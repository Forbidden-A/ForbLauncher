//! Groups of mods.

use std::collections::BTreeSet;

use forb_core::{InstanceContent, Mod};
use gpui_kit::{
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        ActiveTheme, Icon, Sizable,
        button::Button,
        menu::{DropdownMenu, PopupMenu},
    },
    *,
};

use super::FilesPage;
use crate::{full_text::full_text, texts::texts, ui, widgets};

impl FilesPage {
    /// The names of the groups that are there.
    pub(super) fn groups(&self) -> BTreeSet<String> {
        let content = self.content.as_ref();
        content.map(InstanceContent::mod_groups).unwrap_or_default()
    }

    fn group_files(&mut self, paths: Vec<String>, group: Option<String>, cx: &mut Context<Self>) {
        self.selected.clear();
        let (forb, id) = (self.store.read(cx).forb.clone(), self.id.clone());
        let command =
            cx.background_spawn(async move { forb.group_mods(&id, paths, group.as_deref()).await });
        self.read_after(command, cx);
    }

    /// Puts the selected mods into a group.
    pub(super) fn group_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (view, groups) = (cx.weak_entity(), self.groups());
        let paths: Vec<_> = self.selected.iter().cloned().collect();
        let texts = texts(cx);
        Button::new("selected-group")
            .small()
            .icon(Icon::new(IconName::Folder))
            .tooltip(texts.group)
            .accessibility_label(texts.group)
            .dropdown_menu(move |menu, _, cx| {
                group_items(menu, &view, paths.clone(), &groups, None, cx)
            })
    }

    /// The name of a group, where a click hides or shows its mods.
    pub(super) fn group_row(
        &self,
        index: usize,
        name: &Option<String>,
        count: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_closed = self.view.closed.contains(name);
        let icon = match (is_closed, LayoutDirection::global(cx).is_rtl()) {
            (false, _) => IconName::ChevronDown,
            (true, false) => IconName::ChevronRight,
            (true, true) => IconName::ChevronLeft,
        };
        let shown = name.clone().unwrap_or_else(|| texts(cx).other_mods.into());
        let clicked = name.clone();
        let menu = name.clone().map(|it| self.group_menu(index, it, cx));
        widgets::list_row(cx)
            .id(("mod-group", index))
            .w_full()
            .px(px(6.))
            .cursor_pointer()
            .gap(px(8.))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.view.closed.remove(&clicked) {
                    this.view.closed.insert(clicked.clone());
                }
                cx.notify();
            }))
            .child(
                Icon::new(icon)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(full_text(shown)),
            )
            .child(widgets::note(count.to_string(), cx).flex_1())
            // The list's scrollbar needs some space.
            .child(div().pe(px(10.), cx).children(menu))
    }

    fn group_menu(
        &self,
        index: usize,
        name: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let mods = self
            .content
            .iter()
            .flat_map(|it| &it.mods)
            .filter(|it| it.group.as_ref() == Some(&name));
        let paths: Vec<_> = mods.map(Mod::path).collect();
        let title = name.clone();
        ui::more_menu(
            ("group-menu", index),
            Some(&title),
            cx,
            move |menu, _, cx| {
                let texts = texts(cx);
                let switch = |on| {
                    let (view, paths) = (view.clone(), paths.clone());
                    move |_: &mut Window, cx: &mut App| {
                        let _ =
                            view.update(cx, |this, cx| this.switch_files(paths.clone(), on, cx));
                    }
                };
                let (renamed, removed) = (view.clone(), view.clone());
                let (to_rename, to_remove) = (paths.clone(), paths.clone());
                let old = name.clone();
                menu.item(ui::item(texts.switch_all_on, switch(true)))
                    .item(ui::item(texts.switch_all_off, switch(false)))
                    .separator()
                    .item(ui::item(texts.rename_group, move |window, cx| {
                        let title = texts.rename_group;
                        ask_for_group(title, &old, &renamed, to_rename.clone(), window, cx);
                    }))
                    .item(ui::item(texts.remove_group, move |_, cx| {
                        let _ = removed.update(cx, |this, cx| {
                            this.group_files(to_remove.clone(), None, cx);
                        });
                    }))
            },
        )
    }
}

/// The groups that mods can go into, where `current` is the one they're in.
pub(super) fn group_items(
    menu: PopupMenu,
    view: &WeakEntity<FilesPage>,
    paths: Vec<String>,
    groups: &BTreeSet<String>,
    current: Option<&str>,
    cx: &App,
) -> PopupMenu {
    let texts = texts(cx);
    let choices = groups
        .iter()
        .map(|it| (it.as_str(), Some(it.clone())))
        .chain([(texts.no_group, None)]);
    let menu = choices.fold(menu, |menu, (label, group)| {
        let (view, paths, chosen) = (view.clone(), paths.clone(), group.clone());
        let item = ui::item(label.to_owned(), move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                this.group_files(paths.clone(), chosen.clone(), cx);
            });
        });
        menu.item(item.checked(current.is_some() && group.as_deref() == current))
    });
    let view = view.clone();
    menu.separator()
        .item(ui::item(texts.new_group, move |window, cx| {
            let title = texts.new_group;
            ask_for_group(title, "", &view, paths.clone(), window, cx);
        }))
}

/// Asks for the name of the group that mods go into.
fn ask_for_group(
    title: &'static str,
    old: &str,
    view: &WeakEntity<FilesPage>,
    paths: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let view = view.clone();
    let texts = texts(cx);
    ui::ask_text(
        title,
        Some(texts.new_group_hint.into()),
        old,
        texts.save,
        move |name, _, cx| {
            let _ = view.update(cx, |this, cx| {
                this.group_files(paths.clone(), Some(name), cx);
            });
        },
        window,
        cx,
    );
}
