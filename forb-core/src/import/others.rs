//! Instances of launchers that aren't like Prism Launcher.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use chrono::{DateTime, Utc};
use directories::BaseDirs;
use rusqlite::{Connection, OpenFlags, Row};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::{
    Candidate, ImportProblem, ImportableInstance, OtherLauncher, ini::split_arguments,
    prism::Details,
};
use crate::{
    ForbError, ForbResult, GameSettings, Loader, LoaderKind, game::is_launchers,
    metadata::parse_json,
};

/// What Mojang's launcher and its versions keep next to the game's files.
const NOT_THE_GAMES: [&str; 9] = [
    "assets",
    "bin",
    "launcher",
    "libraries",
    "logs",
    "runtime",
    "staging",
    "versions",
    "webcache2",
];

/// The folder with a launcher's data, if it's installed, blocking.
fn root_of(launcher: OtherLauncher) -> Option<PathBuf> {
    let dirs = BaseDirs::new()?;
    let (home, data) = (dirs.home_dir(), dirs.data_dir());
    let roots = match launcher {
        OtherLauncher::Prism | OtherLauncher::MultiMc => return None,
        OtherLauncher::ModrinthApp => vec![
            data.join("ModrinthApp"),
            data.join("com.modrinth.theseus"),
            home.join(".var/app/com.modrinth.ModrinthApp/data/ModrinthApp"),
        ],
        OtherLauncher::CurseForge => vec![
            home.join("Documents/curseforge/minecraft/Instances"),
            home.join("curseforge/minecraft/Instances"),
        ],
        OtherLauncher::GdLauncher => vec![data.join("gdlauncher_carbon/data/instances")],
        OtherLauncher::AtLauncher => vec![
            data.join("ATLauncher/instances"),
            data.join("com.atlauncher.ATLauncher/instances"),
            PathBuf::from("/Applications/ATLauncher.app/Contents/Java/instances"),
            home.join("ATLauncher/instances"),
            home.join(".var/app/com.atlauncher.ATLauncher/data/instances"),
        ],
        OtherLauncher::Official => vec![data.join("minecraft"), home.join(".minecraft")],
    };
    roots.into_iter().find(|it| it.is_dir())
}

/// Every instance of a launcher, empty if it isn't installed, blocking.
pub(super) fn candidates(launcher: OtherLauncher) -> ForbResult<Vec<Candidate>> {
    match root_of(launcher) {
        Some(root) => candidates_in(launcher, &root),
        None => Ok(Vec::new()),
    }
}

/// The instances of a launcher whose files are in `root`, blocking.
pub(super) fn candidates_in(launcher: OtherLauncher, root: &Path) -> ForbResult<Vec<Candidate>> {
    match launcher {
        OtherLauncher::Prism | OtherLauncher::MultiMc => Ok(Vec::new()),
        OtherLauncher::ModrinthApp => modrinth(root),
        OtherLauncher::CurseForge => folders(root, curseforge),
        OtherLauncher::GdLauncher => folders(root, gdlauncher),
        OtherLauncher::AtLauncher => folders(root, atlauncher),
        OtherLauncher::Official => official(root),
    }
}

/// What `read` finds in every folder in `root`, blocking.
fn folders(
    root: &Path,
    read: fn(&Path, String) -> Option<Candidate>,
) -> ForbResult<Vec<Candidate>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root)?.flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        found.extend(read(&entry.path(), folder));
    }
    Ok(found)
}

/// Reads a JSON file, or returns `None` if that fails, blocking.
fn json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    parse_json(path).ok()
}

/// What a launcher's text with arguments says, or nothing.
fn java_arguments(text: Option<&str>) -> Option<Vec<String>> {
    let arguments = split_arguments(text?);
    (!arguments.is_empty()).then_some(arguments)
}

/// An instance with a mod loader called `loader`, or none for "" and "vanilla".
fn candidate(
    launcher: OtherLauncher,
    folder: String,
    name: String,
    version_id: String,
    loader: Option<(String, String)>,
    minecraft: PathBuf,
) -> Candidate {
    let loader = loader.filter(|(name, _)| !name.is_empty() && name != "vanilla");
    let (loader, mut problem) = match loader {
        Some((name, version)) => {
            // Many write Forge's version with Minecraft's in front.
            let in_front = format!("{version_id}-");
            let version = version.strip_prefix(&in_front).unwrap_or(&version);
            match LoaderKind::from_id(&name) {
                Some(_) if version.is_empty() => (None, Some(ImportProblem::Unreadable)),
                Some(kind) => {
                    let version = version.to_owned();
                    (Some(Loader { kind, version }), None)
                }
                None => (None, Some(ImportProblem::Loader(name))),
            }
        }
        None => (None, None),
    };
    problem = problem.or_else(|| ImportProblem::of(&version_id, loader.as_ref()));
    if version_id.is_empty() {
        problem = Some(ImportProblem::Unreadable);
    }
    Candidate {
        instance: ImportableInstance {
            launcher,
            folder,
            name,
            version_id,
            loader,
            problem,
        },
        minecraft,
        left_out: Vec::new(),
        settings: GameSettings::default(),
        icon: None,
        details: Details::default(),
    }
}

