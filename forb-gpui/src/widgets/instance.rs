//! How instances and players look, and what's said about them.

use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use forb_core::{Account, Day, Flower, Frame, Instance, InstanceId, PlayState, flower_box};
use gpui_kit::{component::Icon, *};

use super::{Chunk, blocks, first_letter};
use crate::{
    icons,
    store::{Place, Store},
    texts::texts,
    theme::{HEADING_FONT, RADIUS, look},
};

/// The flower box of an instance, with `count` flowers if the player wants any.
pub(crate) fn flowers(instance: &Instance, count: usize, size: (f32, f32), cx: &App) -> Canvas<()> {
    flowers_of(instance.flower, Some(&instance.id), count, size, cx)
}

/// Like `flowers`, also for an instance that doesn't exist yet.
pub(crate) fn flowers_of(
    flower: Flower,
    id: Option<&InstanceId>,
    count: usize,
    (width, height): (f32, f32),
    cx: &App,
) -> Canvas<()> {
    let appearance = &Store::global(cx).read(cx).settings.appearance;
    let count = appearance.shows_flowers().then_some(count);
    let colors = look(cx).flower_box;
    blocks(flower_box((width, height), count, flower, id, &colors))
        .w(px(width))
        .h(px(height))
}

/// The picture of an instance, or what's in its window.
pub(crate) fn instance_tile(instance: &Instance, side: Pixels, cx: &App) -> Div {
    let radius = side * 0.18;
    let tile = div()
        .flex_none()
        .size(side)
        .overflow_hidden()
        .rounded(radius)
        .bg(rgb(instance.frame.color(false)));
    let picture = match &instance.icon {
        Some(path) => Some(img(path.clone())),
        None => {
            let store = Store::global(cx).read(cx);
            store.window(&instance.id, Place::Tile).map(img)
        }
    };
    tile.children(picture.map(|it| it.size_full().rounded(radius).object_fit(ObjectFit::Cover)))
}

/// The corner of a player's head that's `side` wide.
pub(crate) fn head_corner(side: Pixels) -> Pixels {
    side * 0.25
}

/// The head of an account, or its first letter until there's one.
pub(crate) fn player_head(account: &Account, side: Pixels, cx: &App) -> Div {
    /// How wide the edge is.
    const EDGE: Pixels = px(2.);
    let Some(head) = Store::global(cx).read(cx).head(&account.id) else {
        return player_circle(&account.name, side, cx);
    };
    let corner = head_corner(side);
    div()
        .size(side)
        .flex_none()
        .rounded(corner)
        .border(EDGE)
        .border_color(look(cx).head_border())
        .child(img(head).size_full().rounded(corner - EDGE))
}

/// The circle that stands for a player.
fn player_circle(name: &str, side: Pixels, cx: &App) -> Div {
    div()
        .flex_none()
        .size(side)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(look(cx).selected)
        .text_size(side * 0.4)
        .font_weight(FontWeight::SEMIBOLD)
        .child(first_letter(name))
}

/// The colours of an instance's window and what's on its frame.
#[derive(Clone, Copy)]
pub(crate) struct FrameLook {
    pub(crate) color: Hsla,
    pub(crate) text: Hsla,
    pub(crate) quiet: Hsla,
    pub(crate) button: Chunk,
    /// Whether it glows like a running instance.
    pub(crate) is_lit: bool,
}

impl FrameLook {
    /// The colours of an instance that's in `state`.
    pub(crate) fn of(instance: &Instance, state: PlayState, cx: &App) -> Self {
        let color = |it: u32| Hsla::from(rgb(it));
        if matches!(state, PlayState::Running | PlayState::Quitting) {
            let look = look(cx);
            let frame = look.running_frame.unwrap_or(color(LIT_FRAME));
            return Self {
                color: frame,
                text: readable(color(0x2b1004), frame),
                quiet: readable(color(0x3b1a08), frame),
                button: Chunk {
                    face: look.panel,
                    hovered: look.card,
                    edge: look.panel.blend(black().opacity(0.2)),
                    text: look.text,
                },
                is_lit: true,
            };
        }
        Self::quiet(instance.frame, cx)
    }

    /// The colours of an instance that doesn't run.
    pub(crate) fn quiet(frame: Frame, cx: &App) -> Self {
        let color = |it: u32| Hsla::from(rgb(it));
        let look = look(cx);
        let frame = look.frame(frame);
        let text = readable(look.text, frame);
        if look.dark {
            return Self {
                color: frame,
                text,
                quiet: text.opacity(0.8),
                button: Chunk {
                    face: frame.blend(white().opacity(0.16)),
                    hovered: frame.blend(white().opacity(0.24)),
                    edge: frame.blend(black().opacity(0.25)),
                    text,
                },
                is_lit: false,
            };
        }
        Self {
            color: frame,
            text,
            quiet: text.opacity(0.88),
            button: Chunk {
                face: look.panel,
                hovered: white(),
                edge: color(0xdcd8c2),
                text: look.text,
            },
            is_lit: false,
        }
    }
}

