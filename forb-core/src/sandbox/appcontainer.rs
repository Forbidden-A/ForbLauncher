//! Windows' sandbox for apps, an AppContainer, which only reaches files that name it or one
//! of its capabilities.

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::Path,
    process::{self, Command},
};

use forb_blackmagic::{administrator, appcontainer, permissions::Sid};
use sha2::{Digest, Sha256};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tracing::{info, warn};

use super::{
    OwnFolders,
    permissions::{grant, is_denied, sees_names, show_names},
    profile::Profile,
};
use crate::{ForbError, ForbResult, InstanceId, game::GameFolder, hidden::hidden};

/// The first argument of a Forb that only starts a game in its container.
const MARK: &str = "--game-in-container";
/// The first argument of one that makes the names in the folders after it visible.
const MARK_ABOVE: &str = "--show-names-in";
/// The internet, servers of others on this computer's network, and the own ones.
const NETWORK: [&str; 3] = ["S-1-15-3-1", "S-1-15-3-2", "S-1-15-3-3"];
/// For voice chats.
const MICROPHONE: &str = "microphone";
/// With this one, a game sees the names in the folders above its own, as Java's `toRealPath`
/// looks there.
const FOLDERS_ABOVE: &str = "forb-folders-above";
/// Variables without which programs don't start or don't find the system.
const PASSED_VARIABLES: [&str; 18] = [
    "ALLUSERSPROFILE",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "CommonProgramW6432",
    "ComSpec",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "PUBLIC",
    "SystemDrive",
    "SystemRoot",
    "windir",
];

/// Windows doesn't care about small and capital letters.
pub(super) fn is_passed(name: &str) -> bool {
    let mut passed = PASSED_VARIABLES.iter().chain(&super::PASSED_VARIABLES);
    passed.any(|it| it.eq_ignore_ascii_case(name))
}

/// The folders that the game gets for temporary files and settings.
pub(super) fn own_folders(id: &InstanceId, folder: &GameFolder) -> ForbResult<OwnFolders> {
    let data = folder.home().join("AppData");
    Ok(OwnFolders {
        // Windows gives a container this one, whatever its variables say.
        temp: data
            .join(r"Local\Packages")
            .join(container(id))
            .join(r"AC\Temp"),
        others: vec![data.join("Roaming")],
    })
}

/// Deletes what Windows keeps for the container of an instance.
pub(super) fn forget(id: &InstanceId) {
    let container = container(id);
    if let Err(error) = appcontainer::delete(&container) {
        warn!("can't delete the container '{container}': {error}");
    }
}

/// The name of the instance's container.
fn container(id: &InstanceId) -> String {
    format!("forb-{id}")
}

/// The ID of the capability `name`, as Windows works it out.
fn capability(name: &str) -> String {
    let name: Vec<u8> = name
        .to_uppercase()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let hash = Sha256::digest(name);
    let (numbers, _) = hash.as_chunks();
    let numbers = numbers
        .iter()
        .map(|it| format!("-{}", u32::from_le_bytes(*it)));
    format!("S-1-15-3-1024{}", numbers.collect::<String>())
}

/// How to start a game in its container.
pub(super) struct Confinement {
    container: String,
    capabilities: Vec<String>,
}

impl Confinement {
    /// Changes the permissions of what's in `profile` where they aren't right yet, blocking.
    pub(super) fn new(profile: &Profile, _tag: &str, id: &InstanceId) -> ForbResult<Self> {
        let failed = |error: io::Error| ForbError::Sandbox(error.to_string());
        let container = container(id);
        appcontainer::create(&container, "Forb").map_err(failed)?;

        let mut capabilities: Vec<_> = NETWORK.map(String::from).into();
        capabilities.push(capability(MICROPHONE));
        for rule in profile.rules() {
            // A game gets only those of its rules, so nothing has to be taken back once the
            // player doesn't allow a folder anymore.
            let kind = if rule.write { "write" } else { "read" };
            let own = capability(&format!("forb-{kind}-{}", rule.path.display()));
            let who = Sid::new(&own).map_err(failed)?;
            grant(&rule.path, &who, rule.write).map_err(failed)?;
            if !capabilities.contains(&own) {
                capabilities.push(own);
            }
        }
        let above = capability(FOLDERS_ABOVE);
        show_folders_above(profile, &above).map_err(failed)?;
        capabilities.push(above);
        Ok(Self {
            container,
            capabilities,
        })
    }

