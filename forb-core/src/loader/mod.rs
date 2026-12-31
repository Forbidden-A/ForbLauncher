//! Mod loaders: their versions, and what they change about Minecraft.

use std::{fmt, path::PathBuf};

use crate::{
    Forb, ForbError, ForbResult, Hash,
    dir::{ensure_is_relative, file_name},
    download::RemoteFile,
    loader::{fabric::FabricVersionsItem, maven::MavenId, neoforge::NeoForgeVersionsItem},
    versions::best_place,
};
pub(crate) use neoforge::Installer;
use profile::LoaderProfile;

mod fabric;
mod forge;
mod maven;
mod neoforge;
pub(crate) mod old_window;
mod profile;

/// A mod loader that Forb supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoaderKind {
    Fabric,
    NeoForge,
    Forge,
    Quilt,
}

impl LoaderKind {
    pub const ALL: [Self; 4] = [Self::Fabric, Self::NeoForge, Self::Forge, Self::Quilt];

    /// Its name in files, e.g., "neoforge".
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::NeoForge => "neoforge",
            Self::Forge => "forge",
            Self::Quilt => "quilt",
        }
    }

    /// Its ID in the instances of Prism Launcher.
    pub(crate) fn uid(self) -> &'static str {
        match self {
            Self::Fabric => "net.fabricmc.fabric-loader",
            Self::Quilt => "org.quiltmc.quilt-loader",
            Self::NeoForge => "net.neoforged",
            Self::Forge => "net.minecraftforge",
        }
    }

    /// The one that a file or platform calls `id`, if Forb knows it.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|it| it.id().eq_ignore_ascii_case(id))
    }
}

impl fmt::Display for LoaderKind {
    /// Writes the loader's own name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fabric => "Fabric",
            Self::NeoForge => "NeoForge",
            Self::Forge => "Forge",
            Self::Quilt => "Quilt",
        })
    }
}

/// One version of a mod loader, e.g., "NeoForge 21.1.268".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Loader {
    pub kind: LoaderKind,
    pub version: String,
}

impl Loader {
    /// Whether it can read the classes of Java 25 instead of crashing.
    pub(crate) fn runs_on_java_25(&self) -> bool {
        let first = match self.kind {
            LoaderKind::Fabric => "0.16.14",
            LoaderKind::Quilt => "0.29.0",
            // Their big packs are only tested with Mojang's Java.
            LoaderKind::NeoForge | LoaderKind::Forge => return false,
        };
        version_key(&self.version) >= version_key(first)
    }
}

impl fmt::Display for Loader {
    /// Writes the loader's name and version.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind, self.version)
    }
}

/// A version of a mod loader that players can pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderVersion {
    pub version: String,
    /// Whether its makers recommend it.
    pub stable: bool,
}

impl LoaderVersion {
    /// The place of the one that Forb would choose: the newest one that's recommended.
    pub fn best(versions: &[Self]) -> Option<usize> {
        best_place(versions, |it| it.stable)
    }
}

/// What to sort versions like "0.30.2" and "0.31.0-beta.9" by, where a beta comes before its
/// release.
fn version_key(version: &str) -> (Vec<u32>, bool, Vec<u32>) {
    let numbers = |text: &str| text.split('.').filter_map(|it| it.parse().ok()).collect();
    // What follows a "+" names a build.
    let version = version.split('+').next().unwrap_or(version);
    match version.split_once('-') {
        Some((release, beta)) => (numbers(release), false, numbers(beta)),
        None => (numbers(version), true, Vec::new()),
    }
}

/// What a version of Minecraft needs to start with a loader.
pub(crate) enum LoaderSetup {
    /// It was worked out before, or there's nothing to install.
    Ready(LoaderProfile),
    /// The installer has to run once its files are there.
    Install(Box<Installer>),
}

