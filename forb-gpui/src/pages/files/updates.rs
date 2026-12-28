//! Updates in the list, and the way back.

use std::collections::HashMap;

use forb_core::{InstanceContent, Update};
use gpui_kit::{
    assets::IconName,
    base::LayoutDirection,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        popover::Popover,
        spinner::Spinner,
    },
    prelude::FluentBuilder,
    *,
};

use super::FilesPage;
use crate::{
    full_text::full_text,
    pages::instance::panel::Space,
    store::{ModUpdates, Store},
    texts::texts,
    theme::text_size,
    ui::on_store,
    updates, widgets,
};

impl FilesPage {
    /// Newer versions of the instance's files, by path.
    pub(super) fn updates(&self, cx: &App) -> HashMap<String, Update> {
        let found = self.store.read(cx).found_updates(&self.id);
        let updates = found.into_iter().flat_map(|it| &it.updates);
        updates.map(|it| (it.path.clone(), it.clone())).collect()
    }

    /// Takes back the last update, if there was one.
    pub(super) fn undo_button(&self, content: &InstanceContent, cx: &App) -> Option<Button> {
        let texts = texts(cx);
        let id = self.id.clone();
        let hint = (texts.undo_update)(content.last_update?);
        let button = Button::new("undo-update")
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .icon(Icon::new(IconName::Undo2))
            .label(texts.undo)
            .tooltip(hint.clone())
            .accessibility_label(hint)
            .on_click(on_store(move |store, cx| store.undo_update(&id, cx)));
        Some(button)
    }

    /// What's at the end of the line above the mods.
    pub(super) fn update_buttons(
        &self,
        content: &InstanceContent,
        updates: &HashMap<String, Update>,
        cx: &App,
    ) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let state = store.updates.get(&self.id);
        let buttons = widgets::row(cx).flex_none().gap(px(6.));
        let id = self.id.clone();
        if state.is_some_and(ModUpdates::installing) {
            let percent = store.update_fraction(&id).map(|it| (it * 100.) as u32);
            let cancel = Button::new("cancel-updates")
                .custom(widgets::quiet_accent(cx))
                .xsmall()
                .label(percent.map_or(texts.starting.into(), texts.updating))
                .tooltip(texts.cancel)
                .on_click(on_store(move |store, cx| store.cancel_updates(&id, cx)));
            return buttons.child(cancel);
        }

        let buttons = buttons.children(self.undo_button(content, cx));

        let updates = updatable(content, updates);
        if !updates.is_empty() {
            let label = (texts.update_mods)(updates.len());
            let install = Button::new("update-mods")
                .custom(widgets::quiet_accent(cx))
                .xsmall()
                .label(label)
                .on_click(move |_, window, cx| {
                    updates::show(&id, updates.clone(), window, cx);
                });
            return buttons.child(install);
        }
        if state.is_some_and(ModUpdates::searching) {
            let searching = Spinner::new().xsmall();
            let note = widgets::note(texts.searching_updates, cx);
            // There isn't enough space for both.
            let note = content.last_update.is_none().then_some(note);
            return buttons.child(searching).children(note);
        }