/// `minecraftinstance.json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CurseForgeInstance {
    name: Option<String>,
    #[serde(default)]
    game_version: String,
    base_mod_loader: Option<CurseForgeLoader>,
    last_played: Option<DateTime<Utc>>,
    #[serde(default)]
    is_memory_override: bool,
    allocated_memory: Option<u32>,
    java_args_override: Option<String>,
}

#[derive(Deserialize)]
struct CurseForgeLoader {
    /// e.g., "forge-47.2.0" or "fabric-0.16.10-1.21.1".
    name: String,
}

/// Reads an instance of the CurseForge app, blocking.
fn curseforge(path: &Path, folder: String) -> Option<Candidate> {
    let found: CurseForgeInstance = json(&path.join("minecraftinstance.json"))?;
    let loader = found.base_mod_loader.and_then(|found_loader| {
        let (name, version) = found_loader.name.split_once('-')?;
        let version = version
            .strip_suffix(&format!("-{}", found.game_version))
            .unwrap_or(version);
        Some((name.to_owned(), version.to_owned()))
    });
    let name = found.name.unwrap_or_else(|| folder.clone());
    let launcher = OtherLauncher::CurseForge;
    let minecraft = path.to_path_buf();
    let mut candidate = candidate(
        launcher,
        folder,
        name,
        found.game_version,
        loader,
        minecraft,
    );
    candidate.settings.memory_mb = found.allocated_memory.filter(|_| found.is_memory_override);
    candidate.settings.java_arguments = java_arguments(found.java_args_override.as_deref());
    candidate.details.last_played = found.last_played.map(Into::into);
    candidate.left_out = vec!["minecraftinstance.json".into()];
    Some(candidate)
}

/// GDLauncher's `instance.json`.
#[derive(Deserialize)]
struct GdInstance {
    name: String,
    #[serde(default)]
    seconds_played: u64,
    last_played: Option<DateTime<Utc>>,
    #[serde(default)]
    notes: String,
    icon: Option<Value>,
    game_configuration: GdGame,
}

#[derive(Deserialize)]
struct GdGame {
    version: Option<GdVersion>,
}

#[derive(Default, Deserialize)]
struct GdVersion {
    release: Option<String>,
    #[serde(default)]
    modloaders: Vec<GdLoader>,
}

#[derive(Deserialize)]
struct GdLoader {
    #[serde(rename = "type")]
    kind: String,
    version: String,
}

/// Reads an instance of GDLauncher, blocking.
fn gdlauncher(path: &Path, folder: String) -> Option<Candidate> {
    let found: GdInstance = json(&path.join("instance.json"))?;
    let version = found.game_configuration.version.unwrap_or_default();
    let version_id = version.release.unwrap_or_default();
    let mut loaders = version.modloaders.into_iter();
    let loader = loaders.next().map(|it| (it.kind, it.version));
    let launcher = OtherLauncher::GdLauncher;
    let minecraft = path.join("instance");
    let mut candidate = candidate(launcher, folder, found.name, version_id, loader, minecraft);
    let icon = found.icon.as_ref().and_then(Value::as_str);
    candidate.icon = icon.map(|it| path.join(it)).filter(|it| it.is_file());
    candidate.details = Details {
        last_played: found.last_played.map(Into::into),
        time_played: Duration::from_secs(found.seconds_played),
        notes: found.notes,
        group: None,
    };
    Some(candidate)
}

