//! Programs that start with an administrator's rights on Windows.

use std::{
    ffi::OsString,
    io,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::Path,
};

use windows::{
    Win32::UI::{
        Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_HIDE,
    },
    core::{PCWSTR, w},
};

use crate::{
    windows_error::failed,
    windows_process::{command_line, wait_for},
    windows_text::wide,
};

/// Runs `program` without a window until it ends, returning its exit code, which Windows asks
/// the player about first, blocking.
pub fn run(program: &Path, arguments: &[OsString]) -> io::Result<u32> {
    let (program, line) = (wide(program)?, command_line(arguments)?);
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(line.as_ptr()),
        nShow: SW_HIDE.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: Both texts end with a zero, and live until the program started.
    unsafe { ShellExecuteExW(&raw mut about) }.map_err(failed)?;
    if about.hProcess.is_invalid() {
        return Err(io::Error::other("the system didn't say what it started"));
    }
    // SAFETY: The system opened it for this function, which has to close it.
    let process = unsafe { OwnedHandle::from_raw_handle(about.hProcess.0) };
    wait_for(&process)
}

#[cfg(test)]
mod test_administrator {
    use std::path::Path;

    use super::run;

    // Anything that Windows can start would ask whoever is in front of it.
    #[test]
    fn texts_with_zeros_only_fail() {
        assert!(run(Path::new("a\0b"), &[]).is_err());
        assert!(run(Path::new("missing.exe"), &["a\0b".into()]).is_err());
    }
}
