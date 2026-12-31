//! How pages, rows and settings are laid out, and how much space there is.

use forb_core::ForbResult;
use gpui_kit::{
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        Icon, IconName,
        button::Button,
        slider::{Slider, SliderState},
        spinner::Spinner,
        window_paddings,
    },
    *,
};

use super::{card, hint, note, paragraph, quiet, title};
use crate::{
    full_text::full_text,
    texts::texts,
    theme::{at_least, look, text_size},
};

/// The space around everything in the window.
pub(crate) const MARGIN: Pixels = px(18.);

/// The space between cards.
pub(crate) const GAP: Pixels = px(12.);

/// The space in the cards of a page.
pub(crate) const PAGE_MARGIN: Pixels = px(24.);

/// The least width at which a page shows things next to each other.
const MIN_WIDE_WIDTH: Pixels = px(1000.);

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
        .label(texts(cx).common.try_again)
        .on_click(retry);
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(quiet(problem, cx))
        .child(row(cx).child(retry))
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

/// The slider for memory below its setting.
pub(crate) fn memory_slider(slider: &Entity<SliderState>, cx: &App) -> Div {
    div()
        .pt(px(4.))
        .pb(px(18.))
        .child(Slider::new(slider).accessibility_label(texts(cx).common.memory))
}
