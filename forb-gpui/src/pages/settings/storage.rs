//! Space on the disk.

use super::{SettingsPage, in_order, launcher::folders};
use crate::{
    full_text::full_text,
    store::Page,
    texts::texts,
    theme::look,
    ui::{self, Wanted},
    widgets,
};
use forb_core::StoragePart;
use gpui_kit::{
    component::{Disableable, Sizable, button::Button, spinner::Spinner},
    *,
};

impl SettingsPage {
    /// Measures how much space everything takes.
    pub(super) fn look_at_storage(&self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        ui::run(
            cx,
            async move { forb.storage().await },
            |this, storage, cx| match storage {
                Ok(storage) => {
                    this.storage = Some(storage);
                    cx.notify();
                }
                Err(error) => ui::show_problem(error, cx),
            },
        )
        .detach();
    }

    /// Deletes the files of `part`, which Forb downloads again when it needs them.
    fn free(&mut self, part: StoragePart, cx: &mut Context<Self>) {
        self.freeing = Some(part);
        let forb = self.store.read(cx).forb.clone();
        ui::run(
            cx,
            async move { forb.free_storage(part).await },
            |this, freed, cx| {
                this.freeing = None;
                this.look_at_storage(cx);
                if let Err(error) = freed {
                    ui::show_problem(error, cx);
                }
            },
        )
        .detach();
        cx.notify();
    }

    /// Asks before deleting, with the size and what the files are for.
    fn ask_to_free(
        part: StoragePart,
        name: &str,
        hint: &'static str,
        size: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let texts = texts(cx);
        let page = cx.weak_entity();
        ui::confirm(
            (texts.settings.free_storage_question)(name, &texts.file_size(size)),
            hint,
            texts.settings.free_storage,
            ui::Risk::Dangerous,
            move |_, cx| {
                let _ = page.update(cx, |page, cx| page.free(part, cx));
            },
            window,
            cx,
        );
    }

    /// Lets the player choose where Forb's files go, and moves them there.
    fn choose_data_folder(&self, cx: &mut Context<Self>) {
        ui::choose_one(Wanted::Folder, cx, |this, folder, cx| {
            this.is_moving = true;
            cx.notify();
            let forb = this.store.read(cx).forb.clone();
            let moving = async move { forb.move_data_folder(&folder.join("Forb")).await };
            ui::run(cx, moving, |this, moved, cx| {
                this.is_moving = false;
                match moved {
                    Ok(()) => cx.restart(),
                    Err(error) => ui::show_problem(error, cx),
                }
            })
            .detach();
        });
    }

    /// What takes how much space, and where it is.
    pub(super) fn storage_part(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let folder = store.forb.data_folder().to_path_buf();
        let shown = forb_texts::short_path(&folder);
        let open = Button::new("open-data")
            .small()
            .label(texts.common.open_folder)
            .on_click(move |_, _, cx| cx.open_with_system(&folder));
        let move_it = Button::new("move-data")
            .small()
            .label(texts.settings.move_data)
            .loading(self.is_moving)
            .on_click(cx.listener(|this, _, _, cx| this.choose_data_folder(cx)));
        let buttons = widgets::row(cx).gap(px(4.)).child(open).child(move_it);
        let place = widgets::setting(texts.settings.data_folder, Some(shown), buttons, cx);
        let folders = [place, folders(&store.settings.launcher, cx)];
        let folders = self.sections.section(texts.settings.folders_part, folders);
        let Some(storage) = &self.storage else {
            return in_order([div().child(Spinner::new()), folders]);
        };

        let parts = storage
            .parts
            .iter()
            .enumerate()
            .map(|(index, (part, size))| {
                let (part, size) = (*part, *size);
                let (name, hint) = match part {
                    StoragePart::Minecraft => (
                        texts.settings.storage_minecraft,
                        texts.settings.storage_again,
                    ),
                    StoragePart::Java => (texts.common.java, texts.settings.storage_again),
                    StoragePart::Downloads => (
                        texts.settings.storage_downloads,
                        texts.settings.storage_downloads_hint,
                    ),
                    StoragePart::Lists => {
                        (texts.settings.storage_lists, texts.settings.storage_again)
                    }
                };
                let free = Button::new(("free-storage", index))
                    .small()
                    .label(texts.settings.free_storage)
                    .loading(self.freeing == Some(part))
                    .disabled(size == 0)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        Self::ask_to_free(part, name, hint, size, window, cx);
                    }));
                let control = widgets::row(cx)
                    .gap(px(14.))
                    .child(widgets::note(texts.file_size(size), cx))
                    .child(free);
                widgets::setting(name, Some(hint.into()), control, cx)
            });
        let instances = storage.instances.iter().enumerate();
        let instances = instances.filter_map(|(index, (id, size))| {
            let instance = store.instances.get(id)?;
            let line = widgets::row(cx).id(("stored-instance", index));
            let line = widgets::pressable(line, instance.name.clone(), cx)
                .gap(px(12.))
                .py(px(7.))
                .px(px(8.))
                .cursor_pointer()
                .hover(|it| it.bg(look(cx).card))
                .on_click(ui::open(Page::Instance(id.clone())))
                .child(widgets::instance_tile(instance, px(26.), cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(full_text(instance.name.clone())),
                )
                .child(widgets::note(texts.file_size(*size), cx));
            Some(div().child(line))
        });
        let files = self
            .sections
            .section(texts.settings.downloaded_files, parts);
        let instances = self.sections.section(texts.settings.instances, instances);
        in_order([files, folders, instances])
    }
}
