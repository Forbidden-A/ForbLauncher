//! Panics, which must never reach a system that called Rust.

use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// Runs what the system called, where a panic becomes an error.
pub(crate) fn caught<T>(work: impl FnOnce() -> T) -> io::Result<T> {
    // Whoever gets the error doesn't use what was changed until then.
    catch_unwind(AssertUnwindSafe(work))
        .map_err(|_| io::Error::other("something crashed that the system called"))
}
