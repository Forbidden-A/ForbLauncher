//! Making, changing and deleting instances, and what the sandbox blocked in them.

use std::{collections::HashMap, future::Future, path::PathBuf};

use forb_core::{
    Collection, CopyParts, Flower, ForbResult, Frame, GameVersions, Instance, InstanceId, Kit,
    Loader, LoaderKind, LoaderVersion,
};
use gpui_kit::*;

use super::{
    Store,
    settings::{SAVE_DELAY, SettingsOf},
    tabs::Page,
};
use crate::{texts, ui};

/// An instance that's being made.
pub(crate) struct Creating {
    pub(crate) name: String,
    pub(crate) version_id: String,
    pub(crate) loader: Option<Loader>,
    _task: Task<()>,
}

/// What a new instance has besides its version and mods.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NewDetails {
    pub(crate) frame: Frame,
    pub(crate) flower: Flower,
    /// `None` leaves it to Forb.
    pub(crate) memory_mb: Option<u32>,
}

/// What a new instance can have, and the one that's being made.
#[derive(Default)]
pub(crate) struct Making {
    pub(crate) versions: Option<GameVersions>,
    /// By loader and version of Minecraft, or `None` while they're being loaded.
    pub(crate) loader_versions: HashMap<(LoaderKind, String), Option<Vec<LoaderVersion>>>,
    pub(crate) creating: Option<Creating>,
}

impl Store {
    /// The name of an instance, with its folder if another one has the same name.
    pub(crate) fn tab_name(&self, instance: &Instance) -> String {
        let others = self.instances.instances.iter();
        let mut others = others.filter(|it| it.id != instance.id);
        if others.any(|it| it.name == instance.name) {
            format!("{} ({})", instance.name, instance.folder)
        } else {
            instance.name.clone()
        }
    }

    /// Every instance in the order that the player chose.
    pub(crate) fn sorted(&self) -> Vec<&Instance> {
        let sort = self.settings.appearance.sort.unwrap_or_default();
        self.instances.sorted(sort, self.making.versions.as_ref())
    }

    /// Whether the offer to bring back the deleted instance `name` is hidden.
    pub(crate) fn hides_deleted(&self, name: &str) -> bool {
        self.hidden_deleted.as_deref() == Some(name)
    }

    /// Stops offering to bring back the instance that was deleted last.
    pub(crate) fn hide_deleted(&mut self, cx: &mut Context<Self>) {
        self.hidden_deleted.clone_from(&self.instances.deleted);
        cx.notify();
    }

    /// Reads all instances and the free space again.
    pub(crate) fn reload_instances(&mut self, cx: &mut Context<Self>) {
        let forb = self.forb.clone();
        let command = async move { forb.refresh_instances().await };
        Self::run_or_show(cx, command, |this, (), cx| {
            // The snapshot that the store has can be older.
            this.instances = this.forb.instances();
            this.search_all_updates(cx);
        });
        let forb = self.forb.clone();
        let command = async move { forb.free_space().await };
        ui::run(cx, command, |this, free, _| {
            this.free_space = free.ok().flatten();
        })
        .detach();
    }

    /// Loads the list of Minecraft's versions.
    pub(crate) fn load_versions(&mut self, cx: &mut Context<Self>) {
        let forb = self.forb.clone();
        let command = async move { forb.game_versions().await };
        Self::run_or_show(cx, command, |this, versions, _| {
            this.making.versions = Some(versions);
        });
    }

    /// Loads the versions of `kind` that work with `version_id`, once.
    pub(crate) fn load_loader_versions(
        &mut self,
        kind: LoaderKind,
        version_id: &str,
        cx: &mut Context<Self>,
    ) {
        let key = (kind, version_id.to_owned());
        if self.making.loader_versions.contains_key(&key) {
            return;
        }

        self.making.loader_versions.insert(key.clone(), None);
        let command = {
            let (forb, version_id) = (self.forb.clone(), key.1.clone());
            async move { forb.loader_versions(kind, &version_id).await }
        };
        ui::run(cx, command, move |this, result, _| match result {
            Ok(versions) => {
                this.making.loader_versions.insert(key, Some(versions));
            }
            Err(error) => {
                // Without an entry, choosing the loader again tries again.
                this.making.loader_versions.remove(&key);
                this.show_problem(error);
            }
        })
        .detach();
    }

    /// Creates an instance and installs its starter kit.
    pub(crate) fn create(
        &mut self,
        name: String,
        version_id: String,
        loader: Option<Loader>,
        kit: Option<Kit>,
        details: NewDetails,
        cx: &mut Context<Self>,
    ) {
        let retry = {
            let (name, version_id) = (name.clone(), version_id.clone());
            let (loader, kit) = (loader.clone(), kit.clone());
            move |this: &mut Self, cx: &mut Context<Self>| {
                let (name, version_id) = (name.clone(), version_id.clone());
                this.create(name, version_id, loader.clone(), kit.clone(), details, cx);
            }
        };
        let command = {
            let (forb, name) = (self.forb.clone(), name.clone());
            let (version_id, loader) = (version_id.clone(), loader.clone());
            async move {
                let loader = loader.as_ref();
                let instance = forb.create_instance(&name, &version_id, loader).await?;
                forb.set_frame(&instance.id, details.frame).await?;
                forb.set_flower(&instance.id, details.flower).await?;
                if details.memory_mb.is_some() {
                    let mut settings = forb.instance_settings(&instance.id).await?;
                    settings.memory_mb = details.memory_mb;
                    forb.save_instance_settings(&instance.id, &settings).await?;
                }
                Ok(instance)
            }
        };
        let task = ui::run(cx, command, |this, result: ForbResult<Instance>, cx| {
            this.making.creating = None;
            match result {
                Ok(instance) => {
                    if let Some(kit) = kit {
                        this.install_kit(&instance, kit, cx);
                    }
                    let has_waited = this.navigation.page == Page::NewInstance;
                    this.close(&Page::NewInstance, cx);
                    if has_waited {
                        this.open(Page::Instance(instance.id), cx);
                    }
                }
                Err(error) => this.show_problem_or_retry(Some(error), retry),
            }
        });
        self.problem = None;
        self.making.creating = Some(Creating {
            name,
            version_id,
            loader,
            _task: task,
        });
        cx.notify();
    }

