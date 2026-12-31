//! The command line that starts a game, from the templates in Mojang's version JSON.

use std::{collections::HashMap, env, path::Path, slice};

use md5::{Digest, Md5};
use tracing::warn;

use crate::{
    ForbError, ForbResult, GameSettings, StartIn,
    account::{GameAccount, Secret},
    content::{DEFAULT_PORT, host_and_port},
    dir::text,
    game::{folder::GameFolder, old},
    mojang::models::{Argument, ArgumentValue, Feature, Platform, VersionJson, allowed},
};

const LAUNCHER_NAME: &str = "Forb";
/// Where the game notes the place that it was in last.
pub(super) const QUICK_PLAY_PATH: &str = "quickPlayPath";
const CLASSPATH_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };

/// The player that a game starts with.
pub(super) struct Player {
    pub(super) name: String,
    pub(super) uuid: String,
    /// `None` for a player that no server knows.
    pub(super) token: Option<Secret>,
    /// Whether they only try the game.
    pub(super) demo: bool,
}

impl Player {
    /// Nobody's account, only for development.
    pub(super) fn dev() -> Self {
        Self::offline("Dev")
    }

    /// Somebody that only this computer knows.
    pub(super) fn offline(name: &str) -> Self {
        // What Minecraft gives an offline player with this name.
        let mut uuid: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}")).into();
        uuid[6] = uuid[6] & 0x0f | 0x30;
        uuid[8] = uuid[8] & 0x3f | 0x80;
        Self {
            name: name.into(),
            uuid: hex::encode(uuid),
            token: None,
            demo: false,
        }
    }
}

impl From<GameAccount> for Player {
    /// A signed-in player with their token for the game.
    fn from(GameAccount { account, token }: GameAccount) -> Self {
        Self {
            name: account.name,
            uuid: account.id.to_string(),
            token,
            demo: false,
        }
    }
}

/// What Mojang's `${...}` placeholders stand for.
pub(super) fn placeholders(
    version: &VersionJson,
    folder: &GameFolder,
    classpath: &[impl AsRef<Path>],
    libraries: &Path,
    player: &Player,
) -> ForbResult<HashMap<&'static str, String>> {
    let classpath = env::join_paths(classpath.iter().map(AsRef::as_ref))
        .ok()
        .and_then(|paths| paths.into_string().ok())
        .ok_or_else(|| ForbError::UnsafePath("classpath".into()))?;

    Ok(HashMap::from([
        ("auth_player_name", player.name.clone()),
        ("auth_uuid", player.uuid.clone()),
        // Minecraft doesn't start without one.
        (
            "auth_access_token",
            player.token.as_ref().map_or("0", Secret::expose).into(),
        ),
        (
            "auth_session",
            player.token.as_ref().map_or("-".into(), |token| {
                format!("token:{}:{}", token.expose(), player.uuid)
            }),
        ),
        ("user_properties", "{}".into()),
        ("profile_name", LAUNCHER_NAME.into()),
        ("game_assets", text(&folder.named_assets())?),
        ("auth_xuid", String::new()),
        ("clientid", String::new()),
        ("user_type", "msa".into()),
        (
            "version_name",
            version
                .launch_name
                .as_ref()
                .unwrap_or(&version.version_id)
                .clone(),
        ),
        ("library_directory", text(libraries)?),
        ("classpath_separator", CLASSPATH_SEPARATOR.into()),
        ("version_type", version.kind.to_string()),
        ("game_directory", text(&folder.minecraft())?),
        ("assets_root", text(&folder.assets())?),
        ("assets_index_name", version.asset_index_id.clone()),
        ("natives_directory", text(&folder.natives())?),
        ("launcher_name", LAUNCHER_NAME.into()),
        ("launcher_version", env!("CARGO_PKG_VERSION").into()),
        ("classpath", classpath),
    ]))
}

/// The name of Mojang's jar without ".jar", see `Dir::client_jar`.
fn client_jar_name(version_id: &str) -> String {
    format!("client-{version_id}")
}

/// Replaces every known `${name}` in `template` once.
pub(super) fn fill(template: &str, values: &HashMap<&'static str, String>) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;

    while let Some((before, after)) = rest.split_once("${") {
        filled.push_str(before);
        let Some((name, after_name)) = after.split_once('}') else {
            rest = &rest[before.len()..];
            break;
        };
        match values.get(name) {
            Some(value) => filled.push_str(value),
            None => {
                warn!("unknown placeholder ${{{name}}} in a launch argument");
                filled.push_str(&rest[before.len()..rest.len() - after_name.len()]);
            }
        }
        rest = after_name;
    }

    filled + rest
}

/// The arguments whose rules allow them, with `features` on.
fn applying<'a>(
    arguments: &'a [Argument],
    platform: Platform,
    features: &[Feature],
) -> impl Iterator<Item = &'a str> {
    arguments.iter().flat_map(move |argument| match argument {
        Argument::Plain(value) => slice::from_ref(value).iter().map(String::as_str),
        Argument::Conditional { rules, value } => {
            let values = match value {
                _ if !allowed(rules, platform, features) => &[],
                ArgumentValue::One(value) => slice::from_ref(value),
                ArgumentValue::Many(values) => values.as_slice(),
            };
            values.iter().map(String::as_str)
        }
    })
}

