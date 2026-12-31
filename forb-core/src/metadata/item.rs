//! What Forb has to know about a list from a server to load and save it.

use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::{Dir, MetadataKind, download::RemoteFile};

/// A list from a server that `load_metadata` saves in the cache.
pub(crate) trait MetadataItem: Sync {
    /// What the JSON parses into.
    type Output: DeserializeOwned + Send + 'static;

    /// What it is, for messages about it.
    fn kind(&self) -> MetadataKind;

    /// Where it comes from and where it's cached, though `load_metadata` replaces `etag` and
    /// `validate`.
    fn remote_file(&self, dir: &Dir) -> RemoteFile;

    /// How long the cached copy is used without asking the server.
    fn max_age(&self) -> Duration;
}
