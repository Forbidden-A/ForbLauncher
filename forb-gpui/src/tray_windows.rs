//! The icon in the notification area of Windows, with the games to start or stop.

use std::sync::{Mutex, PoisonError};

use forb_blackmagic::tray::{Event, Picture, Tray};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use tracing::warn;

use crate::{
    menu_bar_icon::{Line, MenuBarIcon},
    ui::run_in_background,
    widgets::is_rtl,
};

/// Tells the picture apart from light and dark taskbars.
const COLOR: [u8; 3] = [0x7d, 0xb4, 0x5f];
/// The line of the menu that shows Forb's window.
const SHOW_FORB: usize = 0;

struct Shown {
    tray: Tray,
    icon: MenuBarIcon,
    lines: Vec<Line>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

/// Runs `work` with the icon that's shown, if there's one.
fn with_shown<T>(work: impl FnOnce(&mut Option<Shown>) -> T) -> T {
    work(&mut SHOWN.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Whether the icon is there, which brings back a hidden window.
pub(crate) fn is_there() -> bool {
    with_shown(|shown| shown.as_ref().is_some_and(|it| it.tray.is_there()))
}

/// Shows the icon, returning the numbers of the lines that get clicked, or `None` if it's
/// already there.
pub(crate) fn show() -> Option<UnboundedReceiver<usize>> {
    with_shown(|shown| {
        if shown.is_some() {
            return None;
        }
        let (click_sender, click_receiver) = unbounded();
        let icon = MenuBarIcon::default();
        let (tray, keeper) = Tray::new("Forb", drawn(icon), move |event| {
            let line = match event {
                Event::Selected => SHOW_FORB,
                Event::Chosen(line) => line,
                Event::Failed(error) => {
                    warn!("a part of the icon in the taskbar doesn't work: {error}");
                    return;
                }
            };
            let _ = click_sender.unbounded_send(line);
        });
        run_in_background("tray", move || {
            if let Err(error) = keeper.keep() {
                warn!("can't show an icon in the taskbar: {error}");
            }
        });
        *shown = Some(Shown {
            tray,
            icon,
            lines: Vec::new(),
        });
        Some(click_receiver)
    })
}

/// Changes what the icon says about games and downloads.
pub(crate) fn set_icon(icon: MenuBarIcon) {
    with_shown(|shown| {
        if let Some(shown) = shown
            && shown.icon != icon
        {
            shown.icon = icon;
            if let Err(error) = shown.tray.set_picture(drawn(icon)) {
                warn!("can't change the icon in the taskbar: {error}");
            }
        }
    });
}

/// Changes what's in the menu.
pub(crate) fn set_lines(lines: Vec<Line>) {
    with_shown(|shown| {
        if let Some(shown) = shown
            && shown.lines != lines
        {
            shown.lines.clone_from(&lines);
            let has_arabic =
                |line: &Line| matches!(line, Line::Item(name) if name.contains(is_rtl));
            let is_rtl = lines.iter().any(has_arabic);
            if let Err(error) = shown.tray.set_menu(lines, is_rtl) {
                warn!("can't change the menu of the icon in the taskbar: {error}");
            }
        }
    });
}

/// Removes the icon.
pub(crate) fn hide() {
    if let Some(shown) = with_shown(Option::take)
        && let Err(error) = shown.tray.remove()
    {
        warn!("can't remove the icon in the taskbar: {error}");
    }
}

/// The picture in the middle of a square, with the same space on every side.
fn drawn(icon: MenuBarIcon) -> Option<Picture> {
    let picture = icon.picture()?;
    let (width, height) = picture.dimensions();
    let size = width.max(height);
    let (left, top) = ((size - width) / 2, (size - height) / 2);
    let mut colors = vec![0; (size * size * 4) as usize];
    for (x, y, pixel) in picture.enumerate_pixels() {
        let start = (((y + top) * size + x + left) * 4) as usize;
        let [red, green, blue] = COLOR;
        colors[start..start + 4].copy_from_slice(&[red, green, blue, pixel.0[3]]);
    }
    Picture::new(size, colors)
        .inspect_err(|error| warn!("can't draw the icon in the taskbar: {error}"))
        .ok()
}
