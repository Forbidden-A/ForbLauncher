//! Games: starting them, what's running right now, and what the window can ask about them.

use std::{
    collections::VecDeque,
    fs::{self, File},
    path::PathBuf,
    slice,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use async_process::{Command, Stdio};
use futures::{
    channel::oneshot,
    future::{Either, select, try_join},
    pin_mut,
};
use tracing::{info, warn};

use crate::{
    AccountId, Forb, ForbError, ForbResult, GameSettings, GameSwitch, Instance, InstanceId,
    StartIn,
    content::next_note,
    dir::text,
    forb::ReadyVersion,
    game::{arguments::Player, link::GameLinks},
    instance::InstanceConfig,
    lock::lock,
    mojang::models::{Platform, VersionJson},
    sandbox::{self, Sandbox},
    system::{is_memory_low, is_on_battery},
    task::{Task, TaskPhase, TasksSnapshot},
};
use left::GameNote;
use running::GameHandle;
use session::{LOG_PAUSES, Watched};

pub use crash::CrashReason;
pub(crate) use folder::{
    GameFolder, ICON_KINDS, copy_with_links, copy_with_links_except, is_launchers,
};
pub use left::LeftGame;
pub use link::GameLink;
pub use log::{GameLogEntry, GameLogLevel, GameLogSource};
pub(crate) use old::{NamedAssets, NativesJar};
pub(crate) use redactor::Redactor;
pub use session::{Sample, Session, Spike, SpikeCause};

mod arguments;
mod battery;
mod beside;
mod crash;
mod folder;
mod left;
mod link;
mod log;
mod old;
mod redactor;
mod running;
mod session;
mod shell;
#[cfg(test)]
mod test_game;

/// Older entries of a running game are forgotten.
const MAX_LOG_ENTRIES: usize = 10_000;
/// Players wait for a game that starts faster.
const SLOW_START: Duration = Duration::from_secs(30);
/// Older Javas don't start with the argument for it.
const FIRST_TO_LOG_PAUSES: u32 = 9;

/// A game that's starting or running.
#[derive(Debug, Clone)]
pub struct Game {
    pub id: u64,
    pub instance_id: InstanceId,
    pub version_id: String,
    /// Who plays it in a folder of its own, next to the instance's own game, or `None` for
    /// that one.
    pub beside: Option<AccountId>,
    /// `None` while its files are being prepared.
    pub started_at: Option<SystemTime>,
    /// When it reached the main menu, as far as its log tells.
    pub ready_at: Option<SystemTime>,
    /// Whether it was asked to save and quit.
    pub quitting: bool,
}

/// What an instance is doing right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayState {
    Ready,
    /// Preparing its files, with `None` for the progress while there's no total.
    Preparing(TaskPhase, Option<f64>),
    Running,
    Quitting,
}

impl Game {
    /// Whether it's the instance's own game, not one that another account plays next to it.
    pub fn is_own_of(&self, id: &InstanceId) -> bool {
        self.instance_id == *id && self.beside.is_none()
    }

    /// Whether it took so long to reach the main menu that the player may be elsewhere.
    pub fn started_slowly(&self) -> bool {
        let times = self.started_at.zip(self.ready_at);
        let took = times.and_then(|(started, ready)| ready.duration_since(started).ok());
        took.is_some_and(|it| it > SLOW_START)
    }
}

/// Every game at one moment.
#[derive(Debug, Clone, Default)]
pub struct GamesSnapshot {
    pub games: Vec<Game>,
}

impl GamesSnapshot {
    /// The instance's own game.
    pub fn get(&self, id: &InstanceId) -> Option<&Game> {
        self.games.iter().find(|it| it.is_own_of(id))
    }

    /// The games that other accounts play next to the instance's own one.
    pub fn beside(&self, id: &InstanceId) -> impl Iterator<Item = &Game> {
        let of_instance = self.games.iter().filter(move |it| it.instance_id == *id);
        of_instance.filter(|it| it.beside.is_some())
    }

    /// Whether any game runs, not only prepares.
    pub fn is_playing(&self) -> bool {
        self.games.iter().any(|it| it.started_at.is_some())
    }

    /// What the instance's own game is doing.
    pub fn state_of(&self, id: &InstanceId, tasks: &TasksSnapshot) -> PlayState {
        Self::state(self.get(id), tasks)
    }

    /// What the game that `account` plays next to the instance's own one is doing.
    pub fn state_beside(
        &self,
        id: &InstanceId,
        account: &AccountId,
        tasks: &TasksSnapshot,
    ) -> PlayState {
        let mut games = self.beside(id);
        Self::state(games.find(|it| it.beside.as_ref() == Some(account)), tasks)
    }

