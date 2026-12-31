//! The icon in the tray of Linux desktops, with the games to start or stop.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use futures::{
    StreamExt,
    channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
    executor::block_on,
};
use ksni::{
    Category, Icon, MenuItem, OfflineReason, ToolTip, Tray, TrayMethods, menu::StandardItem,
};
use tracing::info;

use crate::{
    menu_bar_icon::{Line, MenuBarIcon},
    ui::run_in_background,
};

const ID: &str = "io.github.forbidden-a.forb";
/// Tells the picture apart from light and dark panels.
const COLOR: [u8; 3] = [0x7d, 0xb4, 0x5f];
/// The line of the menu that shows Forb's window.
const SHOW_FORB: usize = 0;

struct ForbTray {
    lines: Vec<Line>,
    icon: MenuBarIcon,
    click_sender: UnboundedSender<usize>,
    is_there: Arc<AtomicBool>,
}

impl Tray for ForbTray {
    /// What desktops know the icon by.
    fn id(&self) -> String {
        ID.into()
    }

    /// The name of the icon.
    fn title(&self) -> String {
        "Forb".into()
    }

    /// What kind of program it's for.
    fn category(&self) -> Category {
        Category::ApplicationStatus
    }

    /// The current picture.
    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icon.picture().map(pixmap).into_iter().collect()
    }

    /// The text under the pointer.
    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.title(),
            ..ToolTip::default()
        }
    }

    /// Shows Forb after a click on the icon.
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.click_sender.unbounded_send(SHOW_FORB);
    }

    /// The lines of the menu.
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let items = self.lines.iter().enumerate();
        let items = items.map(|(index, line)| match line {
            Line::Separator => MenuItem::Separator,
            Line::Item(name) => StandardItem {
                // A single one would mark a key.
                label: name.replace('_', "__"),
                activate: Box::new(move |this: &mut Self| {
                    let _ = this.click_sender.unbounded_send(index);
                }),
                ..StandardItem::default()
            }
            .into(),
        });
        items.collect()
    }

    /// Notes that the desktop has a tray again.
    fn watcher_online(&self) {
        self.is_there.store(true, Ordering::Relaxed);
    }

    /// Notes that the tray is gone, and shows Forb.
    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        info!("the tray is gone: {reason:?}");
        self.is_there.store(false, Ordering::Relaxed);
        // Nobody could open a hidden window anymore.
        let _ = self.click_sender.unbounded_send(SHOW_FORB);
        true
    }
}

/// The picture as trays want it, with the same space on every side.
fn pixmap(picture: image::RgbaImage) -> Icon {
    let (width, height) = picture.dimensions();
    let size = width.max(height);
    let (left, top) = ((size - width) / 2, (size - height) / 2);
    let mut data = vec![0; (size * size * 4) as usize];
    for (x, y, pixel) in picture.enumerate_pixels() {
        let start = (((y + top) * size + x + left) * 4) as usize;
        let [red, green, blue] = COLOR;
        data[start..start + 4].copy_from_slice(&[pixel.0[3], red, green, blue]);
    }
    Icon {
        width: size as i32,
        height: size as i32,
        data,
    }
}

enum Change {
    Icon(MenuBarIcon),
    Lines(Vec<Line>),
}

struct Shown {
    changes: UnboundedSender<Change>,
    is_there: Arc<AtomicBool>,
    icon: MenuBarIcon,
    lines: Vec<Line>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

/// Runs `work` with the icon that's shown, if there's one.
fn with_shown<T>(work: impl FnOnce(&mut Option<Shown>) -> T) -> T {
    work(&mut SHOWN.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Whether the desktop shows the icon, as some have no tray.
pub(crate) fn is_there() -> bool {
    with_shown(|shown| {
        let shown = shown.as_ref();
        shown.is_some_and(|it| it.is_there.load(Ordering::Relaxed))
    })
}

/// Shows the icon, returning the numbers of the lines that get clicked, or `None` if it's
/// already there.
pub(crate) fn show() -> Option<UnboundedReceiver<usize>> {
    with_shown(|shown| {
        if shown.is_some() {
            return None;
        }
        let (click_sender, click_receiver) = unbounded();
        let (change_sender, change_receiver) = unbounded();
        let is_there = Arc::new(AtomicBool::new(false));
        let tray = ForbTray {
            lines: Vec::new(),
            icon: MenuBarIcon::default(),
            click_sender,
            is_there: is_there.clone(),
        };
        run_in_background("tray", move || block_on(keep(tray, change_receiver)));
        *shown = Some(Shown {
            changes,
            is_there,
            icon: MenuBarIcon::default(),
            lines: Vec::new(),
        });
        Some(click_receiver)
    })
}

/// Shows `tray` with every change that arrives, until there can't be more.
async fn keep(tray: ForbTray, mut change_receiver: UnboundedReceiver<Change>) {
    let is_there = tray.is_there.clone();
    let handle = match tray.spawn().await {
        Ok(handle) => handle,
        Err(error) => {
            info!("this desktop has no tray: {error}");
            return;
        }
    };
    is_there.store(true, Ordering::Relaxed);
    while let Some(change) = change_receiver.next().await {
        let changed = handle.update(|tray| match change {
            Change::Icon(icon) => tray.icon = icon,
            Change::Lines(lines) => tray.lines = lines,
        });
        if changed.await.is_none() {
            break;
        }
    }
    is_there.store(false, Ordering::Relaxed);
    handle.shutdown().await;
}

/// Changes what the icon says about games and downloads.
pub(crate) fn set_icon(icon: MenuBarIcon) {
    with_shown(|shown| {
        if let Some(shown) = shown
            && shown.icon != icon
        {
            shown.icon = icon;
            let _ = shown.changes.unbounded_send(Change::Icon(icon));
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
            let _ = shown.changes.unbounded_send(Change::Lines(lines));
        }
    });
}

/// Removes the icon.
pub(crate) fn hide() {
    with_shown(Option::take);
}
