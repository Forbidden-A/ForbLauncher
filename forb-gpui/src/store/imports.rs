//! Imports from other launchers and files, one after the other.

use std::{collections::HashMap, mem, path::PathBuf};

use forb_core::{
    Forb, ForbError, ImportableInstance, InstanceId, OtherLauncher, PackAbout, ProjectKind,
};
use gpui_kit::*;

use super::{
    Store,
    tabs::{NewFrom, Page},
};
use crate::{
    texts,
    ui::{self, Wanted},
};

/// The launcher that an instance is from, and the name of its folder there.
pub(crate) type ImportKey = (OtherLauncher, String);

/// What `Store::imports` knows an instance of another launcher by.
pub(crate) fn import_key(instance: &ImportableInstance) -> ImportKey {
    (instance.launcher, instance.folder.clone())
}

/// How far the import of an instance is.
pub(crate) enum Import {
    /// Others come first.
    Waiting,
    Running(Task<()>),
    Done(InstanceId),
    Failed(ForbError),
}

/// From how many bytes on a dropped modpack needs a question.
const BIG_PACK: u64 = 3_000_000_000;

/// Shows what a file has before it becomes an instance.
fn ask_to_import(path: PathBuf, about: &PackAbout, cx: &mut App) {
    let texts = texts::texts(cx);
    let file = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = about.name.clone().unwrap_or_else(|| file.into_owned());
    let loader = about.loader.as_ref().map(ToString::to_string);
    let version = about.version_id.as_ref().map(|it| texts.game_version(it));
    let files = (about.files > 0)
        .then(|| (texts.messages.pack_files)(about.files, &texts.file_size(about.download)));
    let unpacked = (texts.messages.pack_unpacked)(&texts.file_size(about.unpacked));
    let lines = [version, loader, files, Some(unpacked)];
    let details = lines.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    // A file dialog can still be closing.
    cx.defer(move |cx| {
        let window = cx.active_window().or_else(|| cx.windows().first().copied());
        let Some(window) = window else { return };
        let import = move |_: &mut Window, cx: &mut App| {
            let path = path.clone();
            Store::global(cx).update(cx, |store, cx| store.import_file(path, cx));
        };
        let _ = window.update(cx, |_, window, cx| {
            let title = (texts.messages.pack_question)(&name);
            ui::confirm(
                title,
                details,
                texts.common.install,
                ui::Risk::Harmless,
                import,
                window,
                cx,
            );
        });
    });
}

/// What other launchers have, and how far each import is.
#[derive(Default)]
pub(crate) struct Importing {
    /// The instances of other launchers.
    pub(crate) importable: Vec<ImportableInstance>,
    /// By launcher, and the name of the instance's folder there.
    pub(crate) imports: HashMap<ImportKey, Import>,
    /// Whether an import worked since the player was last told.
    pub(super) has_imported: bool,
}

impl Store {
    /// Tells the player if a new instance has mods that are switched off, which packs do
    /// with optional ones.
    pub(super) fn say_what_is_off(&self, id: &InstanceId, cx: &mut Context<Self>) {
        let (forb, id) = (self.forb.clone(), id.clone());
        let read_content = async move { forb.instance_content(&id).await };
        ui::run(cx, read_content, |_, content, cx| {
            let off_count = content.map_or(0, |it| it.mods.iter().filter(|it| !it.on).count());
            if off_count > 0 {
                ui::say((texts::texts(cx).messages.mods_are_off)(off_count), cx);
            }
        })
        .detach();
    }

    /// Looks again for instances of other launchers on this computer.
    pub(crate) fn reload_importable(&mut self, cx: &mut Context<Self>) {
        let forb = self.forb.clone();
        let command = async move { forb.all_importable().await };
        ui::run(cx, command, |this, found, _| {
            this.importing.importable = found
        })
        .detach();
    }

    /// Whether `instance` has no problem and isn't imported.
    pub(crate) fn can_import(&self, instance: &ImportableInstance) -> bool {
        let is_open = match self.importing.imports.get(&import_key(instance)) {
            None | Some(Import::Failed(_)) => true,
            // The player can have deleted it since.
            Some(Import::Done(id)) => self.instances.get(id).is_none(),
            Some(Import::Waiting | Import::Running(_)) => false,
        };
        instance.problem.is_none() && is_open
    }

