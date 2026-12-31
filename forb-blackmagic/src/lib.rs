//! Everything that needs `unsafe`, behind functions that are safe to call with any value.

#![warn(unreachable_pub)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

#[cfg(windows)]
pub mod battery;
#[cfg(windows)]
mod caught;
#[cfg(windows)]
pub mod credentials;
#[cfg(windows)]
pub mod disk;
pub mod dns;
#[cfg(target_os = "macos")]
pub mod memory;
#[cfg(windows)]
pub mod sound;
#[cfg(windows)]
pub mod trash;
#[cfg(windows)]
mod windows_error;
#[cfg(windows)]
mod windows_text;
