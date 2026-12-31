//! Missing files that aren't an error.

use std::io;

/// For files and folders that may be missing.
pub(crate) trait IfThere<T> {
    /// The value, or `None` if the file isn't there.
    fn if_there(self) -> io::Result<Option<T>>;
}

impl<T> IfThere<T> for io::Result<T> {
    /// Turns "not found" into `None`.
    fn if_there(self) -> io::Result<Option<T>> {
        match self {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            result => result.map(Some),
        }
    }
}
