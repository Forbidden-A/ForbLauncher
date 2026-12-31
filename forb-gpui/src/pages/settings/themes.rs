//! The themes to choose from, with a small picture of each.

use forb_core::{Daylight, Frame, Theme, WindowShape};
use gpui_kit::{
    component::{
        Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        menu::DropdownMenu,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    SettingsPage, change_settings,
    looks::{MENU, MENU_HEIGHT},
};
use crate::{
    full_text::full_text,
    pictures,
    store::Store,
    texts::texts,
    theme::{self, Look, RADIUS, at_least, look},
    ui::{self, Wanted, on_store},
    widgets,
};

/// How big the picture of a theme is.
const THEME: Size<Pixels> = size(px(160.), px(96.));
/// The corners of that picture.
const CORNER: Pixels = RADIUS;
/// How wide the line around the chosen theme is.
const RING: Pixels = px(3.);
/// The frame of the window in the picture of a theme.
const FRAME: Frame = Frame::Mint;

impl SettingsPage {
    /// Draws the small windows that show what a theme looks like.
    pub(super) fn draw_themes(&self, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let draw = async move {
            let mut pictures = Vec::new();
            for light in [Daylight::Day, Daylight::Night] {
                let drawing = forb.new_window(WindowShape::Card, FRAME, light).await;
                pictures.extend(pictures::drawn(drawing).map(|it| (light, it)));
            }
            pictures
        };
        ui::run(cx, draw, |this, pictures, _| this.pictures.extend(pictures)).detach();
    }

    /// The title above the themes, with what can be done with own ones.
    fn theme_title(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let appearance = &self.store.read(cx).settings.appearance;
        let own = match theme::shown(appearance, cx) {
            Theme::Own(name) => Some(name.clone()),
            _ => None,
        };
        let button = |id: &'static str, label| Button::new(id).ghost().small().label(label);
        let path = own
            .as_ref()
            .map(|it| self.store.read(cx).forb.theme_path(it));
        let edit = path.and_then(Result::ok).map(|path| {
            button("edit-theme", texts.common.edit)
                .on_click(move |_, _, cx| ui::open_text(path.clone(), cx))
        });
        let export = own.map(|name| {
            button("export-theme", texts.common.export).on_click(on_store(move |store, cx| {
                store.export_theme(name.clone(), cx);
            }))
        });
        let import = button("import-theme", texts.common.import).on_click(on_store(|_, cx| {
            ui::choose_one(Wanted::File, cx, Store::import_theme);
        }));
        widgets::row(cx)
            .h(px(28.))
            .gap(px(8.))
            .child(widgets::subtitle(texts.settings.theme))
            .children(edit)
            .children(export)
            .child(import)
    }

    /// The themes to choose from, and what can be done with own ones.
    pub(super) fn themes(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let appearance = &self.store.read(cx).settings.appearance;
        let chosen = appearance.theme.clone().unwrap_or(theme::DEFAULT_THEME);
        let system = [false, true].map(|is_dark| {
            let theme = appearance.system_theme(is_dark);
            self.look_of(theme).unwrap_or(look(cx))
        });
        let shown = theme::shown(appearance, cx).clone();
        let every = self.every_theme();
        let count = every.len();
        let (mut others, mut light, mut dark) = (Vec::new(), Vec::new(), Vec::new());
        for (index, theme) in every.into_iter().enumerate() {
            let name = name_of(&theme, cx);
            let look = self.look_of(&theme);
            let picture = match &look {
                Some(look) => self.preview(look, look),
                None => self.preview(&system[0], &system[1]),
            };
            let is_chosen = theme == chosen;
            // A second click stops following the system.
            let next = if is_chosen && theme == Theme::System {
                shown.clone()
            } else {
                theme
            };
            let choose = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let theme = next.clone();
                change_settings(cx, |it| it.appearance.theme = Some(theme));
            };
            let button = theme_button(index, name, picture, is_chosen, cx).on_click(choose);
            match look {
                Some(look) if look.dark => dark.push(button),
                Some(_) => light.push(button),
                None => others.push(button),
            }
        }
        let new_theme = new_theme_button(count, cx);
        let follows_system = chosen == Theme::System;
        let system = follows_system.then(|| {
            div()
                .pt(px(10.))
                .child(self.system_theme(false, cx))
                .child(self.system_theme(true, cx))
        });
        let groups = (!follows_system).then(|| {
            div()
                .child(self.theme_group(false, light, cx))
                .child(self.theme_group(true, dark, cx))
        });
        let content = div()
            .child(self.theme_title(cx).mb(px(10.)))
            .child(tiles(others, cx).child(new_theme))
            .children(system)
            .children(groups);
        self.sections.mark(texts.settings.theme, content)
    }

    /// The light or dark themes, where a click on the title hides or shows them.
    fn theme_group(
        &self,
        is_dark: bool,
        themes: Vec<Stateful<Div>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let texts = texts(cx);
        let (id, name) = if is_dark {
            ("dark-themes", texts.settings.theme_dark)
        } else {
            ("light-themes", texts.settings.theme_light)
        };
        let is_closed = self.closed_themes.contains(&is_dark);
        let title = widgets::row(cx)
            .id(id)
            .h(at_least(px(32.)))
            .gap(px(8.))
            .cursor_pointer()
            .child(widgets::group_arrow(is_closed, cx).with_size(px(16.)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .child(div().flex_1().h(px(1.)).bg(look(cx).hairline))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.closed_themes.remove(&is_dark) {
                    this.closed_themes.insert(is_dark);
                }
                cx.notify();
            }));
        div()
            .mt(px(10.))
            .child(widgets::pressable(title, name, cx).aria_expanded(!is_closed))
            .when(!is_closed, |it| it.child(tiles(themes, cx).mt(px(6.))))
    }

    /// The themes of Forb and the player's own ones.
    fn every_theme(&self) -> Vec<Theme> {
        let names = self.own_themes.iter().map(|it| &it.0);
        let is_free = |it: &Theme| !names.clone().any(|name| it.gives_way_to(name));
        let forbs = Theme::ALL.into_iter().filter(is_free);
        forbs
            .chain(names.clone().cloned().map(Theme::Own))
            .collect()
    }

    /// The colours of a theme, or `None` for the system's and a file that's gone.
    fn look_of(&self, theme: &Theme) -> Option<Look> {
        let Theme::Own(name) = theme else {
            return Look::fixed(theme);
        };
        self.own_look(name)
    }

    /// The colours of one of the player's own themes.
    pub(super) fn own_look(&self, name: &str) -> Option<Look> {
        let mut own = self.own_themes.iter();
        own.find(|it| it.0 == name).map(|it| it.1)
    }

    /// Chooses the theme while the system is dark or light.
    fn system_theme(&self, is_dark: bool, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let (id, title) = if is_dark {
            ("dark-theme", texts.settings.dark_theme)
        } else {
            ("light-theme", texts.settings.light_theme)
        };
        let appearance = &self.store.read(cx).settings.appearance;
        let chosen = appearance.system_theme(is_dark).clone();
        // The system's part of the windows wouldn't fit to the others.
        let mut themes = self.every_theme();
        themes.retain(|it| self.look_of(it).is_some_and(|it| it.dark == is_dark));
        let menu = widgets::dropdown(id, name_of(&chosen, cx), MENU, cx);
        let menu = menu.dropdown_menu(move |menu, _, cx| {
            let menu = menu.max_h(MENU_HEIGHT).scrollable(true);
            themes.iter().fold(menu, |menu, theme| {
                let is_chosen = *theme == chosen;
                let name = name_of(theme, cx);
                let theme = theme.clone();
                let choose = move |_: &mut Window, cx: &mut App| {
                    let theme = Some(theme.clone());
                    change_settings(cx, |settings| {
                        if is_dark {
                            settings.appearance.dark_theme = theme;
                        } else {
                            settings.appearance.light_theme = theme;
                        }
                    });
                };
                menu.item(ui::item(name, choose).checked(is_chosen))
            })
        });
        widgets::setting(title, None, menu, cx)
    }

    /// The picture of a theme: a window in the colours of `left`, and a card with a button in
    /// those of `right`.
    fn preview(&self, left: &Look, right: &Look) -> Div {
        let half = |look: &Look| {
            div()
                .absolute()
                .top_0()
                .w(THEME.width / 2.)
                .h_full()
                .bg(look.window)
        };
        let light = Daylight::of_theme(left.dark);
        let picture = self.pictures.get(&light).cloned();
        let frame = left.own_frame(FRAME);
        let window = div()
            .absolute()
            .top(px(14.))
            .left(px(14.))
            .w(px(60.))
            .h(px(82.))
            .bg(frame.unwrap_or(rgb(FRAME.color(left.dark)).into()))
            .children(picture.map(|picture| {
                img(picture)
                    .absolute()
                    .top(px(5.))
                    .left(px(5.))
                    .w(px(50.))
                    .h(px(58.))
            }))
            .child(
                div()
                    .absolute()
                    .top(px(62.))
                    .left(px(2.))
                    .w(px(56.))
                    .h(px(7.))
                    .bg(rgb(left.flower_box.sill[0])),
            );
        let line = |color, width| div().h(px(5.)).w(px(width)).rounded(px(2.5)).bg(color);
        let card = widgets::stepped(right.panel, px(3.))
            .absolute()
            .top(px(14.))
            .left(px(6.))
            .w(px(62.))
            .h(px(68.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(line(right.text, 26.))
            .child(line(right.quiet_text, 40.))
            .child(line(right.quiet_text, 34.))
            .child(div().h(px(12.)).w(px(28.)).rounded(px(3.)).bg(right.accent));
        div()
            .size_full()
            .child(half(left).left_0().rounded_l(CORNER).child(window))
            .child(
                half(right)
                    .left(THEME.width / 2.)
                    .rounded_r(CORNER)
                    .child(card),
            )
    }

    /// Makes a new theme from the template and opens its file.
    fn make_theme(&mut self, name: String, cx: &mut Context<Self>) {
        let forb = self.store.read(cx).forb.clone();
        let made = {
            let name = name.clone();
            async move { forb.make_theme(&name, theme::TEMPLATE.into()).await }
        };
        ui::run(cx, made, |this, made, cx| match made {
            Ok(path) => {
                this.read_lists(cx);
                change_settings(cx, |it| it.appearance.theme = Some(Theme::Own(name)));
                ui::open_text(path, cx);
            }
            Err(error) => ui::show_problem(error, cx),
        })
        .detach();
    }
}

/// The button after the last theme that makes a new one.
fn new_theme_button(index: usize, cx: &mut Context<SettingsPage>) -> Stateful<Div> {
    let texts = texts(cx);
    let look = look(cx);
    let plus = Icon::new(IconName::Plus).with_size(px(22.));
    let plus = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(CORNER)
        .bg(look.card)
        .child(plus);
    theme_button(index, texts.settings.new_theme.into(), plus, false, cx).on_click(cx.listener(
        |_, _, window, cx| {
            let view = cx.weak_entity();
            ui::ask_text(
                texts.settings.new_theme,
                Some(texts.settings.new_theme_hint.into()),
                "",
                texts.common.create,
                move |name, _, cx| {
                    let _ =
                        view.update(cx, |this: &mut SettingsPage, cx| this.make_theme(name, cx));
                },
                window,
                cx,
            );
        },
    ))
}

/// The name of a theme.
pub(super) fn name_of(theme: &Theme, cx: &App) -> SharedString {
    let texts = texts(cx);
    match theme {
        Theme::Light => texts.settings.theme_light.into(),
        Theme::Dark => texts.settings.theme_dark.into(),
        Theme::System => texts.settings.as_the_system.into(),
        Theme::Ocean => texts.settings.theme_ocean.into(),
        Theme::Lavender => texts.settings.theme_lavender.into(),
        Theme::Cherry => texts.settings.theme_cherry.into(),
        Theme::Honey => texts.settings.theme_honey.into(),
        Theme::Alucard => texts.settings.theme_alucard.into(),
        Theme::CatppuccinLatte => texts.settings.theme_catppuccin_latte.into(),
        Theme::CatppuccinFrappe => texts.settings.theme_catppuccin_frappe.into(),
        Theme::CatppuccinMacchiato => texts.settings.theme_catppuccin_macchiato.into(),
        Theme::CatppuccinMocha => texts.settings.theme_catppuccin_mocha.into(),
        Theme::Dracula => texts.settings.theme_dracula.into(),
        Theme::EverforestDark => texts.settings.theme_everforest_dark.into(),
        Theme::EverforestLight => texts.settings.theme_everforest_light.into(),
        Theme::GruvboxDark => texts.settings.theme_gruvbox_dark.into(),
        Theme::GruvboxLight => texts.settings.theme_gruvbox_light.into(),
        Theme::Nord => texts.settings.theme_nord.into(),
        Theme::RosePine => texts.settings.theme_rose_pine.into(),
        Theme::RosePineDawn => texts.settings.theme_rose_pine_dawn.into(),
        Theme::TokyoNight => texts.settings.theme_tokyo_night.into(),
        Theme::Own(name) => SharedString::from(name),
    }
}

/// The pictures of `themes` in rows.
fn tiles(themes: Vec<Stateful<Div>>, cx: &App) -> Div {
    widgets::row(cx)
        .flex_wrap()
        .mx(-RING)
        .gap(px(16.) - RING * 2.)
        .children(themes)
}

/// A theme with its picture and name.
fn theme_button(
    index: usize,
    name: SharedString,
    picture: Div,
    is_chosen: bool,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let picture = div()
        .relative()
        .w(THEME.width)
        .h(THEME.height)
        .child(picture);
    let frame = div()
        .p(RING)
        .rounded(CORNER + RING)
        .when(is_chosen, |it| it.bg(look.accent))
        .child(picture);
    let check = is_chosen.then(|| Icon::new(IconName::Check).with_size(px(15.)));
    let label = widgets::row(cx)
        .w_full()
        .px(RING)
        .h(px(24.))
        .gap(px(6.))
        .font_weight(FontWeight::SEMIBOLD)
        .children(check)
        .child(div().min_w_0().truncate().child(full_text(name.clone())));
    div()
        .id(("theme", index))
        .tab_index(0)
        .role(Role::Button)
        .aria_label(name)
        .aria_selected(is_chosen)
        .cursor_pointer()
        .w(THEME.width + RING * 2.)
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(frame)
        .child(label)
}
