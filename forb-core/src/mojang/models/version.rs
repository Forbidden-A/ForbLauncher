//! The JSON of one version, which says what it needs to run.

use serde::Deserialize;

use super::{Library, Rule, VersionKind};

/// One version's JSON, i.e., what it needs to run.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VersionJson {
    /// The version's name, e.g., "26.1.2".
    #[serde(rename = "id")]
    pub(crate) version_id: String,
    #[serde(rename = "type")]
    pub(crate) kind: VersionKind,
    /// Which asset index this version uses, e.g., "30".
    #[serde(rename = "assets")]
    pub(crate) asset_index_id: String,
    /// The asset index, e.g., where to download it from.
    pub(crate) asset_index: AssetIndex,
    /// The game's own jars.
    pub(crate) downloads: GameDownloads,
    /// Missing means Java 8 (`jre-legacy`).
    #[serde(default)]
    pub(crate) java_version: JavaVersion,
    /// Libraries this version needs, where missing means none.
    #[serde(default)]
    pub(crate) libraries: Vec<Library>,
    /// Class the game starts from, e.g., "net.minecraft.client.main.Main".
    pub(crate) main_class: String,
    /// The game's and Java's arguments, from 1.13 on.
    pub(crate) arguments: Option<Arguments>,
    /// The game's arguments as one text, up to 1.12.2.
    pub(crate) minecraft_arguments: Option<String>,
    /// Logging config for the game, missing on old versions.
    pub(crate) logging: Option<Logging>,
    /// The mod loader's name for this version, which the game then shows instead of `version_id`.
    #[serde(skip)]
    pub(crate) launch_name: Option<String>,
}

#[cfg(test)]
impl VersionJson {
    /// A real version JSON from `tests/fixtures`.
    pub(crate) fn fixture(version_id: &str) -> Self {
        let root = env!("CARGO_MANIFEST_DIR");
        let path = format!("{root}/tests/fixtures/versions/{version_id}.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
}

/// Which assets a version uses, and where the list of them is.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AssetIndex {
    /// The id of the index, same as `asset_index_id`.
    #[serde(rename = "id")]
    pub(crate) index_id: String,
    pub(crate) sha1: String,
    pub(crate) size: u64,
    pub(crate) url: String,
}

/// The game's own jars.
#[derive(Debug, Deserialize)]
pub(crate) struct GameDownloads {
    pub(crate) client: MojangFile,
    /// The dedicated server jar, missing on the oldest versions.
    pub(crate) server: Option<MojangFile>,
}

/// A file from Mojang with its hash and size, e.g., the game's jar or one of a Java.
#[derive(Debug, Deserialize)]
pub(crate) struct MojangFile {
    pub(crate) sha1: String,
    pub(crate) size: u64,
    pub(crate) url: String,
}

/// The Java that a version of Minecraft needs.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JavaVersion {
    /// Mojang runtime name, e.g., "java-runtime-delta".
    pub(crate) component: String,
    /// Java major version, e.g., 25.
    pub(crate) major_version: u32,
}

impl Default for JavaVersion {
    /// The Java 8 that versions need which don't name one.
    fn default() -> Self {
        Self {
            component: "jre-legacy".into(),
            major_version: 8,
        }
    }
}

/// The arguments to start the game with, from 1.13 on.
#[derive(Debug, Deserialize)]
pub(crate) struct Arguments {
    #[serde(default)]
    pub(crate) game: Vec<Argument>,
    #[serde(default)]
    pub(crate) jvm: Vec<Argument>,
    /// What Mojang suggests for Java if the player has no arguments, e.g., the garbage collector,
    /// from 26.1 on.
    #[serde(rename = "default-user-jvm", default)]
    pub(crate) default_user_jvm: Vec<Argument>,
}

/// One launch argument, plain or behind rules.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Argument {
    /// Always passed, e.g., "--username".
    Plain(String),
    /// Passed when its rules allow.
    Conditional {
        /// Missing means always passed.
        #[serde(default)]
        rules: Vec<Rule>,
        value: ArgumentValue,
    },
}

/// The value of a conditional argument.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum ArgumentValue {
    One(String),
    Many(Vec<String>),
}

/// How the game should log, where only the client's part matters here.
#[derive(Debug, Deserialize)]
pub(crate) struct Logging {
    pub(crate) client: LoggingConfig,
}

/// A logging config file and how to pass it to the game.
#[derive(Debug, Deserialize)]
pub(crate) struct LoggingConfig {
    /// JVM argument with a `${path}` placeholder, e.g., "-Dlog4j.configurationFile=${path}".
    pub(crate) argument: String,
    pub(crate) file: LoggingFile,
    #[serde(rename = "type")]
    pub(crate) kind: LoggingKind,
}

/// A downloadable logging config file.
#[derive(Debug, Deserialize)]
pub(crate) struct LoggingFile {
    /// File name, e.g., "client-1.12.xml".
    pub(crate) id: String,
    pub(crate) sha1: String,
    pub(crate) size: u64,
    pub(crate) url: String,
}

/// Format of a logging config.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoggingKind {
    #[serde(rename = "log4j2-xml")]
    Log4j2Xml,
    #[serde(other)]
    Unknown,
}
