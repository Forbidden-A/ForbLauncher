//! Fabric's API <https://github.com/FabricMC/fabric-meta>, and Quilt's with the same shape
//! <https://meta.quiltmc.org>.

use std::{cmp::Reverse, collections::BTreeMap, time::Duration};

use futures::future::join_all;
use serde::Deserialize;
use tracing::warn;

use crate::{
    Dir, Forb, ForbError, ForbResult, MetadataKind, NetworkError,
    download::RemoteFile,
    loader::{
        Loader, LoaderKind, LoaderVersion, broken,
        maven::MavenId,
        profile::{LoaderLibrary, LoaderProfile},
        version_key,
    },
    metadata::{MetadataItem, read_json},
    write::write_safe,
};

const MAX_AGE: Duration = Duration::from_mins(30);

/// The versions of Fabric or Quilt that work with one version of Minecraft.
pub(super) struct FabricVersionsItem<'a> {
    pub(super) kind: LoaderKind,
    pub(super) version_id: &'a str,
}

/// The address that lists the loader's versions.
fn api(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Quilt => "https://meta.quiltmc.org/v3/versions/loader",
        _ => "https://meta.fabricmc.net/v2/versions/loader",
    }
}

/// One of Fabric's versions, with things that Forb doesn't need.
#[derive(Debug, Deserialize)]
pub(super) struct FabricVersion {
    loader: FabricLoader,
}

#[derive(Debug, Deserialize)]
struct FabricLoader {
    version: String,
    /// Quilt doesn't say.
    stable: Option<bool>,
}

/// Fabric's version JSON, on top of Mojang's.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FabricJson {
    id: String,
    main_class: String,
    #[serde(default)]
    arguments: FabricArguments,
    libraries: Vec<FabricLibrary>,
}

#[derive(Debug, Default, Deserialize)]
struct FabricArguments {
    #[serde(default)]
    game: Vec<String>,
    #[serde(default)]
    jvm: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct FabricLibrary {
    name: String,
    /// The Maven repository.
    url: String,
    /// Fabric doesn't list it for every library.
    sha1: Option<String>,
    size: Option<u64>,
}

impl MetadataItem for FabricVersionsItem<'_> {
    type Output = Vec<FabricVersion>;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::LoaderVersions(self.kind)
    }

    /// The list of versions for one version of Minecraft.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        let Self { kind, version_id } = self;
        let name = format!("{}-versions-{version_id}.json", kind.id());
        let origin = format!("{}/{version_id}", api(*kind));
        RemoteFile::new(&name, origin, dir.loader_cache().join(&name))
    }

    /// How long the saved list is used without asking again.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

/// Whether a version of Fabric or Quilt can start a Minecraft that needs Java `java`.
fn can_start(kind: LoaderKind, version: &str, java: u32) -> bool {
    // The first ones that can, as their source code says.
    let (fabric, quilt) = match java {
        // Minecraft isn't obfuscated anymore since it needs Java 25.
        25.. => ("0.18.0", "0.30.0-beta.5"),
        // Older ones can't read classes for Java 21.
        21.. => ("0.14.20", "0.19.0"),
        _ => return true,
    };
    let first = if kind == LoaderKind::Quilt {
        quilt
    } else {
        fabric
    };
    version_key(version) >= version_key(first)
}

/// The ones that can start a Minecraft that needs Java `java`, newest first, without the
/// betas before the newest release.
pub(super) fn listed(
    versions: Vec<FabricVersion>,
    kind: LoaderKind,
    java: u32,
) -> Vec<LoaderVersion> {
    let versions = versions.into_iter().map(|version| LoaderVersion {
        stable: match version.loader.stable {
            Some(stable) => stable,
            None => !version.loader.version.contains('-'),
        },
        version: version.loader.version,
    });
    let mut versions: Vec<_> = versions
        .filter(|it| can_start(kind, &it.version, java))
        .collect();
    versions.sort_by_cached_key(|it| Reverse(version_key(&it.version)));

    let mut has_release = false;
    versions.retain(|version| {
        let is_beta = version.version.contains('-');
        has_release |= !is_beta;
        !is_beta || !has_release
    });
    versions
}

/// The address of the JSON for one version of the loader and of Minecraft.
fn profile_origin(kind: LoaderKind, version: &str, version_id: &str) -> String {
    format!("{}/{version_id}/{version}/profile/json", api(kind))
}

