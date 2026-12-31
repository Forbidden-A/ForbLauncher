//! What happens around the start: window, place, commands, variables.

use forb_core::{Commands, StartIn};
use gpui_kit::{
    component::{
        ActiveTheme,
        input::{Input, InputState},
    },
    *,
};

use super::{SettingsForm, with_text};
use crate::{texts::texts, theme::look, ui, widgets};

/// Where a game can start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaceKind {
    Menu,
    World,
    Server,
}

impl SettingsForm {
    /// Takes over the typed size of the window.
    pub(super) fn read_size(&mut self, cx: &App) {
        let (width, height) = (ui::text_of(&self.width, cx), ui::text_of(&self.height, cx));
        self.settings.window.read_size(&width, &height);
    }

    /// Takes over the typed commands.
    pub(super) fn read_commands(&mut self, cx: &App) {
        self.settings.commands = Commands {
            before: ui::typed(&self.before, cx),
            wrapper: ui::typed(&self.wrapper, cx),
            after: ui::typed(&self.after, cx),
        };
    }

    /// Takes over where the game starts.
    pub(super) fn read_place(&mut self, cx: &App) {
        self.settings.start_in =
            ui::typed(&self.place, cx).and_then(|place| match self.place_kind {
                PlaceKind::Menu => None,
                PlaceKind::World => Some(StartIn::World(place)),
                PlaceKind::Server => Some(StartIn::Server(place)),
            });
    }

    /// Takes over the typed variables, and notes one that's wrong.
    pub(super) fn read_variables(&mut self, cx: &App) {
        let text = self.variables.read(cx).value();
        self.bad_variable = self.settings.read_variables(&text);
    }

    /// The field for variables.
    pub(super) fn variables(&self, cx: &App) -> impl IntoElement {
        let texts = texts(cx);
        let hint = match self.global {
            Some(_) => texts.settings.variables_of_instance,
            None => texts.settings.variables_hint,
        };
        let problem = self
            .bad_variable
            .as_ref()
            .map(|line| (texts.settings.bad_variable)(line));

        with_text(
            widgets::setting(texts.settings.variables, Some(hint.into()), div(), cx),
            &self.variables,
            problem,
            cx,
        )
    }

    /// The size of the game's window.
    pub(super) fn window(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let input = |state: &Entity<InputState>| div().w(px(84.)).child(Input::new(state));
        let size = widgets::row(cx)
            .gap(px(8.))
            .child(input(&self.width))
            .child("×")
            .child(input(&self.height));
        widgets::setting(
            texts.settings.window_size,
            Some(texts.settings.window_hint.into()),
            size,
            cx,
        )
    }

    /// Where the game starts.
    pub(super) fn start_in(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let kinds = [
            (PlaceKind::Menu, texts.settings.main_menu.into()),
            (PlaceKind::World, texts.common.one_world.into()),
            (PlaceKind::Server, texts.settings.one_server.into()),
        ];
        let choose = ui::on_choice(cx, |this: &mut Self, kind, _, cx| {
            this.place_kind = kind;
            this.read_place(cx);
            this.changed(cx);
        });
        let hint = match self.place_kind {
            PlaceKind::Menu => None,
            PlaceKind::World => Some(texts.settings.world_folder_hint.into()),
            PlaceKind::Server => Some(texts.settings.server_address_hint.into()),
        };
        let choices = widgets::choices("start-in", kinds, self.place_kind, choose, cx);
        let line = widgets::setting(texts.settings.starts_in, hint, choices, cx);
        if self.place_kind == PlaceKind::Menu {
            return line;
        }
        div()
            .border_t_1()
            .border_color(look(cx).hairline)
            .child(line.border_t_0())
            .child(div().pb(px(14.)).child(Input::new(&self.place)))
    }

    /// The fields for the player's own commands.
    pub(super) fn commands(&self, cx: &App) -> Div {
        let texts = texts(cx);
        let lines = [
            (texts.settings.command_before, &self.before),
            (texts.settings.command_wrapper, &self.wrapper),
            (texts.settings.command_after, &self.after),
        ]
        .map(|(name, input)| {
            let input = div()
                .text_left()
                .font_family(cx.theme().mono_font_family.clone())
                .child(Input::new(input));
            widgets::field(name, input)
        });
        div()
            .py(px(14.))
            .border_t_1()
            .border_color(look(cx).hairline)
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(texts.settings.commands),
                    )
                    .child(widgets::hint(texts.settings.commands_hint, cx)),
            )
            .children(lines)
    }
}
