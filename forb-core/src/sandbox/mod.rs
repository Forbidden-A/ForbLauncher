//! The sandbox around a game, which each system does in its own way.

use std::{
    collections::BTreeMap,
    env, fs, io, iter,
    path::{Path, PathBuf},
};

use async_process::Command;
use serde_json::Value;
use tracing::{info, warn};

use crate::{
    Dir, Forb, ForbResult, GameSettings, InstanceId, counted::counted, game::GameFolder,
    if_there::IfThere, java, write::create_link,
};
pub(crate) use limits::real;
use limits::{home_folder, is_never_allowed, is_off_limits};
use profile::Profile;
use system::{Confinement, own_folders};

#[cfg(windows)]
use appcontainer as system;
#[cfg(target_os = "linux")]
use bubblewrap as system;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
use nowhere as system;
#[cfg(target_os = "macos")]
use seatbelt as system;

#[cfg(windows)]
pub use appcontainer::run_as_helper;
pub use blocked::Blocked;
pub(crate) use blocked::BlockedList;
pub(crate) use reports::Reports;

#[cfg(windows)]
mod appcontainer;
mod blocked;
#[cfg(target_os = "linux")]
mod bubblewrap;
mod limits;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod nowhere;
#[cfg(windows)]
mod permissions;
#[cfg(any(target_os = "linux", windows))]
mod process;
mod profile;
mod reports;
#[cfg(target_os = "macos")]
mod seatbelt;
#[cfg(target_os = "linux")]
mod seccomp;
#[cfg(test)]
mod test_confined;

/// Variables from the player's own environment that a game gets, and every "LC_" one.
const PASSED_VARIABLES: [&str; 5] = ["LANG", "LOGNAME", "PATH", "TZ", "USER"];
/// Where Homebrew and others put programs that mods can use, e.g., ffmpeg.
const SHARED_PROGRAMS: [&str; 8] = [
    "/opt/homebrew/Cellar",
    "/opt/homebrew/bin",
    "/opt/homebrew/lib",
    "/opt/homebrew/opt",
    "/opt/homebrew/share",
    "/usr/local/bin",
    "/usr/local/lib",
    "/usr/local/share",
];
/// Discord uses the first one that's free.
pub(crate) const DISCORD_SOCKETS: usize = 10;

/// Whether games can run in a sandbox on this computer.
pub fn can_sandbox() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// Folders outside of an instance's own that belong to its game.
struct OwnFolders {
    temp: PathBuf,
    others: Vec<PathBuf>,
}

impl OwnFolders {
    /// Every folder that the game gets.
    fn all(&self) -> impl Iterator<Item = &PathBuf> {
        self.others.iter().chain([&self.temp])
    }
}

/// Keeps one game inside of its own folder.
pub(crate) struct Sandbox {
    /// The system puts it on every report about this game.
    tag: String,
    home: PathBuf,
    temp: PathBuf,
    confinement: Confinement,
}

impl Sandbox {
    /// Makes the sandbox for the game in `folder`, which has to be prepared, where `shared` are
    /// folders of Forb that it uses with others, blocking.
    pub(crate) fn new(
        dir: &Dir,
        folder: &GameFolder,
        id: &InstanceId,
        settings: &GameSettings,
        java: &Path,
        shared: &[PathBuf],
    ) -> ForbResult<Self> {
        let own = own_folders(id, folder)?;
        fs::remove_dir_all(&own.temp).if_there()?;
        for path in own.all() {
            fs::create_dir_all(path)?;
        }

        let profile = files_for(dir, folder, settings, java, shared, &own)?;
        let tag = format!("forb-{}", InstanceId::random());
        let confinement = Confinement::new(&profile, &tag, id)?;
        info!("made a sandbox with {}", counted(profile.len(), "path"));
        Ok(Self {
            tag,
            home: folder.home(),
            temp: own.temp,
            confinement,
        })
    }

    /// Where the game keeps files for a short time.
    pub(crate) fn temp(&self) -> &Path {
        &self.temp
    }

    /// The folder that the game takes for the player's home folder.
    pub(crate) fn home(&self) -> &Path {
        &self.home
    }

    /// What the system says about this game while it runs, or `None` on systems other than macOS
    /// or if Forb can't read it.
    pub(crate) fn reports(&self) -> Option<Reports> {
        cfg!(target_os = "macos").then(|| Reports::listen(&self.tag))?
    }

