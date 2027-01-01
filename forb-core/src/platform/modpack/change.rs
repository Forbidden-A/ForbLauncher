//! Moves an instance from one version of its modpack to another.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use futures::try_join;
use tempfile::TempDir;
use tracing::{info, warn};

use super::{
    super::{
        ContentFile, InstalledProject,
        install::{add, copy_safe, delete, delete_both, mod_id, mod_ids},
        pack, previous,
        record::ContentRecord,
    },
    ReadyPack, mod_keys,
};
use crate::{
    Dir, Forb, ForbError, ForbResult, InstanceId, LauncherSwitch, TaskKind,
    content::{ModCache, back_up_all, jars, off_path},
    dir::inside,
    game::GameFolder,
    instance::config::with_version,
    platform::ProjectKey,
    walk::files_in,
};

/// Settings that are always the player's, even if a modpack has other ones.
const PLAYERS: [&str; 4] = [
    "options.txt",
    "optionsof.txt",
    "servers.dat",
    "optionsshaders.txt",
];

/// Puts the new version of a pack in the place of the old one, blocking.
pub(crate) fn change(
    dir: &Dir,
    cache: &ModCache,
    folder: &GameFolder,
    record: &mut ContentRecord,
    old: Option<ReadyPack>,
    new: ReadyPack,
    origin: InstalledProject,
) -> ForbResult<()> {
    let minecraft = folder.minecraft();
    info!("the modpack plays {} now", new.version_id);
    let (old_overrides, new_overrides) = (staged(dir, old.as_ref())?, staged(dir, Some(&new))?);
    let new_paths: HashSet<_> = new.files.iter().map(|it| it.path.clone()).collect();

    let old_files = old.map(|it| it.files).unwrap_or_default();
    change_files(dir, cache, &minecraft, record, old_files, new.files)?;
    let overridden = change_overrides(&minecraft, old_overrides.path(), new_overrides.path())?;

    record.pack_mods = Some(mod_keys(&minecraft, |path| {
        new_paths.contains(path) || overridden.contains(path)
    })?);
    record.pack = Some(origin);
    // Those versions belong to the old pack.
    record.undos.clear();
    Ok(())
}

/// The overrides of a pack in a folder of their own, empty without a pack, blocking.
fn staged(dir: &Dir, pack: Option<&ReadyPack>) -> ForbResult<TempDir> {
    let staged = tempfile::tempdir_in(dir.staging())?;
    if let Some(pack) = pack {
        pack::unpack(&pack.zip, &pack.overrides, staged.path())?;
    }
    Ok(staged)
}

/// The project that a file is from, if that's known.
fn project_of(file: &ContentFile) -> Option<ProjectKey> {
    file.origin.as_ref().map(InstalledProject::key)
}

/// The projects of the pack's files that are the same mods as those in the `minecraft` folder, by
/// the paths of the latter, blocking.
fn same_mods(
    dir: &Dir,
    cache: &ModCache,
    minecraft: &Path,
    pack_files: &[ContentFile],
) -> ForbResult<HashMap<String, ProjectKey>> {
    let mut by_id = HashMap::new();
    for file in pack_files.iter().filter(|it| it.path.starts_with("mods/")) {
        if let (Some(id), Some(key)) = (mod_id(dir, file)?, project_of(file)) {
            by_id.insert(id, key);
        }
    }
    let mut same = HashMap::new();
    for jar in jars(&minecraft.join("mods"))? {
        let id = cache.info(&jar)?.id;
        if let Some(key) = id.and_then(|it| by_id.get(&it)) {
            same.insert(jar.key(), key.clone());
        }
    }
    Ok(same)
}

/// Replaces the files that the old version listed, leaving off what's switched off,
/// blocking.
fn change_files(
    dir: &Dir,
    cache: &ModCache,
    minecraft: &Path,
    record: &mut ContentRecord,
    old: Vec<ContentFile>,
    new: Vec<ContentFile>,
) -> ForbResult<()> {
    let mut unwanted = HashSet::new();
    let mut switched_off = HashSet::new();
    // The player could have updated some of the pack's mods.
    let packs: HashSet<_> = old.iter().chain(&new).filter_map(project_of).collect();
    // Or have chosen another platform's file of the same mod.
    let same = same_mods(dir, cache, minecraft, &new)?;
    for (path, origin) in &record.files {
        let twin = record.twin_of(origin).map(InstalledProject::key);
        let keys = [Some(origin.key()), twin, same.get(path).cloned()];
        let keys: Vec<_> = keys.into_iter().flatten().collect();
        if keys.iter().any(|it| packs.contains(it)) {
            if minecraft.join(off_path(path)).exists() {
                switched_off.extend(keys);
            }
            unwanted.insert(path.clone());
        }
    }
    unwanted.extend(old.into_iter().map(|it| it.path));

    for mut file in new {
        file.off |= project_of(&file).is_some_and(|it| switched_off.contains(&it));
        let other = if file.off {
            file.path.clone()
        } else {
            off_path(&file.path)
        };
        unwanted.remove(&file.path);
        add(dir, minecraft, record, file)?;
        delete(&inside(minecraft, &other)?)?;
    }
    for path in unwanted {
        delete_both(minecraft, &path)?;
        record.files.remove(&path);
        record.locked.remove(&path);
    }
    Ok(())
}