/// Every argument after `java`, starting with `first` and ending with the player's own.
pub(super) fn arguments(
    first: Vec<String>,
    version: &VersionJson,
    platform: Platform,
    values: &HashMap<&'static str, String>,
    log_config: Option<&Path>,
    settings: &GameSettings,
    player: &Player,
) -> ForbResult<Vec<String>> {
    let old_templates = old::arguments(version);
    let Some(templates) = version.arguments.as_ref().or(old_templates.as_ref()) else {
        return Err(ForbError::UnsupportedVersion(version.version_id.clone()));
    };
    let filled = |arguments| applying(arguments, platform, &[]).map(|it| fill(it, values));
    // NeoForge ignores "${version_name}.jar" on the classpath, which has to be Mojang's jar.
    let mut java_values = values.clone();
    java_values.insert("version_name", client_jar_name(&version.version_id));

    let mut arguments_so_far = first;
    arguments_so_far
        .extend(applying(&templates.jvm, platform, &[]).map(|it| fill(it, &java_values)));
    if let (Some(logging), Some(path)) = (&version.logging, log_config) {
        let path = HashMap::from([("path", text(path)?)]);
        arguments_so_far.push(fill(&logging.client.argument, &path));
    }
    if settings.java_arguments.is_none() {
        arguments_so_far.extend(filled(&templates.default_user_jvm));
    }
    arguments_so_far.extend(settings.memory_mb.map(|it| format!("-Xmx{it}M")));
    arguments_so_far.extend(settings.java_arguments.iter().flatten().cloned());
    arguments_so_far.push(version.main_class.clone());
    let game = &templates.game;
    arguments_so_far.extend(game_arguments(
        game,
        platform,
        values,
        settings,
        player.demo,
    ));
    Ok(arguments_so_far)
}

/// The arguments for the game itself, with its window and where it starts.
fn game_arguments(
    templates: &[Argument],
    platform: Platform,
    values: &HashMap<&'static str, String>,
    settings: &GameSettings,
    demo: bool,
) -> Vec<String> {
    let mut values = values.clone();
    let mut features = Vec::new();
    let mut extra = Vec::new();
    let knows = |feature| {
        templates.iter().any(|argument| match argument {
            Argument::Conditional { rules, .. } => {
                rules.iter().any(|it| it.features.contains_key(&feature))
            }
            Argument::Plain(_) => false,
        })
    };
    if let Some((width, height)) = settings.window.size {
        let (width, height) = (width.to_string(), height.to_string());
        if knows(Feature::CustomResolution) {
            features.push(Feature::CustomResolution);
            values.insert("resolution_width", width);
            values.insert("resolution_height", height);
        } else {
            extra.extend(["--width".into(), width, "--height".into(), height]);
        }
    }
    if demo {
        if knows(Feature::Demo) {
            features.push(Feature::Demo);
        } else {
            extra.push("--demo".into());
        }
    }
    if settings.window.fullscreen == Some(true) {
        extra.push("--fullscreen".into());
    }

    if knows(Feature::QuickPlaySupport) && values.contains_key(QUICK_PLAY_PATH) {
        features.push(Feature::QuickPlaySupport);
    }
    match &settings.start_in {
        Some(StartIn::World(world)) if knows(Feature::QuickPlaySingleplayer) => {
            features.push(Feature::QuickPlaySingleplayer);
            values.insert("quickPlaySingleplayer", world.clone());
        }
        Some(StartIn::World(_)) => warn!("this version can't start in a world"),
        Some(StartIn::Server(server)) if knows(Feature::QuickPlayMultiplayer) => {
            features.push(Feature::QuickPlayMultiplayer);
            values.insert("quickPlayMultiplayer", server.clone());
        }
        Some(StartIn::Server(server)) => {
            // Before 1.20.
            let (host, port) = host_and_port(server);
            let port = port.unwrap_or(DEFAULT_PORT).to_string();
            extra.extend(["--server".into(), host.into(), "--port".into(), port]);
        }
        None => {}
    }

    let arguments = applying(templates, platform, &features).map(|it| fill(it, &values));
    arguments.chain(extra).collect()
}

#[cfg(test)]
mod test_arguments {
    use std::{collections::HashMap, path::Path};

    use super::{Player, arguments, fill, placeholders};
    use crate::{
        GameSettings, StartIn, WindowSettings,
        game::folder::GameFolder,
        mojang::models::{OsName, Platform, VersionJson},
    };

    const MAC: Platform = Platform {
        os: OsName::Osx,
        arch: "aarch64",
    };

    fn built(version_id: &str, settings: &GameSettings) -> Vec<String> {
        let version = VersionJson::fixture(version_id);
        let folder = GameFolder::new("/root/instances/test".into());
        let classpath = ["/root/a.jar", "/root/client.jar"];
        let values = placeholders(
            &version,
            &folder,
            &classpath,
            Path::new("/root/libraries"),
            &Player::dev(),
        )
        .unwrap();
        arguments(
            vec!["-Dfirst=1".into()],
            &version,
            MAC,
            &values,
            Some(Path::new("/root/log.xml")),
            settings,
            &Player::dev(),
        )
        .unwrap()
    }

