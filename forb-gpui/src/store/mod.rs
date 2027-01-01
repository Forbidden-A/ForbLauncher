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

use std::{future::Future, mem, path::PathBuf, rc::Rc, time::Duration};

use forb_core::{
    AccountsSnapshot, BlockedDownload, Forb, ForbError, ForbResult, GameLink, GamesSnapshot,
    InstanceId, InstancesSnapshot, Settings, TasksSnapshot,
};
use gpui_kit::*;
use tracing::error;

use crate::{texts::texts, ui};
use accounts::SigningIn;
use games::Playing;
use imports::Importing;
use installs::Installing;
use instances::Making;
use itself::OwnUpdate;
use settings::{OwnThemes, Unsaved, save};
use tabs::Navigation;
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
    // The newest snapshots of core.
    pub(crate) instances: InstancesSnapshot,
    pub(crate) games: GamesSnapshot,
    pub(crate) tasks: TasksSnapshot,
    pub(crate) settings: Settings,
    pub(crate) accounts: AccountsSnapshot,
    /// What Forb waits for until the player downloaded it in a browser.
    pub(crate) blocked_downloads: Vec<BlockedDownload>,
    // What the window itself knows, each part with its methods in a file of its own.
    pub(crate) navigation: Navigation,
    pub(crate) signing_in: SigningIn,
    pub(crate) making: Making,
    pub(crate) importing: Importing,
    pub(crate) installing: Installing,
    pub(crate) playing: Playing,
    pub(crate) own_themes: OwnThemes,
    pub(crate) own_update: OwnUpdate,
    pub(crate) unsaved: Unsaved,
    windows: Windows,
    /// What went wrong last, shown until the player closes it.
    pub(crate) problem: Option<ForbError>,
    /// What tries again, if that can solve the problem.
    pub(crate) retry: Option<Retry>,
    /// Counts changes of files in instances, for pages that show them.
    pub(crate) file_changes: u64,
    /// Whether the player sees Forb's window.
    pub(crate) is_in_front: bool,
    /// The deleted instance that the player doesn't want back.
    hidden_deleted: Option<String>,
    /// What the lines in the menu bar's menu do.
    menu_bar_items: Vec<Option<menu_bar::MenuBarItem>>,
    /// In bytes, on the disk with Forb's files.
    pub(crate) free_space: Option<u64>,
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
                navigation: Navigation::new(last_window),
                instances: InstancesSnapshot::default(),
                games: GamesSnapshot::default(),
                tasks: forb.tasks(),
                settings: Settings::default(),
                accounts: AccountsSnapshot::default(),
                windows: Windows::default(),
                signing_in: SigningIn::default(),
                making: Making::default(),
                importing: Importing::default(),
                hidden_deleted: None,
                own_update: OwnUpdate::new(),
                menu_bar_items: Vec::new(),
                playing: Playing::default(),
                file_changes: 0,
                own_themes: OwnThemes::default(),
                is_in_front: true,
                installing: Installing::default(),
                blocked_downloads: Vec::new(),
                problem: None,
                retry: None,
                free_space: None,
                unsaved: Unsaved::default(),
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
                    this.load_new_heads(cx);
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

    /// Saves what's waiting and stops the servers, while running games go on without Forb.
    fn before_quitting(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        for (_, play) in self.playing.plays.drain() {
            play.detach();
        }
        for (_, play) in self.playing.plays_beside.drain() {
            play.detach();
        }
        let has_servers = !self.playing.servers.is_empty();
        for (id, server) in self.playing.servers.drain() {
            self.forb.stop_server(&id);
            server.detach();
        }

        let timer = cx.background_executor().timer(STOP_DELAY);
        let forb = self.forb.clone();
        let settings = self.settings.clone();
        let saves = mem::take(&mut self.unsaved.settings);
        let notes = mem::take(&mut self.unsaved.notes);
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

    /// Runs `work`, which writes the file `to`, then shows that in the system's file manager.
    pub(crate) fn run_export<F>(
        &mut self,
        cx: &mut Context<Self>,
        to: PathBuf,
        work: impl FnOnce(Forb, PathBuf) -> F,
    ) where
        F: Future<Output = ForbResult<()>> + Send + 'static,
    {
        let written = to.clone();
        self.run_command_then(
            cx,
            |forb| work(forb, to),
            move |_, (), cx| {
                ui::say(texts(cx).common.exported, cx);
                cx.reveal_path(&written);
            },
        );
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
            ui::say(texts(cx).messages.link_copied, cx);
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
