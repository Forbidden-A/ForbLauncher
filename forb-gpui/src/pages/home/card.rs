//! An instance as a window with a flower box, or as a row.

use std::time::Duration;

use forb_core::{Day, Instance, PlayState};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{IconName, Sizable, button::Button, menu::ContextMenuExt, tooltip::Tooltip},
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::full_text,
    pages::instance::menus::instance_menu,
    store::{Page, Place, Store, how_it_failed},
    texts::texts,
    theme::{at_least, look, text_size},
    ui::{self, on_store},
    widgets::{self, Chunk, FrameLook},
};

/// How big a card is.
pub(in crate::pages) const CARD: Size<Pixels> = size(px(228.), px(306.));
/// The name and the facts below the picture.
const BOTTOM: Pixels = px(78.);
/// Where the picture is in the card, and how big it is.
pub(in crate::pages) const PICTURE: Bounds<Pixels> = Bounds {
    origin: point(px(10.), px(10.)),
    size: size(px(208.), px(204.)),
};
/// How big the flower box is, which is a little wider than the picture.
pub(in crate::pages) const FLOWERS: (f32, f32) = (212., 72.);

/// An instance as a window, where the one that was played last (`is_last`) has the main button.
pub(super) fn card(
    index: usize,
    instance: &Instance,
    is_last: bool,
    store: &Store,
    cx: &App,
) -> AnyElement {
    let state = store.play_state(&instance.id);
    let frame = FrameLook::of(instance, state, cx);
    let picture = store.window(&instance.id, Place::Card).map(|picture| {
        img(picture)
            .absolute()
            .left(PICTURE.origin.x)
            .top(PICTURE.origin.y)
            .w(PICTURE.size.width)
            .h(PICTURE.size.height)
    });
    let chunk = if is_last && !frame.is_lit {
        Chunk::accent(cx)
    } else {
        frame.button
    };
    let bottom = widgets::row(cx)
        .absolute()
        .left_0()
        .top(px(222.))
        .w_full()
        .h(at_least(BOTTOM))
        .ps(px(20.), cx)
        .pe(px(16.), cx)
        .gap(px(3.))
        .child(card_text(index, instance, &frame, store, cx))
        .child(play(index, instance, state, Some(chunk), cx));
    let flowers = div()
        .absolute()
        .left(px(8.))
        .top(px(152.))
        .child(widgets::flowers(
            instance,
            instance.card_flowers(),
            FLOWERS,
            cx,
        ));
    let glow = frame.is_lit.then(|| widgets::glow(px(12.), cx));

    let menu_id = instance.id.clone();
    widgets::pressable(div().id(("card", index)), &instance.name, cx)
        .relative()
        .flex_none()
        .w(CARD.width)
        .h(CARD.height + at_least(BOTTOM) - BOTTOM)
        .cursor_pointer()
        .on_click(ui::open(Page::Instance(instance.id.clone())))
        .children(glow)
        .child(
            widgets::stepped(frame.color, widgets::STEP)
                .size_full()
                .children(picture)
                .child(flowers)
                .child(bottom),
        )
        .context_menu(move |menu, window, cx| instance_menu(menu, &menu_id, window, cx))
        .into_any_element()
}

/// The name, the version and the facts on a card, or how the last game failed.
fn card_text(index: usize, instance: &Instance, frame: &FrameLook, store: &Store, cx: &App) -> Div {
    let failed = store.failed(&instance.id);
    let facts = match failed {
        Some(ended) => vec![how_it_failed(ended, texts(cx)).to_owned()],
        // There's no space for minutes next to the button.
        None => widgets::played(
            instance,
            whole_hours(instance.time_played),
            store.play_state(&instance.id),
            cx,
        ),
    };
    let last = last_played(instance, cx);
    div()
        .flex_1()
        .min_w_0()
        .child(
            widgets::heading(17., instance.name.clone())
                .truncate()
                .text_color(frame.text),
        )
        .child(
            div()
                .truncate()
                .text_size(text_size(12.))
                .text_color(frame.quiet)
                .child(full_text(widgets::version_beside_name(instance))),
        )
        .child(
            widgets::facts(facts, cx)
                .gap(px(3.))
                .text_color(frame.quiet)
                .when(failed.is_some(), |it| {
                    it.font_weight(FontWeight::SEMIBOLD)
                        .text_color(if look(cx).dark {
                            look(cx).coral
                        } else {
                            rgb(0x8f1d14).into()
                        })
                })
                .id(("card-facts", index))
                .when_some(last, |it, last| {
                    it.tooltip(move |window, cx| Tooltip::new(last.clone()).build(window, cx))
                }),
        )
}

