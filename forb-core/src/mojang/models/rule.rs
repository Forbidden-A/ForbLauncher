//! The rules that say on which systems a library or an argument is used.

use std::{collections::HashMap, env, fmt};

use serde::{Deserialize, de::IgnoredAny};

/// Allows or disallows a library or an argument if its conditions hold.
#[derive(Debug, Deserialize)]
pub(crate) struct Rule {
    pub(crate) action: RuleAction,
    /// `None` matches every OS.
    pub(crate) os: Option<OsRule>,
    /// Whether each launcher feature must be on or off, only for arguments.
    #[serde(default)]
    pub(crate) features: HashMap<Feature, bool>,
}

impl Rule {
    /// Whether every condition holds with these `features` on.
    fn matches(&self, platform: Platform, features: &[Feature]) -> bool {
        self.os.as_ref().is_none_or(|os| os.matches(platform))
            && self
                .features
                .iter()
                .all(|(feature, on)| features.contains(feature) == *on)
    }
}

/// Whether `rules` allow something with these `features` on, where the last matching rule wins,
/// no match means no, and no rules mean yes.
pub(crate) fn allowed(rules: &[Rule], platform: Platform, features: &[Feature]) -> bool {
    if rules.is_empty() {
        return true;
    }

    rules
        .iter()
        .rfind(|rule| rule.matches(platform, features))
        .is_some_and(|rule| rule.action == RuleAction::Allow)
}

/// What a rule does with something that it matches.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RuleAction {
    Allow,
    Disallow,
}

/// OS conditions of a rule, where missing fields match anything.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OsRule {
    pub(crate) name: Option<OsName>,
    /// Only "x86" in Mojang's JSON.
    pub(crate) arch: Option<String>,
    /// A pattern for the version of the system, which never matches here.
    pub(crate) version: Option<String>,
    /// A range of versions of the system, e.g., Windows 10.0.17134 and later, which never
    /// matches here.
    pub(crate) version_range: Option<IgnoredAny>,
    /// Conditions Forb doesn't know, which never match.
    #[serde(flatten)]
    pub(crate) unknown: HashMap<String, IgnoredAny>,
}

impl OsRule {
    /// Whether every condition holds on `platform`.
    pub(crate) fn matches(&self, platform: Platform) -> bool {
        self.version.is_none()
            && self.version_range.is_none()
            && self.unknown.is_empty()
            && self.name.is_none_or(|name| name == platform.os)
            && self
                .arch
                .as_deref()
                .is_none_or(|arch| arch == platform.arch)
    }
}

/// A launcher feature a rule can check.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Feature {
    /// Playing the demo.
    #[serde(rename = "is_demo_user")]
    Demo,
    /// A custom window size is set.
    #[serde(rename = "has_custom_resolution")]
    CustomResolution,
    /// The launcher supports quick play.
    #[serde(rename = "has_quick_plays_support")]
    QuickPlaySupport,
    /// Quick play into a singleplayer world.
    #[serde(rename = "is_quick_play_singleplayer")]
    QuickPlaySingleplayer,
    /// Quick play into a server.
    #[serde(rename = "is_quick_play_multiplayer")]
    QuickPlayMultiplayer,
    /// Quick play into a Realm.
    #[serde(rename = "is_quick_play_realms")]
    QuickPlayRealms,
    /// A feature Forb doesn't know, never on.
    #[serde(other)]
    Unknown,
}

/// A system by Mojang's name for it.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OsName {
    Windows,
    Osx,
    Linux,
    #[serde(other)]
    Unknown,
}

impl OsName {
    /// The OS Forb is running on.
    pub(crate) fn current() -> Self {
        match env::consts::OS {
            "windows" => Self::Windows,
            "macos" => Self::Osx,
            "linux" => Self::Linux,
            _ => Self::Unknown,
        }
    }
}

/// The OS and CPU architecture that rules are checked against.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Platform {
    pub(crate) os: OsName,
    /// The processor by Rust's name for it, e.g., "aarch64".
    pub(crate) arch: &'static str,
}

