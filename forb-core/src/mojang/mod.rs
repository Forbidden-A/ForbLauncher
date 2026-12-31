//! Mojang's files: their formats, addresses, and what Forb changes in them.

mod client;
pub(crate) mod models;
pub(crate) mod new_macs;

pub(crate) use client::{JavaRuntimesItem, VersionManifestItem};