/// `text`, or black or white if it's too close to `background`, which an own theme can choose.
fn readable(text: Hsla, background: Hsla) -> Hsla {
    let brightness = |it: Hsla| {
        let it = it.to_rgb();
        it.r * 0.299 + it.g * 0.587 + it.b * 0.114
    };
    let background_brightness = brightness(background);
    if (brightness(text) - background_brightness).abs() > 0.3 {
        text
    } else if background_brightness > 0.5 {
        black()
    } else {
        white()
    }
}

/// The default frame of a running instance.
const LIT_FRAME: u32 = 0xd98f4a;

/// A square with an icon, or with the first letter of `name` on a colour that it always has.
pub(crate) fn letter_tile(
    name: &str,
    icon: Option<Arc<RenderImage>>,
    side: Pixels,
    cx: &App,
) -> Div {
    let tile = div()
        .flex_none()
        .size(side)
        .flex()
        .items_center()
        .justify_center()
        .rounded(RADIUS);
    if let Some(icon) = icon {
        let icon = img(icon).size_full().rounded(RADIUS);
        return tile.child(icon.object_fit(ObjectFit::Contain));
    }
    let petals = look(cx).petals;
    let name_sum: usize = name.bytes().map(usize::from).sum();
    tile.bg(petals[name_sum % petals.len()])
        .text_color(white())
        .font_family(HEADING_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(side * 0.47)
        .child(first_letter(name))
}

/// The colour of the dot that shows what an instance is doing.
pub(crate) fn state_color(store: &Store, id: &InstanceId, cx: &App) -> Option<Hsla> {
    let look = look(cx);
    match store.play_state(id) {
        PlayState::Running | PlayState::Quitting => Some(look.green),
        PlayState::Preparing(..) => Some(look.accent),
        PlayState::Ready => store.failed(id).map(|_| look.coral),
    }
}

/// What the player's click on Play does now, with an icon.
pub(crate) fn play_action(state: PlayState, cx: &App) -> (Option<Icon>, String) {
    let texts = texts(cx);
    match state {
        PlayState::Ready => (Some(icons::play()), texts.common.play.into()),
        PlayState::Preparing(phase, fraction) => (None, texts.progress(phase, fraction)),
        PlayState::Running => (Some(icons::stop()), texts.common.stop.into()),
        PlayState::Quitting => (None, texts.common.stopping.into()),
    }
}

/// The mod loader and the version of Minecraft, e.g., "Fabric · 26.4.1".
pub(crate) fn version(instance: &Instance) -> String {
    match &instance.loader {
        Some(loader) => format!("{} · {}", loader.kind, instance.version_id),
        None => instance.version_id.clone(),
    }
}

/// Like `version`, or nothing if the name says the same already.
pub(crate) fn version_beside_name(instance: &Instance) -> String {
    let is_repeated = instance.loader.is_none() && instance.name.contains(&instance.version_id);
    if is_repeated {
        String::new()
    } else {
        version(instance)
    }
}

/// The time that a game was played, or `None` if it's too short to show.
pub(crate) fn worth_time(time: Duration) -> Option<Duration> {
    (time >= Duration::from_secs(60)).then_some(time)
}

/// How long an instance was played in all, and when it was last or what it's doing now.
pub(crate) fn played(
    instance: &Instance,
    total: Duration,
    state: PlayState,
    cx: &App,
) -> Vec<String> {
    let texts = texts(cx);
    let appearance = &Store::global(cx).read(cx).settings.appearance;
    let total = worth_time(total).filter(|_| appearance.shows_playtime());
    let last_text = match (state, instance.last_played) {
        (PlayState::Running, _) => texts.window.playing_now.into(),
        (PlayState::Quitting, _) => texts.common.stopping.into(),
        (PlayState::Preparing(phase, fraction), _) => texts.progress(phase, fraction),
        (PlayState::Ready, Some(time)) => match Day::of(time) {
            Day::Today => (texts.common.played_on)(Day::Today),
            day => (texts.common.day)(day),
        },
        (PlayState::Ready, None) => texts.common.not_played.into(),
    };
    let total = total.map(texts.common.duration);
    total.into_iter().chain([last_text]).collect()
}

/// How long `time` is ago, where the future counts as now.
pub(crate) fn since(time: SystemTime) -> Duration {
    time.elapsed().unwrap_or_default()
}

#[cfg(test)]
mod test_frame_text {
    use forb_core::{Frame, Theme};
    use gpui_kit::{Hsla, black, rgb, white};

    use super::{LIT_FRAME, readable};
    use crate::theme::Look;

    #[test]
    fn frames_keep_the_text_of_built_in_themes() {
        for theme in Theme::ALL {
            let Some(look) = Look::fixed(&theme) else {
                continue;
            };
            for frame in Frame::ALL {
                let text = readable(look.text, look.frame(frame));
                assert_eq!(text, look.text, "{theme:?}, {frame:?}");
            }
        }
        let color = |it: u32| Hsla::from(rgb(it));
        assert_eq!(readable(color(0x2b1004), color(LIT_FRAME)), color(0x2b1004));
        assert_eq!(readable(color(0xf0f0f0), color(0xf2d9a8)), black());
        assert_eq!(readable(color(0x202020), color(0x102030)), white());
    }
}
