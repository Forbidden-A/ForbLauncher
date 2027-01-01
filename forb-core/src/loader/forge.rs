//! Forge, whose newer installers work like NeoForge's while older ones only have a list of
//! libraries.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::Deserialize;

use super::neoforge::{Installer, jar_json, open_jar};
use crate::{
    Dir, Forb, ForbError, ForbResult, MetadataKind, NetworkError,
    download::{RemoteFile, sha1_of},
    loader::{
        Loader, LoaderKind, LoaderSetup, LoaderVersion, broken, library_id,
        profile::{LoaderLibrary, LoaderProfile, MadeFile},
    },
    metadata::MetadataItem,
};

/// Where Forge's lists of versions are.
const FILES: &str = "https://files.minecraftforge.net/net/minecraftforge/forge";
/// Forge's own Maven repository.
const MAVEN: &str = "https://maven.minecraftforge.net";
/// The Maven repositories where libraries of old versions can be.
const MAVENS: [&str; 3] = [
    "https://libraries.minecraft.net",
    MAVEN,
    "https://repo1.maven.org/maven2",
];
/// How long a saved list is used without asking again.
const MAX_AGE: Duration = Duration::from_mins(30);

/// The list of all versions of Forge by version of Minecraft, oldest first.
struct ForgeVersionsItem;

/// The list of versions that Forge recommends.
struct PromotionsItem;

#[derive(Debug, Deserialize)]
struct Promotions {
    /// By names like "1.20.1-recommended".
    promos: HashMap<String, String>,
}

/// An old installer's `install_profile.json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldInstallProfile {
    install: OldInstall,
    version_info: OldVersion,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldInstall {
    /// The Maven coordinate of Forge itself.
    path: String,
    /// Its file in the installer.
    file_path: String,
}

/// What an old installer has instead of a `version.json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldVersion {
    id: String,
    main_class: String,
    minecraft_arguments: String,
    libraries: Vec<OldLibrary>,
}

#[derive(Debug, Deserialize)]
struct OldLibrary {
    name: String,
    /// Whether the game needs it, where missing means yes.
    clientreq: Option<bool>,
    /// SHA-1s, where the first one is its own and others are for packed versions.
    #[serde(default)]
    checksums: Vec<String>,
}

/// The file for Forge's list `name`, saved in the cache.
fn listing(name: &str, dir: &Dir) -> RemoteFile {
    let saved_as = format!("forge-{name}");
    let origin = format!("{FILES}/{name}");
    RemoteFile::new(&saved_as, origin, dir.loader_cache().join(&saved_as))
}

impl MetadataItem for ForgeVersionsItem {
    type Output = HashMap<String, Vec<String>>;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::LoaderVersions(LoaderKind::Forge)
    }

    /// The list of all versions.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        listing("maven-metadata.json", dir)
    }

    /// How long the saved list is used without asking again.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

impl MetadataItem for PromotionsItem {
    type Output = Promotions;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::LoaderVersions(LoaderKind::Forge)
    }

    /// The list of recommended versions.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        listing("promotions_slim.json", dir)
    }

    /// How long the saved list is used without asking again.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

/// Forge's own version without Minecraft's before and after it, e.g., "11.15.1.2318" for
/// "1.8.9-11.15.1.2318-1.8.9".
fn short_version<'a>(full: &'a str, version_id: &str) -> &'a str {
    let after = full.strip_prefix(version_id).unwrap_or(full);
    let after = after.strip_prefix('-').unwrap_or(after);
    let short = after.strip_suffix(version_id).unwrap_or(after);
    short.strip_suffix('-').unwrap_or(short)
}

/// Copies the file `name` in the installer `jar` to `dest`, returning its SHA-1, blocking.
fn unpack_file(jar: &Path, loader: &Loader, name: &str, dest: &Path) -> ForbResult<String> {
    let mut archive = open_jar(jar, loader)?;
    let missing = |_| broken(loader, format!("'{name}' is missing"));
    let mut file = archive.by_name(name).map_err(missing)?;
    let folder = dest.parent().unwrap_or(dest);
    fs::create_dir_all(folder)?;
    let mut staged = tempfile::NamedTempFile::new_in(folder)?;
    io::copy(&mut file, staged.as_file_mut())?;
    staged.persist(dest).map_err(|it| it.error)?;
    Ok(sha1_of(dest)?)
}

