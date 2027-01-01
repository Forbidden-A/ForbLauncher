//! The list of every version of Minecraft.

use std::fmt;

use serde::Deserialize;

/// Mojang's list of every Minecraft version.
#[derive(Debug, Deserialize)]
pub(crate) struct VersionManifest {
    pub(crate) latest: LatestVersions,
    #[serde(rename = "versions")]
    pub(crate) version_entries: Vec<VersionEntry>,
}

/// Ids of the newest release and snapshot.
#[derive(Debug, Deserialize)]
pub(crate) struct LatestVersions {
    #[serde(rename = "release")]
    pub(crate) release_id: String,
    #[serde(rename = "snapshot")]
    pub(crate) snapshot_id: String,
}

/// What kind of version something is, e.g., a snapshot.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VersionKind {
    Release,
    Snapshot,
    OldBeta,
    OldAlpha,
    #[serde(other)]
    Unknown,
}

impl fmt::Display for VersionKind {
    /// Writes the kind the way that Mojang does.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Release => "release",
            Self::Snapshot => "snapshot",
            Self::OldBeta => "old_beta",
            Self::OldAlpha => "old_alpha",
            Self::Unknown => "unknown",
        })
    }
}

/// One version in the manifest, pointing at its version JSON.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VersionEntry {
    /// The version's name, e.g., "26.1.2".
    #[serde(rename = "id")]
    pub(crate) version_id: String,
    #[serde(rename = "type")]
    pub(crate) kind: VersionKind,
    /// The address of its JSON.
    pub(crate) url: String,
    pub(crate) release_time: chrono::DateTime<chrono::Utc>,
    /// The hash of its JSON.
    pub(crate) sha1: String,
}
