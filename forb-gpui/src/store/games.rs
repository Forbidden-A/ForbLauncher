//! Starting and stopping games and servers, and notifications about them.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use forb_core::{
    Forb, ForbError, ForbResult, Game, GameEnd, InstanceId, LauncherSwitch, PlayOptions, PlayState,
    ServerStart, StartIn, TaskPhase,
};
use gpui_kit::*;

use super::{Store, accounts::needs_sign_in, beside::Beside, settings::SettingsOf};
use crate::{notify, texts, ui};

/// How often Forb looks whether it's time for a break.
const REMINDER_DELAY: Duration = Duration::from_secs(60);
/// How long servers get to save their worlds before Forb quits.
const LONGEST_STOP: Duration = Duration::from_secs(30);
/// How often to look whether every server has stopped.
const STOP_CHECK: Duration = Duration::from_millis(100);

/// How the last game of an instance ended, or why it didn't start.
pub(crate) type Ended = ForbResult<GameEnd>;

/// Whether the game crashed or didn't start.
pub(super) fn has_failed(ended: &Ended) -> bool {
    ended.as_ref().map_or(true, GameEnd::has_crashed)
}

/// A few words about a game for which `has_failed` is true.
pub(crate) fn how_it_failed(ended: &Ended, texts: &forb_texts::Texts) -> &'static str {
    match ended {
        Ok(_) => texts.games.crashed_last_time,
        Err(ForbError::SessionEnded { .. }) => texts.common.session_ended,
        Err(error) if needs_sign_in(error) => texts.errors.error_not_signed_in,
        Err(_) => texts.games.did_not_start,
    }
}

/// The games and servers of this Forb, and what the player knows about them.
#[derive(Default)]
pub(crate) struct Playing {
    /// The games that were running at the last look.
    pub(super) seen_games: HashSet<u64>,
    /// The games that the player heard about once they were ready.
    pub(super) announced: HashSet<u64>,
    /// `file_changes` when each running game was seen first.
    pub(super) changes_before: HashMap<InstanceId, u64>,
    /// Whether the window was hidden for a game.
    pub(crate) wants_hidden: bool,
    /// Dropping one cancels the preparation, or asks the game to quit.
    pub(super) plays: HashMap<InstanceId, Task<()>>,
    /// The same for games of other accounts.
    pub(super) plays_beside: HashMap<Beside, Task<()>>,
    /// Those that start again once their game has quit.
    pub(super) restarting: HashSet<InstanceId>,
    /// The servers that Forb runs until they're dropped.
    pub(super) servers: HashMap<InstanceId, Task<()>>,
    pub(super) ended: HashMap<InstanceId, Ended>,
    pub(super) ended_beside: HashMap<Beside, Ended>,
}

impl Store {
    /// What the instance's own game is doing.
    pub(crate) fn play_state(&self, id: &InstanceId) -> PlayState {
        match self.games.state_of(id, &self.tasks) {
            // Core hears about it in a moment.
            PlayState::Ready if self.playing.plays.contains_key(id) => {
                PlayState::Preparing(TaskPhase::Starting, None)
            }
            state => state,
        }
    }

    /// Whether this Forb started `game`, and not an earlier one.
    pub(super) fn has_started(&self, game: &Game) -> bool {
        let id = &game.instance_id;
        match &game.beside {
            Some(account) => {
                let beside = (id.clone(), account.clone());
                self.playing.plays_beside.contains_key(&beside)
            }
            None => self.playing.plays.contains_key(id),
        }
    }

    /// Whether files changed since the running game of `id` was seen first.
    pub(crate) fn has_changed_while_playing(&self, id: &InstanceId) -> bool {
        let running = self.play_state(id) == PlayState::Running;
        let before = self.playing.changes_before.get(id);
        running && before.is_some_and(|it| *it != self.file_changes)
    }

    /// Remembers how many files had changed when a game started.
    pub(super) fn note_changes(&mut self) {
        let running: Vec<_> = self
            .games
            .games
            .iter()
            .filter(|it| it.beside.is_none())
            .map(|it| it.instance_id.clone())
            .collect();
        self.playing
            .changes_before
            .retain(|id, _| running.contains(id));
        for id in running {
            self.playing
                .changes_before
                .entry(id)
                .or_insert(self.file_changes);
        }
    }

    /// How the instance's last game ended, or `None` if there's nothing to show about it.
    pub(crate) fn ended(&self, id: &InstanceId) -> Option<&Ended> {
        self.playing.ended.get(id)
    }

