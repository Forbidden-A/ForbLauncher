//! What's being checked and downloaded right now.

use std::mem::DropGuard;

use crate::{Forb, lock::lock};

/// A file whose size and hash are being checked right now.
#[derive(Debug, Clone)]
pub struct ActiveCheck {
    /// The name to show, e.g., "fastutil-8.5.18.jar".
    pub name: String,
    /// The path that the file goes to.
    pub dest: String,
}

/// A file downloading right now.
#[derive(Debug, Clone)]
pub struct ActiveDownload {
    /// The name to show, e.g., "minecraft/sounds/ambient/cave/cave1.ogg".
    pub name: String,
    /// The path that the file goes to.
    pub dest: String,
}

/// A file whose download failed, and which waits for the next attempt.
#[derive(Debug, Clone)]
pub struct StrugglingDownload {
    /// The path that the file goes to.
    pub dest: String,
}

/// Every file being checked or downloaded at one moment.
#[derive(Debug, Clone)]
pub struct DownloadsSnapshot {
    pub checking: Vec<ActiveCheck>,
    pub active: Vec<ActiveDownload>,
    pub struggling: Vec<StrugglingDownload>,
}

impl Forb {
    /// A copy of what's being checked and downloaded right now.
    pub fn downloads(&self) -> DownloadsSnapshot {
        lock(&self.inner.downloads.snapshot).clone()
    }

    /// Changes the snapshot with `add` now, and with `remove` once what's returned is dropped.
    pub(super) fn show_in_downloads(
        &self,
        add: impl FnOnce(&mut DownloadsSnapshot),
        remove: impl FnOnce(&mut DownloadsSnapshot),
    ) -> impl Sized {
        self.update_downloads(add);
        DropGuard::new(remove, |remove| self.update_downloads(remove))
    }

    /// Changes the snapshot of the downloads.
    fn update_downloads(&self, change: impl FnOnce(&mut DownloadsSnapshot)) {
        self.inner.change(&self.inner.downloads.snapshot, change);
    }
}
