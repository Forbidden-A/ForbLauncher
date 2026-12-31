//! What the buttons do with files.

use forb_core::ForbResult;
use gpui_kit::*;

use super::FilesPage;
use crate::{mod_about, ui};

impl FilesPage {
    /// Switches a mod on or off, and shows that right away.
    pub(super) fn switch_mod(&mut self, path: &str, on: bool, cx: &mut Context<Self>) {
        let mods = self.content.iter_mut().flat_map(|it| &mut it.mods);
        for found in mods.filter(|it| it.path() == path) {
            found.on = on;
        }
        cx.notify();

        self.switch_files(vec![path.to_owned()], on, cx);
    }

    /// Switches files on or off.
    pub(super) fn switch_files(&mut self, paths: Vec<String>, on: bool, cx: &mut Context<Self>) {
        self.selected.clear();
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let command = cx.background_spawn(async move { forb.switch_files(&id, &paths, on).await });
        self.read_after(command, cx);
    }

    /// Moves files to the Trash.
    pub(super) fn remove_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.selected.clear();
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let command = cx.background_spawn(async move { forb.remove_files(&id, &paths).await });
        self.read_after(command, cx);
    }

    /// Moves files to the Trash after a question.
    pub(super) fn ask_to_remove(
        &self,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(content) = &self.content else {
            return;
        };
        let view = cx.weak_entity();
        let removed = paths.clone();
        let mods = content.mods.iter().map(|it| (it.path(), &it.name));
        let packs = content.resource_packs.iter().chain(&content.shaders);
        let files = mods.chain(packs.map(|it| (it.path.clone(), &it.name)));
        let names: Vec<_> = files
            .filter(|(path, _)| removed.contains(path))
            .map(|(_, name)| name.clone())
            .collect();
        mod_about::ask_to_remove(
            content,
            &names,
            |it| removed.contains(&it.path()),
            move |cx| {
                let (view, paths) = (view.clone(), paths.clone());
                // The view can be the one that's asking.
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| this.remove_files(paths, cx));
                });
            },
            window,
            cx,
        );
    }

    /// Selects a file or not anymore.
    pub(super) fn toggle_selected(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.selected.remove(path) {
            self.selected.insert(path.to_owned());
        }
        cx.notify();
    }

    /// Waits for `command`, then looks at the instance's folder again.
    pub(super) fn read_after(&self, command: Task<ForbResult<()>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = command.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    ui::show_problem(error, cx);
                }
                this.read(cx);
            });
        })
        .detach();
    }
}