/// ATLauncher's `instance.json`.
#[derive(Deserialize)]
struct AtInstance {
    /// The version of Minecraft.
    id: String,
    launcher: AtLauncherPart,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AtLauncherPart {
    name: String,
    loader_version: Option<AtLoader>,
    maximum_memory: Option<u32>,
    last_played: Option<DateTime<Utc>>,
    java_arguments: Option<String>,
}

#[derive(Deserialize)]
struct AtLoader {
    #[serde(rename = "type")]
    kind: String,
    version: String,
}

/// Reads an instance of ATLauncher, blocking.
fn atlauncher(path: &Path, folder: String) -> Option<Candidate> {
    let found: AtInstance = json(&path.join("instance.json"))?;
    let about = found.launcher;
    let loader = about.loader_version.map(|it| (it.kind, it.version));
    let launcher = OtherLauncher::AtLauncher;
    let minecraft = path.to_path_buf();
    let mut candidate = candidate(launcher, folder, about.name, found.id, loader, minecraft);
    candidate.settings.memory_mb = about.maximum_memory;
    candidate.settings.java_arguments = java_arguments(about.java_arguments.as_deref());
    candidate.details.last_played = about.last_played.map(Into::into);
    let icon = path.join("instance.png");
    candidate.icon = icon.is_file().then_some(icon);
    candidate.left_out = ["instance.json", "instance.png", "bin", "disabledmods"]
        .map(Into::into)
        .into();
    Some(candidate)
}

/// The error for a database that can't be read.
fn broken_database(error: rusqlite::Error) -> ForbError {
    ForbError::from(io::Error::other(error))
}

/// Opens a copy of Modrinth App's database, which is there until the folder is dropped, as the app
/// can go on using the original, blocking.
fn modrinth_database(root: &Path) -> ForbResult<(tempfile::TempDir, Connection)> {
    let copy = tempfile::tempdir()?;
    for name in ["app.db", "app.db-wal"] {
        let from = root.join(name);
        if from.is_file() {
            fs::copy(from, copy.path().join(name))?;
        }
    }
    let path = copy.path().join("app.db");
    let database = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE);
    Ok((copy, database.map_err(broken_database)?))
}

/// Reads the instances of Modrinth App, which has everything about them in a database, blocking.
fn modrinth(root: &Path) -> ForbResult<Vec<Candidate>> {
    const NEW: &str = "SELECT i.path, i.name, i.icon_path, c.game_version, c.loader,
            c.loader_version, i.last_played, i.submitted_time_played + i.recent_time_played
        FROM instances i JOIN instance_content_sets c ON c.id = i.applied_content_set_id";
    /// Before the middle of 2026.
    const OLD: &str = "SELECT path, name, icon_path, game_version, mod_loader,
            mod_loader_version, last_played, submitted_time_played + recent_time_played
        FROM profiles";

    let (_copy, database) = modrinth_database(root)?;
    // The player can keep the instances somewhere else.
    let elsewhere = database.query_row("SELECT custom_dir FROM settings", [], |row| {
        row.get::<_, Option<String>>(0)
    });
    let elsewhere = elsewhere.ok().flatten().map(PathBuf::from);
    let chosen_folder = elsewhere.filter(|it| it.is_absolute());
    let folder = chosen_folder.unwrap_or_else(|| root.to_path_buf());
    let mut query = database
        .prepare(NEW)
        .or_else(|_| database.prepare(OLD))
        .map_err(broken_database)?;
    let found: Result<Vec<_>, _> = query
        .query_map([], |row| modrinth_candidate(row, &folder))
        .map_err(broken_database)?
        .collect();
    let mut found = found.map_err(broken_database)?;
    found.retain(|it| it.minecraft.is_dir());
    Ok(found)
}

/// Reads one instance of Modrinth App, whose files are in `folder`.
fn modrinth_candidate(row: &Row<'_>, folder: &Path) -> rusqlite::Result<Candidate> {
    let path: String = row.get(0)?;
    let version_id: String = row.get(3)?;
    let loader: String = row.get(4)?;
    let loader_version: Option<String> = row.get(5)?;
    let icon: Option<PathBuf> = row.get::<_, Option<String>>(2)?.map(Into::into);
    let last: Option<i64> = row.get(6)?;
    let time: i64 = row.get(7)?;

    let loader = Some((loader, loader_version.unwrap_or_default()));
    let minecraft = folder.join("profiles").join(&path);
    let launcher = OtherLauncher::ModrinthApp;
    let mut candidate = candidate(launcher, path, row.get(1)?, version_id, loader, minecraft);
    candidate.icon = icon.filter(|it| it.is_file());
    let last = last.and_then(|it| u64::try_from(it).ok());
    candidate.details.last_played = last.map(|it| SystemTime::UNIX_EPOCH + Duration::from_secs(it));
    candidate.details.time_played = Duration::from_secs(time.try_into().unwrap_or(0));
    Ok(candidate)
}

