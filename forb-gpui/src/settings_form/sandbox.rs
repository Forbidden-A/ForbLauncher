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
    /// The player's own copies of libraries.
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
                .label(texts.settings.choose)
                .on_click(cx.listener(move |_, _, _, cx| {
                    ui::choose_one(Wanted::File, cx, move |this, path, cx| {
                        *field(&mut this.settings.libraries) = Some(path);
                        this.changed(cx);
                    });
                }));
            let remove = path.is_some().then(|| {
                Button::new(SharedString::from(format!("no-{name}")))
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(texts.common.remove)
                    .accessibility_label(texts.common.remove)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        *field(&mut this.settings.libraries) = None;
                        this.changed(cx);
                    }))
            });
            let control = widgets::row(cx).gap(px(4.)).child(choose).children(remove);
            let hint = shown.unwrap_or_else(|| texts.settings.library_from_game.into());
            widgets::setting(name, Some(hint), control, cx)
        });
        div().children(rows)
    }

    /// The switch of the sandbox, and the folders that it opens.
    pub(super) fn sandbox(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let own = &self.settings.sandbox;
        let is_on = self.is_sandboxed();
        let hint = if is_on {
            texts.settings.sandbox_on
        } else {
            texts.settings.sandbox_off
        };
        let switch = Switch::new("sandbox")
            .checked(is_on)
            .accessibility_label(texts.settings.sandbox)
            .on_change(cx.listener(|this, on: &bool, window, cx| {
                if *on {
                    this.switch_sandbox(true, cx);
                } else {
                    ask_to_switch_off(window, cx);
                }
            }));
        let setting = widgets::setting(texts.settings.sandbox, Some(hint.into()), switch, cx);
        if !is_on {
            return setting;
        }

        let read = own.read.iter().map(|path| (path, Some(false)));
        let write = own.write.iter().map(|path| (path, Some(true)));
        let anyway = own.read_anyway.iter().map(|path| (path, None));
        let folders = read.chain(write).chain(anyway);
        let rows: Vec<_> = folders
            .enumerate()
            .map(|(index, (path, write))| self.folder(index, path, write, cx))
            .collect();
        let add = Button::new("add-folder")
            .small()
            .icon(IconName::Plus)
            .label(texts.settings.add_folder)
            .on_click(cx.listener(|_, _, window, cx| add_folder(window, cx)));
        div()
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(setting.border_t_0())
            .child(widgets::hint(texts.settings.sandbox_limits, cx).pb(px(10.)))
            .children(rows)
            .child(widgets::row(cx).pt(px(4.)).pb(px(16.)).child(add))
    }

    /// A folder that mods can use, and whether they can change it, where `None` means never.
    pub(super) fn folder(
        &self,
        index: usize,
        path: &Path,
        write: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Div {
        let texts = texts(cx);
        let changed = path.to_path_buf();
        let change = write.map(|write| {
            Switch::new(("folder-write", index))
                .small()
                .checked(write)
                .label(texts.settings.folder_write)
                .on_change(cx.listener(move |this, write: &bool, _, cx| {
                    this.settings.sandbox.forget(&changed);
                    this.settings.sandbox.allow(&changed, *write);
                    this.changed(cx);
                }))
        });
        let removed = path.to_path_buf();
        let remove = Button::new(("folder-remove", index))
            .ghost()
            .small()
            .icon(IconName::Close)
            .tooltip(texts.common.remove)
            .accessibility_label(texts.common.remove)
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
            .children(change)
            .child(remove)
    }

    /// Switches the sandbox on or off.
    fn switch_sandbox(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings
            .switch(GameSwitch::Sandbox, on, self.global.as_ref());
        self.changed(cx);
    }

    /// Allows `paths`, returning the ones that the player has to insist on.
    fn allow_folders(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let forb = Store::forb(cx);
        let mut private = Vec::new();
        for path in paths {
            match forb.check_folder(&path) {
                Ok(true) => private.push(path),
                // Reading is enough for most mods, and the player can change it.
                Ok(false) => self.settings.sandbox.allow(&path, false),
                Err(error) => ui::show_problem(error, cx),
            }
        }
        self.changed(cx);
        private
    }
}

/// Lets the player choose folders to open, asking again for private ones.
fn add_folder(window: &Window, cx: &mut Context<SettingsForm>) {
    let window = window.window_handle();
    ui::choose(Wanted::Folders, cx, move |this, paths, cx| {
        let private = this.allow_folders(paths, cx);
        if private.is_empty() {
            return;
        }
        let form = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| ask_to_insist(form, private, window, cx));
        });
    });
}

/// Warns the player before mods can read `paths`, which can hold logins.
fn ask_to_insist(
    form: WeakEntity<SettingsForm>,
    paths: Vec<PathBuf>,
    window: &mut Window,
    cx: &mut App,
) {
    let texts = texts(cx);
    let shown: Vec<_> = paths.iter().map(|it| forb_texts::short_path(it)).collect();
    ui::confirm(
        (texts.settings.private_folder_question)(&shown.join(", ")),
        texts.settings.private_folder_risks,
        texts.settings.allow_anyway,
        ui::Risk::Dangerous,
        move |_, cx| {
            let _ = form.update(cx, |form, cx| {
                for path in &paths {
                    form.settings.sandbox.allow_anyway(path);
                }
                form.changed(cx);
            });
        },
        window,
        cx,
    );
}

/// Warns the player before the sandbox is switched off.
fn ask_to_switch_off(window: &mut Window, cx: &mut Context<SettingsForm>) {
    let texts = texts(cx);
    let form = cx.weak_entity();
    ui::confirm(
        texts.settings.sandbox_question,
        texts.settings.sandbox_risks,
        texts.common.switch_off,
        ui::Risk::Dangerous,
        move |_, cx| {
            let _ = form.update(cx, |form, cx| form.switch_sandbox(false, cx));
        },
        window,
        cx,
    );
}
