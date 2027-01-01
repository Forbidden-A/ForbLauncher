//! Instances: making, finding, changing and deleting them.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime},
};

use chrono::{DateTime, Local, NaiveDate};
use kdl::KdlEntry;
use tempfile::TempDir;
use tracing::{debug, info};

use crate::{
    AccountId, Blocked, Dir, Forb, ForbError, ForbResult, GameSettings, Loader, LoaderKind,
    content::{ProblemSearch, problem_search},
    defaults,
    game::GameFolder,
    if_there::IfThere,
    lock::lock,
    platform::{PreviousPack, is_modpack, previous_pack},
    sandbox::{self, BlockedList},
    settings::writer::quoted,
    trash::move_to_trash,
    write::{sync_folder, write_safe},
};

pub(crate) use config::InstanceConfig;
pub use config::InstanceId;
pub use library::LibrarySort;
pub use organise::{Channel, CopyParts, Follows};
pub(crate) use played::Played;
pub(crate) use window::seed;
pub use window::{Flower, Frame, Panel, Panels, Scenery};

pub(crate) mod config;
mod library;
pub(crate) mod name;
mod organise;
mod played;
#[cfg(test)]
mod test_instance;
mod version;
mod window;

/// The name of a new instance's folder inside its staged one.
const STAGED_NAME: &str = "instance";

/// One way to play, with its own worlds and settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: InstanceId,
    /// Any text on one line, which other instances can have too.
    pub name: String,
    pub version_id: String,
    /// What runs its mods, or `None` for Minecraft as Mojang made it.
    pub loader: Option<Loader>,
    /// Its picture, if the player chose one.
    pub icon: Option<PathBuf>,
    pub last_played: Option<SystemTime>,
    pub time_played: Duration,
    /// What the sandbox blocked, the oldest first.
    pub blocked: Vec<Blocked>,
    /// The group that the player put it into, which the window calls a folder.
    pub group: Option<String>,
    /// Whether the time that it's played is added up.
    pub counts_playtime: bool,
    /// The newest version that it moves to by itself, if any.
    pub follows: Option<Follows>,
    /// Whose account plays it, instead of the selected one.
    pub account: Option<AccountId>,
    /// How finished the updates of its mods and packs have to be.
    pub channel: Channel,
    /// The preset that it shares files with.
    pub preset: Option<String>,
    pub frame: Frame,
    pub flower: Flower,
    pub scenery: Scenery,
    pub panels: Panels,
    /// The name of its folder.
    pub folder: String,
    /// Where its folder is.
    pub path: PathBuf,
    /// Whether it was made from a modpack that Forb can change to another version.
    pub is_modpack: bool,
    /// What it can go back to since its modpack changed.
    pub previous_pack: Option<PreviousPack>,
    /// The search for a mod that causes a problem, if the player started one.
    pub problem_search: Option<ProblemSearch>,
    /// How long it was played on each day.
    pub days: BTreeMap<NaiveDate, Duration>,
}

impl Instance {
    /// Where its worlds, mods and screenshots are, which can be missing before the first start.
    pub fn minecraft_folder(&self) -> PathBuf {
        self.game_folder().minecraft()
    }

    /// Where the files of its server are.
    pub(crate) fn server_folder(&self) -> PathBuf {
        self.path.join("server")
    }

    /// Like `minecraft_folder`, for the game that `account` plays next to the instance's own one.
    pub fn folder_beside(&self, account: &AccountId) -> PathBuf {
        self.game_folder().of_account(account).minecraft()
    }

    /// The folder to show to the player, which is the instance's own one while there's no
    /// `minecraft_folder`.
    pub fn shown_folder(&self) -> PathBuf {
        let minecraft = self.minecraft_folder();
        if minecraft.exists() {
            minecraft
        } else {
            self.path.clone()
        }
    }

    /// The instance's folder, which knows where everything in it is.
    pub(crate) fn game_folder(&self) -> GameFolder {
        GameFolder::new(self.path.clone())
    }

