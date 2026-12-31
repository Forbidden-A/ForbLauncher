//! The icon in macOS's menu bar, with the games to start or stop.

use std::{cell::RefCell, io};

use forb_blackmagic::menu_bar::Icon;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use tracing::warn;

use crate::menu_bar_icon::{Line, MenuBarIcon};

/// What the icon is called, and what it says without a picture.
const NAME: &str = "Forb";

/// The icon that's shown now.
struct Shown {
    item: Icon,
    lines: Vec<Line>,
    icon: MenuBarIcon,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// Whether macOS shows the icon, which the player can forbid in the system's settings.
pub(crate) fn is_there() -> bool {
    SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(|it| it.item.is_there()))
}

/// Shows the icon on the main thread, returning the numbers of the lines that get clicked,
/// or `None` if it's already there.
pub(crate) fn show() -> Option<UnboundedReceiver<usize>> {
    SHOWN.with_borrow_mut(|shown| {
        if shown.is_some() {
            return None;
        }
        let (click_sender, click_receiver) = unbounded();
        let item = Icon::new(move |line| match line {
            Ok(line) => {
                let _ = click_sender.unbounded_send(line);
            }
            Err(error) => warn!("a click in the menu bar didn't work: {error}"),
        });
        let item = item
            .inspect_err(|error| warn!("can't show an icon in the menu bar: {error}"))
            .ok()?;
        let icon = MenuBarIcon::default();
        if let Err(error) = draw(&item, icon).or_else(|_| item.set_title(NAME)) {
            warn!("the icon in the menu bar stays empty: {error}");
        }
        *shown = Some(Shown {
            item,
            lines: Vec::new(),
            icon,
        });
        Some(click_receiver)
    })
}

/// Changes what the icon says about games and downloads.
pub(crate) fn set_icon(icon: MenuBarIcon) {
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if shown.icon == icon {
            return;
        }
        shown.icon = icon;
        if let Err(error) = draw(&shown.item, icon) {
            warn!("can't change the icon in the menu bar: {error}");
        }
    });
}

/// Draws the picture into the icon.
fn draw(item: &Icon, icon: MenuBarIcon) -> io::Result<()> {
    let drawn = icon.draw().ok_or(io::ErrorKind::InvalidData)?;
    item.set_picture(&drawn.png, (drawn.width, drawn.height), NAME)
}

/// Removes the icon.
pub(crate) fn hide() {
    if let Some(shown) = SHOWN.with_borrow_mut(Option::take) {
        shown.item.remove();
    }
}

/// Changes what's in the menu.
pub(crate) fn set_lines(lines: Vec<Line>) {
    SHOWN.with_borrow_mut(|shown| {
        let Some(shown) = shown else {
            return;
        };
        if shown.lines != lines {
            shown.item.set_lines(&lines);
            shown.lines = lines;
        }
    });
}