        let found = store.found_updates(&id);
        let hint = match found {
            Some(found) if found.unknown > 0 => (texts.unknown_mods)(found.unknown),
            _ => texts.search_updates.into(),
        };
        let search = Button::new("search-updates")
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .map(|it| match found {
                Some(found) if found.unknown > 0 => it.label((texts.cannot_check)(found.unknown)),
                Some(_) => it.icon(IconName::Check).label(texts.up_to_date),
                None => it.label(texts.search_updates),
            })
            .tooltip(hint)
            .on_click(on_store(move |store, cx| {
                store.search_updates(&id, true, cx);
            }));
        buttons.child(search)
    }

    /// The button of a small panel that opens the list of updates.
    pub(super) fn small_update_button(
        &self,
        content: &InstanceContent,
        updates: &HashMap<String, Update>,
        cx: &App,
    ) -> Option<Button> {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let state = store.updates.get(&self.id);
        let id = self.id.clone();
        let button = Button::new("small-updates")
            .custom(widgets::quiet_accent(cx))
            .h(px(32.))
            .px(px(11.))
            .font_weight(FontWeight::SEMIBOLD);
        if state.is_some_and(ModUpdates::installing) {
            let percent = store.update_fraction(&id).map(|it| (it * 100.) as u32);
            let label = percent.map_or(texts.starting.into(), texts.updating);
            let cancel = on_store(move |store, cx| store.cancel_updates(&id, cx));
            return Some(button.label(label).tooltip(texts.cancel).on_click(cancel));
        }
        let updates = updatable(content, updates);
        if updates.is_empty() {
            return None;
        }
        let name = (texts.updates)(updates.len());
        let button = button
            .icon(Icon::new(IconName::ArrowUp))
            .accessibility_label(name.clone())
            .on_click(move |_, window, cx| updates::show(&id, updates.clone(), window, cx));
        Some(match self.space {
            Space::Narrow => button.label(updates_label(&name)).tooltip(name),
            _ => button.label(name),
        })
    }

    /// The version of a mod, and the one that's out.
    pub(super) fn version_line(
        &self,
        version: Option<String>,
        update: Option<&Update>,
        cx: &App,
    ) -> Div {
        let new = update.map(|it| {
            let new = &it.version().name;
            let short = self.short_version(new, cx);
            let is_same = version
                .as_ref()
                .is_some_and(|old| self.short_version(old, cx) == short);
            (texts(cx).is_out)(if is_same { new } else { &short })
        });
        let old = version.map(|it| self.short_version(&it, cx));
        let has_both = old.is_some() && new.is_some();
        widgets::row(cx)
            .gap(px(4.))
            .text_size(text_size(12.))
            .text_color(cx.theme().muted_foreground)
            .children(old.map(|it| div().min_w_0().truncate().child(full_text(it))))
            .children(has_both.then(|| div().flex_none().child("·")))
            .children(new.map(|it| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(full_text(it))
            }))
    }

    fn short_version(&self, version: &str, cx: &App) -> String {
        let instance = self.store.read(cx).instances.get(&self.id);
        let short = instance.and_then(|it| {
            Some(forb_texts::short_version(
                version,
                &it.version_id,
                it.loader_kind()?,
            ))
        });
        short.unwrap_or_else(|| version.to_owned())
    }

    /// Asks whether the player wants the beta of the mod `name`.
    pub(super) fn beta_button(&self, index: usize, name: &str, beta: &Update, cx: &App) -> Popover {
        let updates = self.store.read(cx).updates.get(&self.id);
        let version = self.short_version(&beta.version().name, cx);
        let question = SharedString::from((texts(cx).beta_there)(name, &version));
        let trigger = Button::new(("beta", index))
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .label(texts(cx).beta_label)
            .disabled(updates.is_some_and(ModUpdates::installing))
            .accessibility_label(question.clone());
        let anchor = if LayoutDirection::global(cx).is_rtl() {
            Anchor::TopLeft
        } else {
            Anchor::TopRight
        };
        let (id, beta) = (self.id.clone(), beta.clone());
        Popover::new(("beta-question", index))
            .anchor(anchor)
            .trigger(trigger)
            .content(move |_, _, cx| {
                let texts = texts(cx);
                let (id, beta) = (id.clone(), beta.clone());
                let choose = Button::new("use-beta")
                    .custom(widgets::quiet_accent(cx))
                    .small()
                    .label(texts.use_beta)
                    .on_click(cx.listener(move |popover, _, window, cx| {
                        popover.dismiss(window, cx);
                        let store = Store::global(cx);
                        store.update(cx, |store, cx| store.update_mod(&id, &beta, cx));
                    }));
                let question = widgets::paragraph(question.clone(), cx);
                div()
                    .w(px(250.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(question.font_weight(FontWeight::SEMIBOLD))
                    .child(widgets::hint(texts.beta_hint, cx))
                    .child(widgets::row(cx).pt(px(4.)).child(choose))
            })
    }

    pub(super) fn update_button(&self, index: usize, update: &Update, cx: &App) -> Button {
        let store = self.store.read(cx);
        let updates = store.updates.get(&self.id);
        let found = store.found_updates(&self.id);
        let others = found.map_or(0, |it| it.with_needs(update).len() - 1);
        let hint = (texts(cx).update_to)(&update.version().name, others);
        let (id, update) = (self.id.clone(), update.clone());
        Button::new(("update-mod", index))
            .custom(widgets::quiet_accent(cx))
            .xsmall()
            .icon(Icon::new(IconName::ArrowUp))
            .disabled(updates.is_some_and(ModUpdates::installing))
            .tooltip(hint.clone())
            .accessibility_label(hint)
            .on_click(on_store(move |store, cx| {
                store.update_mod(&id, &update, cx)
            }))
    }
}

/// The updates of mods that are still there.
fn updatable(content: &InstanceContent, updates: &HashMap<String, Update>) -> Vec<Update> {
    let mods = content.mods.iter();
    mods.filter_map(|it| updates.get(&it.path()).cloned())
        .collect()
}

/// Only the number in `name`, for a panel without space.
fn updates_label(name: &str) -> String {
    name.chars().filter(char::is_ascii_digit).collect()
}
