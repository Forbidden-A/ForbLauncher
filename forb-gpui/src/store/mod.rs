//! The state that all pages share, and the commands that they run.

mod accounts;
mod beside;
mod games;
mod imports;
mod installs;
mod instances;
mod itself;
mod menu_bar;
mod settings;
mod stopping;
mod tabs;
mod updates;
mod windows;

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    mem,
    rc::Rc,
    time::Duration,
};

use forb_core::{
    AccountId, AccountsSnapshot, BlockedDownload, Forb, ForbError, ForbResult, ForbUpdate,
    GameLink, GameSettings, GameVersions, GamesSnapshot, ImportableInstance, InstalledProject,
    InstanceId, InstancesSnapshot, LastTab, LastWindow, LoaderKind, LoaderVersion, OwnTheme,
    Settings, TasksSnapshot, runs_as_copy,
};
use gpui_kit::*;
use tracing::error;

use crate::{texts::texts, ui};
use accounts::Head;
use beside::Beside;
use imports::ImportKey;
use settings::{SettingsOf, save};
use windows::Windows;

pub(crate) use accounts::needs_sign_in;
pub(crate) use games::{Ended, how_it_failed};
pub(crate) use imports::{Import, import_key};
pub(crate) use installs::{Install, InstallKey};
pub(crate) use instances::{Creating, NewDetails};
pub(crate) use itself::ForbUpdateState;
pub(crate) use tabs::{Neighbor, NewFrom, Page};
pub(crate) use updates::{ModUpdates, SearchedBy};
pub(crate) use windows::Place;

/// How long to collect changes before drawing them.
const REFRESH_DELAY: Duration = Duration::from_millis(100);
/// How long a server needs to read that it should save and stop.
const STOP_DELAY: Duration = Duration::from_millis(60);

