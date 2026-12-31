//! Accounts, signing in and out, and the pictures of heads.

use std::{collections::HashMap, mem, sync::Arc};

use forb_core::{Account, AccountId, Forb, ForbError, ForbResult, Instance, SignInError, Skin};
use gpui_kit::*;
use tracing::warn;

use super::{Ended, Page, Store};
use crate::{pictures, ui};

/// The head of an account, which can still be on its way.
pub(super) struct Head {
    picture: Option<Arc<RenderImage>>,
    _loading: Task<()>,
}

/// Whether a game didn't start because the player has to sign in.
pub(crate) fn needs_sign_in(error: &ForbError) -> bool {
    matches!(
        error,
        ForbError::NotSignedIn
            | ForbError::SessionEnded { .. }
            | ForbError::SignIn(SignInError::SignInAgain)
    )
}

/// A sign-in, and how the accounts look.
#[derive(Default)]
pub(crate) struct SigningIn {
    pub(super) heads: HashMap<AccountId, Head>,
    /// The account that the player chose to dress, where `None` is the default one.
    pub(crate) dressed: Option<AccountId>,
    /// Dropping it cancels the sign-in.
    pub(super) running: Option<Task<()>>,
}

impl Store {
    /// Reads the accounts again, whose snapshot then arrives through `watch`.
    pub(super) fn reload_accounts(&mut self, cx: &mut Context<Self>) {
        let forb = self.forb.clone();
        Self::run_or_show(
            cx,
            async move { forb.refresh_accounts().await },
            |_, (), _| {},
        );
    }

    /// Whether the last start failed because the session of an account ended.
    pub(crate) fn has_ended_session(&self, account: &AccountId) -> bool {
        let ended = self
            .playing
            .ended
            .values()
            .chain(self.playing.ended_beside.values());
        let mut errors = ended.filter_map(|it| it.as_ref().err());
        errors.any(|it| matches!(it, ForbError::SessionEnded { id, .. } if id == account))
    }

    /// The default player.
    pub(crate) fn player(&self) -> Option<&Account> {
        self.accounts.choose(None)
    }

    /// The name of the player who plays `instance`.
    pub(crate) fn player_of(&self, instance: &Instance) -> Option<&str> {
        Some(&self.accounts.choose(instance.account.as_ref())?.name)
    }

    /// The head of an account, once it's there.
    pub(crate) fn head(&self, account: &AccountId) -> Option<Arc<RenderImage>> {
        self.signing_in.heads.get(account)?.picture.clone()
    }

    /// Gets the heads of new accounts: the one that Forb knows, then the current one.
    pub(super) fn look_at_heads(&mut self, cx: &mut Context<Self>) {
        let accounts = &self.accounts.accounts;
        let removed_heads = self
            .signing_in
            .heads
            .extract_if(|id, _| !accounts.iter().any(|it| it.id == *id));
        for old_picture in removed_heads.filter_map(|(_, it)| it.picture) {
            cx.drop_image(old_picture, None);
        }
        for account in accounts {
            let id = &account.id;
            if !self.signing_in.heads.contains_key(id) {
                let _loading = Self::load_head(self.forb.clone(), id.clone(), cx);
                let picture = None;
                self.signing_in
                    .heads
                    .insert(id.clone(), Head { picture, _loading });
            }
        }
    }

    /// Shows the head that Forb saved for an account, then the current one from Mojang.
    fn load_head(forb: Forb, account: AccountId, cx: &mut Context<Self>) -> Task<()> {
        let (forb_for_saved, id) = (forb.clone(), account.clone());
        let saved_head =
            cx.background_spawn(
                async move { pictures::drawn(forb_for_saved.known_head(&id).await?) },
            );
        cx.spawn(async move |this, cx| {
            let saved_head = saved_head.await;
            let _ = this.update(cx, |this, cx| this.show_head(&account, saved_head, cx));
            let id = account.clone();
            let current = cx.background_spawn(async move {
                let head = forb.current_head(&id).await?;
                ForbResult::Ok(head.and_then(pictures::drawn))
            });
            match current.await {
                Ok(head) => {
                    let _ = this.update(cx, |this, cx| this.show_head(&account, head, cx));
                }
                // The one from before still says who it is.
                Err(error) => warn!("can't look at the skin of an account: {error}"),
            }
        })
    }

    /// Replaces the picture of an account's head, freeing the old one.
    fn show_head(
        &mut self,
        account: &AccountId,
        picture: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        let Some(head) = self.signing_in.heads.get_mut(account) else {
            return;
        };
        if let Some(old_picture) = mem::replace(&mut head.picture, picture) {
            cx.drop_image(old_picture, None);
        }
        cx.notify();
    }

    /// Shows the new skin of an account, which Mojang tells everyone a bit later.
    pub(crate) fn show_new_skin(
        &mut self,
        account: &AccountId,
        skin: &Skin,
        cx: &mut Context<Self>,
    ) {
        if let Some(head) = self.signing_in.heads.get_mut(account) {
            head._loading = Task::ready(());
            self.show_head(account, skin.head().and_then(pictures::drawn), cx);
        }
    }

    /// The account that the skins page is about.
    pub(crate) fn account_to_dress(&self) -> Option<&AccountId> {
        Some(&self.accounts.choose(self.signing_in.dressed.as_ref())?.id)
    }

    /// Chooses the account that the skins page is about, where `None` is the default one.
    pub(crate) fn dress(&mut self, account: Option<AccountId>, cx: &mut Context<Self>) {
        self.signing_in.dressed = account;
        cx.notify();
    }

    /// Starts a sign-in, which clears the failed starts that it solves.
    pub(crate) fn sign_in(&mut self, cx: &mut Context<Self>) {
        let forb = self.forb.clone();
        let command = async move { forb.sign_in().await };
        self.problem = None;
        self.signing_in.running = Some(ui::run(cx, command, |this, result, _| {
            this.signing_in.running = None;
            if let Ok(account) = &result {
                let is_solved = |ended: &Ended| match ended {
                    // The player can also have signed in with another account.
                    Err(ForbError::SessionEnded { id, .. }) => *id == account.id,
                    Err(error) => needs_sign_in(error),
                    Ok(_) => false,
                };
                this.playing.ended.retain(|_, ended| !is_solved(ended));
                this.playing
                    .ended_beside
                    .retain(|_, ended| !is_solved(ended));
            }
            this.show_problem(result.err());
        }));
    }

    /// Opens the accounts and starts a sign-in there, unless one is going on.
    pub(crate) fn go_to_sign_in(&mut self, cx: &mut Context<Self>) {
        self.open(Page::Accounts, cx);
        if self.signing_in.running.is_none() {
            self.sign_in(cx);
        }
    }

    /// Stops waiting for the player to sign in.
    pub(crate) fn cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        self.signing_in.running = None;
        cx.notify();
    }

    /// Makes an account the default one.
    pub(crate) fn select_account(&mut self, id: &AccountId, cx: &mut Context<Self>) {
        let id = id.clone();
        self.run_command(
            cx,
            move |forb| async move { forb.select_account(&id).await },
        );
    }

    /// Signs out of an account.
    pub(crate) fn sign_out(&mut self, id: &AccountId, cx: &mut Context<Self>) {
        let id = id.clone();
        self.run_command(cx, move |forb| async move { forb.sign_out(&id).await });
    }
}