    /// The instance's mod loader without its version.
    pub fn loader_kind(&self) -> Option<LoaderKind> {
        self.loader.as_ref().map(|it| it.kind)
    }
}

/// An instance whose config can't be used.
#[derive(Debug, Clone)]
pub struct BrokenInstance {
    /// The name of its folder.
    pub folder: String,
    /// The file with its settings.
    pub file: PathBuf,
    pub error: ForbError,
}

/// Every instance at one moment, empty until `refresh_instances` ran once.
#[derive(Debug, Clone, Default)]
pub struct InstancesSnapshot {
    pub instances: Vec<Instance>,
    pub broken: Vec<BrokenInstance>,
    /// The name of the instance that `undo_delete` would bring back.
    pub deleted: Option<String>,
}

/// What Forb knows about the instances, shared by every copy of `Forb`.
#[derive(Debug, Default)]
pub(crate) struct Instances {
    snapshot: Mutex<InstancesSnapshot>,
    /// Held while folders are read or changed.
    folders: async_lock::Mutex<()>,
    deleted: Mutex<Option<Deleted>>,
}

/// The instance that was deleted last.
#[derive(Debug, Clone)]
struct Deleted {
    name: String,
    /// Where it was.
    path: PathBuf,
    /// Where it is in the Trash.
    trashed: PathBuf,
}

impl Instances {
    /// The lock on the instance that was deleted last.
    fn deleted(&self) -> MutexGuard<'_, Option<Deleted>> {
        lock(&self.deleted)
    }

    /// A copy of what's known about the instance that was deleted last.
    fn last_deleted(&self) -> Option<Deleted> {
        self.deleted().clone()
    }

    /// Forgets the deleted instance, once it's back.
    fn forget_deleted(&self) {
        *self.deleted() = None;
    }
}

impl Forb {
    /// A copy of every known instance.
    pub fn instances(&self) -> InstancesSnapshot {
        lock(&self.inner.instances.snapshot).clone()
    }

