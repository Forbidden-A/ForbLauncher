//! Choosing one of Mojang's Javas.

use crate::mojang::models::{JavaRuntime, JavaRuntimes, JavaVersion, OsName, Platform};

/// Mojang's name for `platform` in the runtime list.
fn platform_key(platform: Platform) -> Option<&'static str> {
    Some(match (platform.os, platform.arch) {
        (OsName::Osx, "aarch64") => "mac-os-arm64",
        (OsName::Osx, "x86_64") => "mac-os",
        (OsName::Linux, "x86_64") => "linux",
        (OsName::Linux, "x86") => "linux-i386",
        (OsName::Windows, "x86_64") => "windows-x64",
        (OsName::Windows, "x86") => "windows-x86",
        (OsName::Windows, "aarch64") => "windows-arm64",
        _ => return None,
    })
}

/// The leading number of a version name, e.g., 21 for "21.0.13.1-1" and 8 for "8u202".
fn major_version(name: &str) -> Option<u32> {
    let end = name
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(name.len());
    name[..end].parse().ok()
}

/// A runtime that fits, with its component name and major version.
#[derive(Debug)]
pub(super) struct Picked<'a> {
    pub(super) component: &'a str,
    pub(super) major_version: u32,
    pub(super) runtime: &'a JavaRuntime,
}

/// The runtime `wanted` names, or else the closest newer one.
pub(super) fn pick<'a>(
    runtimes: &'a JavaRuntimes,
    platform: Platform,
    wanted: &JavaVersion,
) -> Option<Picked<'a>> {
    let components = runtimes.0.get(platform_key(platform)?)?;
    let available = || {
        components.iter().filter_map(|(component, runtimes)| {
            let runtime = runtimes.first()?;
            Some(Picked {
                component,
                major_version: major_version(&runtime.version.name)?,
                runtime,
            })
        })
    };

    if let Some(exact) = available().find(|picked| picked.component == wanted.component) {
        return Some(exact);
    }
    // Versions made for Java 8 break on newer ones.
    if wanted.major_version <= 8 {
        return None;
    }

    available()
        .filter(|picked| {
            picked.major_version >= wanted.major_version && !picked.component.contains("snapshot")
        })
        .min_by_key(|picked| (picked.major_version, picked.component))
}

#[cfg(test)]
mod test_pick {
    use serde_json::json;

    use super::{major_version, pick};
    use crate::mojang::models::{JavaRuntimes, JavaVersion, OsName, Platform};

    const MAC: Platform = Platform {
        os: OsName::Osx,
        arch: "aarch64",
    };
    const LINUX: Platform = Platform {
        os: OsName::Linux,
        arch: "x86_64",
    };

    /// What Mojang offers, as of December 2026.
    fn runtimes() -> JavaRuntimes {
        let runtime = |name: &str| {
            json!([{
                "availability": { "group": 1, "progress": 100 },
                "manifest": { "sha1": "aa", "size": 1, "url": "https://forb.invalid" },
                "version": { "name": name, "released": "2026-11-30T15:51:29+00:00" },
            }])
        };

        serde_json::from_value(json!({
            "mac-os-arm64": {
                "java-runtime-alpha": [],
                "java-runtime-beta": [],
                "java-runtime-delta": runtime("21.0.13.1-1"),
                "java-runtime-epsilon": runtime("25.0.5.1-1"),
                "java-runtime-gamma": runtime("17.0.21.1-1"),
                "java-runtime-gamma-snapshot": runtime("17.0.21.1-1"),
                "jre-legacy": [],
                "minecraft-java-exe": [],
            },
            "linux": {
                "java-runtime-alpha": runtime("16.0.1.9.1"),
                "jre-legacy": runtime("8u202"),
            },
        }))
        .unwrap()
    }

    fn picked(platform: Platform, component: &str, major: u32) -> Option<(String, u32)> {
        let wanted = JavaVersion {
            component: component.into(),
            major_version: major,
        };
        pick(&runtimes(), platform, &wanted)
            .map(|picked| (picked.component.into(), picked.major_version))
    }

    #[test]
    fn picks_the_closest_that_is_new_enough() {
        const NEW_LINUX: Platform = Platform {
            os: OsName::Linux,
            arch: "aarch64",
        };
        for (case, platform, component, major, expected) in [
            (
                "the named one",
                MAC,
                "java-runtime-epsilon",
                25,
                Some(("java-runtime-epsilon", 25)),
            ),
            (
                "the named old one",
                LINUX,
                "jre-legacy",
                8,
                Some(("jre-legacy", 8)),
            ),
            // 1.17 wants Java 16, which Mojang lacks on Apple Silicon.
            (
                "no snapshots",
                MAC,
                "java-runtime-alpha",
                16,
                Some(("java-runtime-gamma", 17)),
            ),
            ("Java 8 is never replaced", MAC, "jre-legacy", 8, None),
            ("nothing new enough", MAC, "java-runtime-zeta", 99, None),
            (
                "unknown platform",
                NEW_LINUX,
                "java-runtime-epsilon",
                25,
                None,
            ),
        ] {
            let expected = expected.map(|(component, major)| (component.to_owned(), major));
            assert_eq!(picked(platform, component, major), expected, "{case}");
        }
    }

    #[test]
    fn major_versions() {
        assert_eq!(major_version("25.0.5.1-1"), Some(25));
        assert_eq!(major_version("8u202"), Some(8));
        assert_eq!(major_version("nightly"), None);
    }
}
