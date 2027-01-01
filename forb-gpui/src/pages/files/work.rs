//! What the buttons do with files.

use forb_core::{Forb, ForbResult, InstanceContent, InstanceId, Mod};
use gpui_kit::*;

use super::FilesPage;
use crate::{texts::texts, ui};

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
        self.change_files(cx, |forb, id| async move {
            forb.switch_files(&id, &paths, on).await
        });
    }

    /// Moves files to the Trash.
    pub(super) fn remove_files(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.change_files(cx, |forb, id| async move {
            forb.remove_files(&id, &paths).await
        });
    }

    /// Runs `work`, which changes the instance's files, without a selection anymore.
    pub(super) fn change_files<F>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Forb, InstanceId) -> F,
    ) where
        F: Future<Output = ForbResult<()>> + Send + 'static,
    {
        self.selected.clear();
        let command = work(self.store.read(cx).forb.clone(), self.id.clone());
        ui::run(cx, command, |this, result, cx| {
            if let Err(error) = result {
                ui::show_problem(error, cx);
            }
            this.read(cx);
        })
        .detach();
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
        ask_to_remove(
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
}

/// Asks before `work` moves the files called `names` to the Trash, also saying which mods
/// need the ones that `is_removed` names.
fn ask_to_remove(
    content: &InstanceContent,
    names: &[String],
    is_removed: impl Fn(&Mod) -> bool,
    work: impl Fn(&mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let removed = content.mods.iter().filter(|it| is_removed(it));
    let mut needing: Vec<_> = removed.flat_map(|it| it.needed_by.clone()).collect();
    needing.sort_by_key(|it| it.to_lowercase());
    needing.dedup();
    needing.retain(|name| {
        content
            .mods
            .iter()
            .any(|it| it.name == *name && !is_removed(it))
    });
    if needing.is_empty() {
        ui::ask_to_trash(names, move |_, cx| work(cx), window, cx);
        return;
    }
    let texts = texts(cx);
    ui::confirm(
        texts.files.remove_question,
        (texts.files.remove_needed)(&needing.join(", ")),
        texts.common.move_to_trash,
        ui::Risk::Dangerous,
        move |_, cx| work(cx),
        window,
        cx,
    );
}
