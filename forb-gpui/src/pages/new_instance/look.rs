//! What the new instance is going to look like, with what changes that.

use forb_core::{Daylight, Flower, Frame, Instance, WindowShape, one_flower};
use gpui_kit::{
    assets,
    component::{Icon, IconName, Selectable, Sizable, button::Button, tooltip::Tooltip},
    prelude::FluentBuilder,
    *,
};

use super::NewInstancePage;
use crate::pages::home::{CARD, FLOWERS, PICTURE};
use crate::{
    full_text::full_text,
    pictures,
    texts::texts,
    theme::{RADIUS, at_least, look, text_size},
    ui::{self},
    widgets::{self, FrameLook},
};

/// How wide the card with the window is.
const PREVIEW: f32 = 506.;
/// How big the flower box on that card is, which is a little wider than the window.
const PREVIEW_FLOWERS: (f32, f32) = (488., 72.);
/// What a picture of the window depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Drawn {
    frame: Frame,
    is_dark: bool,
    is_big: bool,
}

impl NewInstancePage {
    /// What the picture of the window depends on now.
    pub(super) fn drawn(&self, cx: &App) -> Drawn {
        Drawn {
            frame: self.frame,
            is_dark: look(cx).dark,
            is_big: self.shows_look,
        }
    }

    /// The name that the instance gets.
    fn shown_name(&self, cx: &App) -> String {
        if let Some(creating) = &self.store.read(cx).making.creating {
            return creating.name.clone();
        }
        ui::typed(&self.name, cx)
            .or_else(|| self.version.as_deref().map(Instance::default_name))
            .unwrap_or_default()
    }