    /// What a game is doing, with the progress of its version while that's being prepared.
    fn state(game: Option<&Game>, tasks: &TasksSnapshot) -> PlayState {
        match game {
            None => PlayState::Ready,
            Some(game) if game.quitting => PlayState::Quitting,
            Some(game) if game.started_at.is_some() => PlayState::Running,
            Some(game) => {
                let task = tasks.preparing(&game.version_id);
                let phase = task.map_or(TaskPhase::Starting, |it| it.phase);
                PlayState::Preparing(phase, task.and_then(Task::fraction))
            }
        }
    }
}

/// What's different from an instance's settings, for one start.
#[derive(Debug, Clone, Default)]
pub struct PlayOptions {
    pub start_in: Option<StartIn>,
    /// Start even if the game may not run well.
    pub anyway: bool,
    /// Mojang's demo, which ends after some days in the game.
    pub demo: bool,
    /// The name to play with without the internet, which servers don't know.
    pub offline_name: Option<String>,
    /// Waits for a debugger to connect to this port of the computer.
    pub debug_port: Option<u16>,
    /// Another account, which plays with the same mods and packs in a folder of its own, also
    /// while the instance's own game runs.
    pub beside: Option<AccountId>,
}

impl PlayOptions {
    /// The settings to start with.
    fn change(&self, settings: GameSettings) -> GameSettings {
        let warns = |switch| Some(!self.anyway && settings.is_on(switch, None));
        let (java, memory) = (GameSwitch::Warnings, GameSwitch::MemoryWarning);
        let (warnings, memory_warning) = (warns(java), warns(memory));
        GameSettings {
            start_in: self.start_in.clone().or(settings.start_in).filter(|place| {
                // Worlds stay with the instance's own game.
                self.beside.is_none() || !matches!(place, StartIn::World(_))
            }),
            debug_port: self.debug_port,
            warnings,
            memory_warning,
            ..settings
        }
    }
}

/// How a game ended.
#[derive(Debug, Clone)]
pub struct GameEnd {
    /// The `Game` that ended.
    pub game_id: u64,
    /// 0 means it closed normally, where `None` means a signal ended it, e.g., a force
    /// quit.
    pub exit_code: Option<i32>,
    /// Whether Forb was told to stop it.
    pub was_stopped: bool,
    /// Why it crashed, if it did and Forb can tell.
    pub crash: Option<CrashReason>,
    /// The end of its log.
    pub log: Vec<GameLogEntry>,
}

impl GameEnd {
    /// Whether the game failed, and wasn't stopped by the player.
    pub fn has_crashed(&self) -> bool {
        !self.was_stopped && self.exit_code != Some(0)
    }
}

/// Every running game.
#[derive(Debug, Default)]
pub(crate) struct Games {
    next_id: AtomicU64,
    running: Mutex<Vec<RunningGame>>,
    links: Mutex<GameLinks>,
}

#[derive(Debug)]
struct RunningGame {
    game: Game,
    quit_sender: Option<oneshot::Sender<()>>,
    log: VecDeque<GameLogEntry>,
    next_entry: u64,
    watched: Watched,
}

impl Forb {
    /// Prepares and starts the instance `id`, returning once it ends, where dropping the
    /// future asks the game to save and quit.
    pub async fn play(&self, id: &InstanceId, options: PlayOptions) -> ForbResult<GameEnd> {
        let end = self.play_game(id, options).await;
        if let Err(error) = &end {
            warn!("can't play '{id}': {error}");
        }
        end
    }

