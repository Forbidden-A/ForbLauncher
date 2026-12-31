//! What every way to start a program on Windows needs.

use std::{
    ffi::OsString,
    io::{self, ErrorKind},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, OwnedHandle},
    },
};

use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
};

use crate::windows_error::{failed, last_error};

/// One text for all of `command`, which programs split the way that Microsoft describes, with
/// a zero at the end and nowhere else.
pub(crate) fn command_line(command: &[OsString]) -> io::Result<Vec<u16>> {
    let (quote, backslash) = (u16::from(b'"'), u16::from(b'\\'));
    let mut line = Vec::new();
    for argument in command {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        line.push(quote);
        let mut backslashes = 0;
        for unit in argument.encode_wide() {
            if unit == quote {
                // Twice as many before a quote, and one for the quote itself.
                line.extend(vec![backslash; backslashes + 1]);
            }
            backslashes = if unit == backslash {
                backslashes + 1
            } else {
                0
            };
            line.push(unit);
        }
        line.extend(vec![backslash; backslashes]);
        line.push(quote);
    }
    if line.contains(&0) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "there's a zero byte in the arguments",
        ));
    }
    line.push(0);
    Ok(line)
}

/// Waits until `process` ends, returning its exit code, blocking.
pub(crate) fn wait_for(process: &OwnedHandle) -> io::Result<u32> {
    let process = HANDLE(process.as_raw_handle());
    // SAFETY: The handle is open as long as its owner.
    if unsafe { WaitForSingleObject(process, INFINITE) } != WAIT_OBJECT_0 {
        return Err(last_error());
    }
    let mut code = 1;
    // SAFETY: The handle is open, and the system only writes the number.
    unsafe { GetExitCodeProcess(process, &raw mut code) }.map_err(failed)?;
    Ok(code)
}

#[cfg(test)]
mod test_windows_process {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    use super::command_line;

    #[test]
    fn quotes_what_a_program_gets() {
        let command = [r"C:\a b\java.exe", r#"say "hi""#, r"ends\", r#"\""#, ""];
        let line = command_line(&command.map(OsString::from)).unwrap();
        let line = OsString::from_wide(&line[..line.len() - 1]);
        let expected = r#""C:\a b\java.exe" "say \"hi\"" "ends\\" "\\\"" """#;
        assert_eq!(line, expected);
        assert!(command_line(&["a\0b".into()]).is_err());
    }
}