impl Platform {
    /// The machine Forb is running on.
    pub(crate) fn current() -> Self {
        Self {
            os: OsName::current(),
            arch: env::consts::ARCH,
        }
    }
}

impl fmt::Display for Platform {
    /// Writes the platform for messages, e.g., "macos aarch64".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let os = match self.os {
            OsName::Windows => "windows",
            OsName::Osx => "macos",
            OsName::Linux => "linux",
            OsName::Unknown => "unknown",
        };
        write!(f, "{os} {}", self.arch)
    }
}

#[cfg(test)]
mod test_rule {
    use super::{Feature, OsName, Platform, Rule, allowed};
    use crate::mojang::models::{Argument, ArgumentValue, VersionJson};

    const MAC: Platform = Platform {
        os: OsName::Osx,
        arch: "aarch64",
    };
    const LINUX: Platform = Platform {
        os: OsName::Linux,
        arch: "x86_64",
    };
    const WINDOWS: Platform = Platform {
        os: OsName::Windows,
        arch: "x86_64",
    };
    const OLD_WINDOWS: Platform = Platform {
        os: OsName::Windows,
        arch: "x86",
    };

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    fn libraries(version: &VersionJson, platform: Platform) -> Vec<&str> {
        version
            .libraries
            .iter()
            .filter(|library| library.applies(platform))
            .map(|library| library.name.as_str())
            .collect()
    }

