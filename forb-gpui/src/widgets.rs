//! The building blocks of every page, e.g., cards, rows, buttons and text styles.

use std::{
    iter,
    sync::Arc,
    time::{Duration, SystemTime},
};

use forb_core::{
    Account, Block, Day, Flower, ForbResult, Frame, IncludedVersions, Instance, InstanceId,
    LoaderKind, PlayState, flower_box,
};
use gpui_kit::{
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputState},
        slider::{Slider, SliderState},
        spinner::Spinner,
        window_paddings,
    },
    prelude::FluentBuilder,
    *,
};

use crate::{
    full_text::{full_text, shortened},
    icons,
    store::{Place, Store},
    texts::texts,
    theme::{ARABIC_PIXEL_FONT, HEADING_FONT, PIXEL_FONT, RADIUS, at_least, look, text_size},
};

/// The space around everything in the window.
pub(crate) const MARGIN: Pixels = px(18.);
/// The space between cards.
pub(crate) const GAP: Pixels = px(12.);
/// The space in the cards of a page.
pub(crate) const PAGE_MARGIN: Pixels = px(24.);
/// The least width at which a page shows things next to each other.
const MIN_WIDE_WIDTH: Pixels = px(1000.);
/// How far each of the two steps in a card's corner goes in.
pub(crate) const STEP: Pixels = px(8.);
/// The lower edge of a button that stands out.
const EDGE: Pixels = px(5.);
/// The same for messages, which are smaller than cards.
pub(crate) const NOTICE_STEP: Pixels = px(3.);
/// How high fields and menus are.
pub(crate) const CONTROL_HEIGHT: Pixels = px(36.);
/// How high a line of a log is.
pub(crate) const LOG_LINE_HEIGHT: Pixels = px(18.);

/// A box whose corners go in like stairs, in two steps.
pub(crate) fn stepped(color: Hsla, step: Pixels) -> Div {
    let steps = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| paint_steps(bounds, step, color, window),
    );
    div()
        .relative()
        .child(steps.absolute().inset_0().size_full())
}

/// Paints a stepped box in rows that don't overlap, for colours that shine through.
fn paint_steps(bounds: Bounds<Pixels>, step: Pixels, color: Hsla, window: &mut Window) {
    let Bounds { origin, size } = bounds;
    let mut row = |inset: Pixels, from: Pixels, to: Pixels| {
        let from = origin + point(inset, from);
        let to = origin + point(size.width - inset, to);
        window.paint_quad(fill(Bounds::from_corners(from, to), color));
    };
    let bottom = size.height;
    row(step * 2., px(0.), step);
    row(step, step, step * 2.);
    row(px(0.), step * 2., bottom - step * 2.);
    row(step, bottom - step * 2., bottom - step);
    row(step * 2., bottom - step, bottom);
}

/// The shape of `stepped` as shadows without blur, for components that only let their shadow
/// be changed, where `color` has to be opaque, as they overlap.
pub(crate) fn stepped_shadows(color: Hsla, step: Pixels) -> Vec<BoxShadow> {
    let part = |x: f32, y: f32, inset: f32| {
        BoxShadow::new(step * x, step * y, color).spread_radius(-step * inset)
    };
    // Two that are moved apart are as wide or as high as the whole.
    vec![
        part(-2., 0., 2.),
        part(2., 0., 2.),
        part(0., -2., 2.),
        part(0., 2., 2.),
        part(0., 0., 1.),
    ]
}

/// The card that most things are on.
pub(crate) fn card(cx: &App) -> Div {
    stepped(look(cx).panel, STEP)
}

/// Draws rectangles from the top left of their space.
pub(crate) fn blocks(blocks: Vec<Block>) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for it in &blocks {
                let at = bounds.origin + point(px(it.x), px(it.y));
                let bounds = Bounds::new(at, size(px(it.width), px(it.height)));
                window.paint_quad(fill(bounds, rgb(it.color)));
            }
        },
    )
}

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

/// The line above a page with its title, where callers add their buttons.
pub(crate) fn header(text: impl Into<SharedString>, cx: &App) -> Div {
    row(cx)
        .flex_none()
        .min_h(px(42.))
        .mt(px(16.))
        .mb(px(18.))
        // The buttons end where the cards do.
        .ps(px(6.), cx)
        .gap(px(10.))
        .child(title(text, cx).flex_1().min_w_0().truncate())
}

