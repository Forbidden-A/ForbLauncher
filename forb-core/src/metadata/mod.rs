//! Lists from servers, saved so that they work offline and aren't loaded each time.

mod sidecar;

use std::{
    fmt, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::de::DeserializeOwned;
use tracing::{trace, warn};

use crate::{
    Dir, Forb, ForbResult, JavaVendor, LoaderKind,
    download::{Ensured, RemoteFile},
};
use sidecar::Sidecar;

/// Which list something is about, for messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataKind {
    /// Every version of Minecraft.
    VersionManifest,
    /// Mojang's own Javas.
    JavaRuntimes,
    /// Javas that someone else than Mojang made.
    Javas(JavaVendor),
    LoaderVersions(LoaderKind),
}

impl fmt::Display for MetadataKind {
    /// Writes the kind for messages, e.g., "version manifest".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetadataKind::VersionManifest => f.write_str("version manifest"),
            MetadataKind::JavaRuntimes => f.write_str("Java runtime list"),
            MetadataKind::Javas(vendor) => write!(f, "list of Javas from {}", vendor.id()),
            MetadataKind::LoaderVersions(loader) => write!(f, "list of {loader} versions"),
        }
    }
}

/// A list from a server that `load_metadata` saves in the cache.
pub(crate) trait MetadataItem: Sync {
    /// What the JSON parses into.
    type Output: DeserializeOwned + Send + 'static;

    /// What it is, for messages about it.
    fn kind(&self) -> MetadataKind;

    /// Where it comes from and where it's cached, though `load_metadata` replaces `etag` and
    /// `validate`.
    fn remote_file(&self, dir: &Dir) -> RemoteFile;

    /// How long the cached copy is used without asking the server.
    fn max_age(&self) -> Duration;
}

/// Reads and parses a JSON file, blocking.
pub(crate) fn parse_json<T: DeserializeOwned>(path: &Path) -> ForbResult<T> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// Reads and parses a JSON file off the calling thread.
pub(crate) async fn read_json<T: DeserializeOwned + Send + 'static>(
    path: PathBuf,
) -> ForbResult<T> {
    blocking::unblock(move || parse_json(&path)).await
}

impl Forb {
    /// Loads `item` from the server if the cache isn't fresh, or else from its cache, even
    /// an old one if the server doesn't answer.
    pub(crate) async fn load_metadata<I: MetadataItem>(&self, item: &I) -> ForbResult<I::Output> {
        let dir = &self.inner.dir;
        let kind = item.kind();
        let file = item.remote_file(dir);
        let cache_file = file.dest.clone();
        let sidecar = Sidecar::read(&cache_file).await;

        if let Some(sidecar) = &sidecar
            && sidecar.is_fresh(item.max_age())
            && let Ok(value) = read_json(cache_file.clone()).await
        {
            trace!("{kind} is fresh");
            return Ok(value);
        }

        let saved_etag = sidecar.and_then(|it| it.etag);
        let file = RemoteFile {
            etag: saved_etag.clone(),
            validate: Some(|path| parse_json::<I::Output>(path).is_ok()),
            ..file
        };

        let new_sidecar = match self.ensure(&file).await {
            Ok(Ensured::Downloaded { etag }) => Some(Sidecar::now(etag)),
            Ok(Ensured::NotModified) => Some(Sidecar::now(saved_etag)),
            Ok(Ensured::AlreadyValid) => None, // Its hash matched, so nobody was asked.
            Err(error) => {
                let Ok(value) = read_json(cache_file).await else {
                    return Err(error);
                };
                warn!("using the cached {kind}: {error}");
                return Ok(value);
            }
        };

        // After the file, so that a crash in between only costs another fetch.
        if let Some(sidecar) = new_sidecar
            && let Err(error) = sidecar.write(dir, &cache_file).await
        {
            warn!("can't save when the {kind} was fetched: {error}");
        }

        read_json(cache_file).await
    }
}

/// Marks `cache_file` as fetched just now, so that a test doesn't need the internet.
#[cfg(all(test, unix))]
pub(crate) fn mark_fresh(dir: &Dir, cache_file: &Path) {
    futures::executor::block_on(Sidecar::now(None).write(dir, cache_file)).unwrap();
}

