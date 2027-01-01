//! Presets, starter kits, and what new instances get.

use forb_core::{ForbResult, InstanceId, Preset, SharedPart};
use gpui_kit::{
    component::{Sizable, button::Button, checkbox::Checkbox, menu::DropdownMenu},
    *,
};

use super::{SettingsPage, in_order};
use crate::{
    full_text::full_text,
    pages::instance::menus::{ask_for_kit, use_options},
    texts::texts,
    theme::{Look, look, text_size},
    ui, widgets,
};

impl SettingsPage {
    /// Reads the player's own things again.
    pub(super) fn read_lists(&self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let lists = async move {
            let themes = forb.own_themes().await.unwrap_or_default().into_iter();
            let themes = themes.map(|name| {
                let look = forb.own_theme(&name).ok().map(|it| Look::of(&it));
                (name, look)
            });
            let themes: Vec<_> = themes.collect();
            let presets = forb.presets().await.unwrap_or_default();
            let kits = forb.kits().await.unwrap_or_default();
            (themes, presets, kits, forb.has_defaults().await)
        };
        ui::run(cx, lists, |this, lists, _| {
            let themes;
            (themes, this.presets, this.kits, this.has_defaults) = lists;
            // One with a mistake in its file stays as it was, and a new one can't be chosen.
            let themes = themes.into_iter().filter_map(|(name, look)| {
                let look = look.or_else(|| this.own_look(&name))?;
                Some((name, look))
            });
            this.own_themes = themes.collect();
        })
        .detach();
    }

    /// Saves a preset and reads the lists again.
    fn save_preset(&self, preset: Preset, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        self.change_list(async move { forb.save_preset(&preset).await }, cx);
    }

