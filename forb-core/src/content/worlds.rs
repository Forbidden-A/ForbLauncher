//! Worlds: listing, copying, renaming and deleting them, and their backups.

use std::{
    cmp::Reverse,
    fs, iter,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::{Local, NaiveDateTime};
use fastnbt::Value;
use tracing::info;

use super::{
    Pack, entries,
    nbt::{self, find, get, number, text},
    packs,
};
use crate::{
    Forb, ForbError, ForbResult, InstanceId,
    archive::{Archive, unzip},
    dir::ensure_is_relative,
    game::{GameFolder, copy_with_links},
    instance::name::{self, free_name},
    trash::move_to_trash,
    walk::files_in,
};

/// The file that says what a world is called and how it's played.
pub(crate) const LEVEL: &str = "level.dat";
/// How the names of backups start, like Minecraft's own.
const BACKUP_TIME: &str = "%Y-%m-%d_%H-%M-%S";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival,
    Creative,
    Adventure,
    Spectator,
}

/// A world in an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct World {
    /// The name of its folder.
    pub folder: String,
    pub name: String,
    /// Whether Forb can't read what Minecraft wrote about it.
    pub is_broken: bool,
    pub last_played: SystemTime,
    pub mode: Option<GameMode>,
    pub hardcore: bool,
    pub seed: Option<i64>,
    /// The version of Minecraft that played it last.
    pub version_id: Option<String>,
    pub icon: Option<PathBuf>,
    pub data_packs: Vec<Pack>,
    /// The newest one comes first.
    pub backups: Vec<WorldBackup>,
}

/// A zip with a world as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldBackup {
    pub path: PathBuf,
    pub made_at: SystemTime,
    pub size: u64,
}

/// The worlds in a `minecraft` folder, the one played last first, blocking.
pub(super) fn list(minecraft: &Path) -> ForbResult<Vec<World>> {
    let backups = entries(&minecraft.join("backups"))?;
    let mut worlds = Vec::new();
    for (path, folder) in entries(&minecraft.join("saves"))? {
        // Anything else isn't a world.
        let Ok(metadata) = fs::metadata(path.join(LEVEL)) else {
            continue;
        };
        let backups = backups_of(&folder, &backups);
        worlds.push(read_world(&path, folder, metadata.modified()?, backups)?);
    }

    worlds.sort_by_key(|it| Reverse(it.last_played));
    Ok(worlds)
}

/// Reads what Minecraft wrote about the world at `path`, whose `level.dat` was `saved_at` that
/// time, blocking.
fn read_world(
    path: &Path,
    folder: String,
    saved_at: SystemTime,
    backups: Vec<WorldBackup>,
) -> ForbResult<World> {
    let level = nbt::read(&path.join(LEVEL)).ok();
    let data = level.as_ref().and_then(|it| get(it, "Data"));
    let in_data = |name: &str| data.and_then(|it| get(it, name));
    let hardcore = data.and_then(|it| find(it, "hardcore")).and_then(number);
    let version = in_data("Version").and_then(|it| get(it, "Name"));
    let icon = path.join("icon.png");
    let packs = format!("saves/{folder}/datapacks");
    Ok(World {
        name: in_data("LevelName")
            .and_then(text)
            .map(|it| packs::without_formats(&it))
            .filter(|it| !it.trim().is_empty())
            .unwrap_or_else(|| folder.clone()),
        is_broken: data.is_none(),
        last_played: match in_data("LastPlayed").and_then(number) {
            Some(time @ 1..) => UNIX_EPOCH + Duration::from_millis(time.unsigned_abs()),
            _ => saved_at,
        },
        mode: in_data("GameType").and_then(number).and_then(mode_of),
        hardcore: hardcore == Some(1),
        seed: seed_of(path, data),
        version_id: version.and_then(text),
        icon: icon.is_file().then_some(icon),
        data_packs: packs::list_in(&path.join("datapacks"), &packs)?,
        backups,
        folder,
    })
}

/// The game mode that Minecraft saves as `number`.
fn mode_of(number: i64) -> Option<GameMode> {
    match number {
        0 => Some(GameMode::Survival),
        1 => Some(GameMode::Creative),
        2 => Some(GameMode::Adventure),
        3 => Some(GameMode::Spectator),
        _ => None,
    }
}

