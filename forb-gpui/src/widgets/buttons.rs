//! Buttons, fields and choices.

use std::iter;

use forb_core::{IncludedVersions, LoaderKind};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputState},
        slider::{Slider, SliderState},
    },
    prelude::FluentBuilder,
    *,
};

use super::{row, tooltip};
use crate::{
    full_text::full_text,
    texts::texts,
    theme::{RADIUS, at_least, look},
};

/// The lower edge of a button that stands out.
const EDGE: Pixels = px(5.);

/// How high fields and menus are.
pub(crate) const CONTROL_HEIGHT: Pixels = px(36.);

/// Lets the keyboard reach and press a `part` that can be clicked.
pub(crate) fn pressable(
    part: Stateful<Div>,
    name: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let ring = look(cx).green;
    part.tab_index(0)
        .role(Role::Button)
        .aria_label(name)
        .rounded(RADIUS)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(move |it| it.border_color(ring))
}

/// The look of a button that offers something good.
pub(crate) fn quiet_accent(cx: &App) -> ButtonCustomVariant {
    let look = look(cx);
    // Of this colour, only a fifth shows until the pointer is on it.
    ButtonCustomVariant::new(cx)
        .color(look.green)
        .hover(look.green.opacity(0.4))
        .active(look.green.opacity(0.5))
        .foreground(look.text)
}

/// The colours of a button that looks like a block.
#[derive(Clone, Copy)]
pub(crate) struct Chunk {
    pub(crate) face: Hsla,
    pub(crate) hovered: Hsla,
    pub(crate) edge: Hsla,
    pub(crate) text: Hsla,
}

impl Chunk {
    /// The main button of a page.
    pub(crate) fn accent(cx: &App) -> Self {
        let look = look(cx);
        Self {
            face: look.accent,
            hovered: look.accent_hover,
            edge: look.accent_edge,
            text: look.on_accent,
        }
    }

    /// A button that can't be pressed now.
    fn off(cx: &App) -> Self {
        let look = look(cx);
        Self {
            face: look.card,
            hovered: look.card,
            edge: look.card,
            text: look.quiet_text,
        }
    }

    /// These colours for a button of the window library.
    pub(crate) fn variant(self, cx: &App) -> ButtonCustomVariant {
        ButtonCustomVariant::new(cx)
            .color(self.face)
            .hover(self.hovered)
            .active(self.edge)
            .foreground(self.text)
    }
}

/// `button` as a block of `height` with a darker lower edge.
pub(crate) fn chunky(button: Button, chunk: Chunk, height: Pixels, cx: &App) -> Div {
    let edge = if height > px(50.) { px(7.) } else { EDGE };
    let button = button
        .custom(chunk.variant(cx))
        .bg(chunk.face)
        // Otherwise nobody could read one that's disabled.
        .text_color(chunk.text)
        .h(height - edge)
        .rounded(RADIUS)
        .font_weight(FontWeight::SEMIBOLD);
    div()
        .flex_none()
        .h(height)
        .rounded(RADIUS)
        .bg(chunk.edge)
        .child(button)
}

/// The small × that closes or removes something, which `name` explains.
pub(crate) fn close_button(id: impl Into<ElementId>, name: &'static str) -> Button {
    explained_icon(id, IconName::Close, name).ghost().xsmall()
}

/// The button beside a block that opens a menu, with the same colours.
pub(crate) fn menu_beside(
    id: &'static str,
    name: &'static str,
    chunk: Chunk,
    height: Pixels,
    cx: &App,
) -> Button {
    Button::new(id)
        .custom(chunk.variant(cx))
        .bg(chunk.face)
        .w(px(44.))
        .h(height)
        .p_0()
        .rounded(RADIUS)
        .rounded_s(px(0.), cx)
        .icon(Icon::new(IconName::ChevronDown).with_size(px(16.)))
        .tooltip(name)
        .accessibility_label(name)
}

/// The main button of a page, like New instance and Create.
pub(crate) fn main_button(button: Button, cx: &App) -> Div {
    chunky(button.px(px(18.)), Chunk::accent(cx), px(42.), cx)
}

/// Like `main_button`, for one that can be pressed only if `can_press`.
pub(crate) fn main_button_if(can_press: bool, button: Button, cx: &App) -> Div {
    if can_press {
        return main_button(button, cx);
    }
    let button = button.disabled(true).px(px(18.));
    chunky(button, Chunk::off(cx), px(42.), cx)
}

/// A button beside `main_button`, whose label is as high as the one there.
pub(crate) fn other_button(button: Button, cx: &App) -> Div {
    let chunk = Chunk {
        text: look(cx).text,
        hovered: look(cx).selected,
        ..Chunk::off(cx)
    };
    chunky(button.px(px(18.)), chunk, px(42.), cx)
}

/// A button in the header of a page, right on the background.
pub(crate) fn header_button(button: Button, cx: &App) -> Button {
    button
        .h(px(42.))
        .px(px(16.))
        .flex_none()
        .border_0()
        .bg(look(cx).panel)
        .font_weight(FontWeight::SEMIBOLD)
}

