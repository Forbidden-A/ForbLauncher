//! The icon in the notification area of Windows, with the games to start or stop.

use std::{
    cell::RefCell,
    sync::{Mutex, PoisonError, mpsc},
};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use tracing::warn;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETVERSION, NIN_SELECT, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos,
                GetMessageW, HICON, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
                RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TPM_LAYOUTRTL,
                TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP,
                WM_CONTEXTMENU, WM_DESTROY, WM_NULL, WNDCLASSW, WS_POPUP,
            },
        },
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

use crate::{
    menu_bar_icon::{Line, MenuBarIcon},
    ui::run_in_background,
    widgets::is_rtl,
};

/// Tells the picture apart from light and dark taskbars.
const COLOR: [u8; 3] = [0x7d, 0xb4, 0x5f];
/// The line of the menu that shows Forb's window.
const SHOW_FORB: usize = 0;
/// The message about something that the player did with the icon.
const USED: u32 = WM_APP + 1;
/// The message that there are changes to show.
const CHANGED: u32 = WM_APP + 2;
/// Like `NIN_SELECT`, with the keyboard.
const KEY_SELECT: u32 = NIN_SELECT | 1;

enum Change {
    Icon(MenuBarIcon),
    Lines(Vec<Line>),
    Gone,
}

/// The icon's own window, which gets its messages and is never shown.
#[derive(Clone, Copy)]
struct Receiver(HWND);

// SAFETY: Other threads only post messages to it, which every thread may.
unsafe impl Send for Receiver {}

struct Shown {
    changes: mpsc::Sender<Change>,
    /// `None` until its thread made it.
    receiver: Option<Receiver>,
    icon: MenuBarIcon,
    lines: Vec<Line>,
}

impl Shown {
    fn change(&self, change: Change) {
        let _ = self.changes.send(change);
        if let Some(Receiver(window)) = self.receiver {
            // SAFETY: A window that's gone only makes this fail.
            let _ = unsafe { PostMessageW(Some(window), CHANGED, WPARAM(0), LPARAM(0)) };
        }
    }
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

fn with_shown<T>(work: impl FnOnce(&mut Option<Shown>) -> T) -> T {
    work(&mut SHOWN.lock().unwrap_or_else(PoisonError::into_inner))
}

/// What the thread of the icon knows.
struct Tray {
    changes: mpsc::Receiver<Change>,
    clicked: UnboundedSender<usize>,
    icon: MenuBarIcon,
    lines: Vec<Line>,
    /// What the taskbar says after it started again, e.g., after a crash.
    taskbar_created: u32,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

fn with_tray<T>(work: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    TRAY.with_borrow_mut(|tray| tray.as_mut().map(work))
}

/// Whether the icon is there, which brings back a hidden window.
pub(crate) fn is_there() -> bool {
    with_shown(|shown| shown.as_ref().is_some_and(|it| it.receiver.is_some()))
}

/// Shows the icon, returning the numbers of the lines that get clicked, or `None` if it's
/// already there.
pub(crate) fn show() -> Option<UnboundedReceiver<usize>> {
    with_shown(|shown| {
        if shown.is_some() {
            return None;
        }
        let (clicked, clicks) = unbounded();
        let (changes, wanted) = mpsc::channel();
        run_in_background("tray", move || {
            if let Err(error) = keep(clicked, wanted) {
                warn!("can't show an icon in the taskbar: {error}");
            }
        });
        *shown = Some(Shown {
            changes,
            receiver: None,
            icon: MenuBarIcon::default(),
            lines: Vec::new(),
        });
        Some(clicks)
    })
}

/// Changes what the icon says about games and downloads.
pub(crate) fn set_icon(icon: MenuBarIcon) {
    with_shown(|shown| {
        if let Some(shown) = shown
            && shown.icon != icon
        {
            shown.icon = icon;
            shown.change(Change::Icon(icon));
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
            shown.change(Change::Lines(lines));
        }
    });
}

pub(crate) fn hide() {
    if let Some(shown) = with_shown(Option::take) {
        shown.change(Change::Gone);
    }
}

/// Shows the icon with the `changes` until it should be gone.
fn keep(clicked: UnboundedSender<usize>, changes: mpsc::Receiver<Change>) -> Result<()> {
    let class = w!("ForbTray");
    // SAFETY: The window belongs to this thread, and the texts live as long as Forb.
    unsafe {
        let about = WNDCLASSW {
            lpfnWndProc: Some(receive),
            lpszClassName: class,
            ..WNDCLASSW::default()
        };
        // It's still registered the second time.
        RegisterClassW(&raw const about);
        TRAY.set(Some(Tray {
            changes,
            clicked,
            icon: MenuBarIcon::default(),
            lines: Vec::new(),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        }));
        let (style, name) = (WINDOW_EX_STYLE::default(), PCWSTR::null());
        let window = CreateWindowExW(
            style, class, name, WS_POPUP, 0, 0, 0, 0, None, None, None, None,
        )?;
        if !add(window) {
            let error = Error::from_thread();
            let _ = DestroyWindow(window);
            return Err(error);
        }
        with_shown(|shown| {
            if let Some(shown) = shown {
                shown.receiver = Some(Receiver(window));
            }
        });
        // Whatever changed before others knew the window.
        show_changes(window);

        let mut message = MSG::default();
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&raw const message);
        }
    }
    TRAY.set(None);
    Ok(())
}

