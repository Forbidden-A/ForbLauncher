//! What's being checked and downloaded right now.

use crate::{Forb, lock::lock};

/// A file being hashed right now.
#[derive(Debug, Clone)]
pub struct ActiveCheck {
    /// Name to show, e.g., "fastutil-8.5.18.jar".
    pub name: String,
    pub dest: String,
}

/// A file downloading right now.
#[derive(Debug, Clone)]
pub struct ActiveDownload {
    /// Name to show, e.g., "minecraft/sounds/ambient/cave/cave1.ogg".
    pub name: String,
    pub dest: String,
}

/// A file waiting to retry.
#[derive(Debug, Clone)]
pub struct StrugglingDownload {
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
    /// A copy of the current snapshot.
    pub fn downloads(&self) -> DownloadsSnapshot {
        lock(&self.inner.downloads.snapshot).clone()
    }

    /// Changes the snapshot of the downloads.
    pub(super) fn update_downloads(&self, change: impl FnOnce(&mut DownloadsSnapshot)) {
        self.inner.change(&self.inner.downloads.snapshot, change);
    }
}