/// A button with only an icon, which `name` explains.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    name: impl Into<SharedString>,
    side: Pixels,
) -> Button {
    explained_icon(id, icon.into().with_size(px(16.)), name)
        .size(side)
        .p_0()
        .flex_none()
        .border_0()
}

/// A button that only has an icon, explained by `name` on hover and for screen readers.
pub(crate) fn explained_icon(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    name: impl Into<SharedString>,
) -> Button {
    let name = name.into();
    Button::new(id)
        .icon(icon)
        .tooltip(name.clone())
        .accessibility_label(name)
}

/// A slider that `name` explains on hover and for screen readers.
pub(crate) fn named_slider(
    id: &'static str,
    name: &'static str,
    state: &Entity<SliderState>,
) -> Stateful<Div> {
    div()
        .id(id)
        .tooltip(tooltip(name))
        .child(Slider::new(state).accessibility_label(name))
}

/// A button that shows what's `chosen`, for a menu with everything else.
pub(crate) fn dropdown(
    id: &'static str,
    chosen: impl Into<SharedString>,
    width: Pixels,
    cx: &App,
) -> Button {
    let chosen = chosen.into();
    let name = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_start(cx)
        .font_weight(FontWeight::SEMIBOLD)
        .child(full_text(chosen.clone()));
    let arrow = Icon::new(IconName::ChevronDown).with_size(px(16.));
    Button::new(id)
        .w(at_least(width))
        .h(CONTROL_HEIGHT)
        .px(px(12.))
        .border_0()
        .accessibility_label(chosen)
        .child(row(cx).size_full().gap(px(8.)).child(name).child(arrow))
}

/// Buttons side by side that wrap, where one of them is chosen.
pub(crate) fn choices<T: Clone + PartialEq + 'static>(
    id: &'static str,
    choices: impl IntoIterator<Item = (T, SharedString)>,
    chosen: T,
    choose: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let look = look(cx);
    let buttons = choices
        .into_iter()
        .enumerate()
        .map(|(index, (value, name))| {
            let choose = choose.clone();
            let is_chosen = value == chosen;
            Button::new((id, index))
                .ghost()
                .h(px(28.))
                .px(px(12.))
                .rounded(px(5.))
                .font_weight(FontWeight::SEMIBOLD)
                .label(name)
                .selected(is_chosen)
                .when(is_chosen, |it| {
                    it.bg(look.accent).text_color(look.on_accent)
                })
                .on_click(move |_, window, cx| choose(value.clone(), window, cx))
        });
    row(cx).flex_none().child(
        row(cx)
            .flex_wrap()
            .p(px(4.))
            .gap(px(2.))
            .rounded(RADIUS)
            .bg(look.card)
            .children(buttons),
    )
}

/// Whether something is left to Forb, or chosen by the player.
pub(crate) fn automatic_or_own(
    id: &'static str,
    is_own: bool,
    choose: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let texts = texts(cx);
    let kinds = [
        (false, texts.common.automatic.into()),
        (true, texts.common.own_java.into()),
    ];
    choices(id, kinds, is_own, choose, cx)
}

/// The field for a search, in a box with the colour `background`.
pub(crate) fn search_field(input: &Entity<InputState>, background: Hsla, cx: &App) -> Div {
    let icon = Icon::new(IconName::Search)
        .with_size(px(16.))
        .text_color(cx.theme().muted_foreground);
    row(cx).px(px(4.)).rounded(RADIUS).bg(background).child(
        Input::new(input)
            .appearance(false)
            .cleanable(true)
            .prefix(icon),
    )
}

/// Every mod loader to choose from, or none.
pub(crate) fn loaders(
    id: &'static str,
    chosen: Option<LoaderKind>,
    choose: impl Fn(Option<LoaderKind>, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let kinds = LoaderKind::ALL.map(|it| (Some(it), it.to_string().into()));
    let none = (None, texts(cx).window.no_loader.into());
    choices(id, iter::once(none).chain(kinds), chosen, choose, cx)
}

/// Boxes for what a list of versions has besides the releases.
pub(crate) fn included_versions(
    chosen: IncludedVersions,
    choose: impl Fn(IncludedVersions, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let texts = texts(cx);
    let checkbox = |name, is_on, change: fn(&mut IncludedVersions, bool)| {
        let choose = choose.clone();
        Checkbox::new(name)
            .label(name)
            .checked(is_on)
            .on_change(move |on: &bool, window, cx| {
                let mut chosen = chosen;
                change(&mut chosen, *on);
                choose(chosen, window, cx);
            })
    };
    row(cx)
        .flex_wrap()
        .gap(px(12.))
        .child(
            div()
                // Like the checkboxes, also in a dialog.
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(texts.window.include),
        )
        .child(checkbox(
            texts.window.snapshots,
            chosen.snapshots,
            |it, on| it.snapshots = on,
        ))
        .child(checkbox(texts.window.betas, chosen.betas, |it, on| {
            it.betas = on
        }))
        .child(checkbox(texts.window.alphas, chosen.alphas, |it, on| {
            it.alphas = on
        }))
}