    /// Does what `play` says, without a line in the log for errors.
    async fn play_game(&self, id: &InstanceId, options: PlayOptions) -> ForbResult<GameEnd> {
        let instance = self.find_instance(id).await?;
        // Then only the mods may change, and the game has copies of shared files.
        let is_searching = instance.problem_search.is_some();
        let is_beside = options.beside.is_some();
        let instance = if is_searching || is_beside {
            instance
        } else {
            self.newest_version_of(instance).await?
        };
        let main = instance.game_folder();
        let folder = match &options.beside {
            Some(account) => {
                self.ensure_no_search(&main).await?;
                main.of_account(account)
            }
            None => main.clone(),
        };
        let global = self.settings().await?.game;
        let (lock, config) = lock_folder(&main, &folder, is_beside).await?;
        let (version_id, loader) = (config.version_id, config.loader);
        let settings = options.change(config.settings.or(global));
        // Before the player waits for downloads.
        self.ensure_enough_memory(&settings).await?;
        let (mut handle, quit_asked) = self.add_game(id, &version_id, options.beside.clone());

        // Without a player, nothing has to be downloaded.
        let player = self.player(&instance, &options).await?;
        let (ready, ()) = try_join(
            self.prepare(&version_id, loader.as_ref(), &settings),
            self.check_for_malware(&main),
        )
        .await?;
        let redactor = Redactor::new(player.token.as_ref(), slice::from_ref(&player.uuid));
        self.fill_folder(&folder, &ready).await?;
        let shared = self
            .fit_options(&instance, &main, &folder, &settings)
            .await?;
        let settings = blocking::unblock({
            let (minecraft, java) = (folder.minecraft(), ready.java.major_version);
            move || settings.with_opinions(&minecraft, java)
        })
        .await;
        let arguments = settings.java_arguments.iter().flatten();
        let arguments = arguments.map(String::as_str).collect::<Vec<_>>().join(" ");
        info!("starting Java with '{arguments}'");

        let variables = shell::variables(&instance, &folder, &ready.java.path);
        if let Some(command) = &settings.commands.before {
            handle.run_command(command, &variables, &redactor).await?;
        }

        let sandbox_id = match &options.beside {
            Some(account) => id.beside(account),
            None => id.clone(),
        };
        let java = &ready.java.path;
        let sandbox = self
            .sandbox(&sandbox_id, &folder, &settings, java, shared)
            .await?;
        match &sandbox {
            Some(_) => handle.sandboxed_in = Some(folder.minecraft()),
            None => info!("'{}' runs without a sandbox", instance.folder),
        }
        let note = blocking::unblock({
            let minecraft = folder.minecraft();
            move || next_note(&minecraft)
        })
        .await?;
        let mut command = self.command(
            &ready,
            &folder,
            lock,
            &settings,
            &player,
            sandbox.as_ref(),
            note,
        )?;
        if settings.commands.wrapper.is_some() {
            command.envs(variables.iter().cloned());
        }
        if is_searching {
            let folder = folder.clone();
            blocking::unblock(move || folder.note_try()).await?;
        }
        self.note_played(id, Duration::ZERO).await?;
        handle.noted_in = Some(folder.running());
        let start = Instant::now();
        let reports = sandbox.as_ref().and_then(Sandbox::reports);
        let run = handle.run_and_watch(command, quit_asked, &redactor, id, reports);
        let status = if is_beside {
            run.await?
        } else {
            self.show_while(run, &instance, &settings).await?
        };
        let session = self.session(id).filter(|_| !is_beside);
        // Otherwise, an hour with two accounts would be two.
        if !is_beside {
            self.note_played(id, start.elapsed()).await?;
        }
        self.leave_folder(&instance, &folder, session).await?;
        // These can fail, but how the game ended matters more.
        let mut after = Ok(());
        if !is_searching && !is_beside {
            after = self.take_shared(&instance).await;
        }
        if let Some(command) = &settings.commands.after {
            let ran = handle.run_command(command, &variables, &redactor).await;
            after = after.and(ran);
        }

        let end = handle
            .end(status.code(), folder.minecraft().join("mods"))
            .await;
        match end.exit_code {
            Some(code) => info!("'{}' ended with exit code {code}", instance.folder),
            None => info!("'{}' was ended by a signal", instance.folder),
        }
        match after {
            // That it crashed or was stopped says more than what failed after it.
            Err(error) if end.exit_code != Some(0) => {
                warn!("something failed after '{}': {error}", instance.folder);
                Ok(end)
            }
            after => after.map(|()| end),
        }
    }

    /// Waits for `run`, showing the game on Discord until then.
    async fn show_while<T>(
        &self,
        run: impl Future<Output = T>,
        instance: &Instance,
        settings: &GameSettings,
    ) -> T {
        let shown = self.show_on_discord(instance, settings);
        pin_mut!(run, shown);
        match select(run, shown).await {
            Either::Left((ended, _)) => ended,
            Either::Right((never, _)) => match never {},
        }
    }

    /// Fails if the player wants a warning, and hardly any memory is free for the game.
    async fn ensure_enough_memory(&self, settings: &GameSettings) -> ForbResult<()> {
        if settings.memory_warning != Some(true) || !is_memory_low(settings.memory_mb) {
            return Ok(());
        }
        let forb = self.clone();
        let load = blocking::unblock(move || forb.inner.computer.measure()).await;
        let free = load.map_or(0, |it| it.total_memory.saturating_sub(it.used_memory));
        Err(ForbError::LowMemory { free })
    }

