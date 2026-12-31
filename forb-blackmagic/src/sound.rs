//! The sounds that a player chose in Windows.

use std::io;

use windows::Win32::{System::Diagnostics::Debug::MessageBeep, UI::WindowsAndMessaging::MB_OK};

use crate::windows_error::failed;

/// Plays the default sound of messages.
pub fn play_message() -> io::Result<()> {
    // SAFETY: It gets nothing but the number of a sound.
    unsafe { MessageBeep(MB_OK) }.map_err(failed)
}
