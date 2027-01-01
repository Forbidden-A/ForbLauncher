//! The list of Mojang's Javas, and the files of each.

use std::collections::HashMap;

use serde::Deserialize;

use super::MojangFile;

/// Mojang's Java runtimes, by platform and then by component, whose list is empty if Mojang doesn't
/// have it for that platform.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub(crate) struct JavaRuntimes(pub(crate) HashMap<String, HashMap<String, Vec<JavaRuntime>>>);

/// One Java runtime for one platform.
#[derive(Debug, Deserialize)]
pub(crate) struct JavaRuntime {
    /// The list of its files, which parses into `JavaFiles`.
    pub(crate) manifest: MojangFile,
    pub(crate) version: JavaRuntimeVersion,
}

/// Which Java a runtime is.
#[derive(Debug, Deserialize)]
pub(crate) struct JavaRuntimeVersion {
    /// e.g., "21.0.13.1-1", or "8u202" for Java 8.
    pub(crate) name: String,
}

/// Contents of a runtime's file list.
#[derive(Debug, Deserialize)]
pub(crate) struct JavaFiles {
    /// Entries by path, relative to the runtime's folder.
    pub(crate) files: HashMap<String, JavaFile>,
}

/// One entry of a runtime's file list.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum JavaFile {
    Directory,
    File {
        downloads: JavaFileDownloads,
        #[serde(default)]
        executable: bool,
    },
    Link {
        /// Relative to the link's own folder, e.g., "../java.base/LICENSE".
        target: String,
    },
    /// A kind that Forb doesn't know, and leaves out.
    #[serde(other)]
    Unknown,
}

/// The forms a file can be downloaded in.
#[derive(Debug, Deserialize)]
pub(crate) struct JavaFileDownloads {
    /// The file itself, not the compressed form.
    pub(crate) raw: MojangFile,
}
