//! The small file next to each saved list that says how old it is, and which version of it the server sent.

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::{Dir, ForbResult, write::write_safe};

const SIDECAR_VERSION: u32 = 1;

/// When the server was last asked for a cached file, saved next to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Sidecar {
    /// The format of the sidecar itself.
    version: u32,
    pub(super) fetched_at: SystemTime,
    /// The server's name for this version of the file, to ask for newer ones.
    pub(super) etag: Option<String>,
}

impl Sidecar {
    /// A sidecar for a file fetched just now.
    pub(super) fn now(etag: Option<String>) -> Self {
        Self {
            version: SIDECAR_VERSION,
            fetched_at: SystemTime::now(),
            etag,
        }
    }

    /// The sidecar of `cache_file`, or `None` if it's missing, broken or from a newer Forb.
    pub(super) async fn read(cache_file: &Path) -> Option<Self> {
        let path = Dir::sidecar(cache_file);
        let bytes = async_fs::read(&path).await.ok()?;

        match serde_json::from_slice::<Self>(&bytes) {
            Ok(sidecar) if sidecar.version <= SIDECAR_VERSION => Some(sidecar),
            Ok(sidecar) => {
                debug!(
                    "ignoring '{}': format version {} is too new",
                    path.display(),
                    sidecar.version
                );
                None
            }
            Err(error) => {
                debug!("ignoring '{}': {error}", path.display());
                None
            }
        }
    }

    /// Saves this next to `cache_file`.
    pub(super) async fn write(&self, dir: &Dir, cache_file: &Path) -> ForbResult<()> {
        write_safe(dir, &Dir::sidecar(cache_file), serde_json::to_vec(self)?).await
    }

    /// Whether the file is younger than `max_age`, which one from the future never is.
    pub(super) fn is_fresh(&self, max_age: Duration) -> bool {
        SystemTime::now()
            .duration_since(self.fetched_at)
            .is_ok_and(|age| age < max_age)
    }
}

#[cfg(test)]
mod test_sidecar {
    use crate::testing::forb;
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    use futures::executor::block_on;

    use super::Sidecar;
    use crate::Dir;

    const MAX_AGE: Duration = Duration::from_mins(5);

    fn fetched_at(fetched_at: SystemTime) -> Sidecar {
        Sidecar {
            fetched_at,
            ..Sidecar::now(None)
        }
    }

    #[test]
    fn fresh_until_max_age() {
        let now = SystemTime::now();
        assert!(fetched_at(now).is_fresh(MAX_AGE));
        assert!(!fetched_at(now - MAX_AGE).is_fresh(MAX_AGE));
    }

    #[test]
    fn future_is_not_fresh() {
        assert!(!fetched_at(SystemTime::now() + MAX_AGE).is_fresh(MAX_AGE));
    }

    #[test]
    fn reads_what_it_wrote() {
        let (root, forb) = forb();
        let cache_file = root.path().join("list.json");
        let sidecar = Sidecar::now(Some("\"tag\"".into()));

        block_on(sidecar.write(&forb.inner.dir, &cache_file)).unwrap();

        assert!(root.path().join("list.json.meta").is_file());
        assert_eq!(block_on(Sidecar::read(&cache_file)), Some(sidecar));
    }

    #[test]
    fn missing_broken_or_newer_is_none() {
        let root = tempfile::tempdir().unwrap();
        let cache_file = root.path().join("list.json");
        assert_eq!(block_on(Sidecar::read(&cache_file)), None);

        fs::write(Dir::sidecar(&cache_file), "not json").unwrap();
        assert_eq!(block_on(Sidecar::read(&cache_file)), None);

        let newer = Sidecar {
            version: super::SIDECAR_VERSION + 1,
            ..Sidecar::now(None)
        };
        fs::write(
            Dir::sidecar(&cache_file),
            serde_json::to_vec(&newer).unwrap(),
        )
        .unwrap();
        assert_eq!(block_on(Sidecar::read(&cache_file)), None);
    }
}
