//! Showing and hiding Forb's window, and quitting without throwing somebody out of a server.

use gpui_kit::*;

use super::{Risk, confirm};
use crate::{store::Store, texts::texts};

/// Hides Forb's window and its icon in the Dock.
#[cfg(target_os = "macos")]
pub(crate) fn stay_in_menu_bar(cx: &mut App) {
    hide(cx);
    cx.set_activation_policy(ActivationPolicy::Accessory);
}

/// Shows Forb's window, and its icon in the Dock.
#[cfg(target_os = "macos")]
pub(crate) fn come_to_front(cx: &mut App) {
    // The other way around, macOS wouldn't show Forb's menus.
    cx.set_activation_policy(ActivationPolicy::Regular);
    cx.activate(true);
}

/// Hides Forb's window, which the Dock brings back.
#[cfg(target_os = "macos")]
pub(crate) fn hide(cx: &mut App) {
    cx.hide();
}

/// Closes Forb's window without quitting.
#[cfg(not(target_os = "macos"))]
pub(crate) fn stay_in_menu_bar(cx: &mut App) {
    cx.set_quit_mode(QuitMode::Explicit);
    change_windows(cx, |window| window.remove_window());
}

/// Shows Forb's window, or a new one if it was closed.
#[cfg(not(target_os = "macos"))]
pub(crate) fn come_to_front(cx: &mut App) {
    // The store can be in use until then.
    cx.defer(|cx| {
        if cx.windows().is_empty() {
            crate::open_main_window(cx);
        }
        cx.set_quit_mode(QuitMode::LastWindowClosed);
    });
    change_windows(cx, |window| window.activate_window());
}

/// Minimizes Forb's window, as other systems have no Dock to bring it back.
#[cfg(not(target_os = "macos"))]
pub(crate) fn hide(cx: &mut App) {
    change_windows(cx, |window| window.minimize_window());
}

/// Changes every window once nothing uses them anymore.
#[cfg(not(target_os = "macos"))]
fn change_windows(cx: &mut App, change: impl Fn(&mut Window) + 'static) {
    cx.defer(move |cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| change(window));
        }
    });
}

/// Whether the window may close, which hides it if Forb stays in the menu bar, and asks if
/// that would throw somebody out of a server.
pub(crate) fn may_close(cx: &mut App) -> bool {
    if Store::global(cx).read(cx).can_stay_in_menu_bar() {
        stay_in_menu_bar(cx);
        return false;
    }
    let has_servers = Store::global(cx).read(cx).has_servers();
    if has_servers {
        quit(cx);
    }
    !has_servers
}

/// Quits, after asking if that would throw somebody out of a server.
pub(crate) fn quit(cx: &mut App) {
    let texts = texts(cx);
    leave(
        texts.window.quit_server,
        texts.window.stop_and_quit,
        |cx| cx.quit(),
        cx,
    );
}

/// Starts Forb again, after asking if that would throw somebody out of a server.
pub(crate) fn restart(cx: &mut App) {
    let texts = texts(cx);
    let (title, ok_label) = (texts.window.restart_server, texts.window.stop_and_restart);
    leave(title, ok_label, |cx| cx.restart(), cx);
}

/// Runs `then`, which ends Forb, after asking if that would throw somebody out of a server.
fn leave(title: &'static str, ok_label: &'static str, then: fn(&mut App), cx: &mut App) {
    // The window or the store can be in use until then.
    cx.defer(move |cx| {
        let window = cx.windows().into_iter().next();
        let has_servers = Store::try_global(cx).is_some_and(|it| it.read(cx).has_servers());
        let Some(window) = window.filter(|_| has_servers) else {
            return then(cx);
        };
        come_to_front(cx);
        let _ = window.update(cx, |_, window, cx| {
            confirm(
                title,
                texts(cx).window.quit_server_details,
                ok_label,
                Risk::Dangerous,
                move |_, cx| {
                    let store = Store::global(cx);
                    store.update(cx, |store, cx| store.stop_servers_and(then, cx));
                },
                window,
                cx,
            );
        });
    });
}
