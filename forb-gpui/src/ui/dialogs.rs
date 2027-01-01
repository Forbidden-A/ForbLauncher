//! Dialogs in Forb's look, and questions to the player.

use std::rc::Rc;

use forb_core::World;
use gpui_kit::{
    base::{LayoutDirection, LogicalStyledExt},
    component::{
        ActiveTheme, Disableable, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        dialog::{AlertDialog, Dialog},
        input::Input,
    },
    prelude::FluentBuilder,
    *,
};

use super::{focus, line, typed};
use crate::{full_text::full_text, texts::texts, widgets};

/// Gives a dialog the corners of Forb's cards instead of round ones.
fn pixelated<D: Styled>(dialog: D, cx: &App) -> D {
    dialog
        .bg(transparent_black())
        .border_0()
        .rounded_none()
        .shadow(widgets::stepped_shadows(cx.theme().popover, widgets::STEP))
        // Keeps the content out of the corners.
        .p(px(20.))
        .gap(px(16.))
}

/// The look that every dialog has.
pub(crate) fn framed(
    dialog: Dialog,
    title: impl Into<SharedString>,
    width: Pixels,
    cx: &App,
) -> Dialog {
    pixelated(dialog, cx)
        .centered()
        .text_start(cx)
        .w(width)
        .title(title.into())
}

/// Shows `view` in a dialog.
pub(crate) fn show_view<V: Render>(
    title: &'static str,
    width: Pixels,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, cx| {
        framed(dialog, title, width, cx).child(view.clone())
    });
}

/// Shows `view` in a dialog as high as something long can be.
pub(crate) fn show_tall_view<V: Render>(
    title: &'static str,
    width: Pixels,
    view: Entity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let body = div().h(dialog_height(window)).child(view.clone());
        framed(dialog, title, width, cx).child(body)
    });
}

/// How high something long can be in a dialog.
pub(crate) fn dialog_height(window: &Window) -> Pixels {
    (widgets::content_size(window).height - px(240.)).min(px(520.))
}

/// Whether something can cost the player anything, which their questions show with the colour
/// of the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Risk {
    Harmless,
    Dangerous,
}

/// Asks the player before running `work`.
pub(crate) fn confirm(
    title: impl Into<SharedString>,
    details: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    risk: Risk,
    work: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, details, ok_label) = (title.into(), details.into(), ok_label.into());
    let work = Rc::new(work);
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let work = work.clone();
        pixelated(dialog, cx)
            .confirm()
            .centered()
            .text_start(cx)
            .title(title.clone())
            .map(|it| described(it, details.clone(), cx))
            .ok_text(ok_label.clone())
            .ok_variant(match risk {
                Risk::Dangerous => ButtonVariant::Danger,
                Risk::Harmless => ButtonVariant::Primary,
            })
            .cancel_text(texts(cx).common.cancel)
            .on_ok(move |_, window, cx| {
                work(window, cx);
                true
            })
    });
}

/// Asks before the files called `names` go to the Trash.
pub(crate) fn ask_to_trash(
    names: &[String],
    work: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let texts = texts(cx);
    let question = match names {
        [name] => (texts.common.delete_question)(name),
        _ => (texts.window.delete_files_question)(names.len()),
    };
    let details = texts.window.delete_file_details;
    confirm(
        question,
        details,
        texts.common.move_to_trash,
        Risk::Dangerous,
        work,
        window,
        cx,
    );
}

/// Asks before something called `name` is gone for good.
pub(crate) fn ask_to_remove(
    name: &str,
    work: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let texts = texts(cx);
    let question = (texts.window.remove_one_question)(name);
    let details = texts.window.remove_one_details;
    confirm(
        question,
        details,
        texts.common.remove,
        Risk::Dangerous,
        work,
        window,
        cx,
    );
}

/// Puts `text` below the title of a dialog.
fn described(dialog: AlertDialog, text: SharedString, cx: &App) -> AlertDialog {
    if LayoutDirection::global(cx).is_rtl() {
        // GPUI can't lay out several lines of it.
        dialog.description(widgets::paragraph(text, cx))
    } else {
        dialog.description(text)
    }
}

/// Asks for a line of text.
pub(crate) fn ask_text(
    title: impl Into<SharedString>,
    hint: Option<SharedString>,
    initial_text: &str,
    ok_label: impl Into<SharedString>,
    work: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let input = line(initial_text.to_owned(), "", window, cx);
    focus(&input, window, cx);
    let (shown_input, checked_input) = (input.clone(), input.clone());
    show_dialog_if(
        title,
        ok_label,
        move |cx| typed(&checked_input, cx).is_some(),
        move |_, cx| {
            let hint = hint.clone().map(|it| widgets::hint(it, cx));
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(Input::new(&shown_input))
                .children(hint)
                .into_any_element()
        },
        move |window, cx| {
            let text = typed(&input, cx);
            let has_text = text.is_some();
            if let Some(text) = text {
                work(text, window, cx);
            }
            has_text
        },
        window,
        cx,
    );
}

/// Shows a dialog with `body` that closes once `work` returns `true`.
pub(crate) fn show_dialog(
    title: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    work: impl Fn(&mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    show_dialog_if(title, ok_label, |_| true, body, work, window, cx);
}

/// Like `show_dialog`, with a main button that's greyed out until `is_ready`.
pub(crate) fn show_dialog_if(
    title: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    is_ready: impl Fn(&App) -> bool + 'static,
    body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    work: impl Fn(&mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, ok_label) = (title.into(), ok_label.into());
    let (body, work) = (Rc::new(body), Rc::new(work));
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let work = work.clone();
        let body = body(window, cx);
        let cancel = Button::new("cancel-dialog")
            .label(texts(cx).common.cancel)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let work_on_click = work.clone();
        let ok_button = Button::new("confirm-dialog")
            .primary()
            .label(ok_label.clone())
            .disabled(!is_ready(cx))
            .on_click(move |_, window, cx| {
                if work_on_click(window, cx) {
                    window.close_dialog(cx);
                }
            });
        let buttons = widgets::row(cx)
            .justify_end()
            .gap(px(8.))
            .child(cancel)
            .child(ok_button);
        pixelated(dialog, cx)
            .confirm()
            .centered()
            .text_start(cx)
            .width(px(460.))
            .title(title.clone())
            .child(div().py(px(8.)).child(body))
            .footer(buttons)
            .on_ok(move |_, window, cx| work(window, cx))
    });
}

/// Asks for one of `worlds`.
pub(crate) fn choose_world(
    worlds: Vec<World>,
    work: impl Fn(String, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let work = Rc::new(work);
    let title = texts(cx).window.which_world;
    window.open_dialog(cx, move |dialog, _, cx| {
        let rows = worlds.iter().enumerate().map(|(index, world)| {
            let (work, folder) = (work.clone(), world.folder.clone());
            let name = div()
                .min_w_0()
                .truncate()
                .child(full_text(world.name.clone()));
            Button::new(("world", index))
                .w_full()
                .accessibility_label(world.name.clone())
                .child(name)
                .on_click(move |_, window, cx| {
                    work(folder.clone(), cx);
                    window.close_dialog(cx);
                })
        });
        let empty = worlds
            .is_empty()
            .then(|| widgets::note(texts(cx).common.no_worlds, cx));
        framed(dialog, title, px(460.), cx).child(
            div()
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(rows)
                .children(empty),
        )
    });
}