    /// Tidies up after a game: forgets that it runs, saves its `session`, and restores the
    /// graphics that were changed for the battery.
    async fn leave_folder(
        &self,
        instance: &Instance,
        folder: &GameFolder,
        session: Option<Session>,
    ) -> ForbResult<()> {
        blocking::unblock({
            let note = folder.running();
            move || GameNote::forget(&note)
        })
        .await?;
        if let Some(session) = session
            && let Err(error) = self.save_session(&folder.session(), &session).await
        {
            warn!("can't save how '{}' ran: {error}", instance.folder);
        }
        blocking::unblock({
            let folder = folder.clone();
            move || battery::restore(&folder)
        })
        .await
        .unwrap_or_else(|error| warn!("can't restore the options: {error}"));
        Ok(())
    }

    /// Puts what the version needs into the folder of the game.
    async fn fill_folder(&self, folder: &GameFolder, ready: &ReadyVersion) -> ForbResult<()> {
        let (folder, assets) = (folder.clone(), self.inner.dir.asset_objects());
        let index_id = ready.version.asset_index_id.clone();
        let index = ready.asset_index.clone();
        let (named, natives) = (ready.named_assets.clone(), ready.natives.clone());
        blocking::unblock(move || {
            folder.prepare(&index_id, &index, &assets)?;
            old::unpack_natives(&natives, &folder.natives())?;
            match named {
                Some(named) => named.put_into(&folder),
                None => Ok(()),
            }
        })
        .await
    }

    /// Brings the shared options, and lighter graphics on battery, returning the shared
    /// folders that the game writes to, where `main` is the instance's own one.
    async fn fit_options(
        &self,
        instance: &Instance,
        main: &GameFolder,
        folder: &GameFolder,
        settings: &GameSettings,
    ) -> ForbResult<Vec<PathBuf>> {
        // Forb may have quit before it could do this.
        blocking::unblock({
            let folder = folder.clone();
            move || battery::restore(&folder)
        })
        .await?;
        let shared = if main.root() != folder.root() {
            let (main, folder) = (main.clone(), folder.clone());
            let presets = self.inner.dir.presets();
            blocking::unblock(move || beside::fill(&main, &folder, &presets)).await?
        } else if instance.problem_search.is_some() {
            Vec::new()
        } else {
            self.bring_shared(instance).await?.into_iter().collect()
        };
        let (folder, is_wanted) = (folder.clone(), settings.is_on(GameSwitch::Battery, None));
        blocking::unblock(move || {
            if is_wanted && is_on_battery() {
                info!("the game starts with lighter graphics");
                battery::lighten(&folder)?;
            }
            ForbResult::Ok(())
        })
        .await?;
        Ok(shared)
    }

    /// The instance's or the selected account, which only a development build can do
    /// without.
    async fn player(&self, instance: &Instance, options: &PlayOptions) -> ForbResult<Player> {
        if let Some(name) = &options.offline_name {
            self.refresh_accounts().await?;
            let accounts = self.accounts().accounts;
            if accounts.is_empty() && !cfg!(debug_assertions) {
                return Err(ForbError::NotSignedIn);
            }
            // Their own name keeps what they have in their worlds.
            let own = accounts.iter().find(|it| it.name == *name);
            return Ok(match own {
                Some(account) => Player {
                    uuid: account.id.to_string(),
                    ..Player::offline(name)
                },
                None => Player::offline(name),
            });
        }

        let wanted = options.beside.as_ref().or(instance.account.as_ref());
        let player = match self.account_to_play(wanted).await? {
            // It would play in the folder of someone else.
            Some(account)
                if options
                    .beside
                    .as_ref()
                    .is_some_and(|it| *it != account.account.id) =>
            {
                return Err(ForbError::NotSignedIn);
            }
            Some(account) => account.into(),
            None if cfg!(debug_assertions) => Player::dev(),
            None => return Err(ForbError::NotSignedIn),
        };
        Ok(Player {
            demo: options.demo,
            ..player
        })
    }