    /// One preset, with what it shares and who uses it.
    fn preset(&self, index: usize, preset: &Preset, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let store = self.store.read(cx);
        let user_names: Vec<_> = store
            .instances
            .instances
            .iter()
            .filter(|it| it.preset.as_ref() == Some(&preset.name))
            .map(|it| it.name.clone())
            .collect();
        let users = if user_names.is_empty() {
            texts.settings.preset_unused.to_owned()
        } else {
            user_names.join(", ")
        };
        let conflict = texts.preset_conflict(preset, &store.instances.instances);
        let warning = conflict.map(|it| {
            widgets::paragraph(it, cx)
                .text_size(text_size(12.))
                .text_color(look(cx).warning)
        });
        let parts = SharedPart::ALL.map(|part| {
            let preset = preset.clone();
            Checkbox::new(SharedString::from(format!("{part:?}-{index}")))
                .checked(preset.parts.contains(&part))
                .label(texts.shared_part(part))
                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                    let mut preset = preset.clone();
                    preset.parts.retain(|it| *it != part);
                    if *on {
                        preset.parts.push(part);
                    }
                    this.save_preset(preset, cx);
                }))
        });
        let name = preset.name.clone();
        let deleted_name = name.clone();
        let delete = ui::on_agreed(cx, move |this: &mut Self, _, cx| {
            let forb = this.store.read(cx).forb.clone();
            let name = deleted_name.clone();
            this.change_list(async move { forb.delete_preset(&name).await }, cx);
        });
        let menu = ui::more_menu(
            ("preset-menu", index),
            Some(&preset.name),
            cx,
            move |menu, _, _| {
                let (delete, names) = (delete.clone(), [name.clone()]);
                menu.item(
                    ui::item(texts.common.move_to_trash, move |window, cx| {
                        ui::ask_to_trash(&names, delete.clone(), window, cx);
                    })
                    .danger(),
                )
            },
        );
        div()
            .py(px(14.))
            .border_t_1()
            .border_color(look(cx).hairline)
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                widgets::row(cx)
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(full_text(preset.name.clone())))
                            .child(widgets::note(users, cx).truncate()),
                    )
                    .child(menu),
            )
            .child(
                widgets::row(cx)
                    .flex_wrap()
                    .gap_x(px(18.))
                    .gap_y(px(8.))
                    .children(parts),
            )
            .children(warning)
    }

    /// The options that new instances get.
    fn defaults(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.has_defaults {
            return None;
        }
        let texts = texts(cx);
        let folder = self.store.read(cx).forb.defaults_folder();
        let open = Button::new("open-defaults")
            .small()
            .label(texts.common.open_folder)
            .on_click(move |_, _, cx| cx.open_with_system(&folder));
        let remove = Button::new("remove-defaults")
            .small()
            .label(texts.common.remove)
            .on_click(cx.listener(|_, _, window, cx| {
                let names = [texts.settings.own_defaults.to_owned()];
                let work = ui::on_agreed(cx, |this: &mut Self, _, cx| {
                    let forb = this.store.read(cx).forb.clone();
                    this.change_list(async move { forb.remove_defaults().await }, cx);
                });
                ui::ask_to_trash(&names, work, window, cx);
            }));
        let buttons = widgets::row(cx).gap(px(4.)).child(open).child(remove);
        Some(widgets::setting(
            texts.settings.own_defaults_on,
            None,
            buttons,
            cx,
        ))
    }

    /// The starter kits, with a button that deletes each.
    fn kits(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let texts = texts(cx);
        self.kits
            .iter()
            .enumerate()
            .map(|(index, kit)| {
                let name = kit.name.clone();
                let remove = widgets::close_button(("remove-kit", index), texts.common.remove)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let removed = name.clone();
                        let work = ui::on_agreed(cx, move |this: &mut Self, _, cx| {
                            let forb = this.store.read(cx).forb.clone();
                            let name = removed.clone();
                            this.change_list(async move { forb.delete_kit(&name).await }, cx);
                        });
                        ui::ask_to_remove(&name, work, window, cx);
                    }));
                let projects = kit.projects().join(", ");
                let projects =
                    (!projects.is_empty()).then(|| widgets::note(projects, cx).truncate());
                widgets::row(cx)
                    .gap(px(12.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(look(cx).hairline)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(full_text(kit.name.clone())))
                            .children(projects),
                    )
                    .child(remove)
            })
            .collect()
    }

    /// Changes something of the player's, then reads all of it again.
    fn change_list(
        &self,
        work: impl Future<Output = ForbResult<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        ui::run(cx, work, |this, result, cx| {
            this.read_lists(cx);
            if let Err(error) = result {
                ui::show_problem(error, cx);
            }
        })
        .detach();
    }

    /// A button that does something with the instance that the player chooses.
    fn choose_instance(
        &self,
        id: &'static str,
        work: fn(&InstanceId, &mut Window, &mut App),
        cx: &App,
    ) -> Option<Div> {
        let instances = self.store.read(cx).sorted().into_iter();
        let instances: Vec<_> = instances
            .map(|it| (it.id.clone(), it.name.clone()))
            .collect();
        if instances.is_empty() {
            return None;
        }
        let button = Button::new(id)
            .label(texts(cx).settings.from_instance)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(320.));
                instances.iter().fold(menu, |menu, (instance, name)| {
                    menu.item(ui::asking_item(name.clone(), instance, work))
                })
            });
        Some(div().child(widgets::row(cx).pt(px(4.)).child(button)))
    }

    /// The sections with presets, starter kits and defaults.
    pub(super) fn presets_part(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let new = Button::new("new-preset")
            .label(texts.settings.new_preset)
            .on_click(cx.listener(|_, _, window, cx| {
                let view = cx.weak_entity();
                ui::ask_text(
                    texts.settings.new_preset,
                    None,
                    "",
                    texts.common.create,
                    move |name, _, cx| {
                        let _ = view.update(cx, |this: &mut Self, cx| {
                            let parts = vec![SharedPart::Options, SharedPart::Servers];
                            let forb = this.store.read(cx).forb.clone();
                            let preset = Preset { name, parts };
                            this.change_list(async move { forb.create_preset(&preset).await }, cx);
                        });
                    },
                    window,
                    cx,
                );
            }));
        let presets: Vec<_> = self
            .presets
            .clone()
            .iter()
            .enumerate()
            .map(|(index, it)| self.preset(index, it, cx))
            .collect();
        let new = div().child(widgets::row(cx).pt(px(4.)).child(new));
        let presets = presets.into_iter().chain([new]);
        let sections = &self.sections;
        let mut kits = self.kits(cx);
        kits.extend(self.choose_instance("kit-from", ask_for_kit, cx));
        let defaults = self.defaults(cx).into_iter();
        let defaults = defaults.chain(self.choose_instance(
            "defaults-from",
            |id, _, cx| use_options(id, cx),
            cx,
        ));
        in_order([
            sections.explained_section(
                texts.settings.presets,
                texts.settings.presets_hint,
                presets,
                cx,
            ),
            sections.explained_section(
                texts.settings.starter_kits,
                texts.settings.kits_hint,
                kits,
                cx,
            ),
            sections.explained_section(
                texts.settings.own_defaults,
                texts.settings.defaults_hint,
                defaults,
                cx,
            ),
        ])
    }
}
