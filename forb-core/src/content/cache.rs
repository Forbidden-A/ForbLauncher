//! What Forb read from mods already.

use std::{collections::HashMap, path::PathBuf, sync::Mutex, time::SystemTime};

use super::{files::Jar, mod_info::ModInfo};
use crate::{ForbResult, lock::lock};

/// Something about each mod, with when its file changed and its size.
type Known<T> = HashMap<PathBuf, (SystemTime, u64, T)>;

/// What was read from hundreds of jars, once for each one.
#[derive(Debug)]
pub(crate) struct JarCache<T>(Mutex<Known<T>>);

impl<T> Default for JarCache<T> {
    /// An empty cache.
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> JarCache<T> {
    /// What `read` says about `jar`, which is only asked if it's new or has changed,
    /// blocking.
    pub(crate) fn get(&self, jar: &Jar, read: impl FnOnce() -> ForbResult<T>) -> ForbResult<T> {
        let metadata = jar.path.metadata()?;
        let (changed_at, size) = (metadata.modified()?, metadata.len());
        // Switching a mod off only renames it.
        let key = jar.path.with_file_name(&jar.file);
        if let Some((at, bytes, known)) = lock(&self.0).get(&key)
            && (*at, *bytes) == (changed_at, size)
        {
            return Ok(known.clone());
        }

        let new = read()?;
        lock(&self.0).insert(key, (changed_at, size, new.clone()));
        Ok(new)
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