    /// Everything needed to start the game in any way.
    #[expect(clippy::too_many_arguments)]
    fn command(
        &self,
        ready: &ReadyVersion,
        folder: &GameFolder,
        lock: File,
        settings: &GameSettings,
        player: &Player,
        sandbox: Option<&Sandbox>,
        // Where the game notes the place that it was in last.
        note: String,
    ) -> ForbResult<Command> {
        let dir = &self.inner.dir;
        let platform = Platform::current();
        let mut classpath: Vec<PathBuf> = ready
            .version
            .library_files(dir, platform)?
            .into_iter()
            .map(|file| file.dest)
            .collect();
        classpath.push(dir.client_jar(&ready.version.version_id));

        let mut values =
            arguments::placeholders(&ready.version, folder, &classpath, &dir.libraries(), player)?;
        values.insert(arguments::QUICK_PLAY_PATH, note);
        let temp = match sandbox {
            Some(sandbox) => text(sandbox.temp())?,
            None => text(&folder.temp())?,
        };
        let mut own = vec![format!("-Djava.io.tmpdir={temp}")];
        if ready.java.major_version >= FIRST_TO_LOG_PAUSES {
            own.push(LOG_PAUSES.into());
        }
        if let Some(sandbox) = sandbox {
            own.push(format!("-Duser.home={}", text(sandbox.home())?));
        }
        let arguments = arguments::arguments(
            own,
            &ready.version,
            platform,
            &values,
            ready.log_config.as_deref(),
            settings,
            player,
        )?;
        let wrapper = settings.commands.wrapper.as_deref();
        let (program, first) = shell::wrapped(&ready.java.path, wrapper);
        let mut environment = settings.environment.clone();
        if cfg!(unix) {
            environment.entry("TMPDIR".into()).or_insert(temp);
        }
        let mut command = sandbox::command(sandbox, &program, &environment)?;
        command
            .args(first)
            .args(arguments)
            .current_dir(folder.minecraft())
            // The game inherits the lock and keeps it longer than Forb.
            .stdin(Stdio::from(lock))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        Ok(command)
    }

    /// A copy of every game that's starting or running.
    pub fn games(&self) -> GamesSnapshot {
        let running = lock(&self.inner.games.running);
        let games = running.iter().map(|it| it.game.clone()).collect();
        GamesSnapshot { games }
    }

    /// The log of game `id`, starting at entry number `from`.
    pub fn game_log(&self, id: u64, from: u64) -> Vec<GameLogEntry> {
        let games = lock(&self.inner.games.running);
        let Some(running) = games.iter().find(|it| it.game.id == id) else {
            return Vec::new();
        };
        let start = running.log.partition_point(|it| it.number < from);
        running.log.range(start..).cloned().collect()
    }

    /// What sandboxed games wanted to open since the last call, for the frontend to do.
    pub fn take_links(&self) -> Vec<GameLink> {
        lock(&self.inner.games.links).take()
    }

    /// Asks a running game to save and quit, after which `play` returns.
    pub fn quit_game(&self, id: u64) {
        self.update_games(|games| {
            let running = games.iter_mut().find(|running| running.game.id == id);
            if let Some(running) = running
                && let Some(quit) = running
                    .quit_sender
                    .take_if(|_| running.game.started_at.is_some())
            {
                running.game.quitting = quit.send(()).is_ok();
            }
        });
    }

    /// Adds a game that lasts until the handle is dropped, with a receiver that hears
    /// `quit_game`.
    fn add_game(
        &self,
        instance_id: &InstanceId,
        version_id: &str,
        beside: Option<AccountId>,
    ) -> (GameHandle, oneshot::Receiver<()>) {
        let id = self.inner.games.next_id.fetch_add(1, Ordering::Relaxed);
        let (quit_sender, quit_receiver) = oneshot::channel();
        self.update_games(|games| {
            games.push(RunningGame {
                game: Game {
                    id,
                    instance_id: instance_id.clone(),
                    version_id: version_id.into(),
                    beside,
                    started_at: None,
                    ready_at: None,
                    quitting: false,
                },
                quit_sender: Some(quit_sender),
                log: VecDeque::new(),
                next_entry: 0,
                watched: Watched::new(),
            });
        });

        let handle = GameHandle {
            forb: self.clone(),
            id,
            sandboxed_in: None,
            noted_in: None,
        };
        (handle, quit_receiver)
    }

    /// Changes the snapshot of the games.
    fn update_games<T>(&self, change: impl FnOnce(&mut Vec<RunningGame>) -> T) -> T {
        self.inner.change(&self.inner.games.running, change)
    }
}

/// Fails for versions that Forb can't start yet.
pub(crate) fn ensure_playable(version: &VersionJson) -> ForbResult<()> {
    if version.arguments.is_none() && version.minecraft_arguments.is_none() {
        return Err(ForbError::UnsupportedVersion(version.version_id.clone()));
    }
    Ok(())
}

/// Locks `folder` for a game, and reads the instance's config from `main` once nobody can
/// change it anymore.
async fn lock_folder(
    main: &GameFolder,
    folder: &GameFolder,
    is_beside: bool,
) -> ForbResult<(File, InstanceConfig)> {
    let (main, folder) = (main.clone(), folder.clone());
    blocking::unblock(move || {
        if is_beside {
            fs::create_dir_all(folder.root())?;
        }
        let lock = folder.lock()?;
        Ok((lock, InstanceConfig::load(&main.config())?))
    })
    .await
}
