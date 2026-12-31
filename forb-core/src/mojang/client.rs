//! Where Mojang's files are, both online and on the disk.

use std::{collections::HashSet, time::Duration};

use crate::{
    Dir, ForbResult, MetadataKind,
    dir::file_name,
    download::{Hash, RemoteFile},
    metadata::MetadataItem,
    mojang::models::{self, Platform},
};

const MANIFEST_ORIGIN: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const ASSETS_ORIGIN: &str = "https://resources.download.minecraft.net";
const MANIFEST_MAX_AGE: Duration = Duration::from_mins(5);
const JAVA_RUNTIMES_ORIGIN: &str = "https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const JAVA_RUNTIMES_MAX_AGE: Duration = Duration::from_hours(1);

/// Mojang's version manifest, as a metadata item.
pub(crate) struct VersionManifestItem;

impl MetadataItem for VersionManifestItem {
    type Output = models::VersionManifest;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::VersionManifest
    }

    /// The list of every version of Minecraft.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        RemoteFile::new("version_manifest_v2.json", MANIFEST_ORIGIN, dir.manifest())
    }

    /// How long the saved list is used without asking again.
    fn max_age(&self) -> Duration {
        MANIFEST_MAX_AGE
    }
}

/// Mojang's list of Java runtimes, as a metadata item.
pub(crate) struct JavaRuntimesItem;

impl MetadataItem for JavaRuntimesItem {
    type Output = models::JavaRuntimes;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::JavaRuntimes
    }

    /// The list of Mojang's Javas.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        RemoteFile::new(
            "java_runtimes.json",
            JAVA_RUNTIMES_ORIGIN,
            dir.mojang_runtimes(),
        )
    }

    /// How long the saved list is used without asking again.
    fn max_age(&self) -> Duration {
        JAVA_RUNTIMES_MAX_AGE
    }
}

impl models::JavaRuntime {
    /// This runtime's file list, saved next to the runtime's folder.
    pub(crate) fn remote_file(
        &self,
        dir: &Dir,
        vendor: &str,
        name: &str,
    ) -> ForbResult<RemoteFile> {
        Ok(RemoteFile {
            expected_hash: Some(Hash::sha1(&self.manifest.sha1)),
            expected_size: Some(self.manifest.size),
            ..RemoteFile::new(
                format!("{name}.json"),
                &self.manifest.url,
                dir.java_file_list(vendor, name)?,
            )
        })
    }
}

impl models::VersionEntry {
    /// This version's JSON.
    pub(crate) fn remote_file(&self, dir: &Dir) -> RemoteFile {
        RemoteFile {
            expected_hash: Some(Hash::sha1(&self.sha1)),
            ..RemoteFile::new(
                format!("{}.json", self.version_id),
                &self.url,
                dir.version_json(&self.version_id),
            )
        }
    }
}

impl models::Artifact {
    /// This library's jar, failing if its path leaves the libraries folder.
    pub(crate) fn remote_file(&self, dir: &Dir) -> ForbResult<RemoteFile> {
        Ok(RemoteFile {
            expected_hash: Some(Hash::sha1(&self.sha1)),
            expected_size: self.size,
            ..RemoteFile::new(file_name(&self.path), &self.url, dir.library(&self.path)?)
        })
    }
}

impl models::AssetIndex {
    /// The asset index file.
    pub(crate) fn remote_file(&self, dir: &Dir) -> RemoteFile {
        RemoteFile {
            expected_hash: Some(Hash::sha1(&self.sha1)),
            expected_size: Some(self.size),
            ..RemoteFile::new(
                format!("{}.json", self.index_id),
                &self.url,
                dir.asset_index(&self.sha1),
            )
        }
    }
}

impl models::AssetObject {
    /// The object's file, shown as `asset`.
    fn remote_file(&self, dir: &Dir, asset: &str) -> RemoteFile {
        let hash = &self.hash;
        let prefix = hash.get(..2).unwrap_or(hash);

        RemoteFile {
            expected_hash: Some(Hash::sha1(hash)),
            expected_size: Some(self.size),
            ..RemoteFile::new(
                asset,
                format!("{ASSETS_ORIGIN}/{prefix}/{hash}"),
                dir.asset_object(hash),
            )
        }
    }
}

impl models::LoggingFile {
    /// The config that tells the game how to write its log.
    pub(crate) fn remote_file(&self, dir: &Dir) -> RemoteFile {
        RemoteFile {
            expected_hash: Some(Hash::sha1(&self.sha1)),
            expected_size: Some(self.size),
            ..RemoteFile::new(&self.id, &self.url, dir.log_config(&self.sha1))
        }
    }
}

impl models::AssetObjects {
    /// Every object once, even when several assets share it.
    pub(crate) fn remote_files(&self, dir: &Dir) -> Vec<RemoteFile> {
        let mut seen = HashSet::new();

        self.objects
            .iter()
            .filter(|(_, object)| seen.insert(&object.hash))
            .map(|(asset, object)| object.remote_file(dir, asset))
            .collect()
    }
}

impl models::VersionJson {
    /// The game's own jar.
    pub(crate) fn client_jar(&self, dir: &Dir) -> RemoteFile {
        let client = &self.downloads.client;

        RemoteFile {
            expected_hash: Some(Hash::sha1(&client.sha1)),
            expected_size: Some(client.size),
            ..RemoteFile::new(
                format!("client-{}.jar", self.version_id),
                &client.url,
                dir.client_jar(&self.version_id),
            )
        }
    }

