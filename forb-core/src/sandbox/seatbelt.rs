//! macOS's own sandbox, which browsers use the same way without documentation from Apple.

use std::{
    ffi::{CStr, CString, OsString, c_char, c_int, c_void},
    io,
    os::unix::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr,
    sync::Mutex,
};

use super::{OwnFolders, profile::Profile};
use crate::{ForbError, ForbResult, InstanceId, game::GameFolder, lock::lock};

/// Nobody promises that the compiler can do two things at once.
static COMPILER: Mutex<()> = Mutex::new(());

#[repr(C)]
struct RawProfile {
    builtin: *mut c_char,
    data: *const u8,
    size: usize,
}

#[link(name = "sandbox")]
unsafe extern "C" {
    fn sandbox_create_params() -> *mut c_void;
    fn sandbox_set_param(
        parameters: *mut c_void,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn sandbox_free_params(parameters: *mut c_void);
    fn sandbox_compile_string(
        text: *const c_char,
        parameters: *mut c_void,
        error: *mut *mut c_char,
    ) -> *mut RawProfile;
    fn sandbox_free_profile(profile: *mut RawProfile);
    fn sandbox_free_error(error: *mut c_char);
    fn sandbox_apply(profile: *const RawProfile) -> c_int;
}

/// A compiled profile.
pub(super) struct Confinement {
    profile: Vec<u8>,
    /// Tells the system's libraries which folders are the game's own.
    variables: [(&'static str, OsString); 1],
}

/// Blocks.
fn compile(text: &str, parameters: &[(CString, CString)]) -> ForbResult<Vec<u8>> {
    let text = CString::new(text).map_err(|e| ForbError::Sandbox(e.to_string()))?;
    let _compiler = lock(&COMPILER);

    // SAFETY: Every pointer is either checked or stays valid until the end, and
    // each thing is freed once by the library that made it.
    unsafe {
        let raw_parameters = sandbox_create_params();
        if raw_parameters.is_null() {
            return Err(ForbError::Sandbox("no parameters".into()));
        }
        for (name, value) in parameters {
            sandbox_set_param(raw_parameters, name.as_ptr(), value.as_ptr());
        }
        let mut error = ptr::null_mut();
        let profile = sandbox_compile_string(text.as_ptr(), raw_parameters, &raw mut error);
        sandbox_free_params(raw_parameters);

        if profile.is_null() {
            let reason = if error.is_null() {
                "no reason given".into()
            } else {
                let reason = CStr::from_ptr(error).to_string_lossy().into_owned();
                sandbox_free_error(error);
                reason
            };
            return Err(ForbError::Sandbox(reason));
        }
        let bytes = std::slice::from_raw_parts((*profile).data, (*profile).size).to_vec();
        sandbox_free_profile(profile);
        Ok(bytes)
    }
}

impl Confinement {
    /// The system puts `tag` on every report about the game, blocking.
    pub(super) fn new(profile: &Profile, tag: &str, id: &InstanceId) -> ForbResult<Self> {
        Ok(Self {
            profile: compile(&profile.text(tag), &profile.parameters()?)?,
            variables: [("DIRHELPER_USER_DIR_SUFFIX", suffix(id).into())],
        })
    }

    /// Starts `program`, which enters the sandbox right before.
    pub(super) fn command(&self, program: &Path) -> io::Result<Command> {
        let mut command = Command::new(program);
        let bytes = self.profile.clone();
        let enter = move || {
            let profile = RawProfile {
                builtin: ptr::null_mut(),
                data: bytes.as_ptr(),
                size: bytes.len(),
            };
            // SAFETY: `profile` points to `bytes`, which outlive the call.
            match unsafe { sandbox_apply(&raw const profile) } {
                0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        };
        // SAFETY: Between fork and exec, `enter` only makes a system call, neither
        // allocating nor locking.
        unsafe { command.pre_exec(enter) };
        Ok(command)
    }

    pub(super) fn variables(&self) -> &[(&'static str, OsString)] {
        &self.variables
    }
}

fn suffix(id: &InstanceId) -> String {
    format!("forb-{id}")
}

/// Where the system's libraries keep files for the game of an instance.
pub(super) fn own_folders(id: &InstanceId, _folder: &GameFolder) -> ForbResult<OwnFolders> {
    let suffix = suffix(id);
    Ok(OwnFolders {
        temp: user_folder(libc::_CS_DARWIN_USER_TEMP_DIR)?.join(&suffix),
        others: vec![
            user_folder(libc::_CS_DARWIN_USER_DIR)?.join(&suffix),
            user_folder(libc::_CS_DARWIN_USER_CACHE_DIR)?.join(&suffix),
        ],
    })
}

fn user_folder(kind: c_int) -> io::Result<PathBuf> {
    let mut bytes = vec![0; libc::PATH_MAX as usize];
    // SAFETY: The system writes at most as many bytes as there are.
    let size = unsafe { libc::confstr(kind, bytes.as_mut_ptr().cast(), bytes.len()) };
    if size == 0 || size > bytes.len() {
        return Err(io::Error::last_os_error());
    }
    // Without the zero at the end.
    bytes.truncate(size - 1);
    std::fs::canonicalize(OsString::from_vec(bytes))
}
