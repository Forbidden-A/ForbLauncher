//! Forb itself: its own updates, the menu bar, files that the player opens with it.

use std::{collections::HashSet, path::PathBuf};

use forb_core::{LauncherSwitch, WhilePlaying};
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

impl Store {
    /// Hides or quits Forb when a game started, if the player wants that.
    pub(super) fn make_room_for_games(&mut self, cx: &mut Context<Self>) {
        let running: HashSet<_> = self
            .games
            .games
            .iter()
            .filter(|it| it.started_at.is_some())
            .map(|it| it.id)
            .collect();
        let has_new = !running.is_subset(&self.seen_games);
        self.seen_games = running;
        if !has_new {
            return;
        }
        match self.settings.launcher.while_playing.unwrap_or_default() {
            WhilePlaying::Stay => {}
            WhilePlaying::Hide => {
                self.wants_hidden = true;
                ui::hide(cx);
            }
            WhilePlaying::MenuBar => {
                self.wants_hidden = true;
                if self.can_stay_in_menu_bar() {
                    ui::stay_in_menu_bar(cx);
                } else {
                    ui::hide(cx);
                }
            }
            // Friends can still be on it.
            WhilePlaying::Quit if self.has_servers() => {}
            WhilePlaying::Quit => cx.quit(),
        }
    }

    /// Whether the player wants an icon in the menu bar or tray now.
    pub(crate) fn has_menu_bar_icon(&self) -> bool {
        let launcher = &self.settings.launcher;
        let for_game = self.wants_hidden && launcher.while_playing == Some(WhilePlaying::MenuBar);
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
            Ok(update) => this.forb_update = update,
            Err(error) => warn!("can't look for a newer Forb: {error}"),
        })
        .detach();
    }

    /// The same because the player asked for it, so they hear about it either way.
    pub(crate) fn look_for_forb_update_now(&mut self, cx: &mut Context<Self>) {
        self.act_and(
            cx,
            |forb| async move { forb.find_forb_update().await },
            |this, found, cx| {
                if found.is_none() {
                    ui::say(texts::texts(cx).is_newest, cx);
                }
                this.forb_update = found;
                this.forb_update_state = ForbUpdateState::Found;
            },
        );
    }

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

    pub(crate) fn install_forb_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.forb_update.clone() else {
            return;
        };
        self.forb_update_state = ForbUpdateState::Installing;
        let forb = self.forb.clone();
        let command = async move { forb.install_forb_update(&update).await };
        ui::run(cx, command, |this, result, _| {
            this.forb_update_state = match &result {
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