#[cfg(test)]
mod test_metadata {
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, SystemTime},
    };

    use futures::executor::block_on;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{MetadataItem, sidecar::Sidecar};
    use crate::{Dir, Forb, ForbError, MetadataKind, download::RemoteFile};

    const UNREACHABLE: &str = "https://forb.invalid/";
    /// Prism's flake.lock at a fixed commit.
    const REAL_JSON: &str = "https://raw.githubusercontent.com/PrismLauncher/PrismLauncher/768ddbb61f78841cc0913055a6d87f179fd8b70f/flake.lock";

    struct TestItem(&'static str);

    impl MetadataItem for TestItem {
        type Output = Value;

        fn kind(&self) -> MetadataKind {
            MetadataKind::VersionManifest
        }

        fn remote_file(&self, dir: &Dir) -> RemoteFile {
            RemoteFile::new("test.json", self.0, cache_file(dir))
        }

        fn max_age(&self) -> Duration {
            Duration::from_mins(5)
        }
    }

    fn cache_file(dir: &Dir) -> PathBuf {
        dir.cache().join("test.json")
    }

    /// A Forb with `cached` in its cache, last checked `age` ago.
    fn forb(cached: Option<&str>, age: Option<Duration>) -> (TempDir, Forb) {
        let (root, forb) = crate::testing::forb();
        let dir = &forb.inner.dir;
        fs::create_dir_all(dir.cache()).unwrap();

        if let Some(cached) = cached {
            fs::write(cache_file(dir), cached).unwrap();
        }
        if let Some(age) = age {
            set_age(&forb, age, None);
        }

        (root, forb)
    }

    fn set_age(forb: &Forb, age: Duration, etag: Option<String>) {
        let mut sidecar = Sidecar::now(etag);
        sidecar.fetched_at = SystemTime::now() - age;
        let dir = &forb.inner.dir;
        block_on(sidecar.write(dir, &cache_file(dir))).unwrap();
    }

    fn sidecar(forb: &Forb) -> Sidecar {
        block_on(Sidecar::read(&cache_file(&forb.inner.dir))).unwrap()
    }

    const FRESH: Duration = Duration::from_secs(1);
    const OLD: Duration = Duration::from_hours(1);

    #[test]
    fn fresh_cache_skips_the_network() {
        let (_root, forb) = forb(Some("[1]"), Some(FRESH));
        let loaded = block_on(forb.load_metadata(&TestItem(UNREACHABLE))).unwrap();

        assert_eq!(loaded, json!([1]));
    }

    #[test]
    fn failed_refresh_uses_the_cache() {
        let (_root, forb) = forb(Some("[1]"), Some(OLD));
        let before = sidecar(&forb);
        let loaded = block_on(forb.load_metadata(&TestItem(UNREACHABLE))).unwrap();

        assert_eq!(loaded, json!([1]));
        // So it asks again the next time.
        assert_eq!(sidecar(&forb), before);
    }

    /// Without a usable cache the network error comes back, not the parse error.
    #[test]
    fn failed_refresh_without_cache_fails() {
        for cached in [None, Some("not json")] {
            let (_root, forb) = forb(cached, Some(FRESH));
            let error = block_on(forb.load_metadata(&TestItem(UNREACHABLE))).unwrap_err();

            assert!(matches!(error, ForbError::Network(_)), "{error}");
        }
    }

    /// Downloads, then gets a `304`, which only refreshes the time.
    #[test]
    #[ignore]
    fn downloads_then_not_modified() {
        let (_root, forb) = forb(None, None);
        let first = block_on(forb.load_metadata(&TestItem(REAL_JSON))).unwrap();
        let etag = sidecar(&forb).etag;
        assert!(etag.is_some());

        set_age(&forb, OLD, etag.clone());

        let modified = || {
            fs::metadata(cache_file(&forb.inner.dir))
                .unwrap()
                .modified()
                .unwrap()
        };
        let before = modified();
        let second = block_on(forb.load_metadata(&TestItem(REAL_JSON))).unwrap();

        assert_eq!(second, first);
        assert_eq!(modified(), before); // A 304 leaves the file alone.
        assert_eq!(sidecar(&forb).etag, etag);
        assert!(sidecar(&forb).is_fresh(Duration::from_mins(5)));
    }

    /// A broken cache is downloaded again, even when it's fresh and has an ETag.
    #[test]
    #[ignore]
    fn broken_cache_is_replaced() {
        let (_root, forb) = forb(None, None);
        let first = block_on(forb.load_metadata(&TestItem(REAL_JSON))).unwrap();
        fs::write(cache_file(&forb.inner.dir), "not json").unwrap();

        let second = block_on(forb.load_metadata(&TestItem(REAL_JSON))).unwrap();
        assert_eq!(second, first);
    }
}