    /// The instance like on Home, where a click opens what changes its look.
    pub(super) fn small_card(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let frame = FrameLook::quiet(self.frame, cx);
        let picture = self.pictures.get(&self.drawn(cx)).map(|picture| {
            img(picture.clone())
                .absolute()
                .top(PICTURE.origin.y)
                .left(PICTURE.origin.x)
                .w(PICTURE.size.width)
                .h(PICTURE.size.height)
        });
        let flowers = widgets::flowers_of(self.flower, None, 0, FLOWERS, cx)
            .absolute()
            .top(px(152.))
            .left(px(8.));
        let version_id = self.version.as_deref().unwrap_or_default();
        let version = match self.loader {
            Some(loader) => format!("{loader} · {version_id}"),
            None => version_id.to_owned(),
        };
        let text = div()
            .flex_1()
            .min_w_0()
            .child(widgets::heading(17., self.shown_name(cx)).truncate())
            .child(
                div()
                    .truncate()
                    .text_size(text_size(12.))
                    .text_color(frame.quiet)
                    .child(full_text(version)),
            );
        let icon = Icon::new(assets::IconName::Palette).with_size(px(18.));
        let bottom = widgets::row(cx)
            .absolute()
            .left_0()
            .top(px(222.))
            .w_full()
            .h(at_least(px(74.)))
            .px(px(18.))
            .gap(px(8.))
            .child(text)
            .child(icon.text_color(frame.text));
        let name = texts(cx).common.window_look;
        div()
            .id("show-look")
            .flex_none()
            .w(CARD.width)
            .h(CARD.height + at_least(px(74.)) - px(74.))
            .cursor_pointer()
            .tab_index(0)
            .role(Role::Button)
            .aria_label(name)
            .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shows_look = true;
                cx.notify();
            }))
            .child(
                widgets::stepped(frame.color, widgets::STEP)
                    .size_full()
                    .text_color(frame.text)
                    .children(picture)
                    .child(flowers)
                    .child(bottom),
            )
    }

    /// How the instance is going to look, with buttons to change that.
    pub(super) fn preview(&self, cx: &mut Context<Self>) -> Div {
        let texts = texts(cx);
        let frame = FrameLook::quiet(self.frame, cx);
        let picture = self.pictures.get(&self.drawn(cx));
        let picture = picture.map(|picture| {
            img(picture.clone())
                .absolute()
                .top(px(17.))
                .left(px(17.))
                .w(px(472.))
                .h(px(400.))
        });
        let flowers = widgets::flowers_of(self.flower, None, 0, PREVIEW_FLOWERS, cx)
            .absolute()
            .top(px(360.))
            .left(px((PREVIEW - PREVIEW_FLOWERS.0) / 2.));
        let name = self.shown_name(cx);
        let (frame_buttons, flower_buttons) = (self.frame_buttons(cx), self.flower_buttons(cx));
        let choices = |name: &'static str, buttons: Vec<Button>| {
            widgets::row(cx)
                .h(px(48.))
                .child(
                    div()
                        .w(px(70.))
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(widgets::row(cx).gap(px(10.)).children(buttons))
        };
        widgets::stepped(frame.color, widgets::STEP)
            .flex_none()
            .w(px(PREVIEW))
            .pt(px(446.))
            .pb(px(28.))
            .px(px(30.))
            .text_color(frame.text)
            .children(picture)
            .child(flowers)
            .child(
                widgets::row(cx)
                    .gap(px(10.))
                    .child(widgets::heading(26., name).flex_1().min_w_0().truncate())
                    .child(
                        widgets::icon_button(
                            "hide-look",
                            IconName::Close,
                            texts.common.close,
                            px(34.),
                        )
                        .bg(look(cx).panel)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.shows_look = false;
                            cx.notify();
                        })),
                    ),
            )
            .when(self.store.read(cx).making.creating.is_none(), |it| {
                it.child(choices(texts.common.frame, frame_buttons))
                    .child(choices(texts.common.flower, flower_buttons))
            })
    }

    /// A button for each colour of the frame.
    fn frame_buttons(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let texts = texts(cx);
        let buttons = Frame::ALL.into_iter().map(|frame| {
            let color = look(cx).frame(frame);
            let choose = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.frame = frame;
                this.draw(cx);
            });
            let is_chosen = frame == self.frame;
            swatch(
                ("frame", frame as usize),
                texts.frame_color(frame),
                is_chosen,
                cx,
            )
            .bg(color)
            .on_click(choose)
        });
        buttons.collect()
    }

    /// A button for each kind of flower.
    fn flower_buttons(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let texts = texts(cx);
        let buttons = Flower::ALL.into_iter().map(|flower| {
            let choose = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.flower = flower;
                cx.notify();
            });
            let is_chosen = flower == self.flower;
            // Six parts are the side, and the flower leans to the left.
            let petals = one_flower(flower, 4., &look(cx).flower_box);
            let drawn = widgets::blocks(petals).size(px(24.)).ml(px(4.));
            swatch(
                ("flower", flower as usize),
                texts.flower_color(flower),
                is_chosen,
                cx,
            )
            .bg(look(cx).card)
            .child(drawn)
            .on_click(choose)
        });
        buttons.collect()
    }

    /// Draws the window in the chosen frame, unless it's there already.
    pub(super) fn draw(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let key = self.drawn(cx);
        // Starting it again would cancel it, and the page is shown again many times until it's done.
        let is_drawing = self.drawing.as_ref().is_some_and(|(it, _)| *it == key);
        if is_drawing || self.pictures.contains_key(&key) {
            return;
        }
        let light = Daylight::of_theme(key.is_dark);
        let shape = if key.is_big {
            WindowShape::New
        } else {
            WindowShape::Card
        };
        let forb = self.store.read(cx).forb.clone();
        let draw = async move { pictures::drawn(forb.new_window(shape, key.frame, light).await) };
        let task = ui::run(cx, draw, move |this, picture, _| {
            this.pictures.extend(picture.map(|it| (key, it)));
        });
        self.drawing = Some((key, task));
    }
}

/// A square button for a colour or flower.
fn swatch(id: (&'static str, usize), name: &'static str, is_chosen: bool, cx: &App) -> Button {
    let look = look(cx);
    let ring = |color, width| BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset: false,
    };
    Button::new(id)
        .size(px(36.))
        .p_0()
        .border_0()
        .rounded(RADIUS)
        .selected(is_chosen)
        .tooltip(name)
        .accessibility_label(name)
        .when(is_chosen, |it| {
            it.shadow(vec![ring(look.accent, 4.), ring(look.panel, 2.)])
        })
}