/// The seed of the world at `path`, where `data` is from its `level.dat`, blocking.
fn seed_of(path: &Path, data: Option<&Value>) -> Option<i64> {
    // Since 26.1, it's in a file of its own.
    let generator = nbt::read(&path.join("data/minecraft/world_gen_settings.dat")).ok();
    let in_data = |name: &str| data.and_then(|it| get(it, name));
    let seed = generator
        .as_ref()
        .and_then(|it| find(it, "seed"))
        .or(in_data("WorldGenSettings").and_then(|it| get(it, "seed")))
        .or(in_data("RandomSeed"));
    seed.and_then(number)
}

/// The ones of `backups` that are of the world in `folder`, the newest first, blocking.
fn backups_of(folder: &str, backups: &[(PathBuf, String)]) -> Vec<WorldBackup> {
    let matching = backups.iter().filter(|(_, name)| {
        let Ok((_, rest)) = NaiveDateTime::parse_and_remainder(name, BACKUP_TIME) else {
            return false;
        };
        rest.strip_prefix('_')
            .and_then(|it| it.strip_suffix(".zip"))
            == Some(folder)
    });
    let matching = matching.filter_map(|(path, _)| {
        let metadata = fs::metadata(path).ok()?;
        Some(WorldBackup {
            path: path.clone(),
            made_at: metadata.modified().ok()?,
            size: metadata.len(),
        })
    });
    let mut matching: Vec<_> = matching.collect();
    matching.sort_by_key(|it| Reverse(it.made_at));
    matching
}

/// Where a world is, which is `folder` itself or a folder in there, blocking.
fn find_world(folder: &Path) -> ForbResult<Option<PathBuf>> {
    let inside = entries(folder)?.into_iter().map(|(path, _)| path);
    let mut folders = iter::once(folder.to_path_buf()).chain(inside);
    Ok(folders.find(|it| it.join(LEVEL).is_file()))
}

/// Copies a world from a folder or zip into a `minecraft` folder, under a free name, blocking.
pub(super) fn add(minecraft: &Path, from: &Path) -> ForbResult<()> {
    let saves = minecraft.join("saves");
    fs::create_dir_all(&saves)?;
    let staged = tempfile::Builder::new()
        .prefix(".new-world.")
        .tempdir_in(&saves)?;
    let new = staged.path().join("world");
    let name = if from.is_dir() {
        copy_with_links(from, &new)?;
        from.file_name()
    } else {
        unzip(from, &new)?;
        from.file_stem()
    };
    let unknown = || ForbError::UnknownFile(from.display().to_string());
    let world = find_world(&new)?.ok_or_else(unknown)?;
    let name = free_name(&saves, &name.unwrap_or_default().to_string_lossy())?;
    Ok(fs::rename(world, saves.join(name))?)
}

/// Packs the world in `saves/<folder>` like Minecraft does, returning the path of the zip,
/// blocking.
fn back_up(minecraft: &Path, folder: &str) -> ForbResult<PathBuf> {
    let world = minecraft.join("saves").join(folder);
    let backups = minecraft.join("backups");
    fs::create_dir_all(&backups)?;
    let now = Local::now().format(BACKUP_TIME);
    let path = backups.join(format!("{now}_{folder}.zip"));
    let mut archive = Archive::new(&path)?;
    for file in files_in(&world)? {
        let relative = file.strip_prefix(&world).unwrap_or(&file);
        let relative = relative.to_string_lossy().replace('\\', "/");
        // That one only says that the game has the world open.
        if relative != "session.lock" {
            archive.file(&format!("{folder}/{relative}"), &file)?;
        }
    }
    archive.finish()?;
    Ok(path)
}

/// Backs up every world that was played since its last backup, blocking.
pub(crate) fn back_up_all(minecraft: &Path) -> ForbResult<()> {
    for world in list(minecraft)? {
        let newest = world.backups.first();
        if newest.is_none_or(|it| it.made_at < world.last_played) {
            back_up(minecraft, &world.folder)?;
        }
    }
    Ok(())
}

