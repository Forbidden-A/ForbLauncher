//! How Forb looks: the background, texts, and what's on Home.

use forb_core::{Appearance, Background, Language};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{
        menu::DropdownMenu,
        slider::{Slider, SliderState},
        switch::Switch,
    },
    *,
};

use super::{SettingsPage, change_settings};
use crate::{
    store::Store,
    texts::{self, texts},
    theme::{self, at_least},
    ui::{self, Wanted},
    widgets,
};

/// The smallest and the largest size of texts, in percent.
pub(super) const TEXT_SIZES: (f32, f32) = (80., 150.);

impl SettingsPage {
    /// What the player can choose for the background.
    fn background(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let chosen = self.store.read(cx).settings.appearance.background.clone();
        let chosen = chosen.unwrap_or_default();
        let name = match &chosen {
            Background::Newest => texts.common.newest_screenshot.to_owned(),
            Background::Gradient => texts.settings.gradient.to_owned(),
            Background::Picture(path) => {
                let name = path.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
        };
        let menu = widgets::dropdown("background", name, MENU, cx);
        let menu = menu.dropdown_menu(move |menu, _, _| {
            let set = |background: Background| {
                move |_: &mut Window, cx: &mut App| {
                    let background = background.clone();
                    change_settings(cx, |it| it.appearance.background = Some(background));
                }
            };
            let item = |name, background: Background| {
                let is_chosen = chosen == background;
                ui::item(name, set(background)).checked(is_chosen)
            };
            let own = ui::item(texts.common.own_picture, |_, cx| choose_background(cx));
            menu.item(item(texts.settings.gradient, Background::Gradient))
                .item(item(texts.common.newest_screenshot, Background::Newest))
                .item(own.checked(matches!(chosen, Background::Picture(_))))
        });
        widgets::setting(texts.settings.background, None, menu, cx)
    }

    /// The menu with the languages.
    fn languages(&self, cx: &App) -> Div {
        let chosen = self.store.read(cx).settings.appearance.language;
        let default_name = texts(cx).settings.as_the_system;
        let name = move |it: Option<Language>| it.map_or(default_name, texts::name_of);
        let menu = widgets::dropdown("language", name(chosen), MENU, cx);
        let menu = menu.dropdown_menu(move |menu, _, _| {
            let languages = [None].into_iter().chain(Language::ALL.map(Some));
            languages.fold(menu, |menu, language| {
                let choose = move |_: &mut Window, cx: &mut App| {
                    change_settings(cx, |it| it.appearance.language = language);
                };
                menu.item(ui::item(name(language), choose).checked(language == chosen))
            })
        });
        widgets::setting(texts(cx).settings.language, None, menu, cx)
    }

    /// The menu with the fonts.
    fn fonts(&self, cx: &App) -> Div {
        let chosen = self.store.read(cx).settings.appearance.font.clone();
        let default_name = texts(cx).settings.as_the_system;
        let name = chosen.clone().unwrap_or_else(|| default_name.into());
        let menu = widgets::dropdown("font", name, MENU, cx).dropdown_menu(move |menu, _, cx| {
            let set = |font: Option<String>| {
                move |_: &mut Window, cx: &mut App| {
                    let font = font.clone();
                    change_settings(cx, |it| it.appearance.font = font);
                }
            };
            let fonts = cx.text_system().all_font_names().into_iter();
            // The system's own ones start with a dot.
            let fonts = fonts.filter(|it| !it.starts_with('.'));
            let first = ui::item(default_name, set(None)).checked(chosen.is_none());
            fonts.fold(
                menu.max_h(MENU_HEIGHT).scrollable(true).item(first),
                |menu, font| {
                    let is_chosen = chosen.as_ref() == Some(&font);
                    let item = ui::item(font.clone(), set(Some(font)));
                    menu.item(item.checked(is_chosen))
                },
            )
        });
        widgets::setting(texts(cx).settings.font, None, menu, cx)
    }

    /// The background and motion of the window.
    pub(super) fn window_section(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let less_motion = self.store.read(cx).settings.appearance.less_motion;
        let system = theme::system_wants_less_motion();
        let less_motion = Switch::new("less-motion")
            .checked(less_motion.unwrap_or(system))
            .accessibility_label(texts.settings.less_motion)
            .on_change(move |on: &bool, _, cx| {
                let choice = (*on != system).then_some(*on);
                change_settings(cx, |it| it.appearance.less_motion = choice);
            });
        let look_settings = &self.store.read(cx).settings.appearance;
        let load = Switch::new("computer-load")
            .checked(look_settings.shows_computer_load())
            .accessibility_label(texts.settings.show_load)
            .on_change(|on: &bool, _, cx| {
                let shown = (!on).then_some(false);
                change_settings(cx, |it| it.appearance.computer_load = shown);
            });
        let rows = [
            self.background(cx),
            widgets::setting(texts.settings.less_motion, None, less_motion, cx),
            widgets::setting(texts.settings.show_load, None, load, cx),
        ];
        self.sections.section(texts.common.window, rows)
    }

    /// The language, font and size of texts.
    pub(super) fn text_section(&self, cx: &App) -> Div {
        let size = percent(texts(cx).settings.text_size, &self.text_size, cx);
        let rows = [
            self.languages(cx),
            self.fonts(cx),
            widgets::setting(texts(cx).settings.text_size, None, size, cx),
        ];
        self.sections.section(texts(cx).settings.text_part, rows)
    }

    /// What Home shows.
    pub(super) fn home_section(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let appearance = &self.store.read(cx).settings.appearance;
        let switch = |name, is_on, change: fn(&mut Appearance, Option<bool>)| {
            Switch::new(name)
                .checked(is_on)
                .accessibility_label(name)
                .on_change(move |on: &bool, _, cx| {
                    let shown = (!on).then_some(false);
                    change_settings(cx, |it| change(&mut it.appearance, shown));
                })
        };
        let flowers = switch(
            texts.settings.flowers,
            appearance.shows_flowers(),
            |it, shown| it.flowers = shown,
        );
        let playtime = switch(
            texts.settings.show_playtime,
            appearance.shows_playtime(),
            |it, shown| it.playtime = shown,
        );
        let hint = Some(texts.settings.flowers_hint.into());
        let rows = [
            widgets::setting(texts.settings.flowers, hint, flowers, cx),
            widgets::setting(texts.settings.show_playtime, None, playtime, cx),
        ];
        self.sections.section(texts.common.home, rows)
    }
}

/// Lets the player choose a picture that's behind everything.
fn choose_background(cx: &mut App) {
    Store::global(cx).update(cx, |_, cx| {
        ui::choose_one(Wanted::File, cx, |store, path, cx| {
            store.change_settings(cx, |settings| {
                settings.appearance.background = Some(Background::Picture(path));
            });
        });
    });
}

/// How wide menus and fields are.
pub(super) const MENU: Pixels = px(190.);
/// How high a long menu gets before it scrolls.
pub(super) const MENU_HEIGHT: Pixels = px(360.);

/// A slider with its value next to it.
fn percent(name: &'static str, slider: &Entity<SliderState>, cx: &App) -> impl IntoElement + use<> {
    let percent = slider.read(cx).value().end();
    widgets::row(cx)
        .gap(px(12.))
        .child(
            div()
                .w(px(130.))
                .child(Slider::new(slider).accessibility_label(name)),
        )
        .child(
            div()
                .flex_none()
                .min_w(at_least(px(44.)))
                .text_end(cx)
                .child(texts(cx).share(f64::from(percent) / 100.)),
        )
}
