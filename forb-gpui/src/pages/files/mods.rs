//! The list of mods.

use std::ops::Range;

use forb_core::{
    FileKind, ForbError, InstanceContent, InstanceId, Mod, ModLine, ModProblem, ProjectKind,
    ShownMods, Update,
};
use gpui_kit::{
    assets::IconName,
    base::LogicalStyledExt,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};

use super::{FilesPage, browse_button, filled, groups::group_items, nothing, tile};
use crate::{
    full_text::full_text,
    give_packs, missing, mod_about,
    pages::instance::panel::Space,
    store::Store,
    texts::{Texts, texts},
    theme::look,
    ui, version_dialog, versions, widgets,
};

/// Lets the player choose a mod loader for an instance that has none.
pub(crate) fn add_loader_button(id: InstanceId, cx: &App) -> Div {
    let button = Button::new("add-loader")
        .label(texts(cx).files.add_loader)
        .on_click(move |_, window, cx| version_dialog::show(&id, window, cx));
    widgets::row(cx).pt(px(12.)).child(button)
}

impl FilesPage {
    /// The mods in their groups, or why there are none.
    pub(super) fn mods(&self, content: &InstanceContent, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        if content.mods.is_empty() {
            let instance = self.store.read(cx).instances.get(&self.id);
            let has_loader = instance.is_none_or(|it| it.loader.is_some());
            let id = self.id.clone();
            return nothing(texts.files.no_mods, cx).child(if has_loader {
                browse_button(cx)
            } else {
                add_loader_button(id, cx)
            });
        }

        let store = self.store.read(cx);
        let waits_for_start = store.has_changed_while_playing(&self.id);
        let updates = self.updates(cx);
        let updated = updates.keys().cloned().collect();
        let lines = content.mod_lines(&self.view, &updated);
        let count = lines.len();
        let rows = cx.processor(move |this, range: Range<usize>, _, cx| {
            let start = range.start;
            let rows = lines[range].iter().enumerate().filter_map(|(index, line)| {
                let index = match line {
                    ModLine::Group(name, count) => {
                        return Some(this.group_row(start + index, name, *count, cx));
                    }
                    ModLine::Mod(index) => *index,
                };
                let found = this.content.as_ref()?.mods.get(index)?.clone();
                let update = updates.get(&found.path());
                Some(this.mod_row(index, found, update, cx))
            });
            rows.collect::<Vec<_>>()
        });
        let none = (count == 0).then(|| nothing(texts.files.no_mods_like_this, cx));
        filled()
            .children(
                waits_for_start.then(|| widgets::note(texts.common.mods_next_start, cx).pb(px(6.))),
            )
            .children(none)
            .child(uniform_list("mods", count, rows).flex_1().min_h_0())
    }

