//! The kinds of lists that Forb gets from servers.

use std::fmt;

use crate::{JavaVendor, LoaderKind};

/// Which list something is about, for messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataKind {
    /// Every version of Minecraft.
    VersionManifest,
    /// Mojang's own Javas.
    JavaRuntimes,
    /// Javas that someone else than Mojang made.
    Javas(JavaVendor),
    LoaderVersions(LoaderKind),
}

impl fmt::Display for MetadataKind {
    /// Writes the kind for messages, e.g., "version manifest".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetadataKind::VersionManifest => f.write_str("version manifest"),
            MetadataKind::JavaRuntimes => f.write_str("Java runtime list"),
            MetadataKind::Javas(vendor) => write!(f, "list of Javas from {}", vendor.id()),
            MetadataKind::LoaderVersions(loader) => write!(f, "list of {loader} versions"),
        }
    }
}