/// Whether a server answered that it doesn't have a file.
fn is_missing(error: &ForbError) -> bool {
    matches!(
        error,
        ForbError::Network(NetworkError::BadStatus { status: 404, .. })
    )
}

impl Forb {
    /// Leaves out `versions` that can't be installed, which Quilt lists too.
    pub(super) async fn with_profile(
        &self,
        versions: Vec<LoaderVersion>,
        kind: LoaderKind,
        version_id: &str,
    ) -> Vec<LoaderVersion> {
        // The answers don't change, and there's one request for each version.
        let name = format!("{}-profiles-{version_id}.json", kind.id());
        let path = self.inner.dir.loader_cache().join(name);
        let known: BTreeMap<String, bool> = read_json(path.clone()).await.unwrap_or_default();
        let checks = versions.iter().map(|version| async {
            if let Some(is_there) = known.get(&version.version) {
                return Some(*is_there);
            }
            let origin = profile_origin(kind, &version.version, version_id);
            match self.fetch(&origin).await {
                Ok(_) => Some(true),
                Err(error) if is_missing(&error) => Some(false),
                // Without the internet, nobody knows.
                Err(_) => None,
            }
        });
        let found = join_all(checks).await;
        let names = versions.iter().map(|it| it.version.clone());
        let now: BTreeMap<_, _> = names
            .zip(&found)
            .filter_map(|(name, it)| Some((name, (*it)?)))
            .collect();
        if now != known
            && let Ok(bytes) = serde_json::to_vec(&now)
            && let Err(error) = write_safe(&self.inner.dir, &path, bytes).await
        {
            warn!("can't save which versions of {kind} are there: {error}");
        }
        let checked = versions.into_iter().zip(found);
        checked
            .filter(|(_, it)| *it != Some(false))
            .map(|(version, _)| version)
            .collect()
    }

    /// Asks Fabric or Quilt what `loader` needs.
    pub(super) async fn fabric_profile(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<LoaderProfile> {
        let origin = profile_origin(loader.kind, &loader.version, version_id);
        let text = self.fetch(&origin).await?;
        let json: FabricJson = serde_json::from_str(&text)?;

        let mut profile = LoaderProfile::new(json.id, json.main_class);
        profile.game_arguments = json.arguments.game;
        profile.java_arguments = json.arguments.jvm;
        for library in json.libraries {
            let Some(id) = MavenId::parse(&library.name) else {
                return Err(broken(loader, format!("bad library '{}'", library.name)));
            };
            let path = id.path();
            let url = format!("{}/{path}", library.url.trim_end_matches('/'));
            let sha1 = match library.sha1 {
                Some(sha1) => sha1,
                None => self.fetch_sha1(&url).await?,
            };
            profile.libraries.push(LoaderLibrary {
                name: library.name,
                path,
                url,
                sha1,
                size: library.size,
            });
        }

        Ok(profile)
    }
}

#[cfg(test)]
mod test_fabric {
    use super::{FabricVersion, LoaderKind, listed};

    fn names(java: u32) -> Vec<String> {
        // Some of its list for 1.21.11.
        let versions = [
            "0.20.0-beta.9",
            "0.24.0",
            "0.31.0-beta.9",
            "0.31.0-beta.10",
            "0.23.1",
            "0.18.1",
            "0.30.2",
            "0.30.2-beta.1",
        ];
        let json = versions.map(|it| format!(r#"{{"loader":{{"version":"{it}"}}}}"#));
        let versions: Vec<FabricVersion> =
            serde_json::from_str(&format!("[{}]", json.join(","))).unwrap();
        let listed = listed(versions, LoaderKind::Quilt, java);
        assert_eq!(
            listed.iter().find(|it| it.stable).unwrap().version,
            "0.30.2"
        );
        listed.into_iter().map(|it| it.version).collect()
    }

    #[test]
    fn sorts_what_quilt_lists() {
        // The betas before 0.30.2 are gone.
        let newer = ["0.31.0-beta.10", "0.31.0-beta.9", "0.30.2"];
        assert_eq!(names(25), newer);
        assert_eq!(names(21)[..3], newer);
        assert_eq!(names(21)[3..], ["0.24.0", "0.23.1"]);
        assert_eq!(names(17)[3..], ["0.24.0", "0.23.1", "0.18.1"]);
    }
}
