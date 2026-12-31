//! Downloads: checking what's there already, and getting the rest.

use std::{
    collections::HashMap,
    fs,
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use futures::AsyncWriteExt;
use tracing::{debug, error, trace};

use crate::{
    Forb, ForbError, ForbResult, counted::counted, download::hash::Hasher, http::NetworkResponse,
    lock::lock, task::PartProgress,
};

pub use hash::{Hash, Hex};
pub(crate) use hash::{hash_of, sha1_of};
pub use limit::RemoteProvider;
pub(crate) use limit::{MAX_DOWNLOADS, Providers, max_verifies};
pub use progress::{ActiveCheck, ActiveDownload, DownloadsSnapshot, StrugglingDownload};

mod hash;
mod limit;
mod progress;
mod retry;
#[cfg(test)]
mod test_ensure;

/// Download state shared by every file.
#[derive(Debug)]
pub(crate) struct Downloads {
    pub(crate) snapshot: Mutex<DownloadsSnapshot>,
    /// One lock per destination, for as long as someone holds or waits for it.
    pub(crate) path_locks: Mutex<HashMap<PathBuf, Arc<async_lock::Mutex<()>>>>,
    pub(crate) providers: Providers,
    pub(crate) verify_permits: async_lock::Semaphore,
}

/// What `ensure` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ensured {
    AlreadyValid,
    /// The server said `dest` is still current.
    NotModified,
    Downloaded {
        etag: Option<String>,
    },
}

/// What a check found at `dest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileState {
    Valid,
    /// Without an expected hash there's nothing to check.
    NoHash,
    Missing,
    WrongSize,
    /// Unreadable files count too.
    WrongHash,
}

/// A file to download, and where to put it.
#[derive(Debug, Clone)]
pub(crate) struct RemoteFile {
    /// Name to show instead of the hash of an asset.
    pub(crate) name: String,
    pub(crate) origin: String,
    /// Where else it is, for when `origin` fails.
    pub(crate) mirrors: Vec<String>,
    pub(crate) dest: PathBuf,
    pub(crate) provider: RemoteProvider,
    pub(crate) expected_hash: Option<Hash>,
    pub(crate) expected_size: Option<u64>,
    /// Sent as `If-None-Match` while `dest` exists and passes `validate`.
    pub(crate) etag: Option<String>,
    /// Checks the staged file before it moves into place.
    pub(crate) validate: Option<fn(&Path) -> bool>,
}

impl RemoteFile {
    /// A file without anything to check it with.
    pub(crate) fn new(name: impl Into<String>, origin: impl Into<String>, dest: PathBuf) -> Self {
        let origin = origin.into();
        Self {
            name: name.into(),
            provider: RemoteProvider::of(&origin),
            origin,
            mirrors: Vec::new(),
            dest,
            expected_hash: None,
            expected_size: None,
            etag: None,
            validate: None,
        }
    }

    /// Compares `dest` with the expected size and hash.
    async fn verify(&self) -> ForbResult<FileState> {
        let Some(expected_hash) = self.expected_hash.clone() else {
            return Ok(FileState::NoHash);
        };
        let expected_size = self.expected_size;
        let dest = self.dest.clone();

        blocking::unblock(move || {
            let Ok(metadata) = fs::metadata(&dest) else {
                return Ok(FileState::Missing);
            };

            if metadata.is_dir() {
                return Err(ForbError::NotAFile(dest.display().to_string()));
            }

            if let Some(size) = expected_size
                && size != metadata.len()
            {
                return Ok(FileState::WrongSize);
            }

            Ok(match hash::hash_of(&dest, &expected_hash) {
                Ok(actual) if actual == expected_hash => FileState::Valid,
                _ => FileState::WrongHash,
            })
        })
        .await
    }

    /// Verifies `dest` when it's this file's turn, and shows it in the snapshot meanwhile.
    pub(crate) async fn check(&self, forb: &Forb) -> ForbResult<FileState> {
        let _verify_permit = forb.acquire_verify_permit().await;
        let dest = self.dest.display().to_string();
        forb.update_downloads(|snapshot| {
            snapshot.checking.push(ActiveCheck {
                name: self.name.clone(),
                dest: dest.clone(),
            });
        });
        let _checking_guard = DropGuard::new(dest, |dest| {
            forb.update_downloads(|snapshot| {
                snapshot.checking.retain(|check| !check.dest.eq(&dest));
            });
        });

        self.verify().await
    }

    /// Makes sure `dest` is valid, downloading it with retries from `origin` or one of
    /// `mirrors` if not.
    pub(crate) async fn ensure(
        &self,
        forb: Forb,
        progress: Option<PartProgress<'_>>,
    ) -> ForbResult<Ensured> {
        let mut result = self.ensure_from_origin(forb.clone(), progress).await;
        for origin in &self.mirrors {
            let Err(error) = &result else { break };
            debug!("trying '{origin}' instead: {error}");
            let mirror = Self {
                origin: origin.clone(),
                provider: RemoteProvider::of(origin),
                ..self.clone()
            };
            // The first problem says more than the last one.
            result = mirror
                .ensure_from_origin(forb.clone(), progress)
                .await
                .or(result);
        }
        result
    }

