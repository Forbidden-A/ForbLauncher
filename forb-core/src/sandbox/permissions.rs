//! Windows' permissions for files, which decide what a sandboxed game can use.

use std::{
    ffi::c_void,
    fs, io,
    path::{Path, PathBuf},
    ptr,
};

use tracing::{debug, warn};
use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, ERROR_ACCESS_DENIED, HLOCAL, LocalFree},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_FLAGS, ACE_HEADER, ACL,
            Authorization::{
                ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW,
                SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
                TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
            },
            DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetSecurityDescriptorControl,
            INHERIT_ONLY_ACE, InitializeSecurityDescriptor, NO_INHERITANCE, PSECURITY_DESCRIPTOR,
            PSID, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED, SE_DACL_PROTECTED,
            SECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR_CONTROL, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            SetFileSecurityW, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
        },
        Storage::FileSystem::{
            DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_TRAVERSE, SYNCHRONIZE,
        },
        System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, SECURITY_DESCRIPTOR_REVISION},
    },
    core::{HSTRING, PWSTR, Result},
};

/// Every app in a container, which can already read programs and the system.
const EVERY_CONTAINER: &str = "S-1-15-2-1";

/// Somebody that permissions are about.
pub(super) struct Sid(PSID);

impl Sid {
    /// Reads a text like "S-1-15-2-1".
    pub(super) fn new(text: &str) -> Result<Self> {
        let mut sid = PSID::default();
        // SAFETY: The system makes a new one, which is freed on drop.
        unsafe { ConvertStringSidToSidW(&HSTRING::from(text), &raw mut sid)? };
        Ok(Self(sid))
    }

    pub(super) fn raw(&self) -> PSID {
        self.0
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: It's freed once, the way that its maker wants.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Who can do what with a file or folder.
struct Permissions {
    /// Is inside of `descriptor`, or null if everyone can do everything.
    list: *mut ACL,
    descriptor: PSECURITY_DESCRIPTOR,
}

impl Drop for Permissions {
    fn drop(&mut self) {
        // SAFETY: It's freed once, the way that its maker wants.
        unsafe { LocalFree(Some(HLOCAL(self.descriptor.0))) };
    }
}

impl Permissions {
    fn of(path: &Path) -> io::Result<Self> {
        let mut found = Self {
            list: ptr::null_mut(),
            descriptor: PSECURITY_DESCRIPTOR::default(),
        };
        // SAFETY: The system makes a descriptor, which is freed on drop.
        unsafe {
            GetNamedSecurityInfoW(
                &HSTRING::from(path),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&raw mut found.list),
                None,
                &raw mut found.descriptor,
            )
        }
        .ok()?;
        Ok(found)
    }

    /// Whether `who` may do all of `wanted` with it, or with what's inside if `inside`.
    fn allow(&self, who: &Sid, wanted: u32, inside: bool) -> bool {
        if self.list.is_null() {
            return true;
        }
        // SAFETY: The list has as many entries as it says, each starting with its kind, and
        // those that allow something have the same layout.
        unsafe {
            (0..u32::from((*self.list).AceCount)).any(|index| {
                let mut entry: *mut c_void = ptr::null_mut();
                if GetAce(self.list, index, &raw mut entry).is_err() {
                    return false;
                }
                let header = *entry.cast::<ACE_HEADER>();
                let flags = ACE_FLAGS(header.AceFlags.into());
                let is_about_it = if inside {
                    flags.contains(SUB_CONTAINERS_AND_OBJECTS_INHERIT)
                } else {
                    !flags.contains(INHERIT_ONLY_ACE)
                };
                if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE || !is_about_it {
                    return false;
                }
                let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                let found = PSID((&raw mut (*entry).SidStart).cast());
                // Programs' folders have the short forms of these.
                let mask = (*entry).Mask;
                let mask = if mask & (GENERIC_READ | GENERIC_EXECUTE) == mask {
                    FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0
                } else {
                    mask
                };
                mask & wanted == wanted && EqualSid(found, who.raw()).is_ok()
            })
        }
    }

    /// Saves these for `path` with `more`, where the system adds those of its folder.
    fn save(&self, path: &Path, more: &[EXPLICIT_ACCESS_W]) -> io::Result<()> {
        let mut list: *mut ACL = ptr::null_mut();
        // SAFETY: The system makes a list from valid ones, which is freed once after it was
        // copied.
        unsafe {
            let old = self.list.cast_const();
            SetEntriesInAclW(Some(more), Some(old), &raw mut list).ok()?;
            let saved = SetNamedSecurityInfoW(
                &HSTRING::from(path),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(list),
                None,
            );
            LocalFree(Some(HLOCAL(list.cast())));
            Ok(saved.ok()?)
        }
    }
}

/// Lets `who` see the names in `folder`, but nothing inside of what's there, blocking.
pub(super) fn show_names(folder: &Path, who: &Sid) -> io::Result<()> {
    let now = Permissions::of(folder)?;
    let mut list: *mut ACL = ptr::null_mut();
    // SAFETY: The system makes a list from a valid one, which is freed once after it was
    // copied, and only writes what the other values have space for.
    unsafe {
        let entry = entry(who, SEE_NAMES, NO_INHERITANCE);
        let old = now.list.cast_const();
        SetEntriesInAclW(Some(&[entry]), Some(old), &raw mut list).ok()?;
        let saved = (|| {
            let (mut control, mut revision) = (0, 0);
            GetSecurityDescriptorControl(now.descriptor, &raw mut control, &raw mut revision)?;
            let mut new = SECURITY_DESCRIPTOR::default();
            let new = PSECURITY_DESCRIPTOR((&raw mut new).cast());
            InitializeSecurityDescriptor(new, SECURITY_DESCRIPTOR_REVISION)?;
            SetSecurityDescriptorDacl(new, true, Some(list), false)?;
            // How the folder takes permissions from the one above stays the same.
            let mut keep = SE_DACL_PROTECTED.0 & control;
            if control & SE_DACL_AUTO_INHERITED.0 != 0 {
                keep |= SE_DACL_AUTO_INHERITED.0 | SE_DACL_AUTO_INHERIT_REQ.0;
            }
            let all = SE_DACL_PROTECTED | SE_DACL_AUTO_INHERITED | SE_DACL_AUTO_INHERIT_REQ;
            SetSecurityDescriptorControl(new, all, SECURITY_DESCRIPTOR_CONTROL(keep))?;
            // The usual function would go through everything inside, even a whole drive.
            SetFileSecurityW(&HSTRING::from(folder), DACL_SECURITY_INFORMATION, new).ok()
        })();
        LocalFree(Some(HLOCAL(list.cast())));
        Ok(saved?)
    }
}

/// Whether `who` sees the names in `folder` already, blocking.
pub(super) fn sees_names(folder: &Path, who: &Sid) -> io::Result<bool> {
    let now = Permissions::of(folder)?;
    let everyone = Sid::new(EVERY_CONTAINER)?;
    Ok(now.allow(who, SEE_NAMES, false) || now.allow(&everyone, SEE_NAMES, false))
}

/// What Java needs of the folders above its own.
const SEE_NAMES: u32 =
    FILE_LIST_DIRECTORY.0 | FILE_TRAVERSE.0 | FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;

fn entry(who: &Sid, may: u32, how: ACE_FLAGS) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: may,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: how,
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: PWSTR(who.raw().0.cast()),
            ..TRUSTEE_W::default()
        },
    }
}

