//! The windows of other programs on Windows.

use std::io;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
        },
    },
    core::BOOL,
};

use crate::{caught::caught, windows_error::failed};

/// What became of the visible windows of a process.
#[derive(Debug, Default)]
pub struct Closing {
    /// How many were asked to close.
    pub asked: usize,
    /// Why others couldn't be asked.
    pub failed: Vec<io::Error>,
}

/// The search for the windows of a process.
struct Search {
    process: u32,
    closing: Closing,
    crash: Option<io::Error>,
}

impl Search {
    /// Looks at one window, and notes it if it's visible and belongs to the process.
    fn look_at(&mut self, window: HWND) {
        let mut process = 0;
        // SAFETY: The system only writes the number, which stays at zero for a window that's
        // gone.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
        // SAFETY: A window that's gone isn't visible.
        if process != self.process || !unsafe { IsWindowVisible(window) }.as_bool() {
            return;
        }
        // SAFETY: The message has no pointers, and a window that's gone only makes this fail.
        match unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
            Ok(()) => self.closing.asked += 1,
            Err(error) => self.closing.failed.push(failed(error)),
        }
    }
}

/// Gets every window from the system, returning whether it wants more.
unsafe extern "system" fn look_at(window: HWND, search: LPARAM) -> BOOL {
    // SAFETY: `EnumWindows` hands over the search that it got, which nothing else uses.
    let search = unsafe { &mut *(search.0 as *mut Search) };
    search.crash = caught(|| search.look_at(window)).err();
    search.crash.is_none().into()
}

/// Asks every visible window of `process` to close, like its × does, without waiting.
pub fn close_all_of(process: u32) -> io::Result<Closing> {
    let mut search = Search {
        process,
        closing: Closing::default(),
        crash: None,
    };
    // SAFETY: The search lives until every window was looked at, which happens in here.
    let looked = unsafe { EnumWindows(Some(look_at), LPARAM(&raw mut search as isize)) };
    if let Some(crash) = search.crash {
        return Err(crash);
    }
    looked.map_err(failed)?;
    Ok(search.closing)
}

#[cfg(test)]
mod test_window {
    use super::close_all_of;

    #[test]
    fn a_process_without_windows_has_none() {
        // The first has none, the second is the system's own, and the third can't exist.
        for process in [std::process::id(), 0, u32::MAX] {
            let closing = close_all_of(process).unwrap();
            assert!(closing.asked == 0 && closing.failed.is_empty());
        }
    }
}