/// What every page shares, with core's snapshots and commands.
pub(crate) struct Store {
    pub(crate) forb: Forb,
    pub(crate) page: Page,
    /// What `Page::NewInstance` shows.
    pub(crate) new_from: NewFrom,
    /// The pages that were shown before `page`, with the last one at the end.
    before: Vec<Page>,
    /// The pages with a tab after Home's.
    pub(crate) tabs: Vec<Page>,
    /// The tabs that were closed, the last one at the end.
    closed: Vec<Page>,
    /// The tabs of the last start that weren't opened again yet.
    last_tabs: Vec<LastTab>,
    /// How the window looks, as it was saved last.
    pub(crate) last_window: LastWindow,
    /// A new look takes the place of the one before.
    saving_window: Task<()>,
    pub(crate) instances: InstancesSnapshot,
    pub(crate) games: GamesSnapshot,
    pub(crate) tasks: TasksSnapshot,
    pub(crate) settings: Settings,
    pub(crate) accounts: AccountsSnapshot,
    windows: Windows,
    heads: HashMap<AccountId, Head>,
    /// The account that the player chose to dress, where `None` is the default one.
    pub(crate) dressed: Option<AccountId>,
    pub(crate) versions: Option<GameVersions>,
    /// By loader and version of Minecraft, or `None` while they're being loaded.
    pub(crate) loader_versions: HashMap<(LoaderKind, String), Option<Vec<LoaderVersion>>>,
    pub(crate) creating: Option<Creating>,
    /// The instances of other launchers.
    pub(crate) importable: Vec<ImportableInstance>,
    /// By launcher, and the name of the instance's folder there.
    pub(crate) imports: HashMap<ImportKey, Import>,
    /// Whether an import worked since the player was last told.
    has_imported: bool,
    /// The deleted instance that the player doesn't want back.
    hidden_deleted: Option<String>,
    /// A newer version of Forb.
    pub(crate) forb_update: Option<ForbUpdate>,
    pub(crate) forb_update_state: ForbUpdateState,
    /// What the lines in the menu bar's menu do.
    menu_bar_items: Vec<Option<menu_bar::MenuBarItem>>,
    /// The games that were running at the last look.
    seen_games: HashSet<u64>,
    /// The games that the player heard about once they were ready.
    announced: HashSet<u64>,
    /// Counts changes of files in instances, for pages that show them.
    pub(crate) file_changes: u64,
    /// Counts changes of the player's own themes.
    pub(crate) theme_changes: u64,
    /// The own theme that was shown last, which stays while its file has a mistake.
    last_own_theme: Option<(String, OwnTheme)>,
    /// The own theme whose mistake the player was told about, and the mistake.
    theme_mistake: Option<(String, String)>,
    /// `file_changes` when each running game was seen first.
    changes_before: HashMap<InstanceId, u64>,
    /// Whether the window was hidden for a game.
    pub(crate) wants_hidden: bool,
    /// Whether the player sees Forb's window.
    pub(crate) is_in_front: bool,
    /// By project, and the instance that gets it.
    pub(crate) installs: HashMap<InstallKey, Install>,
    /// What's already in an instance, for each one whose projects were looked at.
    pub(crate) installed: HashMap<InstanceId, Vec<InstalledProject>>,
    /// By instance, for each one that was opened.
    pub(crate) updates: HashMap<InstanceId, ModUpdates>,
    /// The instances whose updates are searched next.
    uncounted: Vec<InstanceId>,
    /// What Forb waits for until the player downloaded it in a browser.
    pub(crate) blocked_downloads: Vec<BlockedDownload>,
    /// What went wrong last, shown until the player closes it.
    pub(crate) problem: Option<ForbError>,
    /// What tries again, if that can solve the problem.
    pub(crate) retry: Option<Retry>,
    /// Whether macOS runs a copy of Forb that can't update itself, until the player closes it.
    pub(crate) says_that_its_a_copy: bool,
    /// In bytes, on the disk with Forb's files.
    pub(crate) free_space: Option<u64>,
    /// Dropping one cancels the preparation, or asks the game to quit.
    plays: HashMap<InstanceId, Task<()>>,
    /// The same for games of other accounts.
    plays_beside: HashMap<Beside, Task<()>>,
    /// Those that start again once their game has quit.
    restarting: HashSet<InstanceId>,
    /// The servers that Forb runs until they're dropped.
    servers: HashMap<InstanceId, Task<()>>,
    /// Dropping it cancels the sign-in.
    sign_in: Option<Task<()>>,
    ended: HashMap<InstanceId, Ended>,
    ended_beside: HashMap<Beside, Ended>,
    saves: HashMap<SettingsOf, (GameSettings, Task<()>)>,
    /// The notes that are saved soon, where new ones take the place of those before.
    notes: HashMap<InstanceId, (String, Task<()>)>,
    _watch: Task<()>,
    _theme_watch: Task<()>,
    _reminder: Task<()>,
    _quit: Subscription,
}

/// Does something again that went wrong.
pub(crate) type Retry = Rc<dyn Fn(&mut Store, &mut Context<Store>)>;

/// Makes the store reachable from everywhere in the window.
struct GlobalStore(Entity<Store>);

impl Global for GlobalStore {}

