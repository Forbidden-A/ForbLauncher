//! Puts files into an instance, out of the store.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
};

use tracing::info;

use super::super::{
    ContentFile, InstalledProject, ProjectKey,
    record::{ContentRecord, world_of},
};
use crate::{
    Dir, Forb, ForbResult,
    content::{Jar, ModCache, ModInfo, free_path, jars, off_path, zips},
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
    let with_ids = mods.iter().map(|it| Ok((forb.inner.mods.info(it)?.id, it)));
    let with_ids = with_ids.collect::<ForbResult<Vec<_>>>()?;

    let mut replaced = Vec::new();
    let mut placed = HashSet::new();
    for file in files {
        let id = mod_id(dir, &file)?;
        // A starter kit can have both platforms' files of one mod.
        if id.clone().is_some_and(|it| !placed.insert(it)) {
            continue;
        }
        let project: Vec<_> = file.origin.iter().map(InstalledProject::key).collect();
        // Each world has its own data packs.
        let mut old = record.paths_of(&project, world_of(&file.path));
        let same = with_ids.iter().filter(|(it, _)| id.is_some() && *it == id);
        for (_, same) in same {
            let path = same.key();
            if old.contains(&path) {
                continue;
            }
            if record.files.contains_key(&path) {
                // Another platform's file of the same mod can be downloaded again.
                old.push(path);
            } else if same.on {
                // The player put it there and may want it back.
                let off = minecraft.join(&path);
                let off = if path == file.path {
                    free_path(&off)?
                } else {
                    off
                };
                fs::rename(&same.path, off_path(&off.to_string_lossy()))?;
            }
        }
        for path in &old {
            record.files.remove(path);
        }
        replaced.extend(old.into_iter().map(|old| (old, file.path.clone())));
        add(dir, &minecraft, record, file)?;
    }
    for file in needed {
        let id = mod_id(dir, &file)?;
        if id.clone().is_some_and(|it| !placed.insert(it)) {
            continue;
        }
        match id.and_then(|id| ids.get(&id)) {
            Some(same) if same.on => {}
            Some(same) => fs::rename(&same.path, minecraft.join(same.key()))?,
            None => add(dir, &minecraft, record, file)?,
        }
    }
    for path in record.paths_of(&used, None) {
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

/// The mods in an instance by their IDs, the one that's switched on if there are two,
/// blocking.
pub(crate) fn mod_ids<'a>(
    cache: &ModCache,
    mods: &'a [Jar],
) -> ForbResult<HashMap<String, &'a Jar>> {
    let mut ids = HashMap::new();
    for jar in mods {
        if let Some(id) = cache.info(jar)?.id {
            let known = ids.entry(id).or_insert(jar);
            if jar.on {
                *known = jar;
            }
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

#[cfg(test)]
mod test_place {
    use std::fs;

    use super::place;
    use crate::{
        Hash,
        download::sha1_of,
        http::FakeServer,
        platform::{
            ContentFile, InstalledProject, Platform,
            record::ContentRecord,
            test_install::{forb, mods_folder, names, origin},
        },
        testing::zip,
    };

    #[test]
    fn replaces_the_same_mod_from_another_platform() {
        let server = FakeServer::start(Box::new(|_, _| (500, String::new())));
        let (root, forb, instance) = forb(&server);
        let (folder, mods) = (instance.game_folder(), mods_folder(&forb, &instance));
        fs::create_dir_all(&mods).unwrap();
        let jar = |path: &std::path::Path, version: &str| {
            let about = format!(r#"{{"id":"apple","version":"{version}"}}"#);
            zip(path, &[("fabric.mod.json", &about)]);
        };
        let new = |name: &str| {
            let path = root.path().join("new.jar");
            jar(&path, "2");
            let sha1 = sha1_of(&path).unwrap();
            let stored = forb.inner.dir.store_file(&sha1).unwrap();
            fs::create_dir_all(stored.parent().unwrap()).unwrap();
            fs::copy(path, stored).unwrap();
            ContentFile {
                path: format!("mods/{name}"),
                url: None,
                page: None,
                mirrors: Vec::new(),
                hash: Hash::sha1(&sha1),
                sha1,
                size: 0,
                origin: Some(InstalledProject {
                    platform: Platform::CurseForge,
                    ..origin("10", "102")
                }),
                off: false,
            }
        };
        let install = |record: &mut ContentRecord, name: &str| {
            place(
                &forb,
                &folder,
                record,
                vec![new(name)],
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        };

        // From Modrinth, with another name or the same one, or left twice by an older Forb.
        for there in [
            &["old.jar"][..],
            &["apple.jar"],
            &["old.jar", "apple.jar.disabled"],
        ] {
            let mut record = ContentRecord::default();
            for name in there {
                jar(&mods.join(name), "1");
                let path = format!("mods/{}", name.trim_end_matches(".disabled"));
                record.files.insert(path, origin("apple", "1"));
            }
            install(&mut record, "apple.jar");
            assert_eq!(names(&mods), ["apple.jar"]);
            assert_eq!(record.files.len(), 1);
            let now = &record.files["mods/apple.jar"];
            assert_eq!(now.platform, Platform::CurseForge);
            fs::remove_file(mods.join("apple.jar")).unwrap();
        }

        // Both in one starter kit.
        let (twice, mut record) = (vec![new("a.jar"), new("b.jar")], ContentRecord::default());
        place(&forb, &folder, &mut record, twice, Vec::new(), Vec::new()).unwrap();
        assert_eq!(names(&mods), ["a.jar"]);
        fs::remove_file(mods.join("a.jar")).unwrap();

        // Nobody could download the player's own one again.
        jar(&mods.join("apple.jar"), "mine");
        install(&mut ContentRecord::default(), "apple.jar");
        assert_eq!(names(&mods), ["apple-2.jar.disabled", "apple.jar"]);
    }
}
