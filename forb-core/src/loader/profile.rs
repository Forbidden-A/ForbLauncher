//! What a mod loader changes about a version, and saving that.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{
    Forb, ForbResult, Hash,
    download::hash_of,
    loader::{Loader, maven::MavenId},
    metadata::read_json,
    mojang::models::{Argument, Artifact, Library, LibraryDownloads, VersionJson},
    write::write_safe,
};

/// The format of `LoaderProfile`, where one with another number is worked out again.
const PROFILE_VERSION: u32 = 1;

/// What a mod loader changes about a version, saved so that it's only worked out once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LoaderProfile {
    version: u32,
    /// What the game shows as its version, e.g., "neoforge-21.1.268".
    pub(super) id: String,
    pub(super) main_class: String,
    pub(super) game_arguments: Vec<String>,
    pub(super) java_arguments: Vec<String>,
    pub(super) libraries: Vec<LoaderLibrary>,
    /// Files that installing the loader made.
    pub(super) made: Vec<MadeFile>,
    /// Replaces Mojang's arguments for the game, in versions that have them as one text.
    #[serde(default)]
    pub(super) old_arguments: Option<String>,
}

/// A library that the loader needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct LoaderLibrary {
    /// Its Maven coordinate.
    pub(super) name: String,
    /// Relative to `libraries/`.
    pub(super) path: String,
    pub(super) url: String,
    pub(super) sha1: String,
    pub(super) size: Option<u64>,
}

/// A file that installing the loader made, with the hash that it had then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct MadeFile {
    /// Relative to `libraries/`.
    pub(super) path: String,
    pub(super) sha1: String,
}

impl LoaderLibrary {
    /// The library as a file to download, the way that Mojang describes one.
    pub(super) fn to_artifact(&self) -> Artifact {
        Artifact {
            path: self.path.clone(),
            sha1: self.sha1.clone(),
            size: self.size,
            url: self.url.clone(),
        }
    }

    /// The library as an entry of Mojang's version JSON.
    fn to_library(&self) -> Library {
        Library {
            name: self.name.clone(),
            downloads: LibraryDownloads {
                artifact: Some(self.to_artifact()),
                ..LibraryDownloads::default()
            },
            rules: Vec::new(),
            natives: None,
            extract: None,
        }
    }
}

impl LoaderProfile {
    /// A profile without any libraries or arguments.
    pub(super) fn new(id: String, main_class: String) -> Self {
        Self {
            version: PROFILE_VERSION,
            id,
            main_class,
            game_arguments: Vec::new(),
            java_arguments: Vec::new(),
            libraries: Vec::new(),
            made: Vec::new(),
            old_arguments: None,
        }
    }

    /// Changes Mojang's `version` into one that starts the loader, whose libraries replace
    /// Mojang's versions of the same ones.
    pub(crate) fn apply(&self, version: &mut VersionJson) {
        let loader_ids: Vec<_> = self
            .libraries
            .iter()
            .filter_map(|it| MavenId::parse(&it.name))
            .collect();
        version.libraries.retain(|library| {
            let id = MavenId::parse(&library.name);
            !id.is_some_and(|id| loader_ids.iter().any(|it| it.same_library(&id)))
        });
        let libraries = self.libraries.iter().map(LoaderLibrary::to_library);
        version.libraries.splice(0..0, libraries);

        version.main_class.clone_from(&self.main_class);
        version.launch_name = Some(self.id.clone());
        if let Some(arguments) = &self.old_arguments {
            version.minecraft_arguments = Some(arguments.clone());
        }
        if let Some(arguments) = &mut version.arguments {
            let plain = |text: &String| Argument::Plain(text.clone());
            arguments.jvm.extend(self.java_arguments.iter().map(plain));
            arguments.game.extend(self.game_arguments.iter().map(plain));
        }
    }

    /// Whether every file that installing the loader made is still there and whole.
    async fn is_whole(&self, forb: &Forb) -> ForbResult<bool> {
        let files = self.made.iter().map(|file| {
            let path = forb.inner.dir.library(&file.path)?;
            Ok((path, Hash::sha1(&file.sha1)))
        });
        let files: Vec<(PathBuf, Hash)> = files.collect::<ForbResult<_>>()?;
        let whole = blocking::unblock(move || {
            files
                .iter()
                .all(|(path, hash)| hash_of(path, hash).is_ok_and(|actual| actual == *hash))
        });
        Ok(whole.await)
    }
}

impl Forb {
    /// What was worked out for `loader` before, or `None` if it has to be done again, e.g., as
    /// files that it made are damaged.
    pub(super) async fn saved_profile(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<Option<LoaderProfile>> {
        let path = self.inner.dir.loader_profile(loader, version_id);
        if !path.exists() {
            return Ok(None);
        }

        match read_json::<LoaderProfile>(path).await {
            Ok(profile) if profile.version != PROFILE_VERSION => Ok(None),
            Ok(profile) if profile.is_whole(self).await? => Ok(Some(profile)),
            Ok(_) => {
                warn!("files of {loader} are missing or damaged, installing it again");
                Ok(None)
            }
            Err(error) => {
                warn!("can't read what {loader} needs, working it out again: {error}");
                Ok(None)
            }
        }
    }

    /// Saves what was worked out for `loader`, for the next start.
    pub(super) async fn save_profile(
        &self,
        loader: &Loader,
        version_id: &str,
        profile: &LoaderProfile,
    ) -> ForbResult<()> {
        let path = self.inner.dir.loader_profile(loader, version_id);
        let bytes = serde_json::to_vec_pretty(profile)?;
        write_safe(&self.inner.dir, &path, bytes).await
    }
}