impl Forb {
    /// Runs `work` with the path of the world in `folder`, failing while a game runs or a search
    /// for the mod that causes a problem is going on.
    async fn with_world<T: Send + 'static>(
        &self,
        id: &InstanceId,
        folder: &str,
        work: impl FnOnce(&GameFolder, &Path) -> ForbResult<T> + Send + 'static,
    ) -> ForbResult<T> {
        ensure_is_relative(folder)?;
        let game = self.find_instance(id).await?.game_folder();
        let world = game.minecraft().join("saves").join(folder);
        blocking::unblock(move || game.while_unused(|| work(&game, &world))).await
    }

    /// Packs a world into a zip in the `backups` folder, returning its path.
    pub async fn back_up_world(&self, id: &InstanceId, folder: &str) -> ForbResult<PathBuf> {
        let name = folder.to_owned();
        let path = self
            .with_world(id, folder, move |game, _| back_up(&game.minecraft(), &name))
            .await?;
        info!("backed up '{folder}' to '{}'", path.display());
        Ok(path)
    }

    /// Backs up every world of an instance that was played since its last backup.
    pub async fn back_up_worlds(&self, id: &InstanceId) -> ForbResult<()> {
        let game = self.find_instance(id).await?.game_folder();
        let work = move || game.while_unused(|| back_up_all(&game.minecraft()));
        blocking::unblock(work).await
    }

    /// Puts a world back as it was, moving the one that's there now to the Trash.
    pub async fn restore_world(
        &self,
        id: &InstanceId,
        folder: &str,
        backup: &WorldBackup,
    ) -> ForbResult<()> {
        let backup = backup.path.clone();
        self.with_world(id, folder, move |game, world| {
            let saves = game.minecraft().join("saves");
            let staged = tempfile::Builder::new()
                .prefix(".restored.")
                .tempdir_in(&saves)?;
            unzip(&backup, staged.path())?;
            let unknown = || ForbError::UnknownFile(backup.display().to_string());
            let restored = find_world(staged.path())?.ok_or_else(unknown)?;
            if world.exists() {
                move_to_trash(world)?;
            }
            Ok(fs::rename(restored, world)?)
        })
        .await?;
        info!("restored '{folder}' in '{id}'");
        Ok(())
    }

    /// Copies a world under a new name.
    pub async fn copy_world(&self, id: &InstanceId, folder: &str, name: &str) -> ForbResult<()> {
        let name = name::checked(name)?.to_owned();
        self.with_world(id, folder, move |game, world| {
            let saves = game.minecraft().join("saves");
            let copy = saves.join(free_name(&saves, &name)?);
            copy_with_links(world, &copy)?;
            set_name(&copy, &name)
        })
        .await?;
        info!("copied '{folder}' in '{id}'");
        Ok(())
    }

    /// Changes the name that the game shows, but not the folder's.
    pub async fn rename_world(&self, id: &InstanceId, folder: &str, name: &str) -> ForbResult<()> {
        let name = name::checked(name)?.to_owned();
        self.with_world(id, folder, move |_, world| set_name(world, &name))
            .await?;
        info!("renamed '{folder}' in '{id}'");
        Ok(())
    }

    /// Moves a world to the OS's Trash.
    pub async fn delete_world(&self, id: &InstanceId, folder: &str) -> ForbResult<()> {
        self.with_world(id, folder, |_, world| move_to_trash(world).map(drop))
            .await?;
        info!("moved '{folder}' of '{id}' to the Trash");
        Ok(())
    }

    /// Removes the picture of a world, so that the game makes a new one.
    pub async fn reset_world_icon(&self, id: &InstanceId, folder: &str) -> ForbResult<()> {
        self.with_world(id, folder, |_, world| {
            Ok(fs::remove_file(world.join("icon.png"))?)
        })
        .await?;
        info!("removed the picture of '{folder}' in '{id}'");
        Ok(())
    }
}

/// Changes the name in a world's `level.dat`, blocking.
fn set_name(world: &Path, name: &str) -> ForbResult<()> {
    let path = world.join(LEVEL);
    let mut level = nbt::read(&path)?;
    if let Value::Compound(level) = &mut level
        && let Some(Value::Compound(data)) = level.get_mut("Data")
    {
        data.insert("LevelName".into(), Value::String(name.into()));
    }
    nbt::write(&path, &level, true)
}
