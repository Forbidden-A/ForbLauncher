//! Errors of Windows as those of Rust.

use std::io;

use windows::{Win32::Foundation::WIN32_ERROR, core::Error};

/// The same error, whose kind Rust only knows for the older numbers.
pub(crate) fn failed(error: Error) -> io::Error {
    if error.code().is_ok() {
        return io::Error::other("the system gave no reason");
    }
    match WIN32_ERROR::from_error(&error) {
        Some(code) => io::Error::from_raw_os_error(code.0 as i32),
        None => error.into(),
    }
}

/// What went wrong in the last call on this thread.
pub(crate) fn last_error() -> io::Error {
    failed(Error::from_thread())
}

#[cfg(test)]
mod test_windows_error {
    use std::io::ErrorKind;

    use windows::{
        Win32::Foundation::{E_ACCESSDENIED, ERROR_ACCESS_DENIED},
        core::Error,
    };

    use super::failed;

    #[test]
    fn both_numbers_of_an_error_are_the_same() {
        for code in [E_ACCESSDENIED, ERROR_ACCESS_DENIED.to_hresult()] {
            let error = failed(Error::from_hresult(code));
            assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        }
        assert_eq!(failed(Error::empty()).raw_os_error(), None);
    }
}