    /// Starts another Forb that starts `program`, as Rust can't start it in a container.
    pub(super) fn command(&self, program: &Path) -> io::Result<Command> {
        let mut command = Command::new(env::current_exe()?);
        command
            .args([MARK, &self.container, &self.capabilities.join(",")])
            .arg(program);
        Ok(hidden(command))
    }

    /// More variables for the game, which Windows doesn't need.
    pub(super) fn variables(&self) -> &[(&'static str, OsString)] {
        &[]
    }
}

/// Lets games see the names in every folder above those of `profile`, asking the player for an
/// administrator's rights the first time, as some belong to Windows.
fn show_folders_above(profile: &Profile, who: &str) -> io::Result<()> {
    let sid = Sid::new(who)?;
    let rules = profile.rules().iter();
    let mut folders: Vec<_> = rules
        .flat_map(|it| it.path.ancestors().skip(1))
        .filter(|folder| {
            !profile
                .rules()
                .iter()
                .any(|rule| folder.starts_with(&rule.path))
        })
        .collect();
    folders.sort();
    folders.dedup();

    let mut denied = Vec::new();
    for folder in folders {
        if sees_names(folder, &sid)? {
            continue;
        }
        match show_names(folder, &sid) {
            Err(error) if is_denied(&error) => denied.push(folder),
            shown => shown?,
        }
    }
    // Tests leave Windows' own folders alone.
    if denied.is_empty() || cfg!(test) {
        return Ok(());
    }
    info!("asking for the rights to let games see the names in {denied:?}");
    let mut arguments = vec![OsString::from(MARK_ABOVE)];
    arguments.extend(denied.iter().map(|it| it.as_os_str().to_owned()));
    run_as_administrator(&arguments)
}

/// Starts another Forb with `arguments` as an administrator, waiting until it's done.
fn run_as_administrator(arguments: &[OsString]) -> io::Result<()> {
    match administrator::run(&env::current_exe()?, arguments)? {
        0 => Ok(()),
        code => Err(io::Error::other(format!("the helper ended with {code}"))),
    }
}

/// Runs a sandboxed game or prepares the folders above it as an administrator if another Forb
/// started this one for that, never returning then, which every frontend has to call before
/// anything else.
pub fn run_as_helper() {
    let mut arguments = env::args_os().skip(1);
    let mark = arguments.next();
    let code = match mark.as_deref().and_then(OsStr::to_str) {
        Some(MARK) => {
            let mut text = || arguments.next().unwrap_or_default();
            let (container, capabilities) = (text(), text());
            let command: Vec<_> = arguments.collect();
            let capabilities = capabilities.to_string_lossy();
            let capabilities = capabilities.split(',').map(Sid::new);
            capabilities
                .collect::<io::Result<Vec<_>>>()
                .and_then(|it| appcontainer::run(&container, &it, &command))
        }
        Some(MARK_ABOVE) => Sid::new(&capability(FOLDERS_ABOVE)).and_then(|who| {
            for folder in arguments {
                show_names(Path::new(&folder), &who)?;
            }
            Ok(0)
        }),
        _ => return,
    };
    process::exit(code.map(|it| it as i32).unwrap_or_else(|error| {
        // This ends up in the game's log.
        eprintln!("can't start the game in its sandbox: {error}");
        1
    }));
}

/// The game that another Forb with the number `process` started, or `process` itself without
/// a sandbox, blocking.
pub(super) fn game_in(process: u32) -> Option<u32> {
    let own = env::current_exe().ok()?;
    let own = own.file_name()?;
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        false,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    let mut id = sysinfo::Pid::from_u32(process);
    while system.process(id)?.name() == own {
        let mut processes = system.processes().values();
        // Windows adds one for the output of programs without a window.
        id = processes
            .find(|it| it.parent() == Some(id) && it.name() != "conhost.exe")?
            .pid();
    }
    Some(id.as_u32())
}

#[cfg(test)]
mod test_container {
    use super::{capability, run_as_helper};

    /// Runs before the tests, so that their program can start games too.
    #[used]
    #[expect(unsafe_code, reason = "nothing else can run before the tests")]
    #[unsafe(link_section = ".CRT$XCU")]
    static START: extern "C" fn() = {
        extern "C" fn start() {
            run_as_helper();
        }
        start
    };

    #[test]
    fn knows_the_ids_of_windows() {
        assert_eq!(
            capability("registryRead"),
            "S-1-15-3-1024-1065365936-1281604716-3511738428-1654721687-432734479-3232135806-\
             4053264122-3456934681"
        );
    }
}
