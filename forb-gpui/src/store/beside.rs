//! Games that other accounts play in the same instance, next to its own game.

use forb_core::{AccountId, InstanceId, PlayOptions, PlayState, TaskPhase};
use gpui_kit::*;

use super::{Ended, Store, games::has_failed};
use crate::ui;

/// An instance, and who plays it next to its own game.
pub(super) type Beside = (InstanceId, AccountId);

impl Store {
    /// What the game of `account` next to the instance's own one is doing.
    pub(crate) fn state_beside(&self, id: &InstanceId, account: &AccountId) -> PlayState {
        match self.games.state_beside(id, account, &self.tasks) {
            // Core hears about it in a moment.
            PlayState::Ready
                if self
                    .playing
                    .plays_beside
                    .contains_key(&(id.clone(), account.clone())) =>
            {
                PlayState::Preparing(TaskPhase::Starting, None)
            }
            state => state,
        }
    }

    /// Everyone who plays or starts next to the instance's own game.
    pub(crate) fn playing_beside(&self, id: &InstanceId) -> Vec<AccountId> {
        let signed_in = self.accounts.accounts.iter().map(|it| &it.id);
        // Somebody could have signed out meanwhile.
        let running = self.games.beside(id).filter_map(|it| it.beside.as_ref());
        let mut playing: Vec<AccountId> = Vec::new();
        for account in signed_in.chain(running) {
            if !playing.contains(account) && self.state_beside(id, account) != PlayState::Ready {
                playing.push(account.clone());
            }
        }
        playing
    }

    /// The name of a player, or nothing if they signed out.
    pub(crate) fn name_of(&self, account: &AccountId) -> &str {
        let mut accounts = self.accounts.accounts.iter();
        let found = accounts.find(|it| it.id == *account);
        found.map_or("", |it| &it.name)
    }

    /// The games next to the instance's own one that crashed or didn't start.
    pub(crate) fn failed_beside(&self, id: &InstanceId) -> Vec<(&AccountId, &Ended)> {
        let ended = self.playing.ended_beside.iter();
        let mut failed: Vec<_> = ended
            .filter(|((instance, _), ended)| instance == id && has_failed(ended))
            .map(|((_, account), ended)| (account, ended))
            .collect();
        failed.sort_by_key(|(account, _)| self.name_of(account));
        failed
    }

    /// Doesn't show anymore how the last game of `account` ended.
    pub(crate) fn forget_beside(&mut self, id: &InstanceId, account: &AccountId) {
        self.playing
            .ended_beside
            .remove(&(id.clone(), account.clone()));
    }

    /// Lets `account` play the instance in a folder of its own, also while its own game runs.
    pub(crate) fn play_beside(
        &mut self,
        id: &InstanceId,
        account: &AccountId,
        anyway: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state_beside(id, account) != PlayState::Ready {
            return;
        }
        let beside: Beside = (id.clone(), account.clone());
        self.playing.ended_beside.remove(&beside);
        let options = PlayOptions {
            anyway,
            beside: Some(account.clone()),
            ..PlayOptions::default()
        };
        let command = self.save_and_play(id, options);
        let task = ui::run(cx, command, {
            let beside = beside.clone();
            move |this, result, cx| {
                this.playing.plays_beside.remove(&beside);
                this.game_ended(&beside.0, &result, cx);
                this.playing.ended_beside.insert(beside, result);
            }
        });
        self.playing.plays_beside.insert(beside, task);
        cx.notify();
    }

    /// Like `stop`, for the game of `account`.
    pub(crate) fn stop_beside(
        &mut self,
        id: &InstanceId,
        account: &AccountId,
        cx: &mut Context<Self>,
    ) {
        let mut games = self.games.beside(id);
        let game = games.find(|it| it.beside.as_ref() == Some(account));
        let running = game.filter(|it| it.started_at.is_some()).map(|it| it.id);
        match running {
            Some(game) => self.forb.quit_game(game),
            None => drop(
                self.playing
                    .plays_beside
                    .remove(&(id.clone(), account.clone())),
            ),
        }
        cx.notify();
    }
}