/// An instance in the list, which can replace the cards.
pub(super) fn row(
    index: usize,
    instance: &Instance,
    is_last: bool,
    store: &Store,
    cx: &App,
) -> AnyElement {
    let state = store.play_state(&instance.id);
    let failed = store.failed(&instance.id);
    let facts = match failed {
        Some(ended) => vec![how_it_failed(ended, texts(cx)).to_owned()],
        None => widgets::played(instance, instance.time_played, state, cx),
    };
    let last = last_played(instance, cx);
    let facts = widgets::facts(facts, cx)
        .flex_none()
        .when(failed.is_some(), |it| {
            it.font_weight(FontWeight::SEMIBOLD)
                .text_color(look(cx).coral)
        })
        .id(("row-facts", index))
        .when_some(last, |it, last| {
            it.tooltip(move |window, cx| Tooltip::new(last.clone()).build(window, cx))
        });
    let menu_id = instance.id.clone();
    let chunk = (is_last && state == PlayState::Ready).then(|| Chunk::accent(cx));
    let content = widgets::row(cx).id(("instance-row", index));
    let content = widgets::pressable(content, &instance.name, cx)
        .h(px(56.).max(text_size(50.)))
        .mx(px(6.))
        .px(px(10.))
        .gap(px(12.))
        .cursor_pointer()
        .hover(|it| it.bg(look(cx).card))
        .on_click(ui::open(Page::Instance(instance.id.clone())))
        .child(widgets::instance_tile(instance, px(38.), cx))
        .child(widgets::two_lines(
            instance.name.clone(),
            widgets::version_beside_name(instance),
            cx,
        ))
        .child(facts)
        .child(play(index, instance, state, chunk, cx))
        .context_menu(move |menu, window, cx| instance_menu(menu, &menu_id, window, cx));
    content.into_any_element()
}

/// The day behind a short "Monday" or "22 Nov".
fn last_played(instance: &Instance, cx: &App) -> Option<SharedString> {
    let day = Day::full_date(instance.last_played?);
    Some((texts(cx).home.last_played)(day).into())
}

/// `time` without its minutes, if it's at least an hour.
fn whole_hours(time: Duration) -> Duration {
    const HOUR: u64 = 60 * 60;
    match time.as_secs() {
        ..HOUR => time,
        seconds => Duration::from_secs(seconds / HOUR * HOUR),
    }
}

/// The button that plays or stops, flat without a `chunk`.
fn play(
    index: usize,
    instance: &Instance,
    state: PlayState,
    chunk: Option<Chunk>,
    cx: &App,
) -> impl IntoElement + use<> {
    let (icon, name) = widgets::play_action(state, cx);
    let id = instance.id.clone();
    let is_quitting = state == PlayState::Quitting;
    let button = Button::new(("card-play", index))
        .w(px(40.))
        .p_0()
        .when(!is_quitting, |it| {
            it.icon(icon.unwrap_or(IconName::Close.into()).with_size(px(16.)))
        })
        .loading(is_quitting)
        .tooltip(name.clone())
        .accessibility_label(format!("{name}: {}", instance.name))
        .on_click(on_store(move |store, cx| store.play_or_stop(&id, cx)));
    let button = match chunk {
        Some(chunk) => widgets::chunky(button, chunk, px(40.), cx),
        None => div().child(button.h(px(40.)).border_0()),
    };
    // Otherwise the click would open the instance too.
    div()
        .id(("card-play-area", index))
        .flex_none()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(button)
}
