//! The formats of Mojang's JSON files.

mod asset;
mod java;
mod library;
mod manifest;
mod rule;
mod version;

pub(crate) use asset::*;
pub(crate) use java::*;
pub(crate) use library::*;
pub use manifest::VersionKind;
pub(crate) use manifest::*;
pub(crate) use rule::*;
pub(crate) use version::*;

// Here be black magic
