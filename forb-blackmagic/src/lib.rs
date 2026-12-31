//! Everything that needs `unsafe`, behind functions that are safe to call with any value.

#![warn(unreachable_pub)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

#[cfg(windows)]
pub mod administrator;
#[cfg(windows)]
pub mod appcontainer;
#[cfg(windows)]
pub mod battery;
#[cfg(any(target_os = "macos", windows))]
mod caught;
#[cfg(windows)]
pub mod credentials;
#[cfg(windows)]
pub mod disk;
pub mod dns;
#[cfg(target_os = "macos")]
pub mod memory;
pub mod menu;
#[cfg(target_os = "macos")]
pub mod menu_bar;
#[cfg(windows)]
pub mod permissions;
#[cfg(target_os = "macos")]
pub mod seatbelt;
#[cfg(windows)]
pub mod sound;
#[cfg(windows)]
pub mod trash;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod window;
#[cfg(windows)]
mod windows_error;
#[cfg(windows)]
mod windows_process;
#[cfg(windows)]
mod windows_text;
