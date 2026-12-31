//! The window for when Forb can't start.

use std::path::Path;

use forb_core::{Dir, ForbError};
use gpui_kit::{
    base::LogicalStyledExt,
    component::{
        TitleBar,
        button::{Button, ButtonVariants},
    },
    *,
};

use crate::{texts::texts, theme::look, ui, widgets, window::tabs::TOP_BAR};

/// Shown when Forb can't start.
pub(crate) struct FailedWindow {
    pub(crate) error: ForbError,
}

impl FailedWindow {
    /// What the player can do if the folder with Forb's files isn't there.
    fn ways_out(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !matches!(self.error, ForbError::NoDataFolder(_)) {
            return None;
        }
        let texts = texts(cx);
        let retry = Button::new("try-again")
            .primary()
            .label(texts.window.try_again_now)
            .on_click(|_, _, cx| cx.restart());
        let choose = Button::new("choose-folder")
            .label(texts.window.choose_other_folder)
            .on_click(cx.listener(|_, _, _, cx| {
                ui::choose_one(ui::Wanted::Folder, cx, |this, folder, cx| {
                    this.use_folder(Some(&folder), cx);
                });
            }));
        let start_fresh = Button::new("start-fresh")
            .label(texts.window.start_fresh)
            .on_click(cx.listener(|this, _, _, cx| this.use_folder(None, cx)));
        let buttons = widgets::row(cx)
            .gap(px(10.))
            .child(retry)
            .child(choose)
            .child(start_fresh);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(buttons)
                .child(widgets::hint(texts.window.start_fresh_hint, cx)),
        )
    }

    /// Restarts Forb with its files in `folder`, or in the default place.
    fn use_folder(&mut self, folder: Option<&Path>, cx: &mut Context<Self>) {
        match Dir::use_folder(folder) {
            Ok(()) => cx.restart(),
            Err(error) => self.error = error,
        }
        cx.notify();
    }
}

impl Render for FailedWindow {
    /// Draws what went wrong and what the player can do about it.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let texts = texts(cx);
        div()
            .size_full()
            .bg(look(cx).window)
            .text_color(look(cx).text)
            .flex()
            .flex_col()
            .text_start(cx)
            .child(TitleBar::new().h(TOP_BAR))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(40.))
                    .pt(px(80.))
                    .child(widgets::title(texts.window.cannot_start, cx))
                    .child(widgets::paragraph(texts.error(&self.error), cx))
                    .children(self.ways_out(cx)),
            )
    }
}
