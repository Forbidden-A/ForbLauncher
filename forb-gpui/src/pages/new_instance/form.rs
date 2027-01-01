//! The fields of the form.

use std::iter;

use forb_core::LoaderKind;
use gpui_kit::{
    assets,
    component::{
        Disableable, IconName, button::Button, input::Input, select::Select, slider::Slider,
    },
    *,
};

use super::NewInstancePage;
use crate::{
    store::{Page, Store},
    texts::texts,
    theme::{at_least, look},
    ui::{self, on_store},
    widgets::{self, CONTROL_HEIGHT},
};

impl NewInstancePage {
    /// The fields for a modpack from a file or a link.
    pub(super) fn file_form(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let button = Button::new("choose-file")
            .h(CONTROL_HEIGHT)
            .icon(assets::IconName::FileArchive)
            .label(texts.new_instance.choose_file)
            .on_click(on_store(Store::choose_file_to_import));
        let choose = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(widgets::row(cx).child(button))
            .child(widgets::hint(texts.new_instance.modpack_file_hint, cx));
        let has_link = ui::typed(&self.link, cx).is_some();
        let link = self.link.clone();
        let install = Button::new("install-link")
            .icon(IconName::Plus)
            .label(texts.common.install)
            .h(CONTROL_HEIGHT)
            .disabled(!has_link)
            .on_click(move |_, _, cx: &mut App| {
                if let Some(link) = ui::typed(&link, cx) {
                    Store::global(cx).update(cx, |store, cx| store.install_from_link(link, cx));
                }
            });
        // Beside the link, because a file is installed as soon as it's chosen.
        let link = widgets::row(cx)
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.link).h(CONTROL_HEIGHT)),
            )
            .child(install);
        let buttons = widgets::row(cx).pt(px(18.)).justify_end().child(cancel(cx));
        div()
            .child(line(texts.new_instance.modpack_file, choose, cx))
            .child(line(texts.new_instance.or_a_link, link, cx))
            .child(buttons.border_t_1().border_color(look(cx).hairline))
    }

    /// The fields for an instance from nothing.
    pub(super) fn form(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let include = ui::on_choice(cx, |this: &mut Self, included, window, cx| {
            this.included = included;
            this.list_versions(window, cx);
        });
        let version = widgets::row(cx)
            .flex_wrap()
            .gap(px(18.))
            .child(
                div().w(at_least(px(160.))).child(
                    Select::new(&self.versions)
                        .h(CONTROL_HEIGHT)
                        .placeholder(texts.common.loading)
                        .search_placeholder(texts.common.search),
                ),
            )
            .child(widgets::included_versions(self.included, include, cx));
        let loader = widgets::row(cx)
            .flex_wrap()
            .gap(px(12.))
            .child(self.loaders(cx))
            .children(self.loader.map(|kind| self.loader_version(kind, cx)));
        let has_kits = self.loader.is_some() && !self.kits.is_empty();
        let is_waiting = self.loader.is_some() && self.loader_version.is_none();
        // Why it can't be created yet.
        let reason = if is_waiting {
            texts.new_instance.loader_versions_missing
        } else {
            texts.new_instance.new_instance_hint
        };
        let create = Button::new("create")
            .icon(IconName::Plus)
            .label(texts.common.create)
            .on_click(cx.listener(|this, _, _, cx| this.create(cx)));
        let end = widgets::row(cx)
            .pt(px(18.))
            .gap(px(10.))
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(widgets::hint(reason, cx).flex_1().min_w_0())
            .child(cancel(cx))
            .child(widgets::main_button_if(!is_waiting, create, cx));
        div()
            .child(line(
                texts.common.name,
                Input::new(&self.name).h(CONTROL_HEIGHT),
                cx,
            ))
            .child(line(texts.new_instance.minecraft, version, cx))
            .child(line(texts.common.mod_loader, loader, cx))
            .children(has_kits.then(|| self.kits(cx)))
            .child(self.memory(cx))
            .child(end)
    }

    /// The memory of the new instance, automatic or chosen.
    pub(super) fn memory(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let choose = ui::on_choice(cx, |this: &mut Self, own: bool, _, cx| {
            let shown = this.memory.read(cx).value().end() as u32;
            this.memory_mb = own.then_some(shown);
        });
        let is_own = self.memory_mb.is_some();
        let everywhere = self.store.read(cx).settings.game.memory_mb;
        let hint = match (self.memory_mb, everywhere) {
            (Some(megabytes), _) => texts.gigabytes(megabytes),
            (None, Some(megabytes)) => (texts.common.as_everywhere)(&texts.gigabytes(megabytes)),
            (None, None) => texts.common.memory_automatic.into(),
        };
        let slider =
            is_own.then(|| Slider::new(&self.memory).accessibility_label(texts.common.memory));
        let memory = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                widgets::row(cx)
                    .flex_wrap()
                    .gap(px(12.))
                    .child(widgets::automatic_or_own("new-memory", is_own, choose, cx))
                    .child(widgets::hint(hint, cx)),
            )
            .children(slider);
        line(texts.common.memory, memory, cx)
    }

    /// The mod loaders to choose from.
    fn loaders(&self, cx: &mut Context<Self>) -> Div {
        let choose = ui::on_choice(cx, |this: &mut Self, kind, window, cx| {
            this.loader = kind;
            this.load_loader_versions(window, cx);
        });
        widgets::loaders("loader", self.loader, choose, cx)
    }

    /// The starter kits to choose from.
    pub(super) fn kits(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let names = self.kits.iter().map(|it| it.name.clone());
        let kits = names.map(|it| (Some(it.clone()), it.into()));
        let choices = iter::once((None, texts.new_instance.no_kit.into())).chain(kits);
        let choose = ui::on_choice(cx, |this: &mut Self, kit, _, _| {
            this.kit = kit;
        });
        let choices = widgets::choices("kit", choices, self.kit.clone(), choose, cx);
        let kits = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(choices)
            .child(widgets::hint(texts.new_instance.no_kits, cx));
        line(texts.new_instance.starter_kit, kits, cx)
    }

    /// The versions of the mod loader, or that there are none.
    pub(super) fn loader_version(&self, kind: LoaderKind, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let version = self.version.as_deref().unwrap_or_default();
        let key = (kind, version.to_owned());
        let known = self.store.read(cx).making.loader_versions.get(&key);
        if let Some(Some(versions)) = known
            && versions.is_empty()
        {
            let text = (texts.common.loader_unavailable)(&kind.to_string(), version);
            return div()
                .text_color(look(cx).coral)
                .child(widgets::paragraph(text, cx));
        }

        // The store only forgets them if they couldn't be loaded.
        if known.is_none() && self.version.is_some() {
            let again = Button::new("load-again")
                .label(texts.common.try_again)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.load_loader_versions(window, cx);
                    cx.notify();
                }));
            return div().child(again);
        }

        div().w(at_least(px(160.))).child(
            Select::new(&self.loader_versions)
                .h(CONTROL_HEIGHT)
                .placeholder(texts.common.loading)
                .disabled(self.listed_loader.as_ref() != Some(&key))
                .search_placeholder(texts.common.search),
        )
    }
}

/// A line of the form, with a name at the start and what's chosen next to it.
pub(super) fn line(name: &'static str, control: impl IntoElement, cx: &App) -> Div {
    widgets::row(cx)
        .min_h(px(77.))
        .py(px(16.))
        .border_t_1()
        .border_color(look(cx).hairline)
        .child(
            div()
                .w(at_least(px(112.)))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(div().flex_1().min_w_0().child(control))
}

/// The button that closes the page.
pub(super) fn cancel(cx: &App) -> Div {
    let button = Button::new("close-form")
        .label(texts(cx).common.cancel)
        .on_click(on_store(|store, cx| store.close(&Page::NewInstance, cx)));
    widgets::other_button(button, cx)
}
