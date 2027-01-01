//! Finding, installing and undoing updates of an instance's mods.

use std::{
    future::Future,
    time::{Duration, Instant},
};

use forb_core::{ForbResult, FoundUpdates, InstanceId, Update};
use gpui_kit::*;

use super::Store;
use crate::{texts, ui};

/// How old a search for updates can get before Forb searches again by itself.
const UPDATES_AGE: Duration = Duration::from_secs(60 * 60);

/// Newer versions of an instance's mods.
#[derive(Default)]
pub(crate) struct ModUpdates {
    /// `None` until a search worked.
    pub(crate) found: Option<FoundUpdates>,
    searched_at: Option<Instant>,
    /// Dropping it cancels the search.
    search: Option<Task<()>>,
    /// Dropping it cancels the update.
    install: Option<Task<()>>,
}

/// Who wants to know about updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchedBy {
    /// The player, who hears what went wrong.
    Player,
    /// Forb by itself, so nobody has to know that they're offline.
    Forb,
}

impl ModUpdates {
    /// Whether a search for updates is going on.
    pub(crate) fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// Whether updates are being installed or undone.
    pub(crate) fn installing(&self) -> bool {
        self.install.is_some()
    }
}

impl Store {
    /// Searches for updates unless the last search is newer than `UPDATES_AGE`.
    pub(crate) fn search_updates_if_old(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        let searched_at = self
            .installing
            .updates
            .get(id)
            .and_then(|it| it.searched_at);
        if searched_at.is_none_or(|it| it.elapsed() > UPDATES_AGE) {
            self.search_updates(id, SearchedBy::Forb, cx);
        }
    }

    /// Searches for updates in every instance with a mod loader, one after the other.
    pub(super) fn search_all_updates(&mut self, cx: &mut Context<Self>) {
        let instances = self.instances.instances.iter();
        let modded = instances.filter(|it| it.loader.is_some());
        self.installing.unsearched = modded.map(|it| it.id.clone()).collect();
        if !self.installing.updates.values().any(ModUpdates::searching) {
            self.search_next(cx);
        }
    }

    /// Searches in the next waiting instance whose last search is too old.
    fn search_next(&mut self, cx: &mut Context<Self>) {
        while let Some(id) = self.installing.unsearched.pop() {
            self.search_updates_if_old(&id, cx);
            if self
                .installing
                .updates
                .get(&id)
                .is_some_and(ModUpdates::searching)
            {
                return;
            }
        }
    }

    /// Searches for updates, showing errors only if the player asked for it.
    pub(crate) fn search_updates(
        &mut self,
        id: &InstanceId,
        searched_by: SearchedBy,
        cx: &mut Context<Self>,
    ) {
        let (forb, id) = (self.forb.clone(), id.clone());
        let command = {
            let id = id.clone();
            async move { forb.find_updates(&id).await }
        };
        let search = ui::run(cx, command, {
            let id = id.clone();
            move |this, result, cx| {
                let updates = this.installing.updates.entry(id).or_default();
                updates.search = None;
                match result {
                    Ok(found) => updates.found = Some(found),
                    Err(error) => {
                        // The next look tries again.
                        updates.searched_at = None;
                        if searched_by == SearchedBy::Player {
                            this.show_problem(error);
                        }
                    }
                }
                this.search_next(cx);
            }
        });
        let updates = self.installing.updates.entry(id).or_default();
        updates.searched_at = Some(Instant::now());
        updates.search = Some(search);
        cx.notify();
    }

    /// What the last search found, or `None` if none worked.
    pub(crate) fn found_updates(&self, id: &InstanceId) -> Option<&FoundUpdates> {
        self.installing.updates.get(id)?.found.as_ref()
    }

    /// Installs `update` with the updates of what it needs.
    pub(crate) fn update_mod(&mut self, id: &InstanceId, update: &Update, cx: &mut Context<Self>) {
        if let Some(found) = self.found_updates(id) {
            self.install_updates(id, found.with_needs(update), cx);
        }
    }

    /// Installs `updates` in an instance.
    pub(crate) fn install_updates(
        &mut self,
        id: &InstanceId,
        updates: Vec<Update>,
        cx: &mut Context<Self>,
    ) {
        let (forb, id) = (self.forb.clone(), id.clone());
        let command = {
            let id = id.clone();
            async move { forb.install_updates(&id, updates).await }
        };
        self.change_mods(id, command, cx);
    }

    /// Brings back the mods from before the last update.
    pub(crate) fn undo_update(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        let (forb, id) = (self.forb.clone(), id.clone());
        let command = {
            let id = id.clone();
            async move { forb.undo_update(&id).await }
        };
        self.change_mods(id, command, cx);
    }

    /// Runs `command`, which changes an instance's mods, then searches for updates again.
    fn change_mods(
        &mut self,
        id: InstanceId,
        command: impl Future<Output = ForbResult<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self
            .installing
            .updates
            .get(&id)
            .is_some_and(ModUpdates::installing)
        {
            return;
        }

        self.problem = None;
        let install = ui::run(cx, command, {
            let id = id.clone();
            move |this, result, cx| {
                this.installing
                    .updates
                    .entry(id.clone())
                    .or_default()
                    .install = None;
                this.reload_installed(&id, cx);
                this.search_updates(&id, SearchedBy::Forb, cx);
                if let Some(instance) = this.instances.get(&id) {
                    this.notify_if_ok(
                        &instance.name,
                        texts::texts(cx).messages.now_updated,
                        &result,
                        cx,
                    );
                }
                this.show_problem(result.err());
            }
        });
        self.installing.updates.entry(id).or_default().install = Some(install);
        cx.notify();
    }

    /// Cancels the update of an instance by dropping its task.
    pub(crate) fn cancel_updates(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        if let Some(updates) = self.installing.updates.get_mut(id) {
            updates.install = None;
        }
        cx.notify();
    }

    /// The progress of an instance's update, or `None` while there's no total.
    pub(crate) fn update_fraction(&self, id: &InstanceId) -> Option<f64> {
        self.tasks.updating(id)?.fraction()
    }
}
