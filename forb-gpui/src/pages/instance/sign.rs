//! The wide window of an instance, with the sign that has its name and Play.

use forb_core::{Day, Instance, InstanceId, PlayState};
use gpui_kit::{
    assets::IconName,
    base::LogicalStyledExt,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        menu::DropdownMenu,
    },
    prelude::FluentBuilder,
    *,
};

use super::{
    InstancePage, Large,
    menus::{beside_menu, play_menu},
};
use crate::{
    store::{Place, Store},
    texts::texts,
    theme::{RADIUS, at_least, look, text_size},
    ui::{self, on_store},
    widgets::{self, Chunk, FrameLook},
};

/// How high the part of the window is that shows.
const SHOWN: Pixels = px(340.);
/// How high it is with the flower box, which hangs over the lower edge.
const HEIGHT: Pixels = px(350.);
/// The frame around the picture.
const FRAME: Pixels = px(10.);
/// How high the picture is, whose lower part is hidden.
const PICTURE_HEIGHT: Pixels = px(362.);
/// How high the flower box is.
const FLOWERS_HEIGHT: f32 = 86.;
/// How wide the window is that has all of its flowers.
const FULL_WIDTH: f32 = 1244.;
/// How wide the sign is, enough for the buttons in German.
const SIGN: Pixels = px(524.);
/// How high the sign is.
const SIGN_HEIGHT: Pixels = px(204.);
/// How much of the sign's height are texts.
const SIGN_TEXTS: Pixels = px(80.);
/// How far the sign is from the edges of the window.
const SIGN_FROM: Pixels = px(30.);
/// How many letters a name can have before they get smaller.
const LONG_NAME: usize = 16;

impl InstancePage {
    /// The wide window, with `over` on the free part of its glass.
    pub(super) fn window(
        &mut self,
        instance: &Instance,
        over: Vec<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = widgets::content_size(window).width - widgets::MARGIN * 2.;
        let picture_width = f32::from(width - FRAME * 2.).max(1.) as u32;
        self.store.update(cx, |store, cx| {
            store.want_wide_window(&self.id, picture_width, cx);
        });

        let store = self.store.read(cx);
        let state = store.play_state(&self.id);
        let frame = FrameLook::of(instance, state, cx);
        // While the player resizes the window, the old picture fills it without its edges.
        let picture = store.window(&self.id, Place::Wide).map(|picture| {
            img(picture)
                .absolute()
                .left(FRAME)
                .top(FRAME)
                .w(width - FRAME * 2.)
                .h(PICTURE_HEIGHT)
                .object_fit(ObjectFit::Cover)
        });
        let glass = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(SHOWN)
            .overflow_hidden()
            .child(
                widgets::stepped(frame.color, widgets::STEP)
                    .w_full()
                    .h(PICTURE_HEIGHT + FRAME * 2.)
                    .children(picture),
            );
        let share = f32::from(width) / FULL_WIDTH;
        let count = instance.wide_flowers() as f32 * share.min(1.);
        // Even a few minutes of playing are worth a flower.
        let count = (count.round() as usize).max(instance.wide_flowers().min(1));
        let flowers = widgets::flowers(instance, count, (width.into(), FLOWERS_HEIGHT), cx);
        let flowers = div()
            .absolute()
            .left_0()
            .top(HEIGHT - px(FLOWERS_HEIGHT))
            .child(flowers);
        let glow = frame.is_lit.then(|| widgets::glow(px(7.), cx));

        let is_wide = widgets::is_wide_for_text(window);
        let over = (is_wide && !over.is_empty()).then(|| {
            div()
                .id("notices")
                .absolute()
                .top(SIGN_FROM)
                .inset_e(SIGN_FROM, cx)
                .inset_s(SIGN_FROM + at_least(SIGN) + px(28.), cx)
                .max_h(px(216.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(over)
        });
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(HEIGHT)
            .children(glow)
            .child(glass)
            .child(flowers)
            .child(self.sign(instance, state, width, cx))
            .children(over)
    }

    /// The sign with the name, the version and the buttons.
    fn sign(
        &self,
        instance: &Instance,
        state: PlayState,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let texts = texts(cx);
        let letters = instance.name.chars().count();
        let size = if letters > LONG_NAME { 36. } else { 52. };
        let store = self.store.read(cx);
        let facts = facts(instance, state, store, cx);
        let button = |id: &'static str, icon, name| {
            widgets::icon_button(id, Icon::new(icon), name, px(42.)).rounded(RADIUS)
        };
        let settings = Button::new("instance-settings")
            .h(px(42.))
            .px(px(15.))
            .flex_none()
            .border_0()
            .font_weight(FontWeight::SEMIBOLD)
            .icon(Icon::new(IconName::SlidersHorizontal).with_size(px(16.)))
            .label(texts.instance.instance_options)
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_large(Some(Large::Settings), window, cx);
            }));
        let folder = button("folder", IconName::Folder, texts.common.open_folder).on_click(
            cx.listener(|this, _, _, cx| {
                this.store
                    .update(cx, |store, cx| store.show_folder(&this.id, cx));
            }),
        );
        let buttons = widgets::row(cx)
            .gap(px(8.))
            .child(play(instance, state, store, cx))
            .child(settings)
            .child(folder)
            .child(self.menu(instance, cx));
        widgets::card(cx)
            .absolute()
            .top(SIGN_FROM)
            .inset_s(SIGN_FROM, cx)
            .w(at_least(SIGN).min(width - SIGN_FROM * 2.))
            // Only its texts get bigger, not the buttons.
            .h(SIGN_HEIGHT + at_least(SIGN_TEXTS) - SIGN_TEXTS)
            .occlude()
            .px(px(24.))
            .py(px(16.))
            .child(
                div()
                    .h(at_least(px(60.)))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        widgets::pixels(size, instance.name.clone())
                            .truncate()
                            .text_color(look(cx).text),
                    ),
            )
            .child(
                widgets::facts(facts, cx)
                    .mt(px(4.))
                    .mb(px(16.))
                    .text_size(text_size(14.))
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(buttons)
    }
}