    /// The conditional arguments that apply.
    fn conditional<'a>(
        arguments: &'a [Argument],
        platform: Platform,
        features: &[Feature],
    ) -> Vec<&'a str> {
        let mut applied = Vec::new();
        for argument in arguments {
            if let Argument::Conditional { rules, value } = argument
                && allowed(rules, platform, features)
            {
                match value {
                    ArgumentValue::One(value) => applied.push(value.as_str()),
                    ArgumentValue::Many(values) => {
                        applied.extend(values.iter().map(String::as_str));
                    }
                }
            }
        }
        applied
    }

    #[test]
    fn rules_about_systems() {
        let on_mac = r#"[{"action": "allow", "os": {"name": "osx"}}]"#;
        let except_mac = r#"[{"action": "allow"}, {"action": "disallow", "os": {"name": "osx"}}]"#;
        let last_wins = r#"[{"action": "disallow", "os": {"name": "osx"}}, {"action": "allow"}]"#;
        let old_windows = r#"[{"action": "allow", "os": {"name": "windows", "arch": "x86"}}]"#;
        // Versions of a system, and anything Mojang adds later.
        let version = r#"[{"action": "allow", "os": {"name": "osx", "version": "^10"}}]"#;
        let range = r#"[{"action": "allow", "os": {"name": "osx", "versionRange": {"min": "1"}}}]"#;
        let added =
            r#"[{"action": "allow", "os": {"name": "osx", "added_later": {"some": ["thing"]}}}]"#;
        let unknown = r#"[{"action": "allow", "os": {"name": "haiku"}}]"#;
        for (json, platform, expected) in [
            ("[]", MAC, true),
            (on_mac, MAC, true),
            (on_mac, LINUX, false),
            (except_mac, MAC, false),
            (except_mac, LINUX, true),
            (last_wins, MAC, true),
            (old_windows, OLD_WINDOWS, true),
            (old_windows, WINDOWS, false),
            (old_windows, LINUX, false),
            (version, MAC, false),
            (range, MAC, false),
            (added, MAC, false),
            (unknown, MAC, false),
        ] {
            assert_eq!(
                allowed(&rules(json), platform, &[]),
                expected,
                "{json} on {platform}"
            );
        }
    }

    #[test]
    fn rules_about_features() {
        let demo = r#"[{"action": "allow", "features": {"is_demo_user": true}}]"#;
        let no_demo = r#"[{"action": "allow", "features": {"is_demo_user": false}}]"#;
        let unknown = r#"[{"action": "allow", "features": {"added_later": true}}]"#;
        let demo_on_mac =
            r#"[{"action": "allow", "os": {"name": "osx"}, "features": {"is_demo_user": true}}]"#;
        for (json, platform, features, expected) in [
            (demo, MAC, &[][..], false),
            (demo, MAC, &[Feature::CustomResolution], false),
            (demo, MAC, &[Feature::Demo], true),
            (no_demo, MAC, &[], true),
            (no_demo, MAC, &[Feature::Demo], false),
            (unknown, MAC, &[Feature::Demo], false),
            (demo_on_mac, MAC, &[Feature::Demo], true),
            (demo_on_mac, MAC, &[], false),
            (demo_on_mac, LINUX, &[Feature::Demo], false),
        ] {
            assert_eq!(
                allowed(&rules(json), platform, features),
                expected,
                "{json} on {platform}, {} features",
                features.len()
            );
        }
    }

    #[test]
    fn libraries_of_26_1_2() {
        let version = VersionJson::fixture("26.1.2");
        let mac = libraries(&version, MAC);
        assert_eq!(mac.len(), 71);
        assert!(mac.contains(&"org.lwjgl:lwjgl-glfw:3.4.1:natives-macos-arm64"));
        assert!(mac.contains(&"ca.weblite:java-objc-bridge:1.1"));
        assert!(!mac.iter().any(|name| name.contains("natives-linux")));
        assert!(!mac.iter().any(|name| name.contains("natives-windows")));

        let linux = libraries(&version, LINUX);
        assert_eq!(linux.len(), 61);
        assert!(linux.contains(&"org.lwjgl:lwjgl-glfw:3.4.1:natives-linux"));
        assert!(!linux.iter().any(|name| name.contains("natives-macos")));

        assert_eq!(libraries(&version, WINDOWS).len(), 75);
    }

    /// Macs get a different LWJGL than everyone else.
    #[test]
    fn libraries_of_1_12_2() {
        const MAC_LWJGL: &str = "org.lwjgl.lwjgl:lwjgl:2.9.2-nightly-20140822";
        const OTHER_LWJGL: &str = "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209";

        let version = VersionJson::fixture("1.12.2");
        let mac = libraries(&version, MAC);
        assert_eq!(mac.len(), 36);
        assert!(mac.contains(&MAC_LWJGL) && !mac.contains(&OTHER_LWJGL));

        let linux = libraries(&version, LINUX);
        assert_eq!(linux.len(), 34);
        assert!(linux.contains(&OTHER_LWJGL) && !linux.contains(&MAC_LWJGL));
    }

    /// Its Mac rules only mean macOS 10.5.
    #[test]
    fn libraries_of_b1_7_3() {
        let version = VersionJson::fixture("b1.7.3");
        let mac = libraries(&version, MAC);
        assert_eq!(mac.len(), 10);
        assert!(mac.contains(&"org.lwjgl.lwjgl:lwjgl:2.9.0"));
        assert_eq!(mac, libraries(&version, LINUX));
    }

    #[test]
    fn arguments_of_26_1_2() {
        let arguments = VersionJson::fixture("26.1.2").arguments.unwrap();

        assert!(conditional(&arguments.game, MAC, &[]).is_empty());
        assert_eq!(
            conditional(&arguments.game, MAC, &[Feature::Demo]),
            ["--demo"]
        );
        assert_eq!(
            conditional(&arguments.game, MAC, &[Feature::CustomResolution]),
            [
                "--width",
                "${resolution_width}",
                "--height",
                "${resolution_height}"
            ]
        );

        assert_eq!(
            conditional(&arguments.jvm, MAC, &[]),
            ["-XstartOnFirstThread"]
        );
        assert!(conditional(&arguments.jvm, LINUX, &[]).is_empty());
        assert!(conditional(&arguments.default_user_jvm, MAC, &[]).contains(&"-XX:+UseZGC"));
    }
}