/// A page with its header on the background and `body` on a card that scrolls.
pub(crate) fn page(id: &'static str, header: Div, body: impl IntoElement, cx: &App) -> Div {
    let body = div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .px(PAGE_MARGIN)
        .py(px(20.))
        .child(body);
    fixed_page(header).child(card(cx).flex_1().min_h_0().child(body))
}

/// Like `page`, for something that scrolls by itself.
pub(crate) fn fixed_page(header: Div) -> Div {
    div()
        .size_full()
        .px(MARGIN)
        .pb(px(16.))
        .flex()
        .flex_col()
        .child(header)
}

/// The title of a page, right on the background.
pub(crate) fn title(text: impl Into<SharedString>, cx: &App) -> Div {
    pixels(40., text).text_color(look(cx).title)
}

/// Text in the pixel font.
pub(crate) fn pixels(size: f32, text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let (font, bigger) = if text.contains(is_rtl) {
        ARABIC_PIXEL_FONT
    } else {
        (PIXEL_FONT, 1.)
    };
    div()
        .font_family(font)
        .font_weight(if bigger > 1. {
            FontWeight::BOLD
        } else {
            FontWeight::SEMIBOLD
        })
        .text_size(text_size(size * bigger))
        .line_height(text_size(size * 1.15))
        .child(full_text(text))
}

/// The title of a part of a page.
pub(crate) fn subtitle(text: impl Into<SharedString>) -> Div {
    heading(16., text)
}

/// Text in the font of names and headings.
pub(crate) fn heading(size: f32, text: impl Into<SharedString>) -> Div {
    let size = text_size(size);
    div()
        .font_family(HEADING_FONT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(size)
        .line_height(size * 1.4)
        .child(full_text(text))
}

/// Quiet text on one line.
pub(crate) fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(text_size(12.))
        .text_color(cx.theme().muted_foreground)
        .child(full_text(text))
}

/// The first line of a longer text, which shows all of itself under the pointer.
pub(crate) fn first_line(text: &str, cx: &App) -> Div {
    let line = text.lines().map(str::trim).find(|it| !it.is_empty());
    div()
        .text_size(text_size(12.))
        .text_color(cx.theme().muted_foreground)
        .truncate()
        .child(shortened(
            line.unwrap_or_default().to_owned(),
            text.trim().to_owned(),
        ))
}

/// Short quiet texts with dots between them, whose order stays the same in every language.
pub(crate) fn facts(facts: impl IntoIterator<Item = String>, cx: &App) -> Div {
    let facts = facts.into_iter().enumerate().flat_map(|(index, fact)| {
        let dot = (index > 0).then(|| div().flex_none().child("·"));
        [dot, Some(div().min_w_0().truncate().child(full_text(fact)))]
    });
    row(cx)
        .gap(px(5.))
        .text_size(text_size(12.))
        .text_color(cx.theme().muted_foreground)
        .children(facts.flatten())
}

/// Text with several lines, laid out part by part since GPUI mixes up the lines of
/// right-to-left text.
pub(crate) fn paragraph(text: impl Into<SharedString>, cx: &App) -> Div {
    let text = text.into();
    if !LayoutDirection::global(cx).is_rtl() || !text.contains(is_rtl) {
        return div().child(text);
    }

    let text_parts = parts(&text).into_iter().map(|(text, mark)| {
        // Windows puts a mark after a word on the wrong side without the invisible one.
        let text = if cfg!(windows) && text.contains(is_rtl) {
            format!("{text}\u{200f}")
        } else {
            text
        };
        // Otherwise the mark would end up on the wrong side of a foreign name.
        let line = div().flex().flex_row_reverse().child(text);
        line.children((!mark.is_empty()).then_some(mark))
    });
    div()
        .flex()
        .flex_row_reverse()
        .flex_wrap()
        .gap_x(px(4.))
        .children(text_parts)
}