    /// Starts `program` in the sandbox, with `environment` and little else.
    fn command(
        &self,
        program: &Path,
        environment: &BTreeMap<String, String>,
    ) -> io::Result<Command> {
        let mut command = self.confinement.command(program)?;
        command.env_clear();
        for (name, value) in env::vars_os() {
            if name.to_str().is_some_and(is_passed) {
                command.env(name, value);
            }
        }
        command
            .envs(environment)
            .env("HOME", &self.home)
            .env("TMPDIR", &self.temp);
        if cfg!(windows) {
            let data = self.home.join("AppData");
            command
                .env("USERPROFILE", &self.home)
                .env("APPDATA", data.join("Roaming"))
                .env("LOCALAPPDATA", data.join("Local"))
                .env("TEMP", &self.temp)
                .env("TMP", &self.temp);
        }
        command.envs(self.confinement.variables().iter().cloned());
        Ok(command.into())
    }
}

impl Forb {
    /// The sandbox for a program in the instance's `folder`, if `settings` want one.
    pub(crate) async fn sandbox(
        &self,
        id: &InstanceId,
        folder: &GameFolder,
        settings: &GameSettings,
        java: &Path,
        shared: Vec<PathBuf>,
    ) -> ForbResult<Option<Sandbox>> {
        if !can_sandbox() || !settings.sandbox.is_on() {
            return Ok(None);
        }
        let (dir, id, folder) = (self.inner.dir.clone(), id.clone(), folder.clone());
        let (settings, java) = (settings.clone(), java.to_path_buf());
        let sandbox =
            blocking::unblock(move || Sandbox::new(&dir, &folder, &id, &settings, &java, &shared));
        Ok(Some(sandbox.await?))
    }
}

/// Starts `program` in the sandbox if there's one, with `environment` on top.
pub(crate) fn command(
    sandbox: Option<&Sandbox>,
    program: &Path,
    environment: &BTreeMap<String, String>,
) -> io::Result<Command> {
    if let Some(sandbox) = sandbox {
        return sandbox.command(program, environment);
    }
    let mut command = java::command(program);
    command.envs(environment);
    Ok(command.into())
}

/// Whether a game gets the player's own variable `name`.
fn is_passed(name: &str) -> bool {
    let is_everywhere = PASSED_VARIABLES.contains(&name) || name.starts_with("LC_");
    #[cfg(any(target_os = "linux", windows))]
    let is_everywhere = is_everywhere || system::is_passed(name);
    is_everywhere
}

/// The game itself, which on Linux and Windows isn't the process with the number `process` that Forb
/// started, or `None` if it isn't there yet, blocking.
pub(crate) fn game_in(process: u32) -> Option<u32> {
    #[cfg(any(target_os = "linux", windows))]
    return system::game_in(process);
    #[cfg(not(any(target_os = "linux", windows)))]
    Some(process)
}

/// Ends the program in the sandbox that `process` made right away, which only Linux needs,
/// blocking shortly.
pub(crate) fn end(process: u32) {
    #[cfg(target_os = "linux")]
    system::end(process);
    #[cfg(not(target_os = "linux"))]
    let _ = process;
}

/// Deletes what the system's libraries kept for the instance in `folder`, blocking.
pub(crate) fn forget(id: &InstanceId, folder: &GameFolder) -> ForbResult<()> {
    if can_sandbox() {
        for path in own_folders(id, folder)?.all() {
            fs::remove_dir_all(path).if_there()?;
        }
    }
    #[cfg(windows)]
    system::forget(id);
    Ok(())
}

/// Which files the game in `folder` can use, blocking.
fn files_for(
    dir: &Dir,
    folder: &GameFolder,
    settings: &GameSettings,
    java: &Path,
    shared: &[PathBuf],
    own: &OwnFolders,
) -> ForbResult<Profile> {
    let mut profile = Profile::default();
    for path in [dir.java(), dir.libraries(), dir.assets(), folder.assets()] {
        profile.read(&path);
    }
    if cfg!(target_os = "macos") {
        for path in SHARED_PROGRAMS {
            profile.read(Path::new(path));
        }
        for socket in discord_sockets(&env::temp_dir(), &own.temp) {
            profile.write(&socket);
        }
    }
    profile.read(&java_folder(java));
    let anyway = &settings.sandbox.read_anyway;
    let by_variables = needed_by_variables(&settings.environment);
    for paths in [&by_variables, &settings.sandbox.read, anyway] {
        for path in allowed(paths, anyway, dir)? {
            profile.read(&path);
        }
    }
    for path in allowed(&settings.sandbox.write, &[], dir)? {
        profile.write(&path);
    }
    for path in [
        folder.minecraft(),
        folder.natives(),
        folder.home(),
        folder.skins(),
    ] {
        profile.write(&path);
    }
    // The player can't allow anything in Forb's own folder.
    for path in own.all().chain(shared) {
        profile.write(path);
    }
    Ok(profile)
}

