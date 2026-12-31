//! Pictures as big as the window allows.

use std::path::PathBuf;

use gpui_kit::{
    base::LogicalStyledExt,
    component::{
        Disableable, IconName, WindowExt,
        button::{Button, ButtonVariants},
        spinner::Spinner,
    },
    *,
};

use crate::{full_text::full_text, texts::texts, ui, widgets};

/// Where a picture is.
#[derive(Debug, Clone)]
pub(crate) enum Source {
    Website(String),
    File(PathBuf),
}

/// A picture that the player can enlarge.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub(crate) source: Source,
    pub(crate) title: Option<String>,
}

/// The dialog with one of several pictures.
struct Viewer {
    pictures: Vec<Shown>,
    current: usize,
    focus: FocusHandle,
}

/// Shows one of `pictures` in front of the page, with ways to the ones around it.
pub(crate) fn show(pictures: Vec<Shown>, current: usize, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Viewer {
        pictures,
        current,
        focus: cx.focus_handle(),
    });
    let focus = view.read(cx).focus.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let width = widgets::content_size(window).width - px(80.);
        ui::framed(dialog, texts(cx).screenshots.picture, width, cx).child(view.clone())
    });
    // The dialog takes the focus when it opens.
    window.defer(cx, move |window, cx| window.focus(&focus, cx));
}

impl Viewer {
    /// Goes one picture on or back.
    fn go(&mut self, forward: bool, cx: &mut Context<Self>) {
        let next = if forward {
            self.current + 1
        } else {
            self.current.wrapping_sub(1)
        };
        if next < self.pictures.len() {
            self.current = next;
            cx.notify();
        }
    }
}

impl Render for Viewer {
    /// Draws the picture, with buttons for the ones before and after it.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        let Some(shown) = self.pictures.get(self.current).cloned() else {
            return div().into_any_element();
        };
        let picture = match &shown.source {
            Source::Website(address) => img(address.clone()),
            Source::File(path) => img(path.clone()),
        };
        let failed = texts.screenshots.picture_failed;
        let picture = picture
            .size_full()
            .object_fit(ObjectFit::Contain)
            .with_loading(|| Spinner::new().into_any_element())
            .with_fallback(move || div().child(failed).into_any_element());

        let is_rtl = base::LayoutDirection::global(cx).is_rtl();
        let (back, on) = if is_rtl {
            (IconName::ChevronRight, IconName::ChevronLeft)
        } else {
            (IconName::ChevronLeft, IconName::ChevronRight)
        };
        let step = |id, icon, name, forward, possible: bool| {
            widgets::icon_button(id, icon, name, px(32.))
                .disabled(!possible)
                .on_click(cx.listener(move |this, _, _, cx| this.go(forward, cx)))
        };
        let last = self.pictures.len() - 1;
        let steps = (last > 0).then(|| {
            widgets::row(cx)
                .flex_none()
                .gap(px(6.))
                .child(step(
                    "back",
                    back,
                    texts.screenshots.previous_picture,
                    false,
                    self.current > 0,
                ))
                .child(step(
                    "on",
                    on,
                    texts.screenshots.next_picture,
                    true,
                    self.current < last,
                ))
        });
        let count = (last > 0).then(|| format!("{} / {}", self.current + 1, last + 1));
        let outside = Button::new("open-outside")
            .ghost()
            .label(texts.screenshots.open_outside)
            .on_click(move |_, _, cx| match &shown.source {
                Source::Website(address) => cx.open_url(address),
                Source::File(path) => cx.open_with_system(path),
            });

        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "right" => this.go(!is_rtl, cx),
                    "left" => this.go(is_rtl, cx),
                    _ => {}
                }
            }))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .h((widgets::content_size(window).height - px(200.)).max(px(120.)))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture),
            )
            .child(
                widgets::row(cx)
                    .gap(px(10.))
                    .children(steps)
                    .children(count.map(|it| widgets::note(it, cx).flex_none()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_start(cx)
                            .children(shown.title.map(full_text)),
                    )
                    .child(outside),
            )
            .into_any_element()
    }
}