/// Whether a letter is from a language that's written from right to left.
pub(crate) fn is_rtl(letter: char) -> bool {
    matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Splits right-to-left text into words and foreign names, with the mark after them on its
/// own.
fn parts(text: &str) -> Vec<(String, String)> {
    /// The most bytes of joined foreign words, as longer ones couldn't wrap.
    const LONGEST: usize = 32;
    let is_mark = |it: char| ".,:;!?،؛؟".contains(it);

    let mut parts: Vec<(String, String)> = Vec::new();
    // A path between these marks stays together, whatever it has in it.
    if let Some((before, rest)) = text.split_once('\u{2066}')
        && let Some((path, after)) = rest.split_once('\u{2069}')
    {
        let words = after.trim_start_matches(is_mark);
        let mark = &after[..after.len() - words.len()];
        parts.extend(self::parts(before));
        parts.push((path.into(), mark.into()));
        parts.extend(self::parts(words));
        return parts;
    }
    let mut last_is_foreign = false;
    for word in text.split_whitespace() {
        let name = word.trim_end_matches(is_mark);
        let mark = &word[name.len()..];
        let is_foreign = !name.is_empty() && !name.contains(is_rtl);
        match parts.last_mut() {
            Some((last, last_mark))
                if is_foreign
                    && last_is_foreign
                    && last_mark.is_empty()
                    && last.len() + name.len() < LONGEST =>
            {
                last.push(' ');
                last.push_str(name);
                last_mark.push_str(mark);
            }
            _ if is_foreign => parts.push((name.into(), mark.into())),
            _ => parts.push((word.into(), String::new())),
        }
        last_is_foreign = is_foreign;
    }
    parts
}

/// A longer explanation in small, quiet letters.
pub(crate) fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    quiet(text, cx).text_size(text_size(12.))
}

/// A paragraph that matters less than what's around it.
pub(crate) fn quiet(text: impl Into<SharedString>, cx: &App) -> Div {
    paragraph(text, cx).text_color(cx.theme().muted_foreground)
}

/// What was loaded, or what to show in its place while it's on its way or if that failed.
pub(crate) fn loaded<'a, T>(
    found: &'a Option<ForbResult<T>>,
    cx: &App,
) -> Result<&'a T, AnyElement> {
    match found {
        None => Err(Spinner::new().into_any_element()),
        Some(Err(error)) => Err(paragraph(texts(cx).error(error), cx).into_any_element()),
        Some(Ok(found)) => Ok(found),
    }
}

/// What went wrong while something loaded, with a button to try again.
pub(crate) fn failed(
    problem: impl Into<SharedString>,
    retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let retry = Button::new("load-again")
        .label(texts(cx).try_again)
        .on_click(retry);
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(quiet(problem, cx))
        .child(row(cx).child(retry))
}

/// The box around a message on a page.
pub(crate) fn notice(color: Hsla) -> Div {
    stepped(color, NOTICE_STEP)
        .flex_none()
        .flex()
        .gap(px(10.))
        .px(px(14.))
        .py(px(10.))
}

/// The box around the lines of a log.
pub(crate) fn log_box(cx: &App) -> Div {
    log_text_box(cx)
        .px(px(14.))
        .py(px(10.))
        .rounded(RADIUS)
        .bg(look(cx).well)
}

/// The space for the lines of a log, which are always left to right.
pub(crate) fn log_text_box(cx: &App) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .text_left()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(text_size(12.))
        .line_height(LOG_LINE_HEIGHT)
}

/// A line of a log, with spaces for tabs since GPUI gives them no width.
pub(crate) fn log_text(line: &str) -> SharedString {
    line.replace('\t', "    ").into()
}

/// A widget with its name above it.
pub(crate) fn field(name: impl Into<SharedString>, widget: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(text_size(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name.into()),
        )
        .child(widget)
}

/// How big the window is without the shadow and the border that Forb draws itself on some
/// Linux desktops.
pub(crate) fn content_size(window: &Window) -> Size<Pixels> {
    let shadow = window_paddings(window);
    let with_border = |side: Pixels| if side > px(0.) { side + px(1.) } else { side };
    let size = window.viewport_size();
    Size {
        width: size.width - with_border(shadow.left) - with_border(shadow.right),
        height: size.height - with_border(shadow.top) - with_border(shadow.bottom),
    }
}

/// Whether there's space for something next to the main part of a page.
pub(crate) fn is_wide(window: &Window) -> bool {
    content_size(window).width >= MIN_WIDE_WIDTH
}

/// Like `is_wide`, for parts with so much text that they need more space when it's bigger.
pub(crate) fn is_wide_for_text(window: &Window) -> bool {
    content_size(window).width >= at_least(MIN_WIDE_WIDTH)
}

/// Two halves of a page next to each other, or below each other in a narrow window.
pub(crate) fn columns(is_wide: bool, left: Vec<Div>, right: Vec<Div>, cx: &App) -> Div {
    let column = |parts| div().flex().flex_col().gap(px(26.)).children(parts);
    if !is_wide {
        return column(left.into_iter().chain(right).collect::<Vec<_>>());
    }
    row(cx)
        .items_start()
        .gap(px(38.))
        .child(column(left).flex_1().min_w_0())
        .child(column(right).flex_1().min_w_0())
}