    /// Like `ended`, if the game crashed or didn't start.
    pub(crate) fn failed(&self, id: &InstanceId) -> Option<&Ended> {
        self.ended(id).filter(|it| has_failed(it))
    }

    /// Doesn't show anymore how the last game ended.
    pub(crate) fn forget_end(&mut self, id: &InstanceId) {
        self.playing.ended.remove(id);
    }

    /// Starts the instance's game.
    pub(crate) fn play(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        self.play_with(id, PlayOptions::default(), cx);
    }

    /// Starts the game right in a world or on a server.
    pub(crate) fn play_in(&mut self, id: &InstanceId, place: StartIn, cx: &mut Context<Self>) {
        let options = PlayOptions {
            start_in: Some(place),
            ..PlayOptions::default()
        };
        self.play_with(id, options, cx);
    }

    /// Starts the game with `options`, unless it already runs.
    pub(crate) fn play_with(
        &mut self,
        id: &InstanceId,
        options: PlayOptions,
        cx: &mut Context<Self>,
    ) {
        if self.playing.plays.contains_key(id) {
            return;
        }

        self.playing.ended.remove(id);
        let same_options = options.clone();
        let command = self.save_and_play(id, options);
        let task = ui::run(cx, command, {
            let id = id.clone();
            move |this, result, cx| {
                this.playing.plays.remove(&id);
                if this.playing.restarting.remove(&id) {
                    this.files_changed(cx);
                    this.play_with(&id, same_options, cx);
                    return;
                }
                this.game_ended(&id, &result, cx);
                this.playing.ended.insert(id, result);
            }
        });
        self.playing.plays.insert(id.clone(), task);
        cx.notify();
    }

    /// Saves the settings that are still waiting, then plays the instance with them.
    pub(super) fn save_and_play(
        &mut self,
        id: &InstanceId,
        options: PlayOptions,
    ) -> impl Future<Output = Ended> + Send + use<> {
        let everything = self.take_waiting_save(&SettingsOf::Everything);
        let own = self.take_waiting_save(&SettingsOf::Instance(id.clone()));
        let (forb, id) = (self.forb.clone(), id.clone());
        async move {
            if let Some(save) = everything {
                save.await?;
            }
            if let Some(save) = own {
                save.await?;
            }
            forb.play(&id, options).await
        }
    }

    /// Shows the games that an earlier Forb started, which went on without it.
    pub(super) fn take_over_games(cx: &mut Context<Self>, forb: Forb) {
        let left_games = {
            let forb = forb.clone();
            async move { forb.left_games().await }
        };
        Self::run_or_show(cx, left_games, move |_, left_games, cx| {
            for game in left_games {
                let forb = forb.clone();
                let take_over = async move { forb.take_over_game(&game).await };
                Self::run_or_show(cx, take_over, |this, (), cx| {
                    this.files_changed(cx);
                    this.come_back(cx);
                });
            }
        });
    }

    /// Shows a message from the system, unless the player doesn't want any or sees Forb.
    pub(crate) fn notify_player(&self, title: &str, text: &str, cx: &App) {
        let launcher = &self.settings.launcher;
        if launcher.is_on(LauncherSwitch::Notifications) && !self.is_in_front {
            notify::notify(title, text, false, cx);
        }
    }

    /// Notifies the player that something worked, unless `result` is an error.
    pub(super) fn notify_if_ok<T>(
        &self,
        title: &str,
        text: &str,
        result: &ForbResult<T>,
        cx: &App,
    ) {
        if result.is_ok() {
            self.notify_player(title, text, cx);
        }
    }

    /// Tells the player when a game that took a while is ready.
    pub(super) fn announce_games(&mut self, cx: &App) {
        let launcher = &self.settings.launcher;
        let is_wanted = launcher.is_on(LauncherSwitch::ReadyNotification);
        for game in self.games.games.iter().filter(|it| it.ready_at.is_some()) {
            if self.playing.announced.insert(game.id)
                && is_wanted
                && game.started_slowly()
                && let Some(instance) = self.instances.get(&game.instance_id)
            {
                notify::notify(&instance.name, texts::texts(cx).games.game_ready, true, cx);
            }
        }
    }