    /// Imports an instance of another launcher once those before it are done.
    pub(crate) fn import(&mut self, key: ImportKey, cx: &mut Context<Self>) {
        self.importing.imports.insert(key, Import::Waiting);
        self.import_next(cx);
    }

    /// Imports every instance of a launcher that can be imported.
    pub(crate) fn import_all(&mut self, from: OtherLauncher, cx: &mut Context<Self>) {
        let instances = self
            .importing
            .importable
            .iter()
            .filter(|it| it.launcher == from && self.can_import(it));
        let keys: Vec<_> = instances.map(import_key).collect();
        for key in keys {
            self.importing.imports.insert(key, Import::Waiting);
        }
        self.import_next(cx);
    }

    /// Lets the player choose modpacks or shared instances to import.
    pub(crate) fn choose_file_to_import(&mut self, cx: &mut Context<Self>) {
        ui::choose(Wanted::Files, cx, |this, paths, cx| {
            for path in paths {
                this.offer_file(path, true, cx);
            }
        });
    }

    /// Imports a file after asking, which small ones only need if `always` is set.
    pub(crate) fn offer_file(&mut self, path: PathBuf, always: bool, cx: &mut Context<Self>) {
        let path_to_check = path.clone();
        let check_pack = move |forb: Forb| async move { forb.look_at_pack(&path_to_check).await };
        self.run_command_then(cx, check_pack, move |this, about, cx| {
            if always || about.download.saturating_add(about.unpacked) > BIG_PACK {
                ask_to_import(path, &about, cx);
            } else {
                this.import_file(path, cx);
            }
        });
    }

    /// Makes an instance from a modpack, or an instance that somebody shared.
    pub(crate) fn import_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.run_command_then(
            cx,
            move |forb| async move { forb.import_file(&path).await },
            |this, made, cx| {
                this.notify_player(&made.name, texts::texts(cx).messages.now_installed, cx);
                this.say_what_is_off(&made.id, cx);
                // The player is done there.
                if this.navigation.page == Page::NewInstance
                    && this.navigation.new_from == NewFrom::File
                {
                    this.close(&Page::NewInstance, cx);
                }
                this.open(Page::Instance(made.id), cx);
            },
        );
    }

    /// Makes an instance from the modpack that a link leads to.
    pub(crate) fn install_from_link(&mut self, link: String, cx: &mut Context<Self>) {
        let find = move |forb: Forb| async move {
            match forb.project_from_link(&link).await? {
                (pack, version) if pack.kind == ProjectKind::Modpack => Ok((pack, version)),
                (other, _) => Err(ForbError::NotAProject(other.page)),
            }
        };
        self.run_command_then(cx, find, |this, (pack, version), cx| {
            this.close(&Page::NewInstance, cx);
            this.open(Page::Home, cx);
            this.install(pack, version, None, None, cx);
        });
    }

    /// Starts the next waiting import, unless one is running.
    fn import_next(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let mut states = self.importing.imports.values();
        if states.any(|state| matches!(state, Import::Running(_))) {
            return;
        }
        let waiting = |instance: &&ImportableInstance| {
            let state = self.importing.imports.get(&import_key(instance));
            matches!(state, Some(Import::Waiting))
        };
        let Some(next) = self.importing.importable.iter().find(waiting) else {
            // The page has what went wrong with the others.
            if mem::take(&mut self.importing.has_imported) {
                self.notify_player("Forb", texts::texts(cx).messages.import_done, cx);
            }
            return;
        };

        let key = import_key(next);
        let command = {
            let (forb, (launcher, folder)) = (self.forb.clone(), key.clone());
            async move { forb.import_instance(launcher, &folder).await }
        };
        let task = ui::run(cx, command, {
            let key = key.clone();
            move |this, result, cx| {
                let state = match result {
                    Ok(instance) => {
                        this.importing.has_imported = true;
                        Import::Done(instance.id)
                    }
                    Err(error) => Import::Failed(error),
                };
                // The task that's replaced here is the one running this.
                if let Some(Import::Running(task)) = this.importing.imports.insert(key, state) {
                    task.detach();
                }
                this.import_next(cx);
            }
        });
        self.importing.imports.insert(key, Import::Running(task));
    }
}