impl Forb {
    /// The versions of Forge for `version_id`, newest first.
    pub(super) async fn forge_versions(&self, version_id: &str) -> ForbResult<Vec<LoaderVersion>> {
        let mut all_versions = self.load_metadata(&ForgeVersionsItem).await?;
        let versions = all_versions.remove(version_id).unwrap_or_default();
        let promotions = self.load_metadata(&PromotionsItem).await?;
        let recommended = promotions.promos.get(&format!("{version_id}-recommended"));
        let versions = versions.iter().rev().map(|full| {
            let version = short_version(full, version_id).to_owned();
            LoaderVersion {
                stable: recommended == Some(&version),
                version,
            }
        });
        Ok(versions.collect())
    }

    /// Downloads the installer of one version of Forge.
    pub(super) async fn forge_installer_jar(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<PathBuf> {
        let mut versions = self.load_metadata(&ForgeVersionsItem).await?;
        let full = versions
            .remove(version_id)
            .unwrap_or_default()
            .into_iter()
            .find(|full| short_version(full, version_id) == loader.version)
            .unwrap_or_else(|| format!("{version_id}-{}", loader.version));

        let name = format!("forge-{full}-installer.jar");
        let origin = format!("{MAVEN}/net/minecraftforge/forge/{full}/{name}");
        self.download_installer(&name, &origin).await
    }

    /// Finds out what a version of Forge changes, or returns its installer if that's a newer one
    /// that has to run.
    pub(super) async fn forge_setup(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<LoaderSetup> {
        let jar = self.forge_installer_jar(loader, version_id).await?;
        let old_install = blocking::unblock({
            let (jar, loader) = (jar.clone(), loader.clone());
            move || {
                let mut archive = open_jar(&jar, &loader)?;
                // Newer ones have other fields.
                ForbResult::Ok(jar_json(&mut archive, "install_profile.json", &loader).ok())
            }
        });
        match old_install.await? {
            Some(old) => {
                let profile = self.old_forge_profile(loader, old, jar).await?;
                self.save_profile(loader, version_id, &profile).await?;
                Ok(LoaderSetup::Ready(profile))
            }
            None => {
                let installer = Installer::read(loader.clone(), version_id, jar).await?;
                Ok(LoaderSetup::Install(Box::new(installer)))
            }
        }
    }

    /// Unpacks Forge itself from its old installer `jar`, and finds its libraries.
    async fn old_forge_profile(
        &self,
        loader: &Loader,
        old: OldInstallProfile,
        jar: PathBuf,
    ) -> ForbResult<LoaderProfile> {
        let OldInstallProfile {
            install,
            version_info: version,
        } = old;
        let mut profile = LoaderProfile::new(version.id, version.main_class);
        profile.old_arguments = Some(version.minecraft_arguments);

        let path = library_id(loader, &install.path)?.path();
        let dest = self.inner.dir.library(&path)?;
        let sha1 = blocking::unblock({
            let loader = loader.clone();
            move || unpack_file(&jar, &loader, &install.file_path, &dest)
        })
        .await?;
        profile.made.push(MadeFile {
            path: path.clone(),
            sha1: sha1.clone(),
        });
        profile.libraries.push(LoaderLibrary {
            name: install.path.clone(),
            path,
            url: String::new(),
            sha1,
            size: None,
        });

        for library in version.libraries {
            if library.clientreq == Some(false) || library.name == install.path {
                continue;
            }
            let path = library_id(loader, &library.name)?.path();
            let (url, sha1) = self.find_library(&path, &library.checksums).await?;
            profile.libraries.push(LoaderLibrary {
                name: library.name,
                path,
                url,
                sha1,
                size: None,
            });
        }
        Ok(profile)
    }

    /// The address where a library of an old version is today, and its SHA-1, which is the first
    /// of the installer's `checksums` if no repository has it.
    async fn find_library(&self, path: &str, checksums: &[String]) -> ForbResult<(String, String)> {
        let mut last_error = ForbError::UnsafePath(path.into());
        for maven in MAVENS {
            let url = format!("{maven}/{path}");
            match self.fetch_sha1(&url).await {
                Ok(sha1) => return Ok((url, sha1)),
                Err(error) => last_error = error,
            }
        }
        if let (ForbError::Network(NetworkError::BadStatus { .. }), Some(sha1)) =
            (&last_error, checksums.first())
        {
            return Ok((format!("{MAVEN}/{path}"), sha1.clone()));
        }
        Err(last_error)
    }
}

#[cfg(test)]
mod test_forge {
    use super::short_version;

    #[test]
    fn shortens_versions() {
        for (full, version_id, expected) in [
            ("1.20.1-47.4.32", "1.20.1", "47.4.32"),
            ("1.8.9-11.15.1.2318-1.8.9", "1.8.9", "11.15.1.2318"),
            ("26.4-67.0.8", "26.4", "67.0.8"),
        ] {
            assert_eq!(short_version(full, version_id), expected);
        }
    }
}