    /// Suggests a break once a day, if the player wants that and plays right now.
    pub(super) fn remind(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REMINDER_DELAY).await;
                let update_result = this.update(cx, |this, cx| {
                    let remind_after = this.settings.launcher.play_reminder;
                    if let Some(played) =
                        remind_after.and_then(|it| this.forb.take_break_reminder(it))
                    {
                        let texts = texts::texts(cx);
                        let title = (texts.games.break_title)(&(texts.common.duration)(played));
                        notify::notify(&title, texts.games.break_text, false, cx);
                    }
                });
                if update_result.is_err() {
                    return;
                }
            }
        })
    }

    /// Shows Forb again if it was hidden for games and the last one ended.
    fn come_back(&mut self, cx: &mut Context<Self>) {
        if self.playing.wants_hidden && self.forb.games().games.is_empty() {
            self.playing.wants_hidden = false;
            ui::come_to_front(cx);
            self.show_menu_bar(cx);
        }
    }

    /// Shows what a game changed and Forb itself again, notifying the player if the game failed.
    pub(super) fn game_ended(&mut self, id: &InstanceId, ended: &Ended, cx: &mut Context<Self>) {
        self.files_changed(cx);
        self.come_back(cx);
        let texts = texts::texts(cx);
        if has_failed(ended)
            && let Some(instance) = self.instances.get(id)
        {
            let text = match ended {
                Ok(end) if let Some(reason) = &end.crash => texts.crash(reason),
                _ => how_it_failed(ended, texts).into(),
            };
            self.notify_player(&instance.name, &text, cx);
        }
    }

    /// What pressing the instance's play button does.
    pub(crate) fn play_or_stop(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        match self.play_state(id) {
            PlayState::Ready => self.play(id, cx),
            PlayState::Preparing(..) | PlayState::Running => self.stop(id, cx),
            PlayState::Quitting => {}
        }
    }

    /// Cancels the preparation, or asks the game to save and quit.
    pub(crate) fn stop(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        self.playing.restarting.remove(id);
        match self.games.get(id) {
            Some(game) if game.started_at.is_some() => self.forb.quit_game(game.id),
            _ => drop(self.playing.plays.remove(id)),
        }
        cx.notify();
    }

    /// Asks the game to save and quit, then starts it the same way again.
    pub(crate) fn restart(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        if self.play_state(id) == PlayState::Running && self.playing.plays.contains_key(id) {
            self.stop(id, cx);
            self.playing.restarting.insert(id.clone());
        }
    }
}

// Servers for friends.
impl Store {
    /// Whether this Forb runs any server.
    pub(crate) fn has_servers(&self) -> bool {
        !self.playing.servers.is_empty()
    }

    /// Stops every server, running `then` once they saved their worlds, or after a while.
    pub(crate) fn stop_servers_and(&mut self, then: fn(&mut App), cx: &mut Context<Self>) {
        let servers: Vec<_> = self.playing.servers.keys().cloned().collect();
        for id in servers {
            self.stop_server(&id, cx);
        }
        cx.spawn(async move |this, cx| {
            let start = Instant::now();
            while start.elapsed() < LONGEST_STOP
                && this
                    .read_with(cx, |this, _| this.has_servers())
                    .unwrap_or(false)
            {
                cx.background_executor().timer(STOP_CHECK).await;
            }
            cx.update(then);
        })
        .detach();
    }

    /// Whether this Forb runs the instance's server.
    pub(crate) fn runs_server(&self, id: &InstanceId) -> bool {
        self.playing.servers.contains_key(id)
    }

    /// Starts the instance's server unless it already runs.
    pub(crate) fn run_server(
        &mut self,
        id: &InstanceId,
        start: ServerStart,
        cx: &mut Context<Self>,
    ) {
        if self.runs_server(id) {
            return;
        }
        let (forb, id) = (self.forb.clone(), id.clone());
        let command = {
            let id = id.clone();
            async move { forb.run_server(&id, start).await }
        };
        let server = ui::run(cx, command, {
            let id = id.clone();
            move |this, result, _| {
                this.playing.servers.remove(&id);
                this.show_problem(result.err());
            }
        });
        self.problem = None;
        self.playing.servers.insert(id, server);
        cx.notify();
    }

    /// Asks the server to save and stop, or ends one that's still being prepared.
    pub(crate) fn stop_server(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        if self.forb.running_server(id).is_some_and(|it| it.started) {
            self.forb.stop_server(id);
        } else {
            self.playing.servers.remove(id);
        }
        cx.notify();
    }
}
