//! Windows' sandbox for apps, an AppContainer, which only reaches files that name it or one
//! of its capabilities.

use std::{
    env,
    ffi::{OsStr, OsString, c_void},
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    process::{self, Command},
    ptr,
};

use sha2::{Digest, Sha256};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tracing::info;
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, HANDLE},
        Security::{
            FreeSid,
            Isolation::{
                CreateAppContainerProfile, DeleteAppContainerProfile,
                DeriveAppContainerSidFromAppContainerName,
            },
            SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
        },
        System::{
            Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            SystemServices::SE_GROUP_ENABLED,
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT,
                GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread,
                STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
                WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR, Result, w},
};

use super::{
    OwnFolders,
    permissions::{Sid, grant, is_denied, sees_names, show_names},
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
    // SAFETY: The system only reads the name.
    let _ = unsafe { DeleteAppContainerProfile(&HSTRING::from(container(id))) };
}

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
        make(&container).map_err(|error| failed(error.into()))?;

        let mut capabilities: Vec<_> = NETWORK.map(String::from).into();
        capabilities.push(capability(MICROPHONE));
        for rule in profile.rules() {
            // A game gets only those of its rules, so nothing has to be taken back once the
            // player doesn't allow a folder anymore.
            let kind = if rule.write { "write" } else { "read" };
            let own = capability(&format!("forb-{kind}-{}", rule.path.display()));
            let who = Sid::new(&own).map_err(|error| failed(error.into()))?;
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
        .filter(|it| {
            !profile
                .rules()
                .iter()
                .any(|rule| it.starts_with(&rule.path))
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
    let program = HSTRING::from(env::current_exe()?.as_os_str());
    let line = command_line(arguments);
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(line.as_ptr()),
        nShow: SW_HIDE.0,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: The texts live until the other Forb is gone.
    unsafe {
        ShellExecuteExW(&raw mut about)?;
        let process = Owned(about.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.0, &raw mut code)?;
        if code == 0 {
            Ok(())
        } else {
            Err(io::Error::other(format!("the helper ended with {code}")))
        }
    }
}

/// Makes the container, unless it's there.
fn make(name: &str) -> Result<()> {
    let name = HSTRING::from(name);
    let about = HSTRING::from("Forb");
    // SAFETY: The system only reads the texts, and its answer is freed once.
    unsafe {
        match CreateAppContainerProfile(&name, &about, &about, None) {
            Ok(sid) => drop(FreeSid(sid)),
            Err(error) if error.code() == ERROR_ALREADY_EXISTS.to_hresult() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Does what another Forb started this one for, if that's so, and never returns then: running
/// a sandboxed game, or preparing the folders above it as an administrator.
/// Every frontend has to call this before anything else.
pub fn run_as_helper() {
    let mut arguments = env::args_os().skip(1);
    let mark = arguments.next();
    let code = match mark.as_deref().and_then(OsStr::to_str) {
        Some(MARK) => {
            let mut text = || arguments.next().unwrap_or_default();
            let (container, capabilities) = (text(), text());
            let command: Vec<_> = arguments.collect();
            let capabilities = capabilities.to_string_lossy();
            run(&container, capabilities.split(','), &command)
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

/// Closes a handle on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: Nothing uses it afterwards.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Runs `command` in `container` until it ends, returning its exit code.
fn run<'a>(
    container: &OsStr,
    capabilities: impl Iterator<Item = &'a str>,
    command: &[OsString],
) -> Result<u32> {
    let capabilities: Vec<_> = capabilities.map(Sid::new).collect::<Result<_>>()?;
    let mut raw: Vec<_> = capabilities
        .iter()
        .map(|it| SID_AND_ATTRIBUTES {
            Sid: it.raw(),
            Attributes: SE_GROUP_ENABLED as u32,
        })
        .collect();
    let mut line = command_line(command);
    let program: Vec<u16> = command
        .first()
        .map(|it| it.encode_wide().chain([0]).collect())
        .unwrap_or_default();

    // SAFETY: Everything that the system gets lives until the game is gone, and has the size
    // that it's told.
    unsafe {
        let sid = DeriveAppContainerSidFromAppContainerName(&HSTRING::from(container))?;
        let about = SECURITY_CAPABILITIES {
            AppContainerSid: sid,
            Capabilities: raw.as_mut_ptr(),
            CapabilityCount: raw.len() as u32,
            Reserved: 0,
        };
        let mut start = STARTUPINFOEXW::default();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.StartupInfo.hStdInput = GetStdHandle(STD_INPUT_HANDLE)?;
        start.StartupInfo.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE)?;
        start.StartupInfo.hStdError = GetStdHandle(STD_ERROR_HANDLE)?;
        let info = &start.StartupInfo;
        let mut handles = vec![info.hStdInput, info.hStdOutput, info.hStdError];
        handles.sort_by_key(|it| it.0);
        handles.dedup();
        handles.retain(|it| !it.is_invalid());

        let mut size = 0;
        // It fails, but says how much it needs.
        let _ = InitializeProcThreadAttributeList(None, 2, None, &raw mut size);
        let mut space = vec![0_usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(space.as_mut_ptr().cast());
        InitializeProcThreadAttributeList(Some(list), 2, None, &raw mut size)?;
        let add = |what: u32, value: *const c_void, size: usize| {
            UpdateProcThreadAttribute(list, 0, what as usize, Some(value), size, None, None)
        };
        add(
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
            (&raw const about).cast(),
            size_of_val(&about),
        )?;
        add(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            handles.as_ptr().cast(),
            size_of_val(handles.as_slice()),
        )?;
        start.lpAttributeList = list;

        // The game ends with this Forb, however that ends.
        let job = Owned(CreateJobObjectW(None, PCWSTR::null())?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;

        let mut game = PROCESS_INFORMATION::default();
        CreateProcessW(
            PCWSTR(program.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_SUSPENDED,
            None,
            PCWSTR::null(),
            ptr::from_ref(&start).cast(),
            &raw mut game,
        )?;
        let (process, thread) = (Owned(game.hProcess), Owned(game.hThread));
        if let Err(error) = AssignProcessToJobObject(job.0, process.0) {
            let _ = TerminateProcess(process.0, 1);
            return Err(error);
        }
        ResumeThread(thread.0);
        WaitForSingleObject(process.0, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process.0, &raw mut code)?;
        FreeSid(sid);
        Ok(code)
    }
}

/// One text for all of `command`, which programs split the way that Microsoft describes, with
/// a zero at the end.
fn command_line(command: &[OsString]) -> Vec<u16> {
    let (quote, backslash) = (u16::from(b'"'), u16::from(b'\\'));
    let mut line = Vec::new();
    for argument in command {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        line.push(quote);
        let mut backslashes = 0;
        for unit in argument.encode_wide() {
            if unit == quote {
                // Twice as many before a quote, and one for the quote itself.
                line.extend(vec![backslash; backslashes + 1]);
            }
            backslashes = if unit == backslash {
                backslashes + 1
            } else {
                0
            };
            line.push(unit);
        }
        line.extend(vec![backslash; backslashes]);
        line.push(quote);
    }
    line.push(0);
    line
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
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    use super::{capability, command_line, run_as_helper};

    /// Runs before the tests, so that their program can start games too.
    #[used]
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

    #[test]
    fn quotes_what_a_program_gets() {
        let command = [r"C:\a b\java.exe", r#"say "hi""#, r"ends\", r#"\""#, ""];
        let line = command_line(&command.map(OsString::from));
        let line = OsString::from_wide(&line[..line.len() - 1]);
        let expected = r#""C:\a b\java.exe" "say \"hi\"" "ends\\" "\\\"" """#;
        assert_eq!(line, expected);
    }
}
