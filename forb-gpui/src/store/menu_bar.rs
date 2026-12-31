//! The menu of Forb's icon in the menu bar or tray, and what its lines do.

use std::time::Duration;

use forb_core::{InstanceId, PlayState};
use futures::StreamExt;
use gpui_kit::*;

use super::Store;
#[cfg(target_os = "macos")]
use crate::menu_bar;
#[cfg(target_os = "linux")]
use crate::tray as menu_bar;
#[cfg(windows)]
use crate::tray_windows as menu_bar;
use crate::{
    menu_bar_icon::{Line, MenuBarIcon},
    texts, ui,
};

/// How many instances the menu in the menu bar has.
const MENU_BAR_INSTANCES: usize = 6;
/// How often to look whether the system shows a new icon, and how long to wait in between.
const ICON_CHECKS: usize = 20;
const ICON_DELAY: Duration = Duration::from_millis(50);

/// What clicking a line of the menu does.
#[derive(Debug, Clone)]
pub(super) enum MenuBarItem {
    ShowForb,
    Instance(InstanceId),
    Quit,
}

impl Store {
    /// Whether Forb can be opened again without its window.
    pub(crate) fn can_stay_in_menu_bar(&self) -> bool {
        self.has_menu_bar_icon() && menu_bar::is_there()
    }

    /// Leaves only the icon of Forb while a game runs, or hides the window like any other if
    /// the system doesn't show the icon.
    pub(super) fn go_to_menu_bar(&mut self, cx: &mut Context<Self>) {
        self.show_menu_bar(cx);
        cx.spawn(async move |this, cx| {
            for _ in 0..ICON_CHECKS {
                let is_there = this.read_with(cx, |this, _| this.can_stay_in_menu_bar());
                if is_there.unwrap_or(true) {
                    break;
                }
                cx.background_executor().timer(ICON_DELAY).await;
            }
            let _ = this.update(cx, |this, cx| {
                // The game can be over by now.
                if !this.playing.wants_hidden {
                    return;
                }
                if this.can_stay_in_menu_bar() {
                    ui::stay_in_menu_bar(cx);
                } else {
                    ui::hide(cx);
                }
            });
        })
        .detach();
    }

    /// Shows the icon in the menu bar with what happens and what it can do now, or hides it.
    pub(super) fn show_menu_bar(&mut self, cx: &mut Context<Self>) {
        if !self.has_menu_bar_icon() {
            menu_bar::hide();
            return;
        }

        if let Some(mut clicks) = menu_bar::show() {
            cx.spawn(async move |this, cx| {
                while let Some(line) = clicks.next().await {
                    let update_result = this.update(cx, |this, cx| this.menu_bar_clicked(line, cx));
                    if update_result.is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        let texts = texts::texts(cx);
        let mut lines = vec![(MenuBarItem::ShowForb, texts.messages.show_forb.to_owned())];
        let recent = self.instances.recent(&self.games);
        for instance in recent.into_iter().take(MENU_BAR_INSTANCES) {
            let text = match self.play_state(&instance.id) {
                PlayState::Ready => (texts.messages.play_this)(&instance.name),
                _ => (texts.messages.stop_this)(&instance.name),
            };
            lines.push((MenuBarItem::Instance(instance.id.clone()), text));
        }
        lines.push((MenuBarItem::Quit, texts.common.quit.to_owned()));

        let last_index = lines.len() - 1;
        let mut menu_lines = Vec::new();
        self.menu_bar_items.clear();
        for (index, (item, text)) in lines.into_iter().enumerate() {
            if index == 1 || index == last_index {
                menu_lines.push(Line::Separator);
                self.menu_bar_items.push(None);
            }
            menu_lines.push(Line::Item(text));
            self.menu_bar_items.push(Some(item));
        }
        menu_bar::set_lines(menu_lines);
        let progress = self.tasks.fraction();
        menu_bar::set_icon(MenuBarIcon::new(self.games.is_playing(), progress));
    }

    /// Runs the action of a clicked line.
    fn menu_bar_clicked(&mut self, line: usize, cx: &mut Context<Self>) {
        match self.menu_bar_items.get(line).cloned().flatten() {
            Some(MenuBarItem::ShowForb) => ui::come_to_front(cx),
            Some(MenuBarItem::Instance(id)) => self.play_or_stop(&id, cx),
            Some(MenuBarItem::Quit) => ui::quit(cx),
            None => {}
        }
    }
}