    /// Installs everything in a starter kit.
    fn install_kit(&mut self, instance: &Instance, kit: Kit, cx: &mut Context<Self>) {
        let (forb, id) = (self.forb.clone(), instance.id.clone());
        let command = async move { forb.install_kit(&id, &kit).await };
        self.install_many(instance.id.clone(), instance.name.clone(), command, cx);
    }

    /// Installs everything in a collection from Modrinth.
    pub(crate) fn install_collection(
        &mut self,
        id: &InstanceId,
        collection: Collection,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        let name = collection.name.clone();
        let (forb, target_id) = (self.forb.clone(), id.clone());
        let command = async move { forb.install_collection(&target_id, &collection).await };
        self.install_many(id.clone(), name, command, cx);
    }

    /// Runs `command`, which installs several things in an instance.
    fn install_many(
        &mut self,
        id: InstanceId,
        name: String,
        command: impl Future<Output = ForbResult<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        ui::run(cx, command, move |this, result, cx| {
            this.files_changed(cx);
            this.reload_installed(&id, cx);
            this.notify_if_ok(&name, texts::texts(cx).messages.now_installed, &result, cx);
            this.show_problem(result.err());
        })
        .detach();
    }

    /// Cancels the instance that's being made by dropping its task.
    pub(crate) fn cancel_creating(&mut self, cx: &mut Context<Self>) {
        self.making.creating = None;
        cx.notify();
    }

    /// Gives an instance another name.
    pub(crate) fn rename(&mut self, id: &InstanceId, name: String, cx: &mut Context<Self>) {
        let id = id.clone();
        self.run_command(cx, move |forb| async move {
            forb.rename_instance(&id, &name).await
        });
    }

    /// Copies the chosen parts of an instance into a new one, and shows it.
    pub(crate) fn duplicate(
        &mut self,
        id: &InstanceId,
        name: String,
        parts: CopyParts,
        cx: &mut Context<Self>,
    ) {
        let id = id.clone();
        self.run_command_then(
            cx,
            move |forb| async move { forb.duplicate_instance(&id, &name, parts).await },
            |this, copy, cx| this.open(Page::Instance(copy.id), cx),
        );
    }

    /// Moves an instance to the Trash and offers to bring it back.
    pub(crate) fn delete(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        let id = id.clone();
        self.hidden_deleted = None;
        self.run_command(
            cx,
            move |forb| async move { forb.delete_instance(&id).await },
        );
    }

    /// Saves what the player wrote about an instance, once they stop for a moment.
    pub(crate) fn save_notes_soon(
        &mut self,
        id: &InstanceId,
        notes: String,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn({
            let id = id.clone();
            async move |this, cx| {
                cx.background_executor().timer(SAVE_DELAY).await;
                let _ = this.update(cx, |this, cx| this.save_notes_now(id, cx));
            }
        });
        self.unsaved.notes.insert(id.clone(), (notes, task));
    }

    /// Saves the notes that are waiting, if there are any.
    fn save_notes_now(&mut self, id: InstanceId, cx: &mut Context<Self>) {
        let Some((notes, waiting_task)) = self.unsaved.notes.remove(&id) else {
            return;
        };
        // It's the task that called this.
        waiting_task.detach();

        let forb = self.forb.clone();
        let save = async move { forb.save_notes(&id, notes).await };
        Self::run_or_show(cx, save, |_, (), _| {});
    }

    /// Shows the instance's worlds and mods in the system's file manager.
    pub(crate) fn show_folder(&self, id: &InstanceId, cx: &mut Context<Self>) {
        if let Some(instance) = self.instances.get(id) {
            cx.open_with_system(&instance.shown_folder());
        }
    }
}

// What the sandbox blocked.
impl Store {
    /// Lets the instance use `path` from the next start on.
    pub(crate) fn allow_blocked(&mut self, id: &InstanceId, path: PathBuf, cx: &mut Context<Self>) {
        // Otherwise it would undo this a moment later.
        let waiting_save = self.take_waiting_save(&SettingsOf::Instance(id.clone()));
        let id = id.clone();
        self.run_command(cx, move |forb| async move {
            if let Some(save) = waiting_save {
                save.await?;
            }
            forb.allow_blocked(&id, &path).await
        });
    }

    /// Hides the notice about `path`, which stays blocked.
    pub(crate) fn dismiss_blocked(
        &mut self,
        id: &InstanceId,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let id = id.clone();
        self.run_command(cx, move |forb| async move {
            forb.dismiss_blocked(&id, &path).await
        });
    }
}
