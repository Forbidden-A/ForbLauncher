//! The libraries that a version needs.

use std::collections::HashMap;

use serde::Deserialize;

use super::{OsName, Platform, Rule, allowed};

/// A library that a version lists, though not every system needs it.
#[derive(Debug, Deserialize)]
pub(crate) struct Library {
    /// Maven coordinate, e.g., "org.lwjgl:lwjgl:3.3.3".
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) downloads: LibraryDownloads,
    /// Which systems need it, where no rules mean all of them.
    #[serde(default)]
    pub(crate) rules: Vec<Rule>,
    /// Classifier of the natives jar per OS, only in old versions.
    pub(crate) natives: Option<Natives>,
    /// What to skip when unpacking the natives jar, only in old versions.
    pub(crate) extract: Option<Extract>,
}

impl Library {
    /// Whether `platform` needs this library.
    pub(crate) fn applies(&self, platform: Platform) -> bool {
        allowed(&self.rules, platform, &[])
    }
}

/// What a library entry downloads.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct LibraryDownloads {
    /// The library's jar, missing on old natives-only entries, which use classifiers.
    pub(crate) artifact: Option<Artifact>,
    /// Extra jars by classifier, e.g., "natives-osx", only in old versions.
    #[serde(default)]
    pub(crate) classifiers: HashMap<String, Artifact>,
}

/// A library's jar with its hash and size.
#[derive(Debug, Deserialize)]
pub(crate) struct Artifact {
    /// Where to store the jar, relative to `libraries/`.
    pub(crate) path: String,
    pub(crate) sha1: String,
    /// Its size in bytes, which mod loaders don't always say.
    pub(crate) size: Option<u64>,
    /// Its address, empty if a mod loader's installer makes it.
    pub(crate) url: String,
}

/// Classifier of a library's natives jar per OS.
#[derive(Debug, Deserialize)]
pub(crate) struct Natives {
    /// e.g., "natives-linux".
    pub(crate) linux: Option<String>,
    /// e.g., "natives-osx".
    pub(crate) osx: Option<String>,
    /// May contain `${arch}`, e.g., "natives-windows-${arch}".
    pub(crate) windows: Option<String>,
}

impl Natives {
    /// The classifier for `platform`, or `None` if the library has no natives there.
    pub(crate) fn on(&self, platform: Platform) -> Option<String> {
        let classifier = match platform.os {
            OsName::Osx => &self.osx,
            OsName::Windows => &self.windows,
            OsName::Linux | OsName::Unknown => &self.linux,
        };
        let bits = if platform.arch == "x86" { "32" } else { "64" };
        Some(classifier.as_ref()?.replace("${arch}", bits))
    }
}

/// Rules for unpacking a natives jar.
#[derive(Debug, Deserialize)]
pub(crate) struct Extract {
    /// Path prefixes to skip, e.g., "META-INF/".
    #[serde(default)]
    pub(crate) exclude: Vec<String>,
}
