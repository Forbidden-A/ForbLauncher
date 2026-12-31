//! Windows' sandbox for apps, an AppContainer, which only reaches files that name it or one
//! of its capabilities.

use std::{
    ffi::{OsStr, OsString, c_void},
    io::{self, ErrorKind},
    marker::PhantomData,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr,
};

use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, HANDLE},
        Security::{
            FreeSid,
            Isolation::{
                CreateAppContainerProfile, DeleteAppContainerProfile,
                DeriveAppContainerSidFromAppContainerName,
            },
            PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            SystemServices::SE_GROUP_ENABLED,
            Threading::{
                CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
                EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread,
                STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

use crate::{
    permissions::Sid,
    windows_error::{failed, last_error},
    windows_process::{command_line, wait_for},
    windows_text::wide,
};

/// How many things an `Attributes` can say.
const MOST_ATTRIBUTES: u32 = 2;

/// Who a container is, freed on drop.
struct ContainerSid(PSID);

impl Drop for ContainerSid {
    /// Frees the ID.
    fn drop(&mut self) {
        // SAFETY: The functions for containers want it freed like this, and nothing uses it
        // afterwards.
        unsafe { FreeSid(self.0) };
    }
}

/// Makes the container `name`, unless it's there, blocking.
pub fn create(name: &str, title: &str) -> io::Result<()> {
    let (name, title) = (wide(name)?, wide(title)?);
    // SAFETY: The texts end with a zero, and the system only reads them.
    match unsafe { CreateAppContainerProfile(&name, &title, &title, None) } {
        Ok(sid) => drop(ContainerSid(sid)),
        Err(error) if error.code() == ERROR_ALREADY_EXISTS.to_hresult() => {}
        Err(error) => return Err(failed(error)),
    }
    Ok(())
}

/// Deletes what Windows keeps for the container `name`, if there's something, blocking.
pub fn delete(name: &str) -> io::Result<()> {
    let name = wide(name)?;
    // SAFETY: The text ends with a zero, and the system only reads it.
    unsafe { DeleteAppContainerProfile(&name) }.map_err(failed)
}

/// More about a program that starts, which stays valid as long as the values in it.
struct Attributes<'a> {
    /// Whole words, as the system wants it aligned.
    space: Vec<usize>,
    _values: PhantomData<&'a ()>,
}

impl<'a> Attributes<'a> {
    /// An empty list with space for `MOST_ATTRIBUTES`.
    fn new() -> io::Result<Self> {
        let mut size = 0;
        // It always fails, but says how much space it needs.
        // SAFETY: Without a list, the system only writes the size.
        let _ = unsafe {
            InitializeProcThreadAttributeList(None, MOST_ATTRIBUTES, None, &raw mut size)
        };
        if size == 0 {
            return Err(last_error());
        }
        let mut space = vec![0; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(space.as_mut_ptr().cast());
        // SAFETY: There's as much space as the system wanted.
        unsafe {
            InitializeProcThreadAttributeList(Some(list), MOST_ATTRIBUTES, None, &raw mut size)
        }
        .map_err(failed)?;
        Ok(Self {
            space,
            _values: PhantomData,
        })
    }

    /// The raw list, which is valid as long as `self`.
    fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.space.as_mut_ptr().cast())
    }

    /// Starts the program in `container`.
    fn set_container(&mut self, container: &'a SECURITY_CAPABILITIES) -> io::Result<()> {
        let what = PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize;
        let value: *const c_void = ptr::from_ref(container).cast();
        let (list, size) = (self.raw(), size_of_val(container));
        // SAFETY: The list is ready, and the value has the type and size for this, and lives
        // longer than the list.
        unsafe { UpdateProcThreadAttribute(list, 0, what, Some(value), size, None, None) }
            .map_err(failed)
    }

    /// Only lets the program have these of the handles that others could inherit.
    fn set_handles(&mut self, handles: &'a [HANDLE]) -> io::Result<()> {
        let what = PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize;
        let value: *const c_void = handles.as_ptr().cast();
        let (list, size) = (self.raw(), size_of_val(handles));
        // SAFETY: The list is ready, and the value has the type and size for this, and lives
        // longer than the list.
        unsafe { UpdateProcThreadAttribute(list, 0, what, Some(value), size, None, None) }
            .map_err(failed)
    }
}

impl Drop for Attributes<'_> {
    /// Frees the list.
    fn drop(&mut self) {
        // SAFETY: `new` made the list, and nothing uses it afterwards.
        unsafe { DeleteProcThreadAttributeList(self.raw()) };
    }
}

