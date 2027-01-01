//! Downloads: checking what's there already, and getting the rest.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use futures::AsyncWriteExt;
use tempfile::TempPath;
use tracing::{debug, error, trace};

use crate::{
    Forb, ForbError, ForbResult,
    counted::counted,
    download::hash::Hasher,
    http::{NetworkBody, NetworkResponse},
    lock::lock,
    task::{AttemptProgress, PartProgress},
    write::staged_file,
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

/// What all downloads share.
#[derive(Debug)]
pub(crate) struct Downloads {
    pub(crate) snapshot: Mutex<DownloadsSnapshot>,
    /// One lock per destination, for as long as someone holds or waits for it.
    pub(crate) path_locks: Mutex<HashMap<PathBuf, Arc<async_lock::Mutex<()>>>>,
    pub(crate) providers: Providers,
    /// One for each file that can be hashed at once.
    pub(crate) verify_permits: async_lock::Semaphore,
}

/// What `ensure` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ensured {
    /// The hash of `dest` was right, so nothing was asked.
    AlreadyValid,
    /// The server said that `dest` is still current.
    NotModified,
    Downloaded {
        /// The server's name for this version of the file, to ask for newer ones.
        etag: Option<String>,
    },
}

/// What a check found at `dest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileState {
    Valid,
    /// There's no expected hash to check `dest` with, whether it's there or not, so the server
    /// has to be asked.
    NoHash,
    Missing,
    WrongSize,
    /// A file that can't be read counts too.
    WrongHash,
}

/// A file to download, and where to put it.
#[derive(Debug, Clone)]
pub(crate) struct RemoteFile {
    /// The name to show, as `dest` only has a hash for some, e.g., assets.
    pub(crate) name: String,
    /// Its address.
    pub(crate) origin: String,
    /// Other addresses, for when `origin` fails.
    pub(crate) mirrors: Vec<String>,
    pub(crate) dest: PathBuf,
    pub(crate) provider: RemoteProvider,
    pub(crate) expected_hash: Option<Hash>,
    pub(crate) expected_size: Option<u64>,
    /// Sent as `If-None-Match` while `dest` exists and passes `validate`.
    pub(crate) etag: Option<String>,
    /// Whether the content of a file is usable, asked before a download moves into place, and
    /// before the etag of `dest` is sent.
    pub(crate) validate: Option<fn(&Path) -> bool>,
}

impl RemoteFile {
    /// A file at `origin` that goes to `dest`, without anything to check it with.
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

    /// The same file, which has to have this SHA-1, and this size if it's known.
    pub(crate) fn with_sha1(self, sha1: impl Into<String>, size: Option<u64>) -> Self {
        Self {
            expected_hash: Some(Hash::sha1(sha1)),
            expected_size: size,
            ..self
        }
    }

    /// Compares `dest` with the expected size and hash, failing if it's a folder.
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