    #[test]
    fn fills_each_placeholder_once() {
        let values = HashMap::from([("a", "${b}".into()), ("b", "2".to_owned())]);
        for (template, expected) in [
            ("${a}", "${b}"),
            ("x${b}y${b}", "x2y2"),
            ("${new}-${b}", "${new}-2"),
            ("$b ${b", "$b ${b"),
            ("${b}${", "2${"),
            ("", ""),
        ] {
            assert_eq!(fill(template, &values), expected);
        }
    }

    #[test]
    fn arguments_of_26_1_2() {
        let all = built("26.1.2", &GameSettings::default());
        let main = all
            .iter()
            .position(|it| it == "net.minecraft.client.main.Main")
            .unwrap();
        let (java, game) = all.split_at(main);

        for expected in [
            "-XstartOnFirstThread",
            "-Dfirst=1",
            "-Djava.library.path=/root/instances/test/natives",
            "-Dminecraft.launcher.brand=Forb",
            "-Dlog4j.configurationFile=/root/log.xml",
            "-Xmx4G",
            "-XX:+UseZGC",
        ] {
            let is_there = |it: &String| it.replace('\\', "/") == expected;
            assert!(java.iter().any(is_there), "{expected}");
        }
        let cp = java.iter().position(|it| it == "-cp").unwrap();
        let classpath = ["/root/a.jar", "/root/client.jar"].join(super::CLASSPATH_SEPARATOR);
        assert_eq!(java[cp + 1], classpath);

        for (flag, value) in [
            ("--username", "Dev"),
            ("--version", "26.1.2"),
            ("--gameDir", "/root/instances/test/minecraft"),
            ("--assetsDir", "/root/instances/test/assets"),
            ("--assetIndex", "30"),
            ("--versionType", "release"),
        ] {
            let index = game.iter().position(|it| it == flag).unwrap();
            assert_eq!(game[index + 1].replace('\\', "/"), value, "{flag}");
        }
        assert!(!all.iter().any(|it| it.contains("${")), "{all:?}");
        assert!(!game.iter().any(|it| it == "--demo" || it == "--width"));
    }

    #[test]
    fn memory_comes_after_the_suggestions() {
        let all = built(
            "26.1.2",
            &GameSettings {
                memory_mb: Some(8192),
                ..GameSettings::default()
            },
        );
        let position = |wanted: &str| all.iter().position(|it| it == wanted).unwrap();
        assert!(position("-Xmx4G") < position("-Xmx8192M"));
        assert!(position("-Xmx8192M") < position("net.minecraft.client.main.Main"));
    }

    #[test]
    fn player_arguments_replace_the_suggestions() {
        let all = built(
            "26.1.2",
            &GameSettings {
                java_arguments: Some(vec!["-Xmx6G".into()]),
                ..GameSettings::default()
            },
        );
        assert!(all.contains(&"-Xmx6G".into()));
        assert!(!all.contains(&"-Xmx4G".into()) && !all.contains(&"-XX:+UseZGC".into()));
        assert!(all.contains(&"-XstartOnFirstThread".into()));
    }

    #[test]
    fn opens_the_window_and_the_place_that_the_player_wants() {
        let has = |all: &[String], wanted: &[&str]| {
            assert!(all.windows(wanted.len()).any(|it| it == wanted), "{all:?}");
        };
        let all = built(
            "26.1.2",
            &GameSettings {
                window: WindowSettings {
                    size: Some((1280, 720)),
                    fullscreen: Some(true),
                },
                start_in: Some(StartIn::World("My World".into())),
                ..GameSettings::default()
            },
        );
        has(&all, &["--width", "1280", "--height", "720"]);
        has(&all, &["--quickPlaySingleplayer", "My World"]);
        has(&all, &["--fullscreen"]);

        let all = built(
            "26.1.2",
            &GameSettings {
                start_in: Some(StartIn::Server("a.net:1".into())),
                ..GameSettings::default()
            },
        );
        has(&all, &["--quickPlayMultiplayer", "a.net:1"]);
        assert!(!all.contains(&"--width".into()) && !all.contains(&"--server".into()));
    }

    #[test]
    fn arguments_of_1_12_2() {
        let all = built("1.12.2", &GameSettings::default());
        let main = all
            .iter()
            .position(|it| *it == "net.minecraft.client.main.Main");
        let (java, game) = all.split_at(main.unwrap());
        let classpath = java.iter().position(|it| it == "-cp").unwrap();
        assert!(java[classpath + 1].contains("/root/client.jar"));
        for expected in ["--username", "--gameDir", "--assetIndex", "1.12"] {
            assert!(game.iter().any(|it| it == expected), "no {expected}");
        }
        assert!(!all.iter().any(|it| it.contains("${")), "{all:?}");
    }
}