    /// The search, or what to do with the selected files.
    pub(super) fn search_line(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let line = widgets::row(cx).flex_none().pb(px(10.)).gap(px(6.));
        if self.selected.is_empty() {
            let input = Input::new(&self.search).small().cleanable(true);
            return line.child(input).children(self.shown_button(cx));
        }

        let button = |id: &'static str, name: &'static str| Button::new(id).small().label(name);
        let paths = |this: &Self| this.selected.iter().cloned().collect::<Vec<_>>();
        let group = (self.kind == FileKind::Mod).then(|| self.group_button(cx));
        let give = (self.kind != FileKind::Mod).then(|| {
            Button::new("selected-give")
                .small()
                .icon(Icon::new(IconName::CopyPlus))
                .tooltip(texts.files.give_packs)
                .accessibility_label(texts.files.give_packs)
                .on_click(cx.listener(move |this, _, window, cx| {
                    give_packs::ask(&this.id, paths(this), window, cx);
                }))
        });
        line.child(widgets::note((texts.files.selected)(self.selected.len()), cx).flex_1())
            .children(group)
            .children(give)
            .child(button("selected-on", texts.files.switch_on).on_click(
                cx.listener(move |this, _, _, cx| this.switch_files(paths(this), true, cx)),
            ))
            .child(button("selected-off", texts.common.switch_off).on_click(
                cx.listener(move |this, _, _, cx| this.switch_files(paths(this), false, cx)),
            ))
            .child(
                Button::new("selected-remove")
                    .small()
                    .icon(Icon::new(IconName::Trash).text_color(look(cx).coral))
                    .tooltip(texts.common.move_to_trash)
                    .accessibility_label(texts.common.move_to_trash)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_to_remove(paths(this), window, cx);
                    })),
            )
            .child(
                Button::new("selected-none")
                    .ghost()
                    .small()
                    .icon(gpui_kit::component::IconName::Close)
                    .tooltip(texts.common.cancel)
                    .accessibility_label(texts.common.cancel)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            )
    }

    /// Chooses whose mods the list shows, if Forb knows that.
    fn shown_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let content = self.content.as_ref()?;
        if self.kind != FileKind::Mod || !content.knows_own_mods {
            return None;
        }
        let (view, shown) = (cx.weak_entity(), self.view.shown);
        let button = Button::new("shown-mods")
            .ghost()
            .small()
            .label(texts(cx).shown_mods(shown))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, cx| {
                let texts = texts(cx);
                ShownMods::ALL.into_iter().fold(menu, |menu, other| {
                    let view = view.clone();
                    let item = ui::item(texts.shown_mods(other), move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.view.shown = other;
                            cx.notify();
                        });
                    });
                    menu.item(item.checked(other == shown))
                })
            });
        Some(button)
    }

    /// One mod with its switch, problems and update, where small panels leave out some of it.
    fn mod_row(
        &self,
        index: usize,
        found: Mod,
        update: Option<&Update>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = SharedString::from(&found.name);
        let about = found
            .description
            .as_deref()
            .filter(|_| self.space == Space::Large);
        let description = about.filter(|it| !it.trim().is_empty());
        let about = description.map(|it| {
            widgets::first_line(it, cx)
                .flex_1()
                .min_w_0()
                .when(!found.on, |it| it.opacity(0.55))
        });
        let icon = self.icons.get(&found.file).cloned().flatten();
        let tile = tile(&found.name, icon, found.on, cx);
        let is_large = self.space == Space::Large;
        let group = SharedString::from(format!("mod-{index}"));
        let path = found.path();
        let is_selected = self.selected.contains(&path);
        let clicked = path.clone();
        let problems = self.problem_icon(index, &found, cx);
        let locked = found.locked.then(|| {
            Icon::new(IconName::Lock)
                .xsmall()
                .text_color(cx.theme().muted_foreground)
        });
        let menu = self.mod_menu(index, &found, cx);
        let switched = path.clone();
        let version = self.version_line(found.version, update, cx);
        // Small panels have a button for every update at once.
        let update = update.filter(|_| is_large);
        let update = update.map(|update| self.update_button(index, update, cx));
        let mut betas = self
            .store
            .read(cx)
            .found_updates(&self.id)
            .into_iter()
            .flat_map(|it| &it.betas);
        let beta = betas.find(|it| it.path == path && is_large);
        let beta = beta.map(|beta| self.beta_button(index, &name, beta, cx));
        let switch = Switch::new(("mod", index))
            .disabled(self.is_searching(cx))
            .checked(found.on)
            .accessibility_label(name.clone())
            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                this.switch_mod(&switched, *on, cx);
            }));
        let (menu, hidden_menu) = if is_large {
            (Some(menu), None)
        } else {
            let hidden = div().invisible();
            let hidden = hidden.group_hover(group.clone(), |it| it.visible());
            (None, Some(hidden.child(menu)))
        };
        widgets::list_row(cx)
            .id(("mod-row", index))
            .w_full()
            .group(group.clone())
            .when(is_selected, |it| it.bg(look(cx).selected))
            .when(is_large, |it| {
                it.on_click(cx.listener(move |this, _, _, cx| this.toggle_selected(&clicked, cx)))
            })
            .child(tile)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!found.on, |it| it.opacity(0.55))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(full_text(name)),
                    )
                    .child(version),
            )
            .children(about)
            .children(hidden_menu)
            .children(problems)
            .children(locked)
            .children(beta)
            .children(update)
            .children(menu)
            // The list's scrollbar needs some space.
            .child(div().pe(px(4.), cx).child(switch))
    }

    /// The icon that says why a mod may not work, where a click helps if Forb knows how.
    fn problem_icon(&self, index: usize, found: &Mod, cx: &App) -> Option<Button> {
        if found.problems.is_empty() {
            return None;
        }

        let texts = texts(cx);
        let problems = found.problems.iter().map(|it| problem_text(it, texts));
        let problems: Vec<_> = problems.collect();
        let first = problems.first().cloned().unwrap_or_default();
        let problems = problems.join("\n");
        let mut kinds = found.problems.iter();
        let is_missing = kinds.any(|it| matches!(it, ModProblem::Missing(_)));
        let off = found.problems.iter().filter_map(|problem| match problem {
            ModProblem::Off { path, .. } => Some(path.clone()),
            _ => None,
        });
        let off: Vec<_> = off.collect();
        let needs_loader = found.problems.contains(&ModProblem::NoLoader);
        let id = self.id.clone();
        let button = Button::new(("mod-problem", index))
            .ghost()
            .xsmall()
            .when(self.space == Space::Large, |it| {
                it.max_w(px(320.))
                    .child(div().truncate().child(full_text(first)))
            })
            .when(is_missing || needs_loader || !off.is_empty(), |it| {
                it.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if !off.is_empty() {
                        let (id, off) = (id.clone(), off.clone());
                        Store::global(cx).update(cx, |store, cx| {
                            store.run_file_command(cx, move |forb| async move {
                                forb.switch_files(&id, &off, true).await
                            });
                        });
                    } else if needs_loader {
                        version_dialog::show(&id, window, cx);
                    } else {
                        missing::show(&id, window, cx);
                    }
                })
            })
            .icon(Icon::new(IconName::TriangleAlert).text_color(look(cx).coral))
            .tooltip(problems.clone())
            .accessibility_label(problems);
        Some(button)
    }

    /// The menu with what can be done with a mod.
    fn mod_menu(
        &self,
        index: usize,
        found: &Mod,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (view, id, found) = (cx.weak_entity(), self.id.clone(), found.clone());
        let groups = self.groups();
        let title = found.name.clone();
        ui::more_menu(
            ("mod-menu", index),
            Some(&title),
            cx,
            move |menu, window, cx| {
                let texts = texts(cx);
                let path = found.path();
                let (view_of_about, about) = (view.clone(), found.clone());
                let mut menu = menu.item(ui::item(texts.files.why_here, move |window, cx| {
                    let content = view_of_about.read_with(cx, |this, _| this.content.clone());
                    if let Ok(Some(content)) = content {
                        mod_about::show(&about, &content, window, cx);
                    }
                }));
                if let Some(origin) = found.origin.clone() {
                    let page = origin.page();
                    let id = id.clone();
                    let kind = ProjectKind::Mod;
                    menu = menu
                        .item(ui::item(texts.common.other_version, move |window, cx| {
                            versions::show_for_file(&id, &origin, kind, window, cx);
                        }))
                        .item(ui::item(texts.common.website, move |_, cx| {
                            cx.open_url(&page)
                        }));
                }
                menu = menu.item(lock_item(&id, &found, texts));
                let (grouped, group_path) = (view.clone(), path.clone());
                let (groups, own) = (groups.clone(), found.group.clone());
                menu = menu.submenu(texts.files.group, window, cx, move |menu, _, cx| {
                    let paths = vec![group_path.clone()];
                    group_items(menu, &grouped, paths, &groups, own.as_deref(), cx)
                });
                if let Some(mod_id) = &found.id {
                    menu = menu.item(settings_item(&id, mod_id, texts));
                }
                let view = view.clone();
                menu.separator().item(
                    ui::item(texts.common.move_to_trash, move |window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.ask_to_remove(vec![path.clone()], window, cx);
                        });
                    })
                    .danger(),
                )
            },
        )
    }
}