/// The ones of `paths` that a game may use, where the player insisted on what's in `anyway`,
/// blocking.
fn allowed(paths: &[PathBuf], anyway: &[PathBuf], dir: &Dir) -> ForbResult<Vec<PathBuf>> {
    let home = home_folder()?;
    let root = real(dir.root())?;
    let whole = |path: &PathBuf| match path.strip_prefix("~") {
        Ok(inside) => home.join(inside),
        Err(_) => path.clone(),
    };
    let anyway: Vec<_> = anyway
        .iter()
        .filter_map(|it| real(&whole(it)).ok())
        .filter(|it| !is_never_allowed(it, &home, &root))
        .collect();
    let paths = paths.iter().map(whole).filter(|path| {
        let is_fine = real(path).is_ok_and(|real| {
            let insisted = anyway.iter().any(|it| real.starts_with(it));
            let limit = if insisted {
                is_never_allowed
            } else {
                is_off_limits
            };
            !limit(&real, &home, &root)
        });
        if !is_fine {
            warn!("didn't open '{}' to a sandboxed game", path.display());
        }
        is_fine
    });
    Ok(paths.collect())
}

/// Everything that belongs to the Java with the program `java`.
fn java_folder(java: &Path) -> PathBuf {
    let home = java.parent().and_then(Path::parent).unwrap_or(java);
    // On macOS, parts of it are next to its home.
    match home.parent() {
        Some(contents) if home.ends_with("Contents/Home") => contents.into(),
        _ => home.into(),
    }
}

/// Files that the player's own variables point to, e.g., a Vulkan driver, blocking.
fn needed_by_variables(environment: &BTreeMap<String, String>) -> Vec<PathBuf> {
    let paths = environment
        .values()
        .flat_map(env::split_paths)
        .filter(|path| path.is_absolute() && path.exists());
    let with_drivers = paths.flat_map(|path| {
        let driver = driver_folder(&path);
        iter::once(path).chain(driver)
    });
    with_drivers.collect()
}

/// The folder of the driver or layer that a Vulkan manifest describes, blocking.
fn driver_folder(manifest: &Path) -> Option<PathBuf> {
    if manifest.extension()? != "json" {
        return None;
    }
    let manifest_text = fs::read(manifest).ok()?;
    let content: Value = serde_json::from_slice(&manifest_text).ok()?;
    let mut parts = ["ICD", "layer"].iter().filter_map(|it| content.get(it));
    let relative_path = Path::new(parts.next()?.get("library_path")?.as_str()?);
    let library = manifest.parent()?.join(relative_path);
    fs::canonicalize(library.parent()?).ok()
}

/// Makes Discord's sockets reachable from the game's own `temp` folder, and returns where
/// they are, blocking.
fn discord_sockets(real_temp: &Path, temp: &Path) -> Vec<PathBuf> {
    let names = (0..DISCORD_SOCKETS).map(|number| format!("discord-ipc-{number}"));
    let sockets = names.filter_map(|name| {
        let socket = fs::canonicalize(real_temp.join(&name)).ok()?;
        create_link(&socket, &temp.join(name)).ok()?;
        Some(socket)
    });
    sockets.collect()
}

#[cfg(test)]
mod test_sandbox {
    use std::path::Path;
    #[cfg(unix)]
    use std::{collections::BTreeMap, fs};

    use super::java_folder;
    #[cfg(unix)]
    use super::{discord_sockets, needed_by_variables};

    #[cfg(unix)]
    #[test]
    fn finds_what_variables_need() {
        let root = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        for folder in ["share/icd.d", "lib"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let manifest = root.join("share/icd.d/driver.json");
        let text = r#"{"ICD": {"library_path": "../../lib/driver.dylib"}}"#;
        fs::write(&manifest, text).unwrap();
        fs::write(root.join("list.json"), "[]").unwrap();

        let variable = |name: &str, value: String| (name.to_owned(), value);
        let environment = BTreeMap::from([
            variable("A", format!("{}:/not/there", manifest.display())),
            variable("B", root.join("list.json").display().to_string()),
            variable("C", "1".into()),
        ]);
        assert_eq!(
            needed_by_variables(&environment),
            [manifest, root.join("lib"), root.join("list.json")]
        );
    }

    #[test]
    fn a_java_has_more_than_its_home() {
        let folder = |java: &str| java_folder(Path::new(java));
        assert_eq!(
            folder("/Library/Java/a.jdk/Contents/Home/bin/java"),
            Path::new("/Library/Java/a.jdk/Contents")
        );
        assert_eq!(folder("/opt/jdk-21/bin/java"), Path::new("/opt/jdk-21"));
    }

    #[cfg(unix)]
    #[test]
    fn shares_discord() {
        let (real, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(real.path().join("discord-ipc-1"), "").unwrap();
        let socket = fs::canonicalize(real.path().join("discord-ipc-1")).unwrap();
        assert_eq!(
            discord_sockets(real.path(), own.path()),
            std::slice::from_ref(&socket)
        );
        assert_eq!(
            fs::read_link(own.path().join("discord-ipc-1")).unwrap(),
            socket
        );
    }
}