impl Store {
    /// Creates the store and loads its data, blocking until the settings are read.
    pub(crate) fn start(forb: Forb, cx: &mut App) {
        let loaded = cx.foreground_executor().block_on(forb.settings());
        let last_window = forb.last_window();
        let store = cx.new(|cx| {
            let mut store = Self {
                page: Page::Home,
                new_from: NewFrom::default(),
                before: Vec::new(),
                tabs: Vec::new(),
                closed: Vec::new(),
                last_tabs: last_window.tabs.clone(),
                last_window,
                saving_window: Task::ready(()),
                instances: InstancesSnapshot::default(),
                games: GamesSnapshot::default(),
                tasks: forb.tasks(),
                settings: Settings::default(),
                accounts: AccountsSnapshot::default(),
                windows: Windows::default(),
                heads: HashMap::new(),
                dressed: None,
                sign_in: None,
                versions: None,
                loader_versions: HashMap::new(),
                creating: None,
                importable: Vec::new(),
                imports: HashMap::new(),
                has_imported: false,
                hidden_deleted: None,
                forb_update: None,
                forb_update_state: ForbUpdateState::Found,
                menu_bar_items: Vec::new(),
                seen_games: HashSet::new(),
                announced: HashSet::new(),
                file_changes: 0,
                theme_changes: 0,
                last_own_theme: None,
                theme_mistake: None,
                changes_before: HashMap::new(),
                wants_hidden: false,
                is_in_front: true,
                installs: HashMap::new(),
                installed: HashMap::new(),
                updates: HashMap::new(),
                uncounted: Vec::new(),
                blocked_downloads: Vec::new(),
                problem: None,
                retry: None,
                says_that_its_a_copy: runs_as_copy(),
                free_space: None,
                plays: HashMap::new(),
                plays_beside: HashMap::new(),
                restarting: HashSet::new(),
                servers: HashMap::new(),
                ended: HashMap::new(),
                ended_beside: HashMap::new(),
                saves: HashMap::new(),
                notes: HashMap::new(),
                _watch: Self::watch(forb.clone(), cx),
                _theme_watch: Self::watch_themes(forb.clone(), cx),
                _reminder: Self::remind(cx),
                _quit: cx.on_app_quit(Self::before_quitting),
                forb,
            };
            store.use_settings(loaded, cx);
            store.reload_instances(cx);
            Self::take_over_games(cx, store.forb.clone());
            store.reload_accounts(cx);
            store.reload_importable(cx);
            store.load_versions(cx);
            store.look_for_forb_update(cx);
            store.refresh_malware_list(cx);
            store.draw_windows(cx);
            store
        });
        cx.set_global(GlobalStore(store));
    }