/// What's wrong with a mod, in words.
fn problem_text(problem: &ModProblem, texts: &Texts) -> String {
    match problem {
        ModProblem::Unreadable => texts.files.mod_unreadable.to_owned(),
        ModProblem::NoLoader => texts.files.mod_needs_loader.to_owned(),
        ModProblem::Off { name, .. } => (texts.files.mod_off)(name),
        ModProblem::OtherVersion(name) => (texts.files.mod_other_version)(name),
        ModProblem::Breaks(name) => (texts.files.mod_breaks)(name),
        ModProblem::WrongLoader(loaders) => {
            let names: Vec<_> = loaders.iter().map(ToString::to_string).collect();
            (texts.files.mod_wrong_loader)(&names.join(", "))
        }
        ModProblem::WrongMinecraft => texts.files.mod_wrong_minecraft.to_owned(),
        ModProblem::Missing(id) => (texts.files.mod_missing)(id),
        ModProblem::Twice => texts.files.mod_twice.to_owned(),
    }
}

/// The menu item that keeps a mod at its version, or lets it be updated again.
fn lock_item(id: &InstanceId, found: &Mod, texts: &Texts) -> PopupMenuItem {
    let (id, path, locked) = (id.clone(), found.path(), found.locked);
    let item = ui::store_item(texts.files.lock_mod, move |store, cx| {
        let (id, path) = (id.clone(), path.clone());
        store.run_file_command(cx, move |forb| async move {
            forb.lock_file(&id, &path, !locked).await
        });
    });
    item.checked(locked)
}

/// The menu item that opens the settings file of the mod `mod_id`.
fn settings_item(id: &InstanceId, mod_id: &str, texts: &Texts) -> PopupMenuItem {
    let (id, mod_id) = (id.clone(), mod_id.to_owned());
    ui::store_item(texts.files.mod_settings, move |store, cx| {
        let (id, mod_id) = (id.clone(), mod_id.clone());
        store.run_command_then(
            cx,
            move |forb| async move {
                let files = forb.mod_settings_files(&id, &mod_id).await?;
                files.into_iter().next().ok_or(ForbError::NoSettingsFile)
            },
            |_, file, cx| ui::open_text(file, cx),
        );
    })
}