/// The most width of a page with settings, so that names stay close to their controls.
pub(crate) const FORM_WIDTH: Pixels = px(780.);

/// Things next to each other, from the start of the line.
pub(crate) fn row(cx: &App) -> Div {
    div().flex().flex_row_dir(cx).items_center()
}

/// `widget` at the start of the line, at most `width` wide.
pub(crate) fn narrow(width: Pixels, widget: impl IntoElement, cx: &App) -> Div {
    row(cx)
        .w_full()
        .child(div().flex_1().min_w_0().max_w(width).child(widget))
}

/// The letter that stands for a player.
pub(crate) fn first_letter(name: &str) -> SharedString {
    let letter = name.chars().next().map(|it| it.to_uppercase().to_string());
    letter.unwrap_or_default().into()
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

/// A dot that shows how an instance is doing.
pub(crate) fn dot(color: Hsla) -> Div {
    div().size(px(7.)).flex_none().rounded_full().bg(color)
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

/// The light around a running instance, behind its card, where `blur` is how soft it is.
pub(crate) fn glow(blur: Pixels, cx: &App) -> Div {
    let strength = if look(cx).dark { 0.6 } else { 0.45 };
    let glow_color = look(cx).running_frame.unwrap_or(rgb(0xffa046).into());
    let shadow = BoxShadow {
        color: glow_color.opacity(strength),
        offset: point(px(0.), px(0.)),
        // The light reaches farther than this, and pages cut off what they have no space for.
        blur_radius: blur,
        spread_radius: px(5.),
        inset: false,
    };
    div()
        .absolute()
        .inset(STEP)
        .rounded(px(16.))
        .shadow(vec![shadow])
}

/// A message across the page.
pub(crate) fn strip(color: Hsla, cx: &App) -> Div {
    stepped(color, NOTICE_STEP)
        .flex()
        .flex_row_dir(cx)
        .items_center()
        .flex_none()
        .gap(px(10.))
        .px(px(16.))
        .py(px(10.))
}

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

/// The arrow next to the title of a group, which points down while the group is open.
pub(crate) fn group_arrow(is_closed: bool, cx: &App) -> Icon {
    Icon::new(match (is_closed, LayoutDirection::global(cx).is_rtl()) {
        (false, _) => IconName::ChevronDown,
        (true, false) => IconName::ChevronRight,
        (true, true) => IconName::ChevronLeft,
    })
}

/// How high a row of a list is.
const ROW_HEIGHT: Pixels = px(56.);

/// A row of a list, with a line above it.
pub(crate) fn list_row(cx: &App) -> Div {
    row(cx)
        .flex_none()
        // Two lines of bigger text need a higher row.
        .h(ROW_HEIGHT.max(text_size(50.)))
        .gap(px(10.))
        .border_t_1()
        .border_color(look(cx).hairline)
}

/// A name with something quiet below it, in the middle of a row.
pub(crate) fn two_lines(
    name: impl Into<SharedString>,
    about: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let about = about.into();
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(full_text(name.into())),
        )
        // The name alone stays in the middle.
        .children((!about.is_empty()).then(|| note(about, cx).truncate()))
}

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
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(IconName::Close)
        .tooltip(name)
        .accessibility_label(name)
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
    let name = name.into();
    Button::new(id)
        .size(side)
        .p_0()
        .flex_none()
        .border_0()
        .icon(icon.into().with_size(px(16.)))
        .tooltip(name.clone())
        .accessibility_label(name)
}

/// What the player's click on Play does now, with an icon.
pub(crate) fn play_action(state: PlayState, cx: &App) -> (Option<Icon>, String) {
    let texts = texts(cx);
    match state {
        PlayState::Ready => (Some(icons::play()), texts.play.into()),
        PlayState::Preparing(phase, fraction) => (None, texts.progress(phase, fraction)),
        PlayState::Running => (Some(icons::stop()), texts.stop.into()),
        PlayState::Quitting => (None, texts.stopping.into()),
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
        (PlayState::Running, _) => texts.playing_now.into(),
        (PlayState::Quitting, _) => texts.stopping.into(),
        (PlayState::Preparing(phase, fraction), _) => texts.progress(phase, fraction),
        (PlayState::Ready, Some(time)) => match Day::of(time) {
            Day::Today => (texts.played_on)(Day::Today),
            day => (texts.day)(day),
        },
        (PlayState::Ready, None) => texts.not_played.into(),
    };
    let total = total.map(texts.duration);
    total.into_iter().chain([last_text]).collect()
}