    /// Checks the file, and downloads it from its own address until it's whole or trying again
    /// can't help.
    async fn ensure_from_origin(
        &self,
        forb: Forb,
        progress: Option<PartProgress<'_>>,
    ) -> ForbResult<Ensured> {
        let _path_lock = forb.acquire_path_lock(self.dest.clone()).await;
        if self.check(&forb).await? == FileState::Valid {
            trace!("skipping '{}', which is fine", self.dest.display());
            return Ok(Ensured::AlreadyValid);
        }

        let mut network_retries = 0;
        let mut hash_retries = 0;
        let mut counted_hits = Vec::new(); // Each kind counts once per file.
        loop {
            let error = match self.download_once(&forb, progress).await {
                Ok(ensured) => return Ok(ensured),
                Err(error) => error,
            };

            if let Some(hit) = error.breaker_hit()
                && !counted_hits.contains(&hit)
            {
                counted_hits.push(hit);
                lock(forb.breaker(self.provider)).record(self.provider, hit);
            }

            let retries = if matches!(
                error,
                ForbError::HashMismatch { .. } | ForbError::InvalidContent { .. }
            ) {
                &mut hash_retries
            } else {
                &mut network_retries
            };
            let Some(wait) = error.retry_policy().wait(*retries) else {
                if matches!(
                    error,
                    ForbError::ProviderDown { .. } | ForbError::ProviderUnreachable { .. }
                ) {
                    debug!("skipping '{}': {error}", self.dest.display());
                } else {
                    let attempts = 1 + network_retries + hash_retries;
                    let attempts = counted(attempts as usize, "attempt");
                    error!(
                        "giving up on '{}' after {attempts}: {error}",
                        self.dest.display()
                    );
                }
                return Err(error);
            };
            *retries += 1;
            let next_try = 1 + network_retries + hash_retries;
            debug!(
                "trying '{}' again in {wait:.1?}, attempt {next_try}: {error}",
                self.dest.display()
            );

            let dest = self.dest.display().to_string();
            let struggling /* Same lol */ = StrugglingDownload { dest: dest.clone() };
            forb.update_downloads(|snapshot| snapshot.struggling.push(struggling));
            let _struggling_guard = DropGuard::new(dest, |dest| {
                forb.update_downloads(|snapshot| {
                    snapshot
                        .struggling
                        .retain(|download| !download.dest.eq(&dest));
                });
            });

            async_io::Timer::after(wait).await;
        }
    }

    /// The etag of `dest`, if the file is there and still good.
    async fn usable_etag(&self) -> Option<String> {
        let etag = self.etag.clone()?;
        let (dest, validate) = (self.dest.clone(), self.validate);
        blocking::unblock(move || {
            if !dest.is_file() {
                return None;
            }
            if validate.is_some_and(|is_valid| !is_valid(&dest)) {
                debug!(
                    "'{}' in the cache is damaged, downloading it again",
                    dest.display()
                );
                return None;
            }
            Some(etag)
        })
        .await
    }

    /// Downloads into staging, checks it, then moves it into place.
    async fn download_once(
        &self,
        forb: &Forb,
        progress: Option<PartProgress<'_>>,
    ) -> ForbResult<Ensured> {
        let etag = self.usable_etag().await;
        let _download_permit = forb.acquire_download_permit(self.provider).await;
        lock(forb.breaker(self.provider)).check(self.provider)?;
        debug!("downloading '{}'", self.origin);
        let mut body = match forb.inner.network.get(self.origin.clone(), etag).await? {
            NetworkResponse::NotModified => {
                debug!("'{}' is still the same", self.origin);
                return Ok(Ensured::NotModified);
            }
            NetworkResponse::Body(body) => body,
        };
        let new_etag = body.etag.take();
        let origin = self.origin.to_string();
        let dest = self.dest.display().to_string();

        let parent = self.dest.parent();
        if let Some(parent) = parent {
            async_fs::create_dir_all(parent).await?;
        }
        let mut staged_prefix = self.dest.file_name().map_or_default(|s| s.to_os_string());
        staged_prefix.push(".");
        let (staged_file, staged_path) = tempfile::Builder::new()
            .prefix(&staged_prefix)
            .tempfile_in(forb.inner.dir.staging())?
            .into_parts();
        let mut staged = async_fs::File::from(staged_file);
        let mut hasher = self.expected_hash.as_ref().map(Hasher::new);

        let download = ActiveDownload {
            name: self.name.clone(),
            dest: dest.clone(),
        };
        let mut attempt = progress.map(PartProgress::start_attempt);

        forb.update_downloads(|snapshot| {
            snapshot.active.push(download);
        });

        let _snapshot_entry_guard = DropGuard::new(dest.clone(), |dest| {
            forb.update_downloads(|snapshot| {
                snapshot.active.retain(|download| !download.dest.eq(&dest));
            });
        });

        while let Some(chunk) = body.next_chunk().await? {
            staged.write_all(&chunk).await?;
            if let Some(hasher) = &mut hasher {
                hasher.update(&chunk);
            }
            if let Some(attempt) = &mut attempt {
                attempt.add(chunk.len() as u64);
            }
        }

        if let (Some(hasher), Some(expected)) = (hasher, &self.expected_hash) {
            let actual = hasher.finish();
            if actual != *expected {
                return Err(ForbError::HashMismatch {
                    expected: expected.clone(),
                    actual,
                    path: dest,
                });
            }
            staged.flush().await?; // Its hash is checked before every use.
        } else {
            staged.sync_all().await?;
        }
        drop(staged);

        if let Some(validate) = self.validate {
            let path = staged_path.to_path_buf();
            if !blocking::unblock(move || validate(&path)).await {
                return Err(ForbError::InvalidContent { origin, path: dest });
            }
        }

        let dest = self.dest.clone();

        blocking::unblock(|| staged_path.persist(dest))
            .await
            .map_err(|e| e.error)?;
        if let Some(attempt) = attempt {
            attempt.keep();
        }
        debug!("downloaded '{}'", self.dest.display());

        Ok(Ensured::Downloaded { etag: new_etag })
    }
}