/// Lets `who` use `path` and everything inside, but never move or delete `path` itself,
/// blocking.
pub(super) fn grant(path: &Path, who: &Sid, write: bool) -> io::Result<()> {
    let read = FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0;
    let is_folder = path.is_dir();
    let now = Permissions::of(path)?;
    if !write {
        let everyone = Sid::new(EVERY_CONTAINER)?;
        if now.allow(&everyone, read, false) && (!is_folder || now.allow(&everyone, read, true)) {
            return Ok(());
        }
    }

    let itself = if write {
        read | FILE_GENERIC_WRITE.0
    } else {
        read
    };
    let inside = if write { itself | DELETE.0 } else { itself };
    let has_all = now.allow(who, itself, false) && (!is_folder || now.allow(who, inside, true));
    if !has_all {
        debug!("changing the permissions of '{}'", path.display());
        let mut entries = vec![entry(who, itself, NO_INHERITANCE)];
        if is_folder {
            let how = SUB_CONTAINERS_AND_OBJECTS_INHERIT | INHERIT_ONLY_ACE;
            entries.push(entry(who, inside, how));
        }
        match now.save(path, &entries) {
            // Most programs of others can be read anyway.
            Err(error) if is_denied(&error) && !write => {
                warn!("can't change the permissions of '{}'", path.display());
                return Ok(());
            }
            saved => saved?,
        }
    }
    if is_folder {
        fix_inside(path, who, inside)?;
    }
    Ok(())
}

pub(super) fn is_denied(error: &io::Error) -> bool {
    let code = error.raw_os_error();
    // Newer functions of Windows have the same error with another number.
    code == Some(ERROR_ACCESS_DENIED.0 as i32) || code == Some(E_ACCESSDENIED.0)
}

/// Gives what was moved into `folder` its permissions, as Windows keeps those of the folder
/// before.
fn fix_inside(folder: &Path, who: &Sid, may: u32) -> io::Result<()> {
    let mut folders: Vec<PathBuf> = vec![folder.into()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let (path, kind) = (entry.path(), entry.file_type()?);
            // A link's target has its own.
            if kind.is_symlink() {
                continue;
            }
            if let Err(error) = fix(&path, who, may) {
                warn!("a game can't use '{}': {error}", path.display());
            }
            if kind.is_dir() {
                folders.push(path);
            }
        }
    }
    Ok(())
}

fn fix(path: &Path, who: &Sid, may: u32) -> io::Result<()> {
    let now = Permissions::of(path)?;
    if now.allow(who, may, false) {
        return Ok(());
    }
    now.save(path, &[])?;
    if Permissions::of(path)?.allow(who, may, false) {
        return Ok(());
    }
    // It doesn't take those of its folder.
    let how = if path.is_dir() {
        SUB_CONTAINERS_AND_OBJECTS_INHERIT
    } else {
        NO_INHERITANCE
    };
    now.save(path, &[entry(who, may, how)])
}
