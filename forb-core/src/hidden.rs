//! Programs without a window of their own.

use std::process::Command;

/// Keeps the window of a terminal away that Windows would open for `command`.
#[cfg_attr(not(windows), expect(unused_mut))]
pub(crate) fn hidden(mut command: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    command
}