/// `launcher_profiles.json` of Mojang's launcher.
#[derive(Deserialize)]
struct Profiles {
    profiles: HashMap<String, Profile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    last_version_id: String,
    game_dir: Option<PathBuf>,
    java_args: Option<String>,
    last_used: Option<DateTime<Utc>>,
}

/// A version of Mojang's launcher that a mod loader installed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledVersion {
    inherits_from: Option<String>,
    #[serde(default)]
    libraries: Vec<InstalledLibrary>,
    #[serde(default)]
    arguments: InstalledArguments,
}

#[derive(Default, Deserialize)]
struct InstalledArguments {
    /// Each is a text, or an object with rules.
    #[serde(default)]
    game: Vec<Value>,
}

#[derive(Deserialize)]
struct InstalledLibrary {
    name: String,
}

impl InstalledVersion {
    /// The ID and version of its mod loader, which is one of the libraries, except for NeoForge,
    /// which only tells the game its version.
    fn loader(&self) -> Option<(String, String)> {
        let mut arguments = self.arguments.game.iter().filter_map(Value::as_str);
        if arguments.any(|it| it == "--fml.neoForgeVersion") {
            let version = arguments.next()?.to_owned();
            return Some((LoaderKind::NeoForge.id().to_owned(), version));
        }
        let known = [
            ("net.fabricmc:fabric-loader:", LoaderKind::Fabric),
            ("org.quiltmc:quilt-loader:", LoaderKind::Quilt),
            ("net.neoforged:neoforge:", LoaderKind::NeoForge),
            ("net.minecraftforge:forge:", LoaderKind::Forge),
            ("net.minecraftforge:fmlloader:", LoaderKind::Forge),
        ];
        self.libraries.iter().find_map(|library| {
            let (prefix, kind) = known
                .iter()
                .find(|(prefix, _)| library.name.starts_with(prefix))?;
            let version = library.name[prefix.len()..].split(':').next()?;
            Some((kind.id().to_owned(), version.to_owned()))
        })
    }
}

/// Reads the installations of Mojang's launcher, blocking.
fn official(root: &Path) -> ForbResult<Vec<Candidate>> {
    let files = [
        "launcher_profiles.json",
        "launcher_profiles_microsoft_store.json",
    ];
    let found = files.iter().find_map(|it| json::<Profiles>(&root.join(it)));
    let Some(Profiles { profiles }) = found else {
        return Ok(Vec::new());
    };
    let names = fs::read_dir(root)?.flatten();
    let names = names.filter_map(|it| it.file_name().into_string().ok());
    let not_the_games: Vec<_> = names
        .filter(|it| NOT_THE_GAMES.contains(&it.as_str()) || is_launchers(it))
        .collect();
    let candidates = profiles
        .into_iter()
        .map(|(id, profile)| official_candidate(root, id, profile, &not_the_games));
    Ok(candidates.collect())
}

/// Reads one installation of Mojang's launcher, where `not_the_games` are the names in `root` that
/// belong to the launcher itself, blocking.
fn official_candidate(
    root: &Path,
    id: String,
    profile: Profile,
    not_the_games: &[String],
) -> Candidate {
    let version = profile.last_version_id;
    let path = root.join(format!("versions/{version}/{version}.json"));
    let installed = json::<InstalledVersion>(&path);
    let parent = installed.as_ref().and_then(|it| it.inherits_from.clone());
    let (version_id, loader) = match (parent, &installed) {
        (Some(parent), Some(installed)) => {
            let loader = installed.loader();
            let unknown = || (version.clone(), String::new());
            (parent, Some(loader.unwrap_or_else(unknown)))
        }
        _ => (version.clone(), None),
    };
    let name = match (profile.name.as_str(), version.as_str()) {
        ("", "latest-release") => "Latest release".to_owned(),
        ("", "latest-snapshot") => "Latest snapshot".to_owned(),
        ("", version) => version.to_owned(),
        (name, _) => name.to_owned(),
    };
    let minecraft = profile.game_dir.unwrap_or_else(|| root.to_path_buf());
    let launcher = OtherLauncher::Official;
    let mut candidate = candidate(launcher, id, name, version_id, loader, minecraft);
    if candidate.minecraft == root {
        candidate.left_out = not_the_games.to_vec();
    }
    candidate.settings.java_arguments = java_arguments(profile.java_args.as_deref());
    candidate.details.last_played = profile.last_used.map(Into::into);
    candidate
}