/// Replaces the overrides in the folder `old` with the ones in `new` unless the player
/// changed them, returning the paths of the new ones, blocking.
fn change_overrides(minecraft: &Path, old: &Path, new: &Path) -> ForbResult<BTreeSet<String>> {
    let paths = paths_in(new)?;
    for path in &paths {
        let (was, comes) = (old.join(path), new.join(path));
        let here = on_or_off(minecraft, path)?;
        let is_changed_by_pack = !is_same(&was, &comes);
        if here.exists() {
            let is_players = !is_same(&here, &was);
            if is_players && (!is_changed_by_pack || PLAYERS.contains(&path.as_str())) {
                continue;
            }
            if is_players && !is_same(&here, &comes) {
                copy_safe(&here, &here.with_added_extension("old"))?;
            }
        } else if was.exists() && !is_changed_by_pack {
            // The player deleted it.
            continue;
        }
        copy_safe(&comes, &here)?;
    }
    for path in paths_in(old)?.difference(&paths) {
        let here = on_or_off(minecraft, path)?;
        if is_same(&here, &old.join(path)) {
            delete(&here)?;
        }
    }
    Ok(paths)
}

/// Where a file is, which may be switched off, blocking.
fn on_or_off(minecraft: &Path, path: &str) -> ForbResult<PathBuf> {
    let (as_on, as_off) = (
        inside(minecraft, path)?,
        inside(minecraft, &off_path(path))?,
    );
    Ok(if as_off.exists() && !as_on.exists() {
        as_off
    } else {
        as_on
    })
}

/// Adds a pack's files next to what's there, and returns their paths, blocking.
pub(crate) fn join_in(
    dir: &Dir,
    cache: &ModCache,
    minecraft: &Path,
    record: &mut ContentRecord,
    pack: ReadyPack,
) -> ForbResult<Vec<String>> {
    let staged = staged(dir, Some(&pack))?;
    let mods = jars(&minecraft.join("mods"))?;
    let ids = mod_ids(cache, &mods)?;
    let mut added = Vec::new();
    for file in pack.files {
        let origin = file.origin.as_ref();
        let is_there = origin.is_some_and(|it| record.has(&it.key()))
            || inside(minecraft, &file.path)?.exists()
            || mod_id(dir, &file)?.is_some_and(|it| ids.contains_key(&it));
        if !is_there {
            added.push(file.path.clone());
            add(dir, minecraft, record, file)?;
        }
    }
    for path in paths_in(staged.path())? {
        let here = inside(minecraft, &path)?;
        if !here.exists() && !PLAYERS.contains(&path.as_str()) {
            copy_safe(&staged.path().join(&path), &here)?;
            added.push(path);
        }
    }
    Ok(added)
}

/// Whether two files have the same content, blocking.
fn is_same(a: &Path, b: &Path) -> bool {
    let size = |path: &Path| fs::metadata(path).map(|it| it.len()).ok();
    size(a).is_some() && size(a) == size(b) && fs::read(a).ok() == fs::read(b).ok()
}

/// Every file in `folder` by its path in there, blocking.
fn paths_in(folder: &Path) -> ForbResult<BTreeSet<String>> {
    let files = files_in(folder)?.into_iter();
    let paths = files.filter_map(|file| {
        let path = file.strip_prefix(folder).ok()?;
        Some(path.to_string_lossy().replace('\\', "/"))
    });
    Ok(paths.collect())
}

impl Forb {
    /// Moves an instance to another version of its modpack, keeping what the player added
    /// or changed.
    pub async fn change_pack_version(&self, id: &InstanceId, version: &str) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        let record = self.content_record(&folder).await?;
        let Some(old) = record.pack else {
            return Err(ForbError::NoModpack);
        };
        let task = self.start_task(TaskKind::InstallProject {
            name: instance.name.clone(),
        });

        let new = InstalledProject {
            version: version.into(),
            ..old.clone()
        };
        let (contents, zip) = self.pack_contents(&task, &new, &instance.name).await?;
        let loader = contents.loader.clone();
        let settings = self.merged_settings(id).await?;
        let version_id = contents.version_id.clone();
        let (_, pack) = try_join!(
            self.prepare(&version_id, loader.as_ref(), &settings),
            self.ready_pack(&task, contents, zip),
        )?;
        let old = match self.pack_contents(&task, &old, &instance.name).await {
            Ok((contents, zip)) => Some(ReadyPack::new(contents, zip)),
            Err(error) => {
                warn!("can't tell what the old version had: {error}");
                None
            }
        };

        self.back_up_before_changes(&folder).await?;
        let (before, was) = (instance.clone(), instance.clone());
        self.change_record(&folder, move |forb, folder, record| {
            folder.while_unused(|| {
                previous::keep(folder, &before)?;
                change(
                    &forb.inner.dir,
                    &forb.inner.mods,
                    folder,
                    record,
                    old,
                    pack,
                    new,
                )
                .inspect_err(|_| previous::take_back(folder, &before))
            })
        })
        .await?;
        let changed =
            self.change_config(id, |text| with_version(text, &version_id, loader.as_ref()));
        if let Err(error) = changed.await {
            // The new mods don't work with the old version.
            blocking::unblock(move || {
                folder.while_unused(|| {
                    previous::take_back(&folder, &was);
                    Ok(())
                })
            })
            .await
            .unwrap_or_else(|error| warn!("can't take the change back: {error}"));
            return Err(error);
        }
        task.finish();
        info!("'{}' has version {version} of its modpack", instance.name);
        Ok(())
    }

    /// Backs up the worlds, unless the player doesn't want that.
    pub(crate) async fn back_up_before_changes(&self, folder: &GameFolder) -> ForbResult<()> {
        let settings = self.settings().await?.launcher;
        if settings.is_on(LauncherSwitch::WorldBackups) {
            let minecraft = folder.minecraft();
            blocking::unblock(move || back_up_all(&minecraft)).await?;
        }
        Ok(())
    }
}