            Ok(match hash_of(&dest, &expected_hash) {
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
        let check = ActiveCheck {
            name: self.name.clone(),
            dest: dest.clone(),
        };
        let _shown = forb.show_in_downloads(
            |snapshot| snapshot.checking.push(check),
            move |snapshot| snapshot.checking.retain(|it| it.dest != dest),
        );

        self.verify().await
    }

    /// Makes sure `dest` is valid, downloading it with retries from `origin` or one of
    /// `mirrors` if not.
    pub(crate) async fn ensure(
        &self,
        forb: &Forb,
        progress: Option<PartProgress<'_>>,
    ) -> ForbResult<Ensured> {
        let mut result = self.ensure_from_origin(forb, progress).await;
        for origin in &self.mirrors {
            let Err(error) = &result else { break };
            debug!("trying '{origin}' instead: {error}");
            let mirror = Self {
                origin: origin.clone(),
                provider: RemoteProvider::of(origin),
                ..self.clone()
            };
            // The first problem says more than the last one.
            result = mirror.ensure_from_origin(forb, progress).await.or(result);
        }
        result
    }

    /// Checks the file, and downloads it from `origin` until it's whole or trying again can't
    /// help.
    async fn ensure_from_origin(
        &self,
        forb: &Forb,
        progress: Option<PartProgress<'_>>,
    ) -> ForbResult<Ensured> {
        let _path_lock = forb.acquire_path_lock(self.dest.clone()).await;
        if self.check(forb).await? == FileState::Valid {
            trace!("skipping '{}', which is fine", self.dest.display());
            return Ok(Ensured::AlreadyValid);
        }

        let mut network_retries = 0;
        let mut content_retries = 0;
        let mut counted_hits = Vec::new(); // Each kind counts once per file.
        loop {
            let error = match self.download_once(forb, progress).await {
                Ok(ensured) => return Ok(ensured),
                Err(error) => error,
            };

            if let Some(hit) = error.breaker_hit()
                && !counted_hits.contains(&hit)
            {
                counted_hits.push(hit);
                lock(forb.breaker(self.provider)).record(self.provider, hit);
            }

            let attempts = 1 + network_retries + content_retries;
            let retries = if matches!(
                error,
                ForbError::HashMismatch { .. } | ForbError::InvalidContent { .. }
            ) {
                &mut content_retries
            } else {
                &mut network_retries
            };
            let Some(wait) = error.retry_policy().wait(*retries) else {
                self.log_giving_up(&error, attempts);
                return Err(error);
            };
            *retries += 1;
            debug!(
                "trying '{}' again in {wait:.1?}, attempt {}: {error}",
                self.dest.display(),
                attempts + 1
            );
            self.wait_to_retry(forb, wait).await;
        }
    }

    /// Notes in the log that the file won't be tried again after this many `attempts`.
    fn log_giving_up(&self, error: &ForbError, attempts: u32) {
        let dest = self.dest.display();
        if matches!(
            error,
            ForbError::ProviderDown { .. } | ForbError::ProviderUnreachable { .. }
        ) {
            debug!("skipping '{dest}': {error}");
        } else {
            let attempts = counted(attempts as usize, "attempt");
            error!("giving up on '{dest}' after {attempts}: {error}");
        }
    }

    /// Waits before the next attempt, and shows the file as struggling meanwhile.
    async fn wait_to_retry(&self, forb: &Forb, wait: Duration) {
        let dest = self.dest.display().to_string();
        let struggling /* Same lol */ = StrugglingDownload { dest: dest.clone() };
        let _shown = forb.show_in_downloads(
            |snapshot| snapshot.struggling.push(struggling),
            move |snapshot| snapshot.struggling.retain(|it| it.dest != dest),
        );
        async_io::Timer::after(wait).await;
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

    /// Asks `origin` for the file once, and puts it at `dest` if it's whole, or leaves `dest` as
    /// it is if the server says that it's still current.
    async fn download_once(
        &self,
        forb: &Forb,
        progress: Option<PartProgress<'_>>,
    ) -> ForbResult<Ensured> {
        let known_etag = self.usable_etag().await;
        let _download_permit = forb.acquire_download_permit(self.provider).await;
        lock(forb.breaker(self.provider)).check(self.provider)?;
        debug!("downloading '{}'", self.origin);
        let network = &forb.inner.network;
        let mut body = match network.get(self.origin.clone(), known_etag).await? {
            NetworkResponse::NotModified => {
                debug!("'{}' is still the same", self.origin);
                return Ok(Ensured::NotModified);
            }
            NetworkResponse::Body(body) => body,
        };

        if let Some(parent) = self.dest.parent() {
            async_fs::create_dir_all(parent).await?;
        }
        let staged = staged_file(&forb.inner.dir.staging(), &self.dest)?;
        let (file, staged_path) = staged.into_parts();
        let mut attempt = progress.map(PartProgress::start_attempt);
        let dest = self.dest.display().to_string();
        let download = ActiveDownload {
            name: self.name.clone(),
            dest: dest.clone(),
        };
        let _shown = forb.show_in_downloads(
            |snapshot| snapshot.active.push(download),
            move |snapshot| snapshot.active.retain(|it| it.dest != dest),
        );

        self.receive(&mut body, file.into(), attempt.as_mut())
            .await?;
        self.move_into_place(staged_path).await?;
        if let Some(attempt) = attempt {
            attempt.keep();
        }
        debug!("downloaded '{}'", self.dest.display());

        Ok(Ensured::Downloaded { etag: body.etag })
    }

    /// Writes `body` to the `staged` file as it arrives, counting it for `attempt`, and fails if
    /// it doesn't have the expected hash.
    async fn receive(
        &self,
        body: &mut NetworkBody,
        mut staged: async_fs::File,
        mut attempt: Option<&mut AttemptProgress<'_>>,
    ) -> ForbResult<()> {
        let mut hasher = self.expected_hash.as_ref().map(Hasher::new);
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
                    path: self.dest.display().to_string(),
                });
            }
            staged.flush().await?; // Its hash is checked before every use.
        } else {
            staged.sync_all().await?;
        }
        Ok(())
    }

    /// Moves the staged file to `dest`, failing if it doesn't pass `validate`.
    async fn move_into_place(&self, staged: TempPath) -> ForbResult<()> {
        if let Some(validate) = self.validate {
            let path = staged.to_path_buf();
            if !blocking::unblock(move || validate(&path)).await {
                return Err(ForbError::InvalidContent {
                    origin: self.origin.clone(),
                    path: self.dest.display().to_string(),
                });
            }
        }

        let dest = self.dest.clone();
        blocking::unblock(|| staged.persist(dest))
            .await
            .map_err(|it| it.error)?;
        Ok(())
    }
}