/// Gets every message for the icon's `window`.
extern "system" fn receive(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        USED => match long.0 as u32 & 0xffff {
            NIN_SELECT | KEY_SELECT => click(SHOW_FORB),
            WM_CONTEXTMENU => show_menu(window),
            _ => {}
        },
        CHANGED => show_changes(window),
        // SAFETY: This only ends the loop of the thread that's here.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        message if with_tray(|it| it.taskbar_created) == Some(message) => {
            add(window);
        }
        // SAFETY: These are the values that the system sent.
        _ => return unsafe { DefWindowProcW(window, message, wide, long) },
    }
    LRESULT(0)
}

fn click(line: usize) {
    with_tray(|it| it.clicked.unbounded_send(line));
}

fn show_changes(window: HWND) {
    let changes = with_tray(|it| it.changes.try_iter().collect::<Vec<_>>());
    for change in changes.into_iter().flatten() {
        match change {
            Change::Icon(icon) => {
                with_tray(|it| it.icon = icon);
                notify(window, NIM_MODIFY);
            }
            Change::Lines(lines) => {
                with_tray(|it| it.lines = lines);
            }
            Change::Gone => {
                notify(window, NIM_DELETE);
                // SAFETY: The window belongs to this thread.
                let _ = unsafe { DestroyWindow(window) };
                return;
            }
        }
    }
}

/// Puts the icon into the taskbar, returning whether that worked.
fn add(window: HWND) -> bool {
    notify(window, NIM_ADD) && notify(window, NIM_SETVERSION)
}

/// Tells the taskbar about the icon.
fn notify(window: HWND, what: NOTIFY_ICON_MESSAGE) -> bool {
    let icon = with_tray(|it| it.icon).and_then(drawn);
    let mut about = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: USED,
        hIcon: icon.unwrap_or_default(),
        Anonymous: NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        },
        ..NOTIFYICONDATAW::default()
    };
    for (to, from) in about.szTip.iter_mut().zip("Forb".encode_utf16()) {
        *to = from;
    }
    // SAFETY: The taskbar copies everything, and the icon is only used here.
    unsafe {
        let is_done = Shell_NotifyIconW(what, &raw const about).as_bool();
        if let Some(icon) = icon {
            let _ = DestroyIcon(icon);
        }
        is_done
    }
}

/// The picture as an icon, with the same space on every side.
fn drawn(icon: MenuBarIcon) -> Option<HICON> {
    let picture = icon.picture()?;
    let (width, height) = picture.dimensions();
    let size = width.max(height);
    let (left, top) = ((size - width) / 2, (size - height) / 2);
    let mut colors = vec![0; (size * size * 4) as usize];
    for (x, y, pixel) in picture.enumerate_pixels() {
        let start = (((y + top) * size + x + left) * 4) as usize;
        let [red, green, blue] = COLOR;
        colors[start..start + 4].copy_from_slice(&[blue, green, red, pixel.0[3]]);
    }
    // One bit for each pixel, in rows of whole words, which the colours make useless.
    let mask = vec![0; (size.div_ceil(16) * 2 * size) as usize];
    let side = size as i32;
    // SAFETY: Both pictures have as many bytes as their size needs.
    unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), colors.as_ptr()) }.ok()
}

/// Shows the menu next to the pointer until the player chose something.
fn show_menu(window: HWND) {
    let Some(lines) = with_tray(|it| it.lines.clone()) else {
        return;
    };
    let chosen = choose(window, &lines).unwrap_or_else(|error| {
        warn!("can't show the menu of the icon: {error}");
        None
    });
    if let Some(line) = chosen {
        click(line);
    }
}

fn choose(window: HWND, lines: &[Line]) -> Result<Option<usize>> {
    let has_arabic = |line: &Line| matches!(line, Line::Item(name) if name.contains(is_rtl));
    let mut how = TPM_RETURNCMD | TPM_NONOTIFY;
    if lines.iter().any(has_arabic) {
        how |= TPM_LAYOUTRTL;
    }
    // SAFETY: The menu is only used here, and the system copies its texts.
    unsafe {
        let menu = CreatePopupMenu()?;
        for (index, line) in lines.iter().enumerate() {
            // Zero means that nothing was chosen.
            let _ = match line {
                Line::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, None),
                // A single one would mark a key.
                Line::Item(name) => {
                    let name = HSTRING::from(name.replace('&', "&&"));
                    AppendMenuW(menu, MF_STRING, index + 1, &name)
                }
            };
        }
        let mut pointer = POINT::default();
        let _ = GetCursorPos(&raw mut pointer);
        // Without both of these, a click elsewhere wouldn't close the menu.
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenu(menu, how, pointer.x, pointer.y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        Ok(usize::try_from(chosen.0)
            .ok()
            .and_then(|it| it.checked_sub(1)))
    }
}
