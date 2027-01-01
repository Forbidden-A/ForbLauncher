//! Prism Launcher keeps each instance in a folder with `instance.cfg` (its name and settings)
//! and `mmc-pack.json` (the version of Minecraft and the mod loader).

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use directories::BaseDirs;
use serde::Deserialize;

use crate::{
    Commands, ForbResult, GameSettings, JavaChoice, Loader, LoaderKind, StartIn, WindowSettings,
    dir::ensure_is_relative,
    game::ICON_KINDS,
    if_there::IfThere,
    import::{
        Candidate, ImportProblem, ImportableInstance, OtherLauncher,
        ini::{self, split_arguments},
    },
};

const MINECRAFT: &str = "net.minecraft";
/// Parts that Prism adds by itself.
const ADDED_PARTS: [&str; 4] = [
    "org.lwjgl",
    "org.lwjgl3",
    "net.fabricmc.intermediary",
    "org.quiltmc.hashed",
];

/// `mmc-pack.json`.
#[derive(Debug, Deserialize)]
struct Pack {
    components: Vec<Component>,
}

#[derive(Debug, Deserialize)]
struct Component {
    uid: String,
    version: Option<String>,
    #[serde(default)]
    disabled: bool,
}

/// `instgroups.json`.
#[derive(Debug, Deserialize)]
struct Groups {
    groups: BTreeMap<String, Group>,
}

#[derive(Debug, Deserialize)]
struct Group {
    instances: Vec<String>,
}

/// What an instance has besides its files and settings.
#[derive(Debug, Default)]
pub(super) struct Details {
    pub(super) last_played: Option<SystemTime>,
    pub(super) time_played: Duration,
    pub(super) notes: String,
    pub(super) group: Option<String>,
}

/// The values of an INI file by their names.
type Config = HashMap<String, String>;

/// An installed Prism Launcher.
#[derive(Debug, Clone)]
pub(super) struct Prism {
    root: PathBuf,
    /// Its own settings, which count for every instance that has none.
    config: Config,
}

/// The `instance.cfg` of the instance in `folder`, if there's one, blocking.
fn config_of(folder: &Path) -> Option<Config> {
    let config = fs::read_to_string(folder.join("instance.cfg")).ok()?;
    Some(ini::parse(&config))
}

/// Whether a setting is on.
fn is_on(config: &Config, name: &str) -> bool {
    config.get(name).is_some_and(|it| it == "true")
}

impl Prism {
    /// Looks for Prism Launcher or MultiMC in the usual places, returning `None` if it isn't
    /// installed, blocking.
    pub(super) fn find(launcher: OtherLauncher) -> Option<Self> {
        let dirs = BaseDirs::new()?;
        let (home, data) = (dirs.home_dir(), dirs.data_dir());
        let (roots, config) = if launcher == OtherLauncher::MultiMc {
            let roots = [
                data.join("multimc"),
                data.join("MultiMC"),
                PathBuf::from("/Applications/MultiMC.app/Data"),
                home.join("Applications/MultiMC.app/Data"),
            ];
            (Vec::from(roots), "multimc.cfg")
        } else {
            let flatpak = ".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher";
            let roots = [data.join("PrismLauncher"), home.join(flatpak)];
            (Vec::from(roots), "prismlauncher.cfg")
        };
        let root = roots.into_iter().find(|it| it.join(config).is_file())?;
        Some(Self::at(root, config))
    }

    /// The launcher whose files are in `root`, blocking.
    pub(super) fn at(root: PathBuf, config: &str) -> Self {
        let config_text = fs::read_to_string(root.join(config)).unwrap_or_default();
        let config = ini::parse(&config_text);
        Self { root, config }
    }

    /// Every instance with everything that Forb takes over, blocking.
    pub(super) fn candidates(&self, launcher: OtherLauncher) -> ForbResult<Vec<Candidate>> {
        let mut candidates = Vec::new();
        for entry in fs::read_dir(self.instances())
            .if_there()?
            .into_iter()
            .flatten()
        {
            let path = entry?.path();
            let Some(folder) = path.file_name().and_then(|it| it.to_str()) else {
                continue;
            };
            let Some(own) = config_of(&path) else {
                continue;
            };
            candidates.push(Candidate {
                instance: read(&path, folder, &own, launcher),
                minecraft: minecraft_folder(&path),
                left_out: Vec::new(),
                settings: self.settings(&own),
                icon: self.icon(&own),
                details: self.details(folder, &own),
            });
        }
        Ok(candidates)
    }

    /// The folder with the instances, which the player can move.
    fn instances(&self) -> PathBuf {
        let folder = self.config.get("InstanceDir").filter(|it| !it.is_empty());
        // `join` keeps an absolute path as it is.
        self.root.join(folder.map_or("instances", String::as_str))
    }

