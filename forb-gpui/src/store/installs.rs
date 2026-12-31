//! Installing mods, modpacks and other files.

use std::{collections::HashMap, path::PathBuf};

use forb_core::{FileKind, Forb, ForbResult, InstalledProject, InstanceId, Platform, Project};
use gpui_kit::*;

use super::{ModUpdates, NewFrom, Page, SearchedBy, Store};
use crate::{
    texts,
    ui::{self, Wanted},
};

/// A project for an instance, or for a new one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct InstallKey {
    pub(crate) instance: Option<InstanceId>,
    pub(crate) platform: Platform,
    pub(crate) project: String,
}

/// How far the install of a project is.
pub(crate) enum Install {
    Running {
        /// What the project is called.
        name: String,
        /// Dropping it cancels the install.
        task: Task<()>,
    },
    /// The instance that a modpack became.
    Made(InstanceId),
}

/// What instances have from platforms, get, and could update.
#[derive(Default)]
pub(crate) struct Installing {
    /// By project, and the instance that gets it.
    pub(crate) installs: HashMap<InstallKey, Install>,
    /// What's already in an instance, for each one whose projects were looked at.
    pub(crate) installed: HashMap<InstanceId, Vec<InstalledProject>>,
    /// By instance, for each one that was opened.
    pub(crate) updates: HashMap<InstanceId, ModUpdates>,
    /// The instances whose updates are searched next.
    pub(super) unsearched: Vec<InstanceId>,
}

impl Store {
    /// The progress of what's being installed, or `None` while there's no total.
    pub(crate) fn install_fraction(&self, project: &Project) -> Option<f64> {
        self.tasks.installing(&project.name)?.fraction()
    }

    /// Installs `project` in its newest version or in `version`, into `instance` or as a
    /// new one.
    pub(crate) fn install(
        &mut self,
        project: Project,
        version: Option<String>,
        instance: Option<InstanceId>,
        // The folder of the world that gets a data pack.
        world: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let key = InstallKey {
            instance,
            platform: project.platform,
            project: project.id.clone(),
        };
        let name = project.name.clone();
        let retry = {
            let (project, version, world) = (project.clone(), version.clone(), world.clone());
            let instance = key.instance.clone();
            move |this: &mut Self, cx: &mut Context<Self>| {
                let (version, instance) = (version.clone(), instance.clone());
                this.install(project.clone(), version, instance, world.clone(), cx);
            }
        };
        let command = {
            let (forb, instance) = (self.forb.clone(), key.instance.clone());
            async move {
                let version = version.as_deref();
                match instance {
                    Some(id) => {
                        let world = world.as_deref();
                        forb.install_project(&id, &project, version, world).await?;
                        Ok(None)
                    }
                    None => {
                        let made = forb.install_modpack(&project, version, &project.name);
                        Ok(Some(made.await?.id))
                    }
                }
            }
        };
        let task = ui::run(cx, command, {
            let (key, name) = (key.clone(), name.clone());
            move |this, result: ForbResult<Option<InstanceId>>, cx| {
                if let Some(id) = &key.instance {
                    this.reload_installed(id, cx);
                    this.search_updates(id, SearchedBy::Forb, cx);
                    this.files_changed(cx);
                }
                // This runs in that task and can't drop it.
                if let Some(Install::Running { task, .. }) = this.installing.installs.remove(&key) {
                    task.detach();
                }
                this.notify_if_ok(&name, texts::texts(cx).messages.now_installed, &result, cx);
                match result {
                    Ok(Some(made)) => {
                        this.say_what_is_off(&made, cx);
                        this.installing
                            .installs
                            .insert(key, Install::Made(made.clone()));
                        this.leave_modpacks(made, cx);
                    }
                    Ok(None) => {}
                    Err(error) => this.show_problem_or_retry(Some(error), retry),
                }
            }
        });
        self.problem = None;
        self.installing
            .installs
            .insert(key, Install::Running { name, task });
        cx.notify();
    }

    /// Closes the page that led to a new modpack and opens it if the player waited there,
    /// unless another one is still being installed.
    fn leave_modpacks(&mut self, made: InstanceId, cx: &mut Context<Self>) {
        let is_busy = self.installing.installs.iter().any(|(key, install)| {
            key.instance.is_none() && matches!(install, Install::Running { .. })
        });
        // The player can be making another instance there.
        let is_left =
            self.navigation.new_from != NewFrom::Modpacks || self.making.creating.is_some();
        if is_busy || is_left || !self.navigation.tabs.contains(&Page::NewInstance) {
            return;
        }
        let has_waited = self.navigation.page == Page::NewInstance;
        self.close(&Page::NewInstance, cx);
        if has_waited {
            self.open(Page::Instance(made), cx);
        }
    }

    /// Lets the player choose files and adds them to an instance.
    pub(crate) fn choose_files_to_add(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        let id = id.clone();
        ui::choose(Wanted::Anything, cx, move |this, paths, cx| {
            this.add_files(&id, paths, cx);
        });
    }

    /// Copies files of the player into an instance, where modpacks become new ones.
    pub(crate) fn add_files(
        &mut self,
        id: &InstanceId,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.add_files_and(id, paths, |_, _| {}, cx);
    }

    /// Adds files, then tells `then` whether all of that worked.
    pub(crate) fn add_files_and(
        &mut self,
        id: &InstanceId,
        paths: Vec<PathBuf>,
        then: impl FnOnce(bool, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let id = id.clone();
        let work = move |forb: Forb| async move { Ok(forb.add_files(&id, paths).await) };
        self.run_command_then(cx, work, move |this, files, cx| {
            then(files.result.is_ok(), cx);
            this.files_changed(cx);
            this.say_what_was_added(&files.added, cx);
            this.show_problem(files.result.err());
            for path in files.modpacks {
                this.offer_file(path, false, cx);
            }
        });
    }

    /// Says where files went, as the player can drop anything anywhere.
    fn say_what_was_added(&self, added: &[FileKind], cx: &mut Context<Self>) {
        let texts = texts::texts(cx);
        let name = |kind: &FileKind| match kind {
            FileKind::Mod => Some(texts.common.mods),
            FileKind::ResourcePack => Some(texts.common.resource_packs),
            FileKind::Shader => Some(texts.common.shaders),
            FileKind::DataPack => Some(texts.common.data_packs),
            FileKind::World => Some(texts.common.worlds),
            FileKind::Modpack => None,
        };
        let mut places: Vec<_> = added.iter().filter_map(name).collect();
        places.sort_unstable();
        places.dedup();
        if !places.is_empty() {
            ui::say((texts.messages.added_to)(&places.join(", ")), cx);
        }
    }

    /// Cancels an install by dropping its task.
    pub(crate) fn cancel_install(&mut self, key: &InstallKey, cx: &mut Context<Self>) {
        self.installing.installs.remove(key);
        cx.notify();
    }

    /// Reads which projects an instance has, and finds them on the other platform.
    pub(crate) fn reload_installed(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        let (forb, id) = (self.forb.clone(), id.clone());
        let command = {
            let id = id.clone();
            async move { forb.installed_projects(&id).await }
        };
        Self::run_or_show(cx, command, |this, installed, cx| {
            this.installing.installed.insert(id.clone(), installed);
            let forb = this.forb.clone();
            let command = {
                let id = id.clone();
                async move { forb.find_twins(&id).await }
            };
            Self::run_or_show(cx, command, |this, installed, _| {
                this.installing.installed.insert(id, installed);
            });
        });
    }
}
