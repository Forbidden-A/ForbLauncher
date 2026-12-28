//! The sandbox, and libraries of the player.

use std::path::{Path, PathBuf};

use forb_core::{GameSwitch, OwnLibraries};
use gpui_kit::{
    component::{
        IconName, Sizable,
        button::{Button, ButtonVariants},
        switch::Switch,
    },
    *,
};

use super::SettingsForm;
use crate::{
    full_text::full_text,
    store::Store,
    texts::texts,
    theme::look,
    ui::{self, Wanted},
    widgets,
};

impl SettingsForm {
    pub(super) fn libraries(&self, cx: &mut Context<Self>) -> Div {
        type Library = (&'static str, fn(&mut OwnLibraries) -> &mut Option<PathBuf>);
        let texts = texts(cx);
        let all: [Library; 3] = [
            ("GLFW", |it| &mut it.glfw),
            ("OpenAL", |it| &mut it.openal),
            ("SDL", |it| &mut it.sdl),
        ];
        let mut own = self.settings.libraries.clone();
        let rows = all.map(|(name, field)| {
            let path = field(&mut own).clone();
            let shown = path.as_ref().map(|it| forb_texts::short_path(it));
            let choose = Button::new(name)
                .small()
                .label(texts.choose)
                .on_click(cx.listener(move |_, _, _, cx| {
                    ui::choose(Wanted::File, cx, move |this, mut paths, cx| {
                        *field(&mut this.settings.libraries) = paths.pop();
                        this.changed(cx);
                    });
                }));
            let remove = path.is_some().then(|| {
                Button::new(SharedString::from(format!("no-{name}")))
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label(texts.remove)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        *field(&mut this.settings.libraries) = None;
                        this.changed(cx);
                    }))
            });
            let control = widgets::row(cx).gap(px(4.)).child(choose).children(remove);
            let hint = shown.unwrap_or_else(|| texts.library_from_game.into());
            widgets::setting(name, Some(hint), control, cx)
        });
        div().children(rows)
    }

    pub(super) fn sandbox(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let own = &self.settings.sandbox;
        let is_on = self.is_sandboxed();
        let hint = if is_on {
            texts.sandbox_on
        } else {
            texts.sandbox_off
        };
        let switch = Switch::new("sandbox")
            .checked(is_on)
            .accessibility_label(texts.sandbox)
            .on_change(cx.listener(|this, on: &bool, window, cx| {
                if *on {
                    this.switch_sandbox(true, cx);
                } else {
                    ask_to_switch_off(window, cx);
                }
            }));
        let setting = widgets::setting(texts.sandbox, Some(hint.into()), switch, cx);
        if !is_on {
            return setting;
        }

        let read = own.read.iter().map(|path| (path, false));
        let folders = read.chain(own.write.iter().map(|path| (path, true)));
        let rows: Vec<_> = folders
            .enumerate()
            .map(|(index, (path, write))| self.folder(index, path, write, cx))
            .collect();
        let add = Button::new("add-folder")
            .small()
            .icon(IconName::Plus)
            .label(texts.add_folder)
            .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx)));
        div()
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(setting.border_t_0())
            .child(widgets::hint(texts.sandbox_limits, cx).pb(px(10.)))
            .children(rows)
            .child(widgets::row(cx).pt(px(4.)).pb(px(16.)).child(add))
    }

    /// A folder that mods can use, and whether they can change it.
    pub(super) fn folder(
        &self,
        index: usize,
        path: &Path,
        write: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let texts = texts(cx);
        let changed = path.to_path_buf();
        let change = Switch::new(("folder-write", index))
            .small()
            .checked(write)
            .label(texts.folder_write)
            .on_change(cx.listener(move |this, write: &bool, _, cx| {
                this.settings.sandbox.forget(&changed);
                this.settings.sandbox.allow(&changed, *write);
                this.changed(cx);
            }));
        let removed = path.to_path_buf();
        let remove = Button::new(("folder-remove", index))
            .ghost()
            .small()
            .icon(IconName::Close)
            .tooltip(texts.remove)
            .accessibility_label(texts.remove)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.sandbox.forget(&removed);
                this.changed(cx);
            }));
        widgets::row(cx)
            .h(px(36.))
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(full_text(forb_texts::short_path(path))),
            )
            .child(change)
            .child(remove)
    }

    fn switch_sandbox(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings
            .switch(GameSwitch::Sandbox, on, self.global.as_ref());
        self.changed(cx);
    }

    fn add_folder(&self, cx: &mut Context<Self>) {
        ui::choose(Wanted::Folders, cx, Self::allow_folders);
    }

    fn allow_folders(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let store = Store::global(cx);
        for path in paths {
            if let Err(error) = store.read(cx).forb.check_folder(&path) {
                ui::show_problem(error, cx);
                continue;
            }
            // Reading is enough for most mods, and the player can change it.
            self.settings.sandbox.allow(&path, false);
        }
        self.changed(cx);
    }
}

/// Warns the player before the sandbox is switched off.
fn ask_to_switch_off(window: &mut Window, cx: &mut Context<SettingsForm>) {
    let texts = texts(cx);
    let form = cx.weak_entity();
    ui::confirm(
        texts.sandbox_question,
        texts.sandbox_risks,
        texts.switch_off,
        true,
        move |_, cx| {
            let _ = form.update(cx, |form, cx| form.switch_sandbox(false, cx));
        },
        window,
        cx,
    );
}
