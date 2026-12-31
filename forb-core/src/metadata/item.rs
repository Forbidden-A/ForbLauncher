//! What a list that Forb gets from a server has to tell.

use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::{Dir, MetadataKind, download::RemoteFile};

/// A remote JSON that Forb caches.
pub(crate) trait MetadataItem: Sync {
    /// What the JSON parses into.
    type Output: DeserializeOwned + Send + 'static;

    /// What it is, for messages about it.
    fn kind(&self) -> MetadataKind;

    /// Where it comes from and where it's cached, while the manager sets `etag` and
    /// `validate`.
    fn remote_file(&self, dir: &Dir) -> RemoteFile;

    /// How long the cached copy is used without asking the server.
    fn max_age(&self) -> Duration;
}
