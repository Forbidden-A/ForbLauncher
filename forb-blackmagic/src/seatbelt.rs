//! macOS's own sandbox, which browsers use the same way without documentation from Apple.
//!
//! - The functions, as Apple declares them in WebKit:
//!   <https://github.com/WebKit/WebKit/blob/main/Source/WTF/wtf/spi/darwin/SandboxSPI.h>
//! - How WebKit compiles, keeps and applies a profile:
//!   <https://github.com/WebKit/WebKit/blob/main/Source/WebKit/Shared/mac/AuxiliaryProcessMac.mm>
//! - The same in Chromium, with who frees what:
//!   <https://github.com/chromium/chromium/blob/main/sandbox/mac/seatbelt.cc>
//! - Why Chromium does it, with a short guide to profiles at the end:
//!   <https://chromium.googlesource.com/chromium/src/+/main/sandbox/mac/seatbelt_sandbox_design.md>
//! - The language of profiles, from 2011 but still the most complete:
//!   <https://reverse.put.as/wp-content/uploads/2011/09/Apple-Sandbox-Guide-v1.0.pdf>

use std::{
    ffi::{CStr, CString, OsString, c_char, c_int, c_void},
    io,
    marker::PhantomData,
    os::unix::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::Command,
    ptr, slice,
    sync::{Mutex, PoisonError},
};

/// Lets only one thread compile, as nobody promises that more can do it at once.
static COMPILER: Mutex<()> = Mutex::new(());

/// `sandbox_profile_t` of WebKit and Chromium.
#[repr(C)]
struct RawProfile {
    builtin: *mut c_char,
    data: *const u8,
    size: usize,
}

#[link(name = "sandbox")]
unsafe extern "C" {
    /// Makes an empty list of parameters.
    fn sandbox_create_params() -> *mut c_void;
    /// Adds a parameter, returning 0 if that worked.
    fn sandbox_set_param(
        parameters: *mut c_void,
        name: *const c_char,
        value: *const c_char,
    ) -> c_int;
    /// Frees a list of parameters.
    fn sandbox_free_params(parameters: *mut c_void);
    /// Compiles a profile, or returns null and writes an error.
    fn sandbox_compile_string(
        text: *const c_char,
        parameters: *mut c_void,
        error: *mut *mut c_char,
    ) -> *mut RawProfile;
    /// Frees a compiled profile.
    fn sandbox_free_profile(profile: *mut RawProfile);
    /// Frees the text of an error.
    fn sandbox_free_error(error: *mut c_char);
    /// Puts this process into the sandbox for good, returning 0 if that worked.
    fn sandbox_apply(profile: *const RawProfile) -> c_int;
}

/// The values for a profile's text, freed on drop.
struct Parameters<'a> {
    raw: *mut c_void,
    /// The library only remembers where the texts are.
    _values: PhantomData<&'a [(CString, CString)]>,
}

impl<'a> Parameters<'a> {
    /// Parameters with `values`.
    fn new(values: &'a [(CString, CString)]) -> io::Result<Self> {
        let parameters = Self {
            // SAFETY: It gets nothing.
            raw: unsafe { sandbox_create_params() },
            _values: PhantomData,
        };
        if parameters.raw.is_null() {
            return Err(io::Error::other("no parameters"));
        }
        for (name, value) in values {
            // SAFETY: The parameters are there, and both texts end with a zero and live longer.
            let result =
                unsafe { sandbox_set_param(parameters.raw, name.as_ptr(), value.as_ptr()) };
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(parameters)
    }
}

impl Drop for Parameters<'_> {
    /// Frees the parameters.
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: The library made them, and nothing uses them afterwards.
            unsafe { sandbox_free_params(self.raw) };
        }
    }
}

/// What the compiler made, freed on drop.
struct Compiled {
    /// Is null if it didn't work.
    profile: *mut RawProfile,
    /// Is null if there's nothing to say.
    error: *mut c_char,
}

impl Drop for Compiled {
    /// Frees the profile and the error.
    fn drop(&mut self) {
        if !self.profile.is_null() {
            // SAFETY: The library made it, and nothing uses it afterwards.
            unsafe { sandbox_free_profile(self.profile) };
        }
        if !self.error.is_null() {
            // SAFETY: The library made it, and nothing uses it afterwards.
            unsafe { sandbox_free_error(self.error) };
        }
    }
}

/// A compiled profile, which says what a program may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile(Vec<u8>);

