//! Forb's own updates, making room for games, and opening files.

use std::path::PathBuf;

use forb_core::{ForbUpdate, LauncherSwitch, WhilePlaying, is_theme_file, runs_as_copy};
use gpui_kit::*;
use tracing::warn;

use super::{Store, tabs::Page};
use crate::{texts, ui};

/// How far the update of Forb itself is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ForbUpdateState {
    Found,
    Installing,
    /// The new version starts the next time.
    Installed,
    /// The player closed the message.
    Hidden,
}

/// The update of Forb itself, and what the player sees of it.
pub(crate) struct OwnUpdate {
    /// A newer version of Forb.
    pub(crate) found: Option<ForbUpdate>,
    pub(crate) state: ForbUpdateState,
    /// Whether macOS runs a copy of Forb that can't update itself, until the player closes it.
    pub(crate) says_that_its_a_copy: bool,
}

impl OwnUpdate {
    /// Nothing found, with a hint if macOS runs a copy.
    pub(super) fn new() -> Self {
        Self {
            found: None,
            state: ForbUpdateState::Found,
            says_that_its_a_copy: runs_as_copy(),
        }
    }
}

impl Store {
    /// Hides or quits Forb when a game started, if the player wants that.
    pub(super) fn make_room_for_games(&mut self, cx: &mut Context<Self>) {
        let games = self.games.games.iter();
        let running = games.filter(|it| it.started_at.is_some());
        // The player opened Forb while a game from before was already running.
        let mut started_here = running.clone().filter(|it| self.has_started(it));
        let has_new = started_here.any(|it| !self.playing.seen_games.contains(&it.id));
        self.playing.seen_games = running.map(|it| it.id).collect();
        if !has_new {
            return;
        }
        match self.settings.launcher.while_playing.unwrap_or_default() {
            WhilePlaying::Stay => {}
            WhilePlaying::Hide => {
                self.playing.wants_hidden = true;
                ui::hide(cx);
            }
            WhilePlaying::MenuBar => {
                self.playing.wants_hidden = true;
                self.go_to_menu_bar(cx);
            }
            // Friends can still be on it.
            WhilePlaying::Quit if self.has_servers() => {}
            WhilePlaying::Quit => cx.quit(),
        }
    }

    /// Whether the player wants an icon in the menu bar or tray now.
    pub(crate) fn has_menu_bar_icon(&self) -> bool {
        let launcher = &self.settings.launcher;
        let for_game =
            self.playing.wants_hidden && launcher.while_playing == Some(WhilePlaying::MenuBar);
        for_game || launcher.is_on(LauncherSwitch::MenuBar)
    }

    /// Looks for a newer Forb, unless the player doesn't want that or this one is being
    /// developed.
    pub(super) fn look_for_forb_update(&mut self, cx: &mut Context<Self>) {
        let launcher = &self.settings.launcher;
        if !launcher.is_on(LauncherSwitch::ForbUpdates) || cfg!(debug_assertions) {
            return;
        }
        let forb = self.forb.clone();
        let command = async move { forb.find_forb_update().await };
        ui::run(cx, command, |this, found, _| match found {
            Ok(update) => this.own_update.found = update,
            Err(error) => warn!("can't look for a newer Forb: {error}"),
        })
        .detach();
    }

    /// Looks for a newer Forb and always says what came of it.
    pub(crate) fn look_for_forb_update_now(&mut self, cx: &mut Context<Self>) {
        self.run_command_then(
            cx,
            |forb| async move { forb.find_forb_update().await },
            |this, found, cx| {
                if found.is_none() {
                    ui::say(texts::texts(cx).messages.is_newest, cx);
                }
                this.own_update.found = found;
                this.own_update.state = ForbUpdateState::Found;
            },
        );
    }

    /// Downloads the newest list of known malware, if that check is on.
    pub(super) fn refresh_malware_list(&self, cx: &mut Context<Self>) {
        if !self.settings.launcher.is_on(LauncherSwitch::MalwareCheck) {
            return;
        }
        let forb = self.forb.clone();
        cx.background_spawn(async move {
            if let Err(error) = forb.refresh_malware_list().await {
                warn!("can't get the newest list of malware: {error}");
            }
        })
        .detach();
    }

    /// Installs the newer Forb that was found, which starts the next time.
    pub(crate) fn install_forb_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.own_update.found.clone() else {
            return;
        };
        self.own_update.state = ForbUpdateState::Installing;
        let forb = self.forb.clone();
        let command = async move { forb.install_forb_update(&update).await };
        ui::run(cx, command, |this, result, _| {
            this.own_update.state = match &result {
                Ok(()) => ForbUpdateState::Installed,
                Err(_) => ForbUpdateState::Found,
            };
            this.show_problem(result.err());
        })
        .detach();
        cx.notify();
    }

    /// Opens files that were dropped on Forb or opened with it.
    pub(crate) fn open_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            if is_theme_file(&path) {
                self.import_theme(path, cx);
                continue;
            }
            match self.forb.read_shortcut(&path) {
                Ok(Some(id)) => {
                    self.open(Page::Instance(id.clone()), cx);
                    self.play(&id, cx);
                }
                Ok(None) => self.offer_file(path, false, cx),
                Err(error) => self.show_problem(error),
            }
        }
        cx.notify();
    }
}