    /// Reads every instance again, e.g., after the player changed a file.
    pub async fn refresh_instances(&self) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        self.read_instances().await.map(drop)
    }

    /// Creates an instance with the player's default files, once everything it needs is
    /// downloaded.
    pub async fn create_instance(
        &self,
        name: &str,
        version_id: &str,
        loader: Option<&Loader>,
    ) -> ForbResult<Instance> {
        let name = name::checked(name)?;
        let global = self.settings().await?.game;
        self.prepare(version_id, loader, &global).await?;

        let settings = GameSettings::default();
        let (dir, version) = (self.inner.dir.clone(), version_id.to_owned());
        let fill = move |new: &GameFolder| defaults::apply(&dir, &new.minecraft(), &version);
        self.add_filled_instance(name, version_id, loader, &settings, fill)
            .await
    }

    /// Adds an instance after `fill` got its new folder, which has no `minecraft` folder
    /// yet.
    pub(crate) async fn add_filled_instance(
        &self,
        name: &str,
        version_id: &str,
        loader: Option<&Loader>,
        settings: &GameSettings,
        fill: impl FnOnce(&GameFolder) -> ForbResult<()> + Send + 'static,
    ) -> ForbResult<Instance> {
        let id = InstanceId::random();
        let basic_config = config::new_config(&id, name, version_id, loader);
        let config = config::with_settings(&basic_config, settings)?;
        let staging = self.inner.dir.staging();
        let staged = blocking::unblock(move || {
            let staged = staged_folder(&staging)?;
            let folder = GameFolder::new(staged.path().join(STAGED_NAME));
            fs::create_dir(folder.root())?;
            fill(&folder)?;
            ForbResult::Ok(staged)
        })
        .await?;

        self.add_instance(staged, config, id, name).await
    }

    /// Makes an instance of its own out of a copied folder, which is `broken` because another
    /// instance has the same ID.
    pub async fn give_new_id(&self, broken: &BrokenInstance) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        let copied_config = async_fs::read_to_string(&broken.file).await?;
        let id = InstanceId::random();
        let new_id = ("id", Some(quoted(&id.to_string())));
        let config = config::changed(&copied_config, [new_id])?;
        write_safe(&self.inner.dir, &broken.file, config.into_bytes()).await?;
        info!("'{}' is an instance of its own now, '{id}'", broken.folder);
        self.read_instances().await.map(drop)
    }

    /// Changes the shown name and not the folder's, also while a game runs.
    pub async fn rename_instance(&self, id: &InstanceId, name: &str) -> ForbResult<()> {
        let name = name::checked(name)?;
        self.change_line(id, "name", Some(quoted(name))).await
    }

    /// Replaces the text of an instance's config with what `change` makes of it.
    pub(crate) async fn change_config(
        &self,
        id: &InstanceId,
        change: impl FnOnce(&str) -> ForbResult<String> + Send,
    ) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        let instance = find(self.read_instances().await?, id)?;

        let path = instance.game_folder().config();
        let current = async_fs::read_to_string(&path).await?;
        let changed = change(&current)?;
        write_safe(&self.inner.dir, &path, changed.into_bytes()).await?;

        self.read_instances().await.map(drop)
    }

    /// Sets the value `name` in an instance's config, or removes its line for `None`.
    pub(crate) async fn change_line(
        &self,
        id: &InstanceId,
        name: &'static str,
        value: Option<KdlEntry>,
    ) -> ForbResult<()> {
        self.change_config(id, |text| config::changed(text, [(name, value)]))
            .await?;
        info!("changed the {name} of '{id}'");
        Ok(())
    }

    /// What's set for this instance alone.
    pub async fn instance_settings(&self, id: &InstanceId) -> ForbResult<GameSettings> {
        let folder = self.find_instance(id).await?.game_folder();
        let config = blocking::unblock(move || InstanceConfig::load(&folder.config())).await?;
        Ok(config.settings)
    }

    /// What a game of this instance uses: its own settings, and the ones for every game where it
    /// has none.
    pub(crate) async fn merged_settings(&self, id: &InstanceId) -> ForbResult<GameSettings> {
        let of_instance = self.instance_settings(id).await?;
        Ok(of_instance.or(self.settings().await?.game))
    }

    /// Changes what's set for this instance alone, from the next start on.
    pub async fn save_instance_settings(
        &self,
        id: &InstanceId,
        settings: &GameSettings,
    ) -> ForbResult<()> {
        self.change_config(id, |text| config::with_settings(text, settings))
            .await?;
        info!("saved the settings of '{id}'");
        Ok(())
    }

    /// Remembers that the instance was played for `time` until now.
    pub(crate) async fn note_played(&self, id: &InstanceId, time: Duration) -> ForbResult<()> {
        self.note_played_until(id, time, SystemTime::now()).await
    }

    /// Remembers that the instance was played for `time` until `end`, or only when that was if
    /// its playtime doesn't count.
    pub(crate) async fn note_played_until(
        &self,
        id: &InstanceId,
        time: Duration,
        end: SystemTime,
    ) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        let instance = find(self.read_instances().await?, id)?;
        let path = instance.game_folder().played();
        let mut played = Played {
            last: Some(end),
            time: instance.time_played,
            days: instance.days,
        };
        if instance.counts_playtime && !time.is_zero() {
            played.time += time;
            let day = DateTime::<Local>::from(end).date_naive();
            *played.days.entry(day).or_default() += time;
        }
        write_safe(&self.inner.dir, &path, played.to_json()?).await?;
        self.read_instances().await.map(drop)
    }

    /// Changes the list of what the sandbox blocked, and saves it if `change` returns whether it
    /// did something with `true`.
    pub(crate) async fn change_blocked(
        &self,
        id: &InstanceId,
        change: impl FnOnce(&mut BlockedList) -> bool + Send,
    ) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        let instance = find(self.read_instances().await?, id)?;
        let mut list = BlockedList::new(instance.blocked.clone());
        if change(&mut list) {
            let path = instance.game_folder().blocked();
            write_safe(&self.inner.dir, &path, list.to_json()?).await?;
            self.read_instances().await?;
        }
        Ok(())
    }

    /// Copies the `parts` of an instance to a new one, failing while a game runs in it.
    pub async fn duplicate_instance(
        &self,
        id: &InstanceId,
        name: &str,
        parts: CopyParts,
    ) -> ForbResult<Instance> {
        let name = name::checked(name)?;
        let folder = self.find_instance(id).await?.game_folder();

        let staging = self.inner.dir.staging();
        let (staged, config) = blocking::unblock(move || {
            folder.while_unused(|| {
                let staged = staged_folder(&staging)?;
                folder.copy_to(&staged.path().join(STAGED_NAME), parts)?;
                Ok((staged, fs::read_to_string(folder.config())?))
            })
        })
        .await?;

        let new_id = InstanceId::random();
        let changes = [
            ("id", Some(quoted(&new_id.to_string()))),
            ("name", Some(quoted(name))),
        ];
        let new_config = config::changed(&config, changes)?;
        self.add_instance(staged, new_config, new_id, name).await
    }

    /// Moves an instance to the Trash, worlds included, failing while a game or server runs in
    /// it.
    pub async fn delete_instance(&self, id: &InstanceId) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        let instance = find(self.read_instances().await?, id)?;

        let folder = instance.game_folder();
        let server = GameFolder::new(instance.server_folder());
        let id = id.clone();
        let trashed = blocking::unblock(move || trash_folder(&id, &folder, &server)).await?;
        info!("instance '{}' deleted", instance.folder);
        *self.inner.instances.deleted() = trashed.map(|trashed| Deleted {
            name: instance.name,
            path: instance.path,
            trashed,
        });

        self.read_instances().await.map(drop)
    }

    /// Finds an instance by what's on disk right now.
    pub(crate) async fn find_instance(&self, id: &InstanceId) -> ForbResult<Instance> {
        let _folders = self.inner.instances.folders.lock().await;
        find(self.read_instances().await?, id)
    }

    /// Moves a staged folder into place, with `config` as the text of its `instance.kdl`.
    async fn add_instance(
        &self,
        staged: TempDir,
        config: String,
        id: InstanceId,
        name: &str,
    ) -> ForbResult<Instance> {
        let _folders = self.inner.instances.folders.lock().await;
        let wanted_folder = name::folder_name(name, &id);
        let instances = self.inner.dir.instances();
        blocking::unblock(move || {
            let path = staged.path().join(STAGED_NAME);
            let mut file = File::create_new(GameFolder::new(path.clone()).config())?;
            file.write_all(config.as_bytes())?;
            file.sync_all()?;
            // Windows can't move a folder with an open file.
            drop(file);

            fs::create_dir_all(&instances)?;
            let folder = name::free_name(&instances, &wanted_folder)?;
            fs::rename(path, instances.join(&folder))?;
            sync_folder(&instances)?;
            info!("instance '{folder}' created");
            ForbResult::Ok(())
        })
        .await?;

        find(self.read_instances().await?, &id)
    }

    /// Reads every instance again and puts them into the snapshot, returning a copy, where the
    /// caller has to hold the `folders` lock.
    async fn read_instances(&self) -> ForbResult<InstancesSnapshot> {
        let dir = self.inner.dir.clone();
        let mut folders = vec![dir.instances()];
        // A mistake in the settings is shown elsewhere.
        let settings = self.settings().await.unwrap_or_default();
        folders.extend(settings.launcher.instance_folders);
        let mut new = blocking::unblock(move || {
            let mut snapshot = InstancesSnapshot::default();
            for folder in &folders {
                read_instances_in(folder, &dir, &mut snapshot)?;
            }
            ForbResult::Ok(snapshot)
        })
        .await?;
        let instances = &self.inner.instances;
        new.deleted = instances.deleted().as_ref().map(|it| it.name.clone());
        self.inner
            .change(&instances.snapshot, |it| it.clone_from(&new));
        Ok(new)
    }
}

