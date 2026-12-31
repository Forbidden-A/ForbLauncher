//! How much happens at once: slots for each provider, and one download for each file.

use std::{
    array, fmt,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};

use crate::{Forb, download::retry::Breaker, http::host_of, lock::lock};

/// Downloads at once per provider.
pub(crate) const MAX_DOWNLOADS: usize = 8;

/// Files hashed at once, one per CPU core.
pub(crate) fn max_verifies() -> usize {
    thread::available_parallelism().map_or(4, |cores| cores.get())
}

/// Who serves a file, each with its own download slots and breaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteProvider {
    Mojang,
    Fabric,
    NeoForge,
    Modrinth,
    GitHub,
    GitLab,
    Forge,
    Quilt,
    MavenCentral,
    Azul,
    Adoptium,
    McpHackers,
    CurseForge,
}

/// How many `RemoteProvider`s there are, which has to name the last one.
const PROVIDERS: usize = RemoteProvider::CurseForge as usize + 1;

impl RemoteProvider {
    /// Who serves `url`, which is Mojang for everything without an own entry.
    pub(crate) fn of(url: &str) -> Self {
        let host = host_of(url);
        let of = |domain: &str| host.ends_with(domain);
        if of("fabricmc.net") {
            Self::Fabric
        } else if of("neoforged.net") {
            Self::NeoForge
        } else if of("modrinth.com") {
            Self::Modrinth
        } else if of("github.com") || of("githubusercontent.com") {
            Self::GitHub
        } else if of("gitlab.com") {
            Self::GitLab
        } else if of("minecraftforge.net") {
            Self::Forge
        } else if of("quiltmc.org") {
            Self::Quilt
        } else if of("maven.org") {
            Self::MavenCentral
        } else if of("azul.com") {
            Self::Azul
        } else if of("adoptium.net") {
            Self::Adoptium
        } else if of("mcphackers.org") || of("glass-launcher.net") {
            Self::McpHackers
        } else if of("curseforge.com") || of("forgecdn.net") {
            Self::CurseForge
        } else {
            Self::Mojang
        }
    }
}

/// The download slots and breaker of one provider.
#[derive(Debug)]
pub(crate) struct ProviderState {
    permits: async_lock::Semaphore,
    breaker: Mutex<Breaker>,
}

impl ProviderState {
    /// No downloads yet, and room for `downloads` at once.
    fn new(downloads: usize) -> Self {
        Self {
            permits: async_lock::Semaphore::new(downloads),
            breaker: Mutex::default(),
        }
    }
}

/// The state of every provider.
#[derive(Debug)]
pub(crate) struct Providers([ProviderState; PROVIDERS]);

impl Providers {
    /// `downloads` is how many each one sends at once.
    pub(crate) fn new(downloads: usize) -> Self {
        Self(array::from_fn(|_| ProviderState::new(downloads)))
    }

    /// The state of one provider.
    fn get(&self, provider: RemoteProvider) -> &ProviderState {
        &self.0[provider as usize]
    }
}

impl fmt::Display for RemoteProvider {
    /// Writes the name that players know.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mojang => "Mojang",
            Self::Fabric => "Fabric",
            Self::NeoForge => "NeoForge",
            Self::Modrinth => "Modrinth",
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
            Self::Forge => "Forge",
            Self::Quilt => "Quilt",
            Self::MavenCentral => "Maven Central",
            Self::Azul => "Azul",
            Self::Adoptium => "Adoptium",
            Self::McpHackers => "MCPHackers",
            Self::CurseForge => "CurseForge",
        })
    }
}

/// Holds the lock on one destination, or waits for it.
pub(crate) struct PathLockGuard {
    forb: Forb,
    dest: PathBuf,
    lock: Option<async_lock::MutexGuardArc<()>>,
}

impl Drop for PathLockGuard {
    /// Releases the lock, and forgets it if nobody else waits for it.
    fn drop(&mut self) {
        let mut path_locks = lock(&self.forb.inner.downloads.path_locks);
        self.lock = None;
        // Only the map's copy is left.
        if path_locks.get(&self.dest).map(Arc::strong_count) == Some(1) {
            path_locks.remove(&self.dest);
        }
    }
}

impl Forb {
    /// Waits for one of `provider`'s download slots.
    pub(super) async fn acquire_download_permit(
        &self,
        provider: RemoteProvider,
    ) -> async_lock::SemaphoreGuard<'_> {
        let provider = self.inner.downloads.providers.get(provider);
        provider.permits.acquire().await
    }

    /// Waits for a turn to hash a file.
    pub(super) async fn acquire_verify_permit(&self) -> async_lock::SemaphoreGuard<'_> {
        self.inner.downloads.verify_permits.acquire().await
    }

    /// The breaker of one provider.
    pub(super) fn breaker(&self, provider: RemoteProvider) -> &Mutex<Breaker> {
        &self.inner.downloads.providers.get(provider).breaker
    }

    /// Waits until no one else is working on `path`.
    pub(crate) async fn acquire_path_lock(&self, path: PathBuf) -> PathLockGuard {
        // It's there before the wait, so that a cancelled one cleans up too.
        let mut guard = PathLockGuard {
            forb: self.clone(),
            dest: path.clone(),
            lock: None,
        };
        let path_lock = lock(&self.inner.downloads.path_locks)
            .entry(path)
            .or_default()
            .clone();
        guard.lock = Some(path_lock.lock_arc().await);
        guard
    }
}