    /// The libraries this version needs on `platform`.
    pub(crate) fn library_files(
        &self,
        dir: &Dir,
        platform: Platform,
    ) -> ForbResult<Vec<RemoteFile>> {
        let mut files = Vec::new();

        for library in &self.libraries {
            if library.applies(platform)
                && let Some(artifact) = &library.downloads.artifact
            {
                files.push(artifact.remote_file(dir)?);
            }
        }

        // Some versions list the same jar twice, e.g., 1.12.2.
        let mut seen = HashSet::new();
        files.retain(|file| seen.insert(file.dest.clone()));

        Ok(files)
    }

    /// Like `library_files`, without the ones that an installer makes.
    pub(crate) fn library_downloads(
        &self,
        dir: &Dir,
        platform: Platform,
    ) -> ForbResult<Vec<RemoteFile>> {
        let mut files = self.library_files(dir, platform)?;
        files.retain(|file| !file.origin.is_empty());
        Ok(files)
    }

    /// The jars with natives that old versions need unpacked, and what to skip in each.
    pub(crate) fn native_files(
        &self,
        dir: &Dir,
        platform: Platform,
    ) -> ForbResult<Vec<(RemoteFile, Vec<String>)>> {
        let mut files = Vec::new();
        for library in &self.libraries {
            if library.applies(platform)
                && let Some(classifier) = library.natives.as_ref().and_then(|it| it.on(platform))
                && let Some(artifact) = library.downloads.classifiers.get(&classifier)
            {
                let skipped = library.extract.as_ref().map(|it| it.exclude.clone());
                files.push((artifact.remote_file(dir)?, skipped.unwrap_or_default()));
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod test_client {
    use std::{assert_matches, collections::HashSet};

    use tempfile::TempDir;

    use crate::{
        Dir, ForbError,
        mojang::models::{AssetObjects, OsName, Platform, VersionJson},
    };

    const MAC: Platform = Platform {
        os: OsName::Osx,
        arch: "aarch64",
    };

    fn dir() -> (TempDir, Dir) {
        let root = tempfile::tempdir().unwrap();
        let dir = Dir::at(root.path()).unwrap();
        (root, dir)
    }

    #[test]
    fn library_files_of_26_1_2() {
        let (_root, dir) = dir();
        let files = VersionJson::fixture("26.1.2")
            .library_files(&dir, MAC)
            .unwrap();

        assert_eq!(files.len(), 71);
        assert!(files.iter().all(|file| {
            file.dest.starts_with(dir.libraries())
                && file.expected_hash.is_some()
                && file.expected_size.is_some()
        }));
        let size: u64 = files.iter().filter_map(|file| file.expected_size).sum();
        assert_eq!(size, 68_479_970);
    }

    #[test]
    fn nothing_without_an_address_is_downloaded() {
        let (_root, dir) = dir();
        let mut version = VersionJson::fixture("26.1.2");
        let artifact = version.libraries[0].downloads.artifact.as_mut();
        artifact.unwrap().url.clear();
        // It's still needed to play.
        assert_eq!(version.library_files(&dir, MAC).unwrap().len(), 71);
        assert_eq!(version.library_downloads(&dir, MAC).unwrap().len(), 70);
    }

    /// 34 jars, 2 of them listed twice.
    #[test]
    fn repeated_jars_count_once() {
        let (_root, dir) = dir();
        let files = VersionJson::fixture("1.12.2")
            .library_files(&dir, MAC)
            .unwrap();
        let unique: HashSet<_> = files.iter().map(|file| &file.dest).collect();

        assert_eq!(files.len(), 32);
        assert_eq!(unique.len(), files.len());
    }

    #[test]
    fn asset_index_is_named_by_hash() {
        let (_root, dir) = dir();
        let file = VersionJson::fixture("26.1.2").asset_index.remote_file(&dir);
        assert!(
            file.dest
                .ends_with("indexes/054ff714e314c1b874349442442a5d21ddc3f2a8.json")
        );
    }

    #[test]
    fn shared_objects_count_once() {
        const A: &str = "aa00000000000000000000000000000000000001";
        const B: &str = "bb00000000000000000000000000000000000002";

        let (_root, dir) = dir();
        let assets: AssetObjects = serde_json::from_value(serde_json::json!({
            "objects": {
                "minecraft/sounds/a.ogg": { "hash": A, "size": 10 },
                "minecraft/sounds/a_copy.ogg": { "hash": A, "size": 10 },
                "minecraft/lang/b.json": { "hash": B, "size": 20 },
            }
        }))
        .unwrap();
        let mut files = assets.remote_files(&dir);
        files.sort_by(|a, b| a.dest.cmp(&b.dest));

        assert_eq!(files.len(), 2);
        assert!(files[0].dest.ends_with(format!("objects/aa/{A}")));
        assert_eq!(
            files[1].origin,
            format!("https://resources.download.minecraft.net/bb/{B}")
        );
        assert_eq!(files[1].expected_size, Some(20));
        assert_eq!(files[1].name, "minecraft/lang/b.json");
    }

    #[test]
    fn unsafe_library_path_fails() {
        let (_root, dir) = dir();
        for path in ["../../evil.jar", "/tmp/evil.jar"] {
            let mut version = VersionJson::fixture("26.1.2");
            version.libraries[0]
                .downloads
                .artifact
                .as_mut()
                .unwrap()
                .path = path.into();
            assert_matches!(
                version.library_files(&dir, MAC),
                Err(ForbError::UnsafePath(_))
            );
        }
    }
}