/// A new folder in `staging`, deleted on drop, blocking.
fn staged_folder(staging: &Path) -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix("instance.")
        .tempdir_in(staging)
}

/// The instance with this ID out of `snapshot`, failing if it's gone.
fn find(snapshot: InstancesSnapshot, id: &InstanceId) -> ForbResult<Instance> {
    snapshot
        .instances
        .into_iter()
        .find(|instance| instance.id == *id)
        .ok_or_else(|| ForbError::UnknownInstance(id.clone()))
}

/// Moves an instance's `folder` to the Trash and forgets its sandboxes, failing while a game or
/// its `server` runs, and returning where it is now if the system tells, blocking.
fn trash_folder(
    id: &InstanceId,
    folder: &GameFolder,
    server: &GameFolder,
) -> ForbResult<Option<PathBuf>> {
    if server.root().is_dir() {
        // Its lock would name the server's folder.
        server.while_no_game(|| Ok(())).map_err(|it| match it {
            ForbError::InstanceInUse(_) => folder.in_use(),
            other => other,
        })?;
    }
    let games_beside = folder.beside()?;
    let trashed = if cfg!(windows) {
        // The lock is a file in there, and Windows only moves folders without open ones.
        folder.while_no_game(|| Ok(()))?;
        move_to_trash(folder.root())?
    } else {
        folder.while_no_game(|| move_to_trash(folder.root()))?
    };
    for (account, folder_beside) in games_beside {
        sandbox::forget(&id.beside(&account), &folder_beside)?;
    }
    sandbox::forget(id, folder)?;
    Ok(trashed)
}

