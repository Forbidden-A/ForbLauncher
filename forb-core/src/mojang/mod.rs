//! Mojang's files: their formats, addresses, and what Forb changes in them.

mod files;
pub(crate) mod models;
pub(crate) mod new_macs;

pub(crate) use files::{JavaRuntimesItem, VersionManifestItem};