    /// The store, which panics if Forb couldn't start.
    pub(crate) fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalStore>().0.clone()
    }

    /// Like `global`, or `None` if Forb couldn't start.
    pub(crate) fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalStore>().map(|it| it.0.clone())
    }

    /// Reads core's snapshots again after each change.
    fn watch(forb: Forb, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut seen = 0;
            loop {
                seen = forb.wait_for_change(seen).await;
                let update_result = this.update(cx, |this, cx| {
                    this.instances = this.forb.instances();
                    this.games = this.forb.games();
                    this.tasks = this.forb.tasks();
                    this.accounts = this.forb.accounts();
                    this.blocked_downloads = this.forb.blocked_downloads();
                    this.note_changes();
                    this.look_at_heads(cx);
                    this.close_missing_tabs();
                    this.open_last_tabs();
                    this.draw_changed_windows(cx);
                    this.make_room_for_games(cx);
                    this.announce_games(cx);
                    this.show_menu_bar(cx);
                    for link in this.forb.take_links() {
                        match link {
                            GameLink::Website(address) => cx.open_url(&address),
                            GameLink::File(path) => cx.reveal_path(&path),
                        }
                    }
                    cx.notify();
                });
                if update_result.is_err() {
                    return;
                }
                cx.background_executor().timer(REFRESH_DELAY).await;
            }
        })
    }

    /// Saves what's waiting, and lets running games go on without Forb.
    fn before_quitting(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        for (_, play) in self.plays.drain() {
            play.detach();
        }
        for (_, play) in self.plays_beside.drain() {
            play.detach();
        }
        let has_servers = !self.servers.is_empty();
        for (id, server) in self.servers.drain() {
            self.forb.stop_server(&id);
            server.detach();
        }

        let timer = cx.background_executor().timer(STOP_DELAY);
        let forb = self.forb.clone();
        let settings = self.settings.clone();
        let saves = mem::take(&mut self.saves);
        let notes = mem::take(&mut self.notes);
        async move {
            for (scope, (game_settings, _)) in saves {
                let _ = save(&forb, &scope, &settings, &game_settings).await;
            }
            for (id, (text, _)) in notes {
                let _ = forb.save_notes(&id, text).await;
            }
            if has_servers {
                timer.await;
            }
        }
    }

    /// A copy of core's handle, for work in the background.
    pub(crate) fn forb(cx: &App) -> Forb {
        Self::global(cx).read(cx).forb.clone()
    }

    /// Runs `work` with core in the background, or shows what went wrong.
    pub(crate) fn run_command<F>(&mut self, cx: &mut Context<Self>, work: impl FnOnce(Forb) -> F)
    where
        F: Future<Output = ForbResult<()>> + Send + 'static,
    {
        self.run_command_then(cx, work, |_, (), _| {});
    }

    /// Like `run_command`, then does `done` with the result.
    pub(crate) fn run_command_then<T: Send + 'static, F>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Forb) -> F,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) where
        F: Future<Output = ForbResult<T>> + Send + 'static,
    {
        self.problem = None;
        Self::run_or_show(cx, work(self.forb.clone()), done);
    }

    /// Like `run_command`, for something that changes the files of an instance.
    pub(crate) fn run_file_command<T: Send + 'static, F>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Forb) -> F,
    ) where
        F: Future<Output = ForbResult<T>> + Send + 'static,
    {
        self.problem = None;
        ui::run(cx, work(self.forb.clone()), |this, result, cx| {
            this.files_changed(cx);
            this.show_problem(result.err());
        })
        .detach();
    }

    /// Runs `work` against what went wrong in the last game of `id`, without showing that
    /// anymore.
    pub(crate) fn run_fix<F>(
        &mut self,
        id: &InstanceId,
        cx: &mut Context<Self>,
        work: impl FnOnce(Forb, InstanceId) -> F,
    ) where
        F: Future<Output = ForbResult<()>> + Send + 'static,
    {
        self.forget_end(id);
        let id = id.clone();
        self.run_file_command(cx, |forb| work(forb, id));
    }

    /// Shows and logs what went wrong, or shows nothing anymore.
    pub(crate) fn show_problem(&mut self, problem: impl Into<Option<ForbError>>) {
        self.problem = problem.into();
        self.retry = None;
        if let Some(problem) = &self.problem {
            error!("giving up: {problem}");
        }
    }

    /// Like `show_problem`, with a button that does it again if that can help.
    pub(crate) fn show_problem_or_retry(
        &mut self,
        problem: Option<ForbError>,
        retry: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let can_help = problem.as_ref().is_some_and(ForbError::is_worth_a_retry);
        self.show_problem(problem);
        self.retry = can_help.then(|| Rc::new(retry) as Retry);
    }

    /// Tells pages to read the files of instances again.
    pub(crate) fn files_changed(&mut self, cx: &mut Context<Self>) {
        self.file_changes += 1;
        self.draw_windows(cx);
    }

    /// Redraws the windows of instances if a game made new screenshots.
    pub(crate) fn look_for_screenshots(&mut self, cx: &mut Context<Self>) {
        self.draw_windows(cx);
    }

    /// Uploads something, then copies its address and opens it.
    pub(crate) fn upload<F>(&mut self, cx: &mut Context<Self>, work: impl FnOnce(Forb) -> F)
    where
        F: Future<Output = ForbResult<String>> + Send + 'static,
    {
        self.run_command_then(cx, work, |_, address, cx| {
            cx.open_url(&address);
            cx.write_to_clipboard(ClipboardItem::new_string(address));
            ui::say(texts(cx).link_copied, cx);
        });
    }

    /// Runs `command` in the background, and shows what went wrong.
    fn run_or_show<T: Send + 'static>(
        cx: &mut Context<Self>,
        command: impl Future<Output = ForbResult<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        ui::run(cx, command, |this, result, cx| match result {
            Ok(value) => done(this, value, cx),
            Err(error) => this.show_problem(error),
        })
        .detach();
    }
}