/// "Fabric 26.4.1", when it was played last and how long in all.
fn facts(instance: &Instance, state: PlayState, store: &Store, cx: &App) -> Vec<String> {
    let texts = texts(cx);
    let version = match instance.loader_kind() {
        Some(kind) => Some(format!("{kind} {}", instance.version_id)),
        // Most of these are called like their version.
        None if instance.name.contains(&instance.version_id) => None,
        None => Some(texts.game_version(&instance.version_id)),
    };
    let since = store.games.get(&instance.id).and_then(|it| it.started_at);
    let last = match (state, since, instance.last_played) {
        (PlayState::Running, Some(since), _) => {
            (texts.instance.playing_for)(&(texts.common.duration)(widgets::since(since)))
        }
        (_, _, Some(time)) => (texts.common.played_on)(Day::of(time)),
        (_, _, None) => texts.common.not_played.into(),
    };
    let total = widgets::worth_time(instance.time_played);
    let total = total.filter(|_| store.settings.appearance.shows_playtime());
    let total = total.map(texts.common.time_played);
    version.into_iter().chain([last]).chain(total).collect()
}

/// The biggest button, with other ways to start next to it.
fn play(
    instance: &Instance,
    state: PlayState,
    store: &Store,
    cx: &App,
) -> impl IntoElement + use<> {
    /// How high the button is with the edge below it.
    const HIGH: Pixels = px(58.);
    /// How high that edge is.
    const EDGE: Pixels = px(7.);
    let (icon, name) = widgets::play_action(state, cx);
    let chunk = Chunk::accent(cx);
    let id = instance.id.clone();
    let is_ready = state == PlayState::Ready;
    let is_running = state == PlayState::Running;
    let cancels = matches!(state, PlayState::Preparing(..));
    let label =
        widgets::heading(if cancels { 15. } else { 21. }, name.clone()).text_color(chunk.text);
    let button = Button::new("play")
        .custom(chunk.variant(cx))
        .bg(chunk.face)
        .w(at_least(px(168.)))
        .h(HIGH - EDGE)
        .rounded(RADIUS)
        .when(is_ready || is_running, |it| it.rounded_e(px(0.), cx))
        .disabled(state == PlayState::Quitting)
        .accessibility_label(name)
        .when(cancels, |it| it.tooltip(texts(cx).common.cancel))
        .child(
            widgets::row(cx)
                .gap(px(11.))
                .children(icon.map(|it| it.with_size(text_size(20.))))
                .child(label),
        )
        .on_click(on_store(move |store, cx| store.play_or_stop(&id, cx)));
    let other = if is_ready {
        Some(play_menu(instance, store, chunk, HIGH - EDGE, cx).into_any_element())
    } else {
        is_running.then(|| running_menu(&instance.id, chunk, HIGH - EDGE, cx).into_any_element())
    };
    let other = other.map(|menu| {
        widgets::row(cx)
            .child(div().w(px(1.)).h(HIGH - EDGE).bg(black().opacity(0.18)))
            .child(menu)
    });
    widgets::row(cx)
        .items_start()
        .flex_none()
        .h(HIGH)
        .rounded(RADIUS)
        .bg(chunk.edge)
        .child(button)
        .children(other)
}

/// The button next to Stop with what else can be done.
fn running_menu(
    id: &InstanceId,
    chunk: Chunk,
    height: Pixels,
    cx: &App,
) -> impl IntoElement + use<> {
    let id = id.clone();
    let name = texts(cx).instance.more_ways_to_play;
    widgets::menu_beside("running-menu", name, chunk, height, cx).dropdown_menu(
        move |menu, window, cx| {
            let restart = ui::asking_item(texts(cx).common.restart, &id, ask_to_restart);
            beside_menu(menu.item(restart), &id, window, cx)
        },
    )
}

/// Asks first, since the player loses their place in the game.
fn ask_to_restart(id: &InstanceId, window: &mut Window, cx: &mut App) {
    let (texts, id) = (texts(cx), id.clone());
    ui::confirm(
        texts.instance.restart_question,
        texts.instance.restart_details,
        texts.common.restart,
        ui::Risk::Harmless,
        move |_, cx| Store::global(cx).update(cx, |store, cx| store.restart(&id, cx)),
        window,
        cx,
    );
}