impl Profile {
    /// Compiles `text` with the names and values of its `parameters`, blocking.
    pub fn compile(text: &str, parameters: &[(CString, CString)]) -> io::Result<Self> {
        let text = CString::new(text)?;
        let _compiler = COMPILER.lock().unwrap_or_else(PoisonError::into_inner);
        let parameters = Parameters::new(parameters)?;
        let mut error = ptr::null_mut();
        // SAFETY: The text ends with a zero, the parameters are there, and the library only
        // writes where its error is.
        let profile =
            unsafe { sandbox_compile_string(text.as_ptr(), parameters.raw, &raw mut error) };
        let compiled = Compiled { profile, error };

        // SAFETY: A profile that isn't null is there until `compiled` is dropped.
        if let Some(profile) = unsafe { compiled.profile.as_ref() } {
            if profile.data.is_null() {
                return Err(io::Error::other("the profile is empty"));
            }
            // SAFETY: The data isn't null, and has as many bytes as the profile says.
            let bytes = unsafe { slice::from_raw_parts(profile.data, profile.size) };
            return Ok(Self(bytes.to_vec()));
        }
        if compiled.error.is_null() {
            return Err(io::Error::other("no reason given"));
        }
        // SAFETY: The error isn't null, and the library ends it with a zero.
        let reason = unsafe { CStr::from_ptr(compiled.error) };
        Err(io::Error::other(reason.to_string_lossy()))
    }

    /// Lets `command` enter the sandbox right before its program starts, which fails to start
    /// if that doesn't work.
    pub fn confine(&self, command: &mut Command) {
        let bytes = self.0.clone();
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
        // SAFETY: Between fork and exec, `enter` neither allocates nor locks anything itself, and
        // the library only makes a system call and looks up a function, whose lock macOS keeps
        // usable in the new process:
        // <https://github.com/apple-oss-distributions/Libsystem/blob/main/init.c>
        unsafe { command.pre_exec(enter) };
    }
}

/// A folder of macOS that every user has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserFolder {
    Temp,
    Cache,
    /// The one for everything else.
    Own,
}

impl UserFolder {
    /// Where it really is, blocking.
    pub fn path(self) -> io::Result<PathBuf> {
        let kind = match self {
            Self::Temp => libc::_CS_DARWIN_USER_TEMP_DIR,
            Self::Cache => libc::_CS_DARWIN_USER_CACHE_DIR,
            Self::Own => libc::_CS_DARWIN_USER_DIR,
        };
        let mut bytes = vec![0; libc::PATH_MAX as usize];
        // SAFETY: The system writes at most as many bytes as there are.
        let size = unsafe { libc::confstr(kind, bytes.as_mut_ptr().cast(), bytes.len()) };
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        if size > bytes.len() {
            return Err(io::Error::other("the path is too long"));
        }
        // Without the zero at the end.
        bytes.truncate(size - 1);
        std::fs::canonicalize(OsString::from_vec(bytes))
    }
}

#[cfg(test)]
mod test_seatbelt {
    use std::{
        ffi::CString,
        fs,
        io::ErrorKind,
        path::Path,
        process::{Command, Stdio},
    };

    use super::{Profile, UserFolder};

    /// Allows everything but one file.
    const TEXT: &str = "(version 1) (allow default) (deny file-read* (literal (param \"FILE\")))";

    fn can_read(profile: &Profile, file: &Path) -> bool {
        let mut command = Command::new("/bin/cat");
        command
            .arg(file)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        profile.confine(&mut command);
        command.status().unwrap().success()
    }

    #[test]
    fn a_program_only_reads_what_it_may() {
        let root = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        let (open, closed) = (root.join("open"), root.join("closed \" ü"));
        fs::write(&open, "").unwrap();
        fs::write(&closed, "").unwrap();
        let value = CString::new(closed.to_str().unwrap()).unwrap();
        let profile = Profile::compile(TEXT, &[(c"FILE".into(), value)]).unwrap();
        assert!(can_read(&profile, &open));
        assert!(!can_read(&profile, &closed));
    }

    #[test]
    fn bad_profiles_only_fail() {
        let error = |text: &str| Profile::compile(text, &[]).unwrap_err();
        assert_eq!(error("(version 1)\0").kind(), ErrorKind::InvalidInput);
        for text in [
            "",
            "(version 1",
            "(version 1) (allow nonsense)",
            &"(".repeat(100_000),
        ] {
            assert!(!error(text).to_string().is_empty());
        }
    }

    #[test]
    fn a_broken_profile_keeps_the_program_from_starting() {
        let mut command = Command::new("/usr/bin/true");
        Profile(b"broken".into()).confine(&mut command);
        assert!(command.status().is_err());
    }

    #[test]
    fn every_user_has_folders() {
        let path = |it: UserFolder| it.path().unwrap();
        let (own, temp) = (path(UserFolder::Own), path(UserFolder::Temp));
        let cache = path(UserFolder::Cache);
        assert!(own != temp && own != cache && temp != cache);
        // All of them are next to each other.
        assert!(own.parent() == temp.parent() && own.parent() == cache.parent());
    }
}