/// Makes a job, which ends every program in it when it's closed.
fn new_job() -> io::Result<OwnedHandle> {
    // SAFETY: It gets nothing.
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(failed)?;
    // SAFETY: The system opened it for this function, which has to close it.
    let job = unsafe { OwnedHandle::from_raw_handle(job.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: The job is open, and the value has the type and size for this.
    unsafe {
        SetInformationJobObject(
            HANDLE(job.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    }
    .map_err(failed)?;
    Ok(job)
}

/// A handle that this program got from the one that started it.
fn inherited(handle: RawHandle) -> io::Result<HANDLE> {
    let handle = HANDLE(handle);
    if handle.is_invalid() {
        return Err(io::Error::other(
            "this program has no input, output or place for errors",
        ));
    }
    Ok(handle)
}

/// Runs `command` in `container` with `capabilities`, passing on this program's input and
/// output, until it or this program ends, returning its exit code, blocking.
pub fn run(container: &OsStr, capabilities: &[Sid], command: &[OsString]) -> io::Result<u32> {
    let Some(program) = command.first() else {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "there's no program to start",
        ));
    };
    let (program, mut line) = (wide(program)?, command_line(command)?);
    let container = wide(container)?;
    // SAFETY: The text ends with a zero, and the system only reads it.
    let container = unsafe { DeriveAppContainerSidFromAppContainerName(&container) };
    let container = ContainerSid(container.map_err(failed)?);
    let mut capabilities: Vec<_> = capabilities
        .iter()
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid.raw(),
            Attributes: SE_GROUP_ENABLED as u32,
        })
        .collect();
    let about = SECURITY_CAPABILITIES {
        AppContainerSid: container.0,
        Capabilities: capabilities.as_mut_ptr(),
        CapabilityCount: capabilities.len() as u32,
        Reserved: 0,
    };

    let mut start = STARTUPINFOEXW::default();
    start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    start.StartupInfo.hStdInput = inherited(io::stdin().as_raw_handle())?;
    start.StartupInfo.hStdOutput = inherited(io::stdout().as_raw_handle())?;
    start.StartupInfo.hStdError = inherited(io::stderr().as_raw_handle())?;
    let info = &start.StartupInfo;
    let mut handles = vec![info.hStdInput, info.hStdOutput, info.hStdError];
    handles.sort_by_key(|it| it.0);
    handles.dedup();
    let mut attributes = Attributes::new()?;
    attributes.set_container(&about)?;
    attributes.set_handles(&handles)?;
    start.lpAttributeList = attributes.raw();

    // The program ends with this one, however that ends.
    let job = new_job()?;
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: The texts end with a zero, `line` can be written to, `start` has the size that it
    // says, and everything that it points to lives until the end of this function.
    unsafe {
        CreateProcessW(
            &program,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_SUSPENDED,
            None,
            PCWSTR::null(),
            ptr::from_ref(&start).cast(),
            &raw mut started,
        )
    }
    .map_err(failed)?;
    // SAFETY: The system opened it for this function, which has to close it.
    let process = unsafe { OwnedHandle::from_raw_handle(started.hProcess.0) };
    // SAFETY: The same.
    let thread = unsafe { OwnedHandle::from_raw_handle(started.hThread.0) };

    add_to_job(&process, &job)?;
    // SAFETY: The thread is open.
    if unsafe { ResumeThread(HANDLE(thread.as_raw_handle())) } == u32::MAX {
        return Err(last_error());
    }
    wait_for(&process)
}

/// Adds the suspended program `process` to `job`, or ends it if that fails.
fn add_to_job(process: &OwnedHandle, job: &OwnedHandle) -> io::Result<()> {
    let (raw_job, raw_process) = (job.as_raw_handle(), process.as_raw_handle());
    // SAFETY: Both are open.
    let joined = unsafe { AssignProcessToJobObject(HANDLE(raw_job), HANDLE(raw_process)) };
    if let Err(error) = joined {
        // SAFETY: The process is open.
        let ended = unsafe { TerminateProcess(HANDLE(raw_process), 1) };
        let error = failed(error);
        return Err(match ended {
            Ok(()) => error,
            Err(more) => io::Error::other(format!("{error}, and it can't be ended: {more}")),
        });
    }
    Ok(())
}

#[cfg(test)]
mod test_appcontainer {
    use std::ffi::{OsStr, OsString};

    use super::{create, delete, run};

    const NAME: &str = "blackmagic-test";

    #[test]
    fn containers_come_and_go() {
        let name = format!("{NAME}-{}", std::process::id());
        create(&name, "Test").unwrap();
        create(&name, "Test").unwrap();
        delete(&name).unwrap();
        // It isn't there anymore.
        delete(&name).unwrap();
    }

    #[test]
    fn bad_names_only_fail() {
        for name in ["", "a\0b", &"a".repeat(10_000)] {
            assert!(create(name, "Test").is_err());
            assert!(delete(name).is_err());
        }
    }

    #[test]
    fn only_programs_can_run() {
        let run = |command: &[&str]| {
            let command: Vec<_> = command.iter().map(OsString::from).collect();
            run(OsStr::new(NAME), &[], &command)
        };
        assert!(run(&[]).is_err());
        assert!(run(&[r"C:\missing.exe"]).is_err());
        assert!(run(&[r"C:\Windows\System32\cmd.exe", "\0"]).is_err());
    }
}