impl Forb {
    /// Downloads the installer of `loader` for `version_id`, failing if it doesn't have one.
    pub(crate) async fn installer_jar(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<PathBuf> {
        match loader.kind {
            LoaderKind::NeoForge => self.neoforge_installer_jar(loader).await,
            LoaderKind::Forge => self.forge_installer_jar(loader, version_id).await,
            kind => Err(ForbError::UnsupportedLoader(kind.to_string())),
        }
    }

    /// The versions of `kind` that can start `version_id`, newest first, empty if there's
    /// none.
    pub async fn loader_versions(
        &self,
        kind: LoaderKind,
        version_id: &str,
    ) -> ForbResult<Vec<LoaderVersion>> {
        match kind {
            LoaderKind::Fabric | LoaderKind::Quilt => {
                let item = FabricVersionsItem { kind, version_id };
                let all_versions = self.load_metadata(&item).await?;
                let java = self.version_json(version_id).await?.java_version;
                let versions = fabric::listed(all_versions, kind, java.major_version);
                Ok(match kind {
                    LoaderKind::Quilt => self.with_profile(versions, kind, version_id).await,
                    _ => versions,
                })
            }
            LoaderKind::Forge => self.forge_versions(version_id).await,
            LoaderKind::NeoForge => {
                let versions = self.load_metadata(&NeoForgeVersionsItem).await?;
                Ok(versions.listed(version_id))
            }
        }
    }

    /// Finds out what `loader` changes about `version_id`, or what installs it, using what was
    /// saved before if there's something.
    pub(crate) async fn loader_setup(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<LoaderSetup> {
        // Somebody else's instance can say anything, and it's in the name of a file.
        ensure_is_relative(&loader.version)?;
        if let Some(profile) = self.saved_profile(loader, version_id).await? {
            return Ok(LoaderSetup::Ready(profile));
        }

        match loader.kind {
            LoaderKind::Fabric | LoaderKind::Quilt => {
                let profile = self.fabric_profile(loader, version_id).await?;
                self.save_profile(loader, version_id, &profile).await?;
                Ok(LoaderSetup::Ready(profile))
            }
            LoaderKind::NeoForge => {
                let installer = self.neoforge_installer(loader, version_id).await?;
                Ok(LoaderSetup::Install(Box::new(installer)))
            }
            LoaderKind::Forge => self.forge_setup(loader, version_id).await,
        }
    }

    /// Downloads a mod loader's installer from `origin` into the cache as `name`.
    async fn download_installer(&self, name: &str, origin: &str) -> ForbResult<PathBuf> {
        let jar = self.inner.dir.loader_cache().join(name);
        let file = RemoteFile {
            expected_hash: Some(Hash::sha1(self.fetch_sha1(origin).await?)),
            ..RemoteFile::new(name, origin, jar.clone())
        };
        self.ensure(&file).await?;
        Ok(jar)
    }

    /// Downloads a small text without keeping its file.
    pub(crate) async fn fetch(&self, origin: &str) -> ForbResult<String> {
        let folder = tempfile::tempdir_in(self.inner.dir.staging())?;
        let dest = folder.path().join("text");
        let file = RemoteFile::new(file_name(origin), origin, dest.clone());
        self.ensure(&file).await?;
        Ok(async_fs::read_to_string(dest).await?)
    }

    /// The SHA-1 that a Maven repository has next to the file at `url`.
    async fn fetch_sha1(&self, url: &str) -> ForbResult<String> {
        let origin = format!("{url}.sha1");
        let text = self.fetch(&origin).await?;
        let sha1 = text.split_whitespace().next().unwrap_or_default();
        if sha1.len() == 40 && sha1.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(sha1.to_ascii_lowercase())
        } else {
            Err(ForbError::InvalidContent {
                path: origin.clone(),
                origin,
            })
        }
    }
}

/// Reads the Maven coordinate `name` of a library, failing if it isn't one.
fn library_id<'a>(loader: &Loader, name: &'a str) -> ForbResult<MavenId<'a>> {
    MavenId::parse(name).ok_or_else(|| broken(loader, format!("bad library '{name}'")))
}

/// The error for a loader whose files aren't as expected.
fn broken(loader: &Loader, reason: String) -> ForbError {
    ForbError::BrokenLoader {
        loader: loader.clone(),
        reason,
    }
}

#[cfg(test)]
mod test_loader {
    use crate::testing::forb;
    use futures::executor::block_on;

    use super::{Loader, LoaderKind, LoaderSetup};
    use crate::Forb;

    const VERSION: &str = "1.21.1";

    /// The newest one that its makers recommend.
    fn newest(forb: &Forb, kind: LoaderKind) -> Loader {
        let versions = block_on(forb.loader_versions(kind, VERSION)).unwrap();
        let stable = versions.into_iter().find(|it| it.stable).unwrap();
        Loader {
            kind,
            version: stable.version,
        }
    }

    #[test]
    fn ids_can_be_in_any_case() {
        assert_eq!(LoaderKind::from_id("neoforge"), Some(LoaderKind::NeoForge));
        assert_eq!(LoaderKind::from_id("NeoForge"), Some(LoaderKind::NeoForge));
        assert_eq!(LoaderKind::from_id("liteloader"), None);
    }

    #[test]
    #[ignore = "needs the internet"]
    fn fabric_is_worked_out_once() {
        let (_root, forb) = forb();
        let loader = newest(&forb, LoaderKind::Fabric);
        let LoaderSetup::Ready(profile) = block_on(forb.loader_setup(&loader, VERSION)).unwrap()
        else {
            panic!("Fabric has no installer");
        };
        assert!(profile.libraries.len() > 5);
        assert!(profile.libraries.iter().all(|it| it.sha1.len() == 40));

        let saved = block_on(forb.saved_profile(&loader, VERSION)).unwrap();
        assert_eq!(saved, Some(profile));
    }

    /// One version for each kind of installer that Forge had.
    #[test]
    #[ignore = "needs the internet"]
    fn forge_and_quilt_are_there() {
        let (_root, forb) = forb();
        for version_id in ["1.21.1", "1.20.1", "1.16.5", "1.12.2", "1.7.10"] {
            let versions = block_on(forb.loader_versions(LoaderKind::Forge, version_id)).unwrap();
            let loader = Loader {
                kind: LoaderKind::Forge,
                version: versions[0].version.clone(),
            };
            let setup = block_on(forb.loader_setup(&loader, version_id));
            assert!(setup.is_ok(), "{version_id}: {}", setup.err().unwrap());
        }
        let versions = block_on(forb.loader_versions(LoaderKind::Quilt, VERSION)).unwrap();
        let loader = Loader {
            kind: LoaderKind::Quilt,
            version: versions[0].version.clone(),
        };
        let setup = block_on(forb.loader_setup(&loader, VERSION)).unwrap();
        assert!(matches!(setup, LoaderSetup::Ready(_)));
    }

    #[test]
    #[ignore = "needs the internet"]
    fn neoforge_has_an_installer() {
        let (_root, forb) = forb();
        let loader = newest(&forb, LoaderKind::NeoForge);
        let setup = block_on(forb.loader_setup(&loader, VERSION)).unwrap();
        assert!(matches!(setup, LoaderSetup::Install(_)));
    }
}
