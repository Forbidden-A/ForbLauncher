//! How much happens at once: slots for each provider, and one download for each file.

use std::{
    array, fmt,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};

use crate::{Forb, download::retry::Breaker, http::host_of, lock::lock};

/// How many files each provider sends at once.
pub(crate) const MAX_DOWNLOADS: usize = 8;

/// How many files are hashed at once, which is one for each core of the CPU.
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

/// How many `RemoteProvider`s there are, where the last one of them has to be named.
const PROVIDERS: usize = RemoteProvider::CurseForge as usize + 1;

impl RemoteProvider {
    /// Who serves `url`, which is Mojang for every address that isn't listed here.
    pub(crate) fn of(url: &str) -> Self {
        let host = host_of(url);
        let is_at = |domain: &str| host.ends_with(domain);
        if is_at("fabricmc.net") {
            Self::Fabric
        } else if is_at("neoforged.net") {
            Self::NeoForge
        } else if is_at("modrinth.com") {
            Self::Modrinth
        } else if is_at("github.com") || is_at("githubusercontent.com") {
            Self::GitHub
        } else if is_at("gitlab.com") {
            Self::GitLab
        } else if is_at("minecraftforge.net") {
            Self::Forge
        } else if is_at("quiltmc.org") {
            Self::Quilt
        } else if is_at("maven.org") {
            Self::MavenCentral
        } else if is_at("azul.com") {
            Self::Azul
        } else if is_at("adoptium.net") {
            Self::Adoptium
        } else if is_at("mcphackers.org") || is_at("glass-launcher.net") {
            Self::McpHackers
        } else if is_at("curseforge.com") || is_at("forgecdn.net") {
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
    /// Every provider without downloads yet, and with room for `downloads` at once each.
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

/// The lock on one destination, held or still waited for.
pub(crate) struct PathLockGuard {
    forb: Forb,
    dest: PathBuf,
    /// `None` while it waits.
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
    /// Waits for one of `provider`'s download slots, which is free again on drop.
    pub(super) async fn acquire_download_permit(
        &self,
        provider: RemoteProvider,
    ) -> async_lock::SemaphoreGuard<'_> {
        let state = self.inner.downloads.providers.get(provider);
        state.permits.acquire().await
    }

    /// Waits for a turn to hash a file, which ends on drop.
    pub(super) async fn acquire_verify_permit(&self) -> async_lock::SemaphoreGuard<'_> {
        self.inner.downloads.verify_permits.acquire().await
    }

    /// The breaker of one provider.
    pub(super) fn breaker(&self, provider: RemoteProvider) -> &Mutex<Breaker> {
        &self.inner.downloads.providers.get(provider).breaker
    }

    /// Waits until nobody else works on the file at `path`, and keeps others away until the guard
    /// is dropped.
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
