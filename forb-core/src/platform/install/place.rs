//! Puts files into an instance, out of the store.

use std::{collections::HashMap, fs, io, path::Path};

use tracing::info;

use super::super::{
    ContentFile, InstalledProject, ProjectKey,
    record::{ContentRecord, world_of},
};
use crate::{
    Dir, Forb, ForbResult,
    content::{Jar, ModCache, ModInfo, jars, off_path, zips},
    dir::inside,
    game::GameFolder,
    if_there::IfThere,
    options::keep_using,
};

/// Puts `files` and what they need into the instance, blocking.
pub(super) fn place(
    forb: &Forb,
    folder: &GameFolder,
    record: &mut ContentRecord,
    files: Vec<ContentFile>,
    needed: Vec<ContentFile>,
    // Projects that `files` need and the instance already has.
    used: Vec<ProjectKey>,
) -> ForbResult<()> {
    let dir = &forb.inner.dir;
    let minecraft = folder.minecraft();
    let mods = jars(&minecraft.join("mods"))?;
    let ids = mod_ids(&forb.inner.mods, &mods)?;

    let mut replaced = Vec::new();
    for file in files {
        let is_old = |path: &str, it: &InstalledProject| {
            let origin = file.origin.as_ref();
            // Each world has its own data packs.
            origin.is_some_and(|new| new.key() == it.key())
                && world_of(path) == world_of(&file.path)
        };
        let old: Vec<_> = record
            .files
            .extract_if(.., |path, it| is_old(path, it))
            .map(|(path, _)| path)
            .collect();

        let same = mod_id(dir, &file)?.and_then(|id| ids.get(&id));
        if let Some(same) = same.filter(|it| it.on && !old.contains(&it.key())) {
            // The player put it there and may want it back.
            fs::rename(&same.path, minecraft.join(off_path(&same.key())))?;
        }
        replaced.extend(old.into_iter().map(|old| (old, file.path.clone())));
        add(dir, &minecraft, record, file)?;
    }
    for file in needed {
        match mod_id(dir, &file)?.and_then(|id| ids.get(&id)) {
            Some(same) if same.on => {}
            Some(same) => fs::rename(&same.path, minecraft.join(same.key()))?,
            None => add(dir, &minecraft, record, file)?,
        }
    }
    for path in record.paths_of(&used) {
        let (on, off) = (
            inside(&minecraft, &path)?,
            inside(&minecraft, &off_path(&path))?,
        );
        if !on.exists() && off.exists() {
            info!("switching on '{path}', which something needs");
            fs::rename(off, on)?;
        }
    }

    // Last, in case copying fails.
    for (old, new) in replaced {
        delete(&inside(&minecraft, &off_path(&old))?)?;
        keep_using(&minecraft, &old, &new)?;
        record.follow(&old, &new);
        if old != new {
            delete(&inside(&minecraft, &old)?)?;
        }
    }
    // Going back further could take away what this one needs.
    record.undos.clear();
    Ok(())
}

/// The mods in an instance by their IDs, blocking.
pub(crate) fn mod_ids<'a>(
    cache: &ModCache,
    mods: &'a [Jar],
) -> ForbResult<HashMap<String, &'a Jar>> {
    let mut ids = HashMap::new();
    for jar in mods {
        if let Some(id) = cache.info(jar)?.id {
            ids.insert(id, jar);
        }
    }
    Ok(ids)
}

/// The ID of a mod in the store, blocking.
pub(crate) fn mod_id(dir: &Dir, file: &ContentFile) -> ForbResult<Option<String>> {
    Ok(ModInfo::read(&dir.store_file(&file.sha1)?).id)
}

/// Puts `file` into the `minecraft` folder, and remembers where it's from, blocking.
pub(crate) fn add(
    dir: &Dir,
    minecraft: &Path,
    record: &mut ContentRecord,
    file: ContentFile,
) -> ForbResult<()> {
    copy_safe(&dir.store_file(&file.sha1)?, &file.dest(minecraft)?)?;
    if let Some(origin) = file.origin {
        record.files.insert(file.path, origin);
    }
    Ok(())
}

/// Copies a file in one step, as a clone where the disk supports it, blocking.
pub(crate) fn copy_safe(from: &Path, to: &Path) -> ForbResult<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = to.with_added_extension("new");
    fs::copy(from, &staged)?;
    Ok(fs::rename(staged, to)?)
}

/// Deletes a file if it's there, blocking.
pub(crate) fn delete(path: &Path) -> io::Result<()> {
    fs::remove_file(path).if_there().map(drop)
}

/// Deletes the file at `path` in a `minecraft` folder, whether or not it's switched on,
/// blocking.
pub(crate) fn delete_both(minecraft: &Path, path: &str) -> ForbResult<()> {
    delete(&inside(minecraft, path)?)?;
    Ok(delete(&inside(minecraft, &off_path(path))?)?)
}

/// What's known about files that are still there, blocking.
pub(crate) fn load(folder: &GameFolder) -> ContentRecord {
    let mut record = ContentRecord::load(&folder.content());
    record.forget_missing(&folder.minecraft());
    record
}

/// Every data pack of a world in a `minecraft` folder that's a file, blocking.
pub(crate) fn placed_data_packs(minecraft: &Path) -> ForbResult<Vec<Jar>> {
    let mut files = Vec::new();
    let worlds = fs::read_dir(minecraft.join("saves")).if_there()?;
    for world in worlds.into_iter().flatten() {
        let folder = world?.path().join("datapacks");
        if folder.is_dir() {
            files.extend(zips(&folder)?);
        }
    }
    Ok(files)
}

/// Every mod, resource pack and shader in a `minecraft` folder that's a file, blocking.
pub(crate) fn placed_files(minecraft: &Path) -> ForbResult<Vec<Jar>> {
    let mut files = jars(&minecraft.join("mods"))?;
    for folder in ["resourcepacks", "shaderpacks"] {
        files.extend(zips(&minecraft.join(folder))?);
    }
    Ok(files)
}
