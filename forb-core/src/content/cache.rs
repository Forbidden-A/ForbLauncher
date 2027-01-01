//! What Forb read from the jars of mods already.

use std::{collections::HashMap, path::PathBuf, sync::Mutex, time::SystemTime};

use super::{files::Jar, mod_info::ModInfo};
use crate::{ForbResult, lock::lock};

/// What was read from a jar, and how its file was then.
#[derive(Debug)]
struct Cached<T> {
    changed_at: SystemTime,
    size: u64,
    value: T,
}

/// What was read from hundreds of jars, by their paths while they're switched on.
#[derive(Debug)]
pub(crate) struct JarCache<T>(Mutex<HashMap<PathBuf, Cached<T>>>);

impl<T> Default for JarCache<T> {
    /// An empty cache.
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> JarCache<T> {
    /// What `read` returned for `jar`, calling it only if the file is new or has changed,
    /// blocking.
    pub(crate) fn get(&self, jar: &Jar, read: impl FnOnce() -> ForbResult<T>) -> ForbResult<T> {
        let metadata = jar.path.metadata()?;
        let (changed_at, size) = (metadata.modified()?, metadata.len());
        // Switching a mod off only renames it.
        let key = jar.path.with_file_name(&jar.file);
        if let Some(cached) = lock(&self.0).get(&key)
            && (cached.changed_at, cached.size) == (changed_at, size)
        {
            return Ok(cached.value.clone());
        }

        let value = read()?;
        let cached = Cached {
            changed_at,
            size,
            value: value.clone(),
        };
        lock(&self.0).insert(key, cached);
        Ok(value)
    }
}

/// What the jars of mods say.
pub(crate) type ModCache = JarCache<ModInfo>;

impl ModCache {
    /// What `jar` says about itself, blocking.
    pub(crate) fn info(&self, jar: &Jar) -> ForbResult<ModInfo> {
        self.get(jar, || Ok(ModInfo::read(&jar.path)))
    }
}
