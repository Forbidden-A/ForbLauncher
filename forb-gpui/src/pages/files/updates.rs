//! Updates in the list, and the way back.

use std::collections::HashMap;

use forb_core::{FileKind, InstanceContent, Platform, Update};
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
    dialogs,
    full_text::full_text,
    pages::instance::panel::Space,
    store::{ModUpdates, SearchedBy, Store},
    texts::texts,
    theme::text_size,
    ui::on_store,
    widgets,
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
        let hint = (texts.files.undo_update)(content.last_update?);
        let button = Button::new("undo-update")
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .icon(Icon::new(IconName::Undo2))
            .label(texts.common.undo)
            .tooltip(hint.clone())
            .accessibility_label(hint)
            .on_click(on_store(move |store, cx| store.undo_update(&id, cx)));
        Some(button)
    }

    /// `button` with how far the update is, where a click cancels it.
    fn cancel_button(&self, button: Button, cx: &App) -> Button {
        let (texts, id) = (texts(cx), self.id.clone());
        let fraction = self.store.read(cx).update_fraction(&id);
        let label = match fraction {
            Some(fraction) => (texts.files.updating)((fraction * 100.) as u32),
            None => texts.common.starting.into(),
        };
        button
            .label(label)
            .tooltip(texts.common.cancel)
            .on_click(on_store(move |store, cx| store.cancel_updates(&id, cx)))
    }

    /// The buttons for updates above the mods, whichever fit to what's known now.
    pub(super) fn update_buttons(
        &self,
        content: &InstanceContent,
        updates: &HashMap<String, Update>,
        cx: &App,
    ) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let state = store.installing.updates.get(&self.id);
        let buttons = widgets::row(cx).flex_none().gap(px(6.));
        let id = self.id.clone();
        if state.is_some_and(ModUpdates::installing) {
            let button = Button::new("cancel-updates")
                .custom(widgets::quiet_accent(cx))
                .xsmall();
            return buttons.child(self.cancel_button(button, cx));
        }

        let buttons = buttons.children(self.undo_button(content, cx));

        let updates = updatable(content, updates);
        if !updates.is_empty() {
            let label = (texts.files.update_mods)(updates.len());
            let install = Button::new("update-mods")
                .custom(widgets::quiet_accent(cx))
                .xsmall()
                .label(label)
                .on_click(move |_, window, cx| {
                    dialogs::choose_updates::show(&id, updates.clone(), window, cx);
                });
            return buttons.child(install);
        }
        if let Some(unchecked) = self.unchecked_button(content, cx) {
            return buttons.child(unchecked);
        }
        if state.is_some_and(ModUpdates::searching) {
            let searching = Spinner::new().xsmall();
            let note = widgets::note(texts.files.searching_updates, cx);
            // There isn't enough space for both.
            let note = content.last_update.is_none().then_some(note);
            return buttons.child(searching).children(note);
        }

        let found = store.found_updates(&id);
        let search = Button::new("search-updates")
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .map(|it| match found {
                Some(_) => it.icon(IconName::Check).label(texts.files.up_to_date),
                None => it.label(texts.files.search_updates),
            })
            .tooltip(texts.files.search_updates)
            .on_click(on_store(move |store, cx| {
                store.search_updates(&id, SearchedBy::Player, cx);
            }));
        buttons.child(search)
    }

    /// The names of this panel's files that can't be checked for updates, and why.
    fn unchecked(&self, content: &InstanceContent, cx: &App) -> Vec<(String, String)> {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let folder = match self.kind {
            FileKind::Shader => "shaderpacks/",
            FileKind::ResourcePack => "resourcepacks/",
            _ => "mods/",
        };
        let unknown = store
            .found_updates(&self.id)
            .into_iter()
            .flat_map(|it| &it.unknown);
        // Some could be gone since the search.
        let unknown = unknown.filter_map(|unchecked| {
            let file = unchecked.path.strip_prefix(folder)?;
            let name = if self.kind == FileKind::Mod {
                &content.mods.iter().find(|it| it.file == file)?.name
            } else {
                let packs = content.resource_packs.iter().chain(&content.shaders);
                &packs
                    .into_iter()
                    .find(|pack| pack.path == unchecked.path)?
                    .name
            };
            let reason = match unchecked.origin.as_ref().map(|it| it.platform) {
                None => texts.files.came_from_nowhere.into(),
                Some(Platform::CurseForge) if !store.forb.has_curseforge_key() => {
                    texts.errors.error_no_curseforge_key.into()
                }
                Some(platform) => (texts.files.no_answer_from)(&platform.to_string()),
            };
            Some((name.clone(), reason))
        });
        unknown.collect()
    }

    /// Lists the files that can't be checked for updates, if there are any.
    pub(super) fn unchecked_button(&self, content: &InstanceContent, cx: &App) -> Option<Popover> {
        /// More names would make the hint too long.
        const NAMES: usize = 3;

        let unchecked = self.unchecked(content, cx);
        if unchecked.is_empty() {
            return None;
        }
        let title = (texts(cx).files.unknown_files)(unchecked.len());
        let names = unchecked.iter().take(NAMES).map(|it| it.0.as_str());
        let mut names = names.collect::<Vec<_>>().join(", ");
        if unchecked.len() > NAMES {
            names += &format!(", +{}", unchecked.len() - NAMES);
        }
        let hint = format!("{title} ({names})");
        let trigger = Button::new("unchecked")
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .label((texts(cx).files.cannot_check)(unchecked.len()))
            .tooltip(hint.clone())
            .accessibility_label(hint);
        let updates = self.store.read(cx).installing.updates.get(&self.id);
        let is_searching = updates.is_some_and(ModUpdates::searching);
        let id = self.id.clone();
        let popover = Popover::new("unchecked-files")
            .anchor(end_anchor(cx))
            .trigger(trigger)
            .content(move |_, _, cx| {
                let id = id.clone();
                let search = Button::new("search-again")
                    .custom(widgets::quiet_accent(cx))
                    .small()
                    .label(texts(cx).files.search_updates)
                    .loading(is_searching)
                    .on_click(on_store(move |store, cx| {
                        store.search_updates(&id, SearchedBy::Player, cx);
                    }));
                let rows = unchecked.iter().map(|(name, reason)| {
                    let name = div().min_w_0().truncate().child(full_text(name.clone()));
                    div()
                        .py(px(4.))
                        .child(widgets::row(cx).child(name))
                        .child(widgets::hint(reason.clone(), cx))
                });
                let list = div()
                    .id("unchecked-list")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .children(rows);
                div()
                    .w(px(280.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(widgets::paragraph(title.clone(), cx).font_weight(FontWeight::SEMIBOLD))
                    .child(list)
                    .child(widgets::row(cx).pt(px(4.)).child(search))
            });
        Some(popover)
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
        let state = store.installing.updates.get(&self.id);
        let id = self.id.clone();
        let button = Button::new("small-updates")
            .custom(widgets::quiet_accent(cx))
            .h(px(32.))
            .px(px(11.))
            .font_weight(FontWeight::SEMIBOLD);
        if state.is_some_and(ModUpdates::installing) {
            return Some(self.cancel_button(button, cx));
        }
        let updates = updatable(content, updates);
        if updates.is_empty() {
            return None;
        }
        let name = (texts.common.updates)(updates.len());
        let button = button
            .icon(Icon::new(IconName::ArrowUp))
            .accessibility_label(name.clone())
            .on_click(move |_, window, cx| {
                dialogs::choose_updates::show(&id, updates.clone(), window, cx)
            });
        Some(match self.space {
            Space::Narrow => button.label(updates_label(&name)).tooltip(name),
            _ => button.label(name),
        })
    }

    /// The version of a mod, and the newer one if there's one.
    pub(super) fn version_line(
        &self,
        version: Option<String>,
        update: Option<&Update>,
        cx: &App,
    ) -> Div {
        let new = update.map(|update| {
            let new = &update.version().name;
            let short = self.short_version(new, cx);
            let is_same = version
                .as_ref()
                .is_some_and(|old| self.short_version(old, cx) == short);
            (texts(cx).files.is_out)(if is_same { new } else { &short })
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

    /// A version without what the player knows already, e.g., the mod loader.
    fn short_version(&self, version: &str, cx: &App) -> String {
        let instance = self.store.read(cx).instances.get(&self.id);
        let short = instance.and_then(|instance| {
            Some(forb_texts::short_version(
                version,
                &instance.version_id,
                instance.loader_kind()?,
            ))
        });
        short.unwrap_or_else(|| version.to_owned())
    }

    /// The button that asks whether the player wants the beta of the mod `name`.
    pub(super) fn beta_button(&self, index: usize, name: &str, beta: &Update, cx: &App) -> Popover {
        let updates = self.store.read(cx).installing.updates.get(&self.id);
        let version = self.short_version(&beta.version().name, cx);
        let question = SharedString::from((texts(cx).files.beta_there)(name, &version));
        let trigger = Button::new(("beta", index))
            .ghost()
            .xsmall()
            .text_color(cx.theme().muted_foreground)
            .label(texts(cx).files.beta_label)
            .disabled(updates.is_some_and(ModUpdates::installing))
            .accessibility_label(question.clone());
        let (id, beta) = (self.id.clone(), beta.clone());
        Popover::new(("beta-question", index))
            .anchor(end_anchor(cx))
            .trigger(trigger)
            .content(move |_, _, cx| {
                let texts = texts(cx);
                let (id, beta) = (id.clone(), beta.clone());
                let choose = Button::new("use-beta")
                    .custom(widgets::quiet_accent(cx))
                    .small()
                    .label(texts.files.use_beta)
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
                    .child(widgets::hint(texts.files.beta_hint, cx))
                    .child(widgets::row(cx).pt(px(4.)).child(choose))
            })
    }

    /// The button that updates one file and what it needs.
    pub(super) fn update_button(&self, index: usize, update: &Update, cx: &App) -> Button {
        let store = self.store.read(cx);
        let updates = store.installing.updates.get(&self.id);
        let found = store.found_updates(&self.id);
        let others = found.map_or(0, |it| it.with_needs(update).len() - 1);
        let hint = (texts(cx).files.update_to)(&update.version().name, others);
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

/// Where a popover opens from a button at the end of a line.
fn end_anchor(cx: &App) -> Anchor {
    if LayoutDirection::global(cx).is_rtl() {
        Anchor::TopLeft
    } else {
        Anchor::TopRight
    }
}

/// The updates of mods that are still there.
fn updatable(content: &InstanceContent, updates: &HashMap<String, Update>) -> Vec<Update> {
    let mods = content.mods.iter();
    mods.filter_map(|it| updates.get(&it.path()).cloned())
        .collect()
}

/// Only the number in `name`, for a panel without space for the words.
fn updates_label(name: &str) -> String {
    name.chars().filter(char::is_ascii_digit).collect()
}