/// A setting with what it does, and what changes it at the end of the line.
pub(crate) fn setting(
    name: &'static str,
    hint: Option<String>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let hint = hint.map(|it| self::hint(it, cx));
    setting_line(name, hint, control, cx)
}

/// A setting that says in red what's wrong with its value, in place of what it does.
pub(crate) fn checked_setting(
    name: &'static str,
    hint: &'static str,
    problem: Option<String>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let hint = match problem {
        Some(problem) => self::hint(problem, cx).text_color(look(cx).coral),
        None => self::hint(hint, cx),
    };
    setting_line(name, Some(hint), control, cx)
}

/// The line that `setting` and `checked_setting` share.
fn setting_line(name: &'static str, hint: Option<Div>, control: impl IntoElement, cx: &App) -> Div {
    row(cx)
        .min_h(px(57.))
        .py(px(10.))
        .gap(px(24.))
        .border_t_1()
        .border_color(look(cx).hairline)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                .children(hint),
        )
        .child(div().flex_none().max_w(relative(0.65)).child(control))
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
        (false, texts.automatic.into()),
        (true, texts.own_java.into()),
    ];
    choices(id, kinds, is_own, choose, cx)
}

/// The slider for memory below its setting.
pub(crate) fn memory_slider(slider: &Entity<SliderState>, cx: &App) -> Div {
    div()
        .pt(px(4.))
        .pb(px(18.))
        .child(Slider::new(slider).accessibility_label(texts(cx).memory))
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
    let none = (None, texts(cx).no_loader.into());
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
                .child(texts.include),
        )
        .child(checkbox(texts.snapshots, chosen.snapshots, |it, on| {
            it.snapshots = on
        }))
        .child(checkbox(texts.betas, chosen.betas, |it, on| it.betas = on))
        .child(checkbox(texts.alphas, chosen.alphas, |it, on| {
            it.alphas = on
        }))
}

/// How long `time` is ago, where the future counts as now.
pub(crate) fn since(time: SystemTime) -> Duration {
    time.elapsed().unwrap_or_default()
}

#[cfg(test)]
mod test_widgets {
    use super::parts;

    #[test]
    fn keeps_foreign_names_together() {
        let found = parts("بعد: Chat Heads, Cloth Config، +3 في Minecraft.");
        let found: Vec<_> = found
            .iter()
            .map(|(text, mark)| (text.as_str(), mark.as_str()))
            .collect();
        let expected = [
            ("بعد:", ""),
            ("Chat Heads", ","),
            ("Cloth Config", "،"),
            ("+3", ""),
            ("في", ""),
            ("Minecraft", "."),
        ];
        assert_eq!(found, expected);

        let found = parts("خطأ في \u{2066}/a b/Forb data/x.kdl\u{2069}، السطر 4: x");
        let expected = ["خطأ", "في", "/a b/Forb data/x.kdl", "السطر", "4", "x"];
        assert_eq!(found.iter().map(|it| &it.0).collect::<Vec<_>>(), expected);
        assert_eq!(found[2].1, "،");
    }
}

#[cfg(test)]
mod test_steps {
    use gpui_kit::{Bounds, black, point, px, size};

    use super::stepped_shadows;

    #[test]
    fn shadows_have_the_shape_of_a_card() {
        let (width, height) = (100, 60);
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(60.)));
        let parts = stepped_shadows(black(), px(8.));
        let parts = parts.iter();
        let parts: Vec<_> = parts
            .map(|it| (bounds + it.offset).dilate(it.spread_radius))
            .collect();
        for x in -5..width + 5 {
            for y in -5..height + 5 {
                // How far it is from the closest edges.
                let (from_side, from_end) = (x.min(width - 1 - x), y.min(height - 1 - y));
                let is_inside = match from_end {
                    ..0 => false,
                    0..8 => from_side >= 16,
                    8..16 => from_side >= 8,
                    _ => from_side >= 0,
                };
                let at = point(px(x as f32 + 0.5), px(y as f32 + 0.5));
                let is_covered = parts.iter().any(|it| it.contains(&at));
                assert_eq!(is_covered, is_inside, "{x}, {y}");
            }
        }
    }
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