    /// What an instance starts with, its own settings or Prism's.
    fn settings(&self, own: &Config) -> GameSettings {
        let setting = |switch: &str, name: &str| {
            let config = if is_on(own, switch) {
                own
            } else {
                &self.config
            };
            config.get(name)
        };

        let memory = setting("OverrideMemory", "MaxMemAlloc");
        let arguments = setting("OverrideJavaArgs", "JvmArgs").map(|it| split_arguments(it));
        let environment: Option<BTreeMap<String, String>> =
            setting("OverrideEnv", "Env").and_then(|it| serde_json::from_str(it).ok());
        let command = |name: &str| {
            let command = setting("OverrideCommands", name)?.trim();
            (!command.is_empty()).then(|| command.to_owned())
        };
        let number = |name| setting("OverrideWindow", name)?.parse().ok();
        // Prism always has a size, which is Minecraft's own if nobody changed it.
        let size = number("MinecraftWinWidth")
            .zip(number("MinecraftWinHeight"))
            .filter(|it| *it != (854, 480));
        let start_in = match (
            own.get("JoinServerOnLaunchAddress"),
            own.get("JoinWorldOnLaunch"),
        ) {
            _ if !is_on(own, "JoinServerOnLaunch") => None,
            (Some(server), _) if !server.is_empty() => Some(StartIn::Server(server.clone())),
            (_, Some(world)) if !world.is_empty() => Some(StartIn::World(world.clone())),
            _ => None,
        };
        GameSettings {
            memory_mb: memory.and_then(|it| it.parse().ok()),
            java_arguments: arguments.filter(|it| !it.is_empty()),
            java: self.java(own),
            environment: environment.unwrap_or_default(),
            window: WindowSettings {
                size,
                fullscreen: None,
            },
            commands: Commands {
                before: command("PreLaunchCommand"),
                wrapper: command("WrapperCommand"),
                after: command("PostExitCommand"),
            },
            start_in,
            ..GameSettings::default()
        }
    }

    /// The Java that the player chose, if Prism didn't do it.
    fn java(&self, own: &Config) -> Option<JavaChoice> {
        let (config, prism_picks) = if is_on(own, "OverrideJavaLocation") {
            (own, is_on(own, "AutomaticJava"))
        } else {
            (&self.config, is_on(&self.config, "AutomaticJavaSwitch"))
        };
        let path = PathBuf::from(config.get("JavaPath")?);
        // Forb has the ones that Prism downloaded too, and newer.
        let is_prisms = path.starts_with(self.root.join("java"));
        let is_own = !prism_picks && !is_prisms && path.is_absolute() && path.is_file();
        is_own.then_some(JavaChoice::Own(path))
    }

    /// What Prism knows about an instance that isn't for the game, blocking.
    fn details(&self, folder: &str, own: &Config) -> Details {
        let number = |name: &str| own.get(name).and_then(|it| it.parse::<u64>().ok());
        let last = number("lastLaunchTime").filter(|it| *it > 0);
        let mut groups = fs::read(self.instances().join("instgroups.json"))
            .ok()
            .and_then(|it| serde_json::from_slice::<Groups>(&it).ok())
            .map(|it| it.groups)
            .unwrap_or_default()
            .into_iter();
        Details {
            last_played: last.map(|it| SystemTime::UNIX_EPOCH + Duration::from_millis(it)),
            time_played: Duration::from_secs(number("totalTimePlayed").unwrap_or(0)),
            notes: own.get("notes").cloned().unwrap_or_default(),
            group: groups
                .find(|(_, group)| group.instances.iter().any(|it| it == folder))
                .map(|(name, _)| name),
        }
    }

    /// The instance's picture, if the player or a modpack gave it one, blocking.
    fn icon(&self, own: &Config) -> Option<PathBuf> {
        let key = own.get("iconKey")?;
        // Prism's own pictures aren't there as files.
        let icons = self.root.join("icons");
        let names = ICON_KINDS.map(|kind| format!("{key}.{kind}"));
        let found = fs::read_dir(icons).ok()?.flatten().find(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            names.iter().any(|it| it.to_lowercase() == name)
        });
        found.map(|entry| entry.path())
    }
}

/// The picture that an exported instance has with it, blocking.
pub(super) fn exported_icon(folder: &Path) -> Option<PathBuf> {
    let key = config_of(folder)?.remove("iconKey")?;
    // Somebody else wrote it.
    ensure_is_relative(&key).ok()?;
    let names = ICON_KINDS.map(|kind| folder.join(format!("{key}.{kind}")));
    names.into_iter().find(|it| it.is_file())
}

/// Reads an instance's name, versions and problems, blocking.
fn read(path: &Path, folder: &str, config: &Config, launcher: OtherLauncher) -> ImportableInstance {
    let mut instance = ImportableInstance {
        launcher,
        folder: folder.to_owned(),
        name: config.get("name").map_or(folder, String::as_str).to_owned(),
        version_id: String::new(),
        loader: None,
        problem: None,
    };

    let pack = fs::read(path.join("mmc-pack.json"));
    match pack.map(|bytes| serde_json::from_slice::<Pack>(&bytes)) {
        Ok(Ok(pack)) => instance.problem = read_pack(pack, &mut instance).err(),
        _ => instance.problem = Some(ImportProblem::Unreadable),
    }
    instance
}

/// Takes over the versions of Minecraft and the mod loader, failing if Forb can't play them.
fn read_pack(pack: Pack, instance: &mut ImportableInstance) -> Result<(), ImportProblem> {
    let parts = pack.components.into_iter().filter(|part| !part.disabled);
    for Component { uid, version, .. } in parts {
        let version = version.unwrap_or_default();
        if let Some(kind) = LoaderKind::ALL.into_iter().find(|it| it.uid() == uid) {
            instance.loader = Some(Loader { kind, version });
            continue;
        }
        match uid.as_str() {
            MINECRAFT => instance.version_id = version,
            "com.mumfrey.liteloader" => return Err(ImportProblem::Loader("LiteLoader".into())),
            uid if ADDED_PARTS.contains(&uid) => {}
            _ => return Err(ImportProblem::OwnPart(uid)),
        }
    }

    if instance.version_id.is_empty() {
        return Err(ImportProblem::Unreadable);
    }
    let problem = ImportProblem::of(&instance.version_id, instance.loader.as_ref());
    problem.map_or(Ok(()), Err)
}

/// Its worlds, mods and everything else the game sees.
fn minecraft_folder(path: &Path) -> PathBuf {
    let hidden = path.join(".minecraft");
    let visible = path.join("minecraft");
    if hidden.exists() && !visible.exists() {
        hidden
    } else {
        visible
    }
}
