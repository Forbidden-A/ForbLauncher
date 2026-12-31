//! Libraries of old versions that work on Macs with Apple's processors, the same files as
//! in <https://github.com/PrismLauncher/meta>.

use std::collections::HashMap;

use serde::Deserialize;

use super::models::{
    Artifact, Extract, Library, LibraryDownloads, Natives, OsName, Platform, VersionJson,
};

const LIST: &str = include_str!("new_macs.json");
const CLASSIFIER: &str = "natives-osx-arm64";

#[derive(Debug, Deserialize)]
struct Replacement {
    /// How the Maven coordinates start, where all of LWJGL 2 belongs together.
    replaces: Vec<String>,
    by: Vec<NewLibrary>,
}

#[derive(Debug, Clone, Deserialize)]
struct NewLibrary {
    name: String,
    path: String,
    url: String,
    sha1: String,
    size: u64,
    /// Whether it has to be unpacked.
    native: bool,
}

impl From<NewLibrary> for Library {
    /// Turns an entry of Forb's own list into one of Mojang's format.
    fn from(new: NewLibrary) -> Self {
        let artifact = Artifact {
            path: new.path,
            sha1: new.sha1,
            size: Some(new.size),
            url: new.url,
        };
        let mut downloads = LibraryDownloads::default();
        if new.native {
            downloads.classifiers = HashMap::from([(CLASSIFIER.to_owned(), artifact)]);
        } else {
            downloads.artifact = Some(artifact);
        }
        Self {
            name: new.name,
            downloads,
            rules: Vec::new(),
            natives: new.native.then(|| Natives {
                linux: None,
                osx: Some(CLASSIFIER.into()),
                windows: None,
            }),
            extract: Some(Extract {
                exclude: vec!["META-INF/".into()],
            }),
        }
    }
}

/// Replaces what doesn't run on `platform`, if that's a Mac with Apple's processor.
pub(crate) fn fit(version: &mut VersionJson, platform: Platform) {
    if platform.os != OsName::Osx || platform.arch != "aarch64" {
        return;
    }

    let list: Vec<Replacement> = serde_json::from_str(LIST).expect("the list is part of Forb");
    for replacement in list {
        let libraries = &mut version.libraries;
        let before = libraries.len();
        let replaces = |name: &str| replacement.replaces.iter().any(|it| name.starts_with(it));
        libraries.retain(|it| !replaces(&it.name));
        if libraries.len() < before {
            libraries.extend(replacement.by.into_iter().map(Library::from));
        }
    }
}

#[cfg(test)]
mod test_new_macs {
    use super::{LIST, Replacement, fit};
    use crate::mojang::models::{OsName, Platform, VersionJson};

    #[test]
    fn has_one_version_of_lwjgl() {
        for version_id in ["b1.7.3", "1.12.2"] {
            let mut version = VersionJson::fixture(version_id);
            let platform = Platform {
                os: OsName::Osx,
                arch: "aarch64",
            };
            fit(&mut version, platform);
            let names = version.libraries.iter().map(|it| it.name.as_str());
            let mut names: Vec<_> = names
                .filter_map(|it| it.strip_prefix("org.lwjgl.lwjgl:"))
                .collect();
            names.sort();
            let expected = ["lwjgl-platform", "lwjgl", "lwjgl_util"]
                .map(|it| format!("{it}:2.9.4-nightly-20150209"));
            assert_eq!(names, expected, "{version_id}");
        }
    }

    #[test]
    fn reads_the_list() {
        let list: Vec<Replacement> = serde_json::from_str(LIST).unwrap();
        assert!(list.iter().all(|it| !it.by.is_empty()));
        let by = list.iter().flat_map(|it| &it.by);
        assert!(by.clone().any(|it| it.native) && by.clone().any(|it| !it.native));
    }
}
