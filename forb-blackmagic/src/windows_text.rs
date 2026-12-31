//! Texts the way that Windows wants them.

use std::{
    ffi::OsStr,
    io::{self, ErrorKind},
};

use windows::core::HSTRING;

/// `text` with a zero at the end, failing if there's one before, where Windows would stop.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> io::Result<HSTRING> {
    let text = HSTRING::from(text.as_ref());
    if text.contains(&0) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "there's a zero byte in the text",
        ));
    }
    Ok(text)
}
