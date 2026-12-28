//! Messages from the system while Forb isn't in front.

#[cfg(not(windows))]
use std::{
    process::{Command, Stdio},
    thread,
};

use gpui_kit::*;
#[cfg(not(windows))]
use tracing::warn;
#[cfg(windows)]
use windows::Win32::{System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_OK};

#[cfg(windows)]
use crate::ui;

/// Takes the texts as arguments instead of code.
#[cfg(target_os = "macos")]
const SCRIPT: &str = "on run {about, body, noise}
if noise is \"\" then
display notification body with title about
else
display notification body with title about sound name noise
end if
end run";

/// Lets a click on a message show Forb.
#[cfg(windows)]
pub(crate) fn listen(cx: &App) {
    cx.on_system_notification_response(|_, cx| ui::come_to_front(cx));
}

/// Shows a message, if that's possible.
#[cfg(windows)]
pub(crate) fn notify(title: &str, body: &str, with_sound: bool, cx: &App) {
    cx.show_system_notification(SystemNotification {
        // A newer one about the same thing takes its place.
        tag: title.to_owned().into(),
        title: title.to_owned().into(),
        body: body.to_owned().into(),
        actions: Vec::new(),
    });
    if with_sound {
        // SAFETY: It only plays a sound, and silence is fine too.
        let _ = unsafe { MessageBeep(MB_OK) };
    }
}

/// Shows a message, if that's possible.
#[cfg(not(windows))]
pub(crate) fn notify(title: &str, body: &str, with_sound: bool, _: &App) {
    #[cfg(target_os = "macos")]
    let command = Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT, title, body])
        .arg(if with_sound { "Glass" } else { "" })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    #[cfg(not(target_os = "macos"))]
    let command = Command::new("notify-send")
        .arg("--app-name=Forb")
        .args(with_sound.then_some("--hint=string:sound-name:message-new-instant"))
        .args(["--", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match command {
        // Otherwise it stays as a zombie.
        Ok(mut child) => drop(thread::spawn(move || child.wait())),
        Err(error) => warn!("can't show a notification: {error}"),
    }
}