/// Adds every instance in `folder` to `snapshot`, and the ones that can't be used to its broken
/// ones, blocking.
fn read_instances_in(folder: &Path, dir: &Dir, snapshot: &mut InstancesSnapshot) -> ForbResult<()> {
    let Some(entries) = fs::read_dir(folder).if_there()? else {
        return Ok(());
    };
    let mut paths: Vec<_> = entries
        .map(|entry| entry.map(|it| it.path()))
        .collect::<Result<_, _>>()?;
    // So the same one wins each time two share an ID.
    paths.sort();

    for path in paths {
        let game_folder = GameFolder::new(path);
        let config_path = game_folder.config();
        if !config_path.exists() {
            debug!(
                "'{}' has no config, so it's no instance",
                game_folder.name()
            );
            continue;
        }

        let is_taken = |id: &InstanceId| snapshot.instances.iter().any(|it| it.id == *id);
        match InstanceConfig::load(&config_path) {
            Ok(config) if !is_taken(&config.id) => {
                let instance = read_instance(config, &game_folder, dir);
                snapshot.instances.push(instance);
            }
            unusable => snapshot.broken.push(BrokenInstance {
                folder: game_folder.name(),
                file: config_path,
                error: match unusable {
                    Ok(config) => ForbError::RepeatedInstance(config.id),
                    Err(error) => error,
                },
            }),
        }
    }

    Ok(())
}

/// The instance in `folder`, from its `config` and the other files that Forb keeps there,
/// blocking.
fn read_instance(config: InstanceConfig, folder: &GameFolder, dir: &Dir) -> Instance {
    let played = Played::load(&folder.played());
    Instance {
        frame: config.window.frame(&config.id),
        flower: config.window.flower(&config.id),
        scenery: config.window.scenery,
        panels: config.window.panels,
        id: config.id,
        name: config.name,
        version_id: config.version_id,
        loader: config.loader,
        icon: folder.icon(),
        last_played: played.last,
        time_played: played.time,
        days: played.days,
        blocked: BlockedList::load(&folder.blocked(), dir.root()),
        group: config.group,
        counts_playtime: config.counts_playtime,
        follows: config.follows,
        account: config.account,
        channel: config.channel,
        preset: config.preset,
        is_modpack: is_modpack(folder),
        previous_pack: previous_pack(folder),
        problem_search: problem_search(folder),
        folder: folder.name(),
        path: folder.root().to_path_buf(),
    }
}
