//! Files whose authors only allow downloads on the website, which Forb takes from the
//! Downloads folder.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_io::Timer;
use tracing::info;

use super::{ContentFile, by_hand::downloads_folder, install::copy_safe};
use crate::{Dir, Forb, ForbError, ForbResult, counted::counted, download::sha1_of, lock::lock};

/// How often Forb looks for new files.
const PAUSE: Duration = Duration::from_secs(1);

/// A file that the player has to download on its website.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedDownload {
    /// The name of the file.
    pub name: String,
    /// The address where the browser downloads it.
    pub page: Option<String>,
    /// Whether it arrived.
    pub done: bool,
}

/// Every file that Forb waits for, by the number of the install that needs it.
#[derive(Debug, Default)]
pub(crate) struct BlockedDownloads {
    next: AtomicU64,
    waiting: Mutex<Vec<(u64, BlockedDownload)>>,
}

/// A file, and where it goes in the store.
type Missing = (ContentFile, PathBuf);

/// Files that Forb waits for until it's dropped.
struct Waiting {
    forb: Forb,
    number: u64,
}

impl Waiting {
    /// Whether the player gave up.
    fn is_stopped(&self) -> bool {
        let waiting = lock(&self.forb.inner.platforms.blocked.waiting);
        waiting.iter().all(|(owner, _)| *owner != self.number)
    }
}

impl Drop for Waiting {
    /// Stops waiting for these files.
    fn drop(&mut self) {
        let number = self.number;
        self.forb
            .change_waiting(|it| it.retain(|(owner, _)| *owner != number));
    }
}

impl Forb {
    /// What the player has to download right now.
    pub fn blocked_downloads(&self) -> Vec<BlockedDownload> {
        let waiting = lock(&self.inner.platforms.blocked.waiting);
        waiting.iter().map(|(_, it)| it.clone()).collect()
    }

    /// Lets everything fail that waits for the player's downloads.
    pub fn stop_waiting_for_downloads(&self) {
        self.change_waiting(Vec::clear);
    }

    /// Changes what Forb waits for in the snapshot.
    fn change_waiting(&self, change: impl FnOnce(&mut Vec<(u64, BlockedDownload)>)) {
        self.inner
            .change(&self.inner.platforms.blocked.waiting, change);
    }

    /// Waits until the player downloaded every file, and copies them into the store.
    pub(super) async fn wait_for_blocked(&self, files: Vec<ContentFile>) -> ForbResult<()> {
        if files.is_empty() {
            return Ok(());
        }
        self.wait_for_blocked_in(downloads_folder()?, files).await
    }

    /// Waits until every file arrived in `folder`, and moves each one into the store.
    pub(super) async fn wait_for_blocked_in(
        &self,
        folder: PathBuf,
        files: Vec<ContentFile>,
    ) -> ForbResult<()> {
        let dir = self.inner.dir.clone();
        let mut missing = blocking::unblock(move || missing_in_store(&dir, files)).await?;
        if missing.is_empty() {
            return Ok(());
        }

        let number = self
            .inner
            .platforms
            .blocked
            .next
            .fetch_add(1, Ordering::Relaxed);
        let waiting = Waiting {
            forb: self.clone(),
            number,
        };
        let shown = missing.iter().map(|(file, _)| BlockedDownload {
            name: file.name().into(),
            page: file.page.clone(),
            done: false,
        });
        let shown: Vec<_> = shown.map(|it| (number, it)).collect();
        self.change_waiting(|it| it.extend(shown));
        let count = counted(missing.len(), "file");
        info!("waiting until the player downloads {count}");

        loop {
            let folder = folder.clone();
            let looked = blocking::unblock(move || take(&folder, missing));
            let arrived;
            (missing, arrived) = looked.await?;
            if missing.is_empty() {
                break;
            }
            if !arrived.is_empty() {
                self.change_waiting(|waiting| {
                    let own = waiting.iter_mut().filter(|(owner, _)| *owner == number);
                    for (_, shown) in own.filter(|(_, waiting)| arrived.contains(&waiting.name)) {
                        shown.done = true;
                    }
                });
            }
            if waiting.is_stopped() {
                let names = missing.iter().map(|(file, _)| file.name().to_owned());
                return Err(ForbError::SomeNotAdded(names.collect()));
            }
            Timer::after(PAUSE).await;
        }
        drop(waiting);
        info!("waiting until the player downloads {count} done");
        Ok(())
    }
}

/// Those of `files` that aren't in the store, and where they go there, blocking.
fn missing_in_store(dir: &Dir, files: Vec<ContentFile>) -> ForbResult<Vec<Missing>> {
    let mut missing = Vec::new();
    for file in files {
        let dest = dir.store_file(&file.sha1)?;
        if !is_it(&dest, &file) {
            missing.push((file, dest));
        }
    }
    Ok(missing)
}

/// Whether `file` is at `path`, comparing the size first since that's quick, blocking.
fn is_it(path: &Path, file: &ContentFile) -> bool {
    let has_size = fs::metadata(path).is_ok_and(|it| it.is_file() && it.len() == file.size);
    has_size && sha1_of(path).is_ok_and(|it| it == file.sha1)
}

/// Copies what's in `folder` under any name, since browsers rename files, returning what's
/// still missing and the names of what arrived, blocking.
fn take(folder: &Path, files: Vec<Missing>) -> ForbResult<(Vec<Missing>, Vec<String>)> {
    let mut there = Vec::new();
    for entry in fs::read_dir(folder)?.flatten() {
        // Browsers can have renamed it in the meantime.
        if let Ok(about) = fs::metadata(entry.path()) {
            there.push((about.len(), entry.path()));
        }
    }
    let (mut missing, mut arrived) = (Vec::new(), Vec::new());
    for (file, dest) in files {
        let mut same_size = there.iter().filter(|(size, _)| *size == file.size);
        match same_size.find(|(_, path)| is_it(path, &file)) {
            Some((_, found)) => {
                copy_safe(found, &dest)?;
                arrived.push(file.name().to_owned());
            }
            None => missing.push((file, dest)),
        }
    }
    Ok((missing, arrived))
}
