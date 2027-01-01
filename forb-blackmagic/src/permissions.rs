//! Who can do what with a file or folder of Windows.

use std::{ffi::c_void, io, path::Path, ptr};

use windows::{
    Win32::{
        Foundation::{GENERIC_EXECUTE, GENERIC_READ, HLOCAL, LocalFree},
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
        Storage::FileSystem as rights,
        System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, SECURITY_DESCRIPTOR_REVISION},
    },
    core::PWSTR,
};

use crate::{
    windows_error::{failed, last_error},
    windows_text::wide,
};

// What somebody can do with a file or folder, as bits.
pub const READ: u32 = rights::FILE_GENERIC_READ.0;
pub const WRITE: u32 = rights::FILE_GENERIC_WRITE.0;
pub const EXECUTE: u32 = rights::FILE_GENERIC_EXECUTE.0;
pub const DELETE: u32 = rights::DELETE.0;
pub const LIST_FOLDER: u32 = rights::FILE_LIST_DIRECTORY.0;
pub const TRAVERSE_FOLDER: u32 = rights::FILE_TRAVERSE.0;
pub const READ_ATTRIBUTES: u32 = rights::FILE_READ_ATTRIBUTES.0;
pub const SYNCHRONIZE: u32 = rights::SYNCHRONIZE.0;

/// Somebody that permissions are about.
pub struct Sid(PSID);

impl Sid {
    /// Reads a text like "S-1-15-2-1".
    pub fn new(text: &str) -> io::Result<Self> {
        let text = wide(text)?;
        let mut sid = PSID::default();
        // SAFETY: The text ends with a zero, and the system only writes where its new one is.
        unsafe { ConvertStringSidToSidW(&text, &raw mut sid) }.map_err(failed)?;
        Ok(Self(sid))
    }

    /// The raw ID, which is valid as long as `self`.
    pub(crate) fn raw(&self) -> PSID {
        self.0
    }
}

impl Drop for Sid {
    /// Frees the ID.
    fn drop(&mut self) {
        // SAFETY: `ConvertStringSidToSidW` wants it freed like this, and nothing uses it
        // afterwards.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// What an entry of a folder is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Itself,
    Inside,
    Both,
}

impl Reach {
    /// What Windows calls this reach.
    fn flags(self) -> ACE_FLAGS {
        match self {
            Self::Itself => NO_INHERITANCE,
            Self::Inside => SUB_CONTAINERS_AND_OBJECTS_INHERIT | INHERIT_ONLY_ACE,
            Self::Both => SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        }
    }
}

/// An entry that lets `who` do everything in `may`.
#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub who: &'a Sid,
    pub may: u32,
    pub reach: Reach,
}

impl Entry<'_> {
    /// The raw entry, which is valid as long as `who`.
    fn raw(&self) -> EXPLICIT_ACCESS_W {
        EXPLICIT_ACCESS_W {
            grfAccessPermissions: self.may,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: self.reach.flags(),
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: PWSTR(self.who.raw().0.cast()),
                ..TRUSTEE_W::default()
            },
        }
    }
}

/// A new list of entries, freed on drop.
struct List(*mut ACL);

impl Drop for List {
    /// Frees the list.
    fn drop(&mut self) {
        // SAFETY: `SetEntriesInAclW` wants it freed like this, and nothing uses it afterwards.
        unsafe { LocalFree(Some(HLOCAL(self.0.cast()))) };
    }
}

/// The permissions that a file or folder had when they were read.
pub struct Permissions {
    /// Is inside of `descriptor`, or null if everyone can do everything.
    list: *const ACL,
    descriptor: PSECURITY_DESCRIPTOR,
}

impl Drop for Permissions {
    /// Frees the permissions.
    fn drop(&mut self) {
        // SAFETY: `GetNamedSecurityInfoW` wants it freed like this, and nothing uses it
        // afterwards.
        unsafe { LocalFree(Some(HLOCAL(self.descriptor.0))) };
    }
}

impl Permissions {
    /// Reads those of `path`, blocking.
    pub fn of(path: &Path) -> io::Result<Self> {
        let path = wide(path)?;
        let mut list: *mut ACL = ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: The path ends with a zero, and the system only writes where its new
        // descriptor and the list in there are.
        let read = unsafe {
            GetNamedSecurityInfoW(
                &path,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&raw mut list),
                None,
                &raw mut descriptor,
            )
        };
        read.ok().map_err(failed)?;
        Ok(Self { list, descriptor })
    }

    /// Whether one entry lets `who` do all of `wanted` with it, or with what's inside if
    /// `inside`.
    pub fn allow(&self, who: &Sid, wanted: u32, inside: bool) -> io::Result<bool> {
        // SAFETY: A list that isn't null is valid as long as `self`.
        let Some(list) = (unsafe { self.list.as_ref() }) else {
            return Ok(true);
        };
        for index in 0..u32::from(list.AceCount) {
            if self.allows(index, who, wanted, inside)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Like `allow`, for the entry `index` of a list that isn't null.
    fn allows(&self, index: u32, who: &Sid, wanted: u32, inside: bool) -> io::Result<bool> {
        let mut entry: *mut c_void = ptr::null_mut();
        // SAFETY: The list is valid, and the system checks the number and only writes where
        // the entry is.
        unsafe { GetAce(self.list, index, &raw mut entry) }.map_err(failed)?;
        // SAFETY: Every entry starts with this, and stays as long as the list.
        let header = unsafe { entry.cast::<ACE_HEADER>().read() };
        let flags = ACE_FLAGS(header.AceFlags.into());
        let is_about_it = if inside {
            flags.contains(SUB_CONTAINERS_AND_OBJECTS_INHERIT)
        } else {
            !flags.contains(INHERIT_ONLY_ACE)
        };
        if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE || !is_about_it {
            return Ok(false);
        }
        let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: Entries that allow something have this layout.
        let mask = unsafe { (*entry).Mask };
        // Programs' folders have the short forms of these.
        let mask = if mask & (GENERIC_READ.0 | GENERIC_EXECUTE.0) == mask {
            READ | EXECUTE
        } else {
            mask
        };
        if mask & wanted != wanted {
            return Ok(false);
        }
        // SAFETY: This only works out where the owner of the entry starts, which is in there.
        let found = PSID(unsafe { &raw mut (*entry).SidStart }.cast());
        // SAFETY: Both are valid, and it only "fails" if they aren't the same.
        Ok(unsafe { EqualSid(found, who.raw()) }.is_ok())
    }

    /// The same list with `more`.
    fn with(&self, more: &[Entry]) -> io::Result<List> {
        let more: Vec<_> = more.iter().map(Entry::raw).collect();
        let mut list = List(ptr::null_mut());
        // SAFETY: The old list is null or valid, everyone in `more` lives longer than this
        // call, and the system only writes where its new list is.
        unsafe { SetEntriesInAclW(Some(&more), Some(self.list), &raw mut list.0) }
            .ok()
            .map_err(failed)?;
        Ok(list)
    }

    /// Saves these for `path` with `more`, where the system adds those of its folder and
    /// changes everything inside, blocking.
    pub fn save(&self, path: &Path, more: &[Entry]) -> io::Result<()> {
        let (path, list) = (wide(path)?, self.with(more)?);
        // SAFETY: The path ends with a zero, and the list lives until it was copied.
        let saved = unsafe {
            SetNamedSecurityInfoW(
                &path,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(list.0),
                None,
            )
        };
        saved.ok().map_err(failed)
    }

    /// Saves these for `folder` with `more`, but changes nothing inside, blocking.
    pub fn save_only_here(&self, folder: &Path, more: &[Entry]) -> io::Result<()> {
        let (folder, list) = (wide(folder)?, self.with(more)?);
        let (mut control, mut revision) = (0, 0);
        // SAFETY: The descriptor is valid, and the system only writes the two numbers.
        unsafe {
            GetSecurityDescriptorControl(self.descriptor, &raw mut control, &raw mut revision)
        }
        .map_err(failed)?;

        let mut descriptor = SECURITY_DESCRIPTOR::default();
        let new = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast());
        // SAFETY: There's space for a descriptor.
        unsafe { InitializeSecurityDescriptor(new, SECURITY_DESCRIPTOR_REVISION) }
            .map_err(failed)?;
        // SAFETY: The descriptor is valid now, and the list lives until it was copied.
        unsafe { SetSecurityDescriptorDacl(new, true, Some(list.0), false) }.map_err(failed)?;
        // How the folder takes permissions from the one above stays the same.
        let mut keep = SE_DACL_PROTECTED.0 & control;
        if control & SE_DACL_AUTO_INHERITED.0 != 0 {
            keep |= SE_DACL_AUTO_INHERITED.0 | SE_DACL_AUTO_INHERIT_REQ.0;
        }
        let all = SE_DACL_PROTECTED | SE_DACL_AUTO_INHERITED | SE_DACL_AUTO_INHERIT_REQ;
        // SAFETY: The descriptor is valid.
        unsafe { SetSecurityDescriptorControl(new, all, SECURITY_DESCRIPTOR_CONTROL(keep)) }
            .map_err(failed)?;
        // `SetNamedSecurityInfoW` would go through everything inside, even a whole drive.
        // SAFETY: The path ends with a zero, and the system copies the descriptor and its list.
        if unsafe { SetFileSecurityW(&folder, DACL_SECURITY_INFORMATION, new) }.as_bool() {
            Ok(())
        } else {
            Err(last_error())
        }
    }
}

#[cfg(test)]
mod test_permissions {
    use std::{fs, path::Path};

    use super::{DELETE, EXECUTE, Entry, Permissions, READ, Reach, Sid};

    /// The capability "documentsLibrary", which nothing here has.
    const SOMEONE: &str = "S-1-15-3-7";

    #[test]
    fn bad_names_only_fail() {
        for text in [
            "",
            "S-1",
            "someone else",
            "S-1-15-2-1\0",
            &"S-1-5".repeat(100_000),
        ] {
            assert!(Sid::new(text).is_err());
        }
    }

    #[test]
    fn missing_files_have_no_permissions() {
        let folder = tempfile::tempdir().unwrap();
        for path in [
            &folder.path().join("missing"),
            Path::new(""),
            Path::new("a\0b"),
        ] {
            assert!(Permissions::of(path).is_err());
        }
        let missing = folder.path().join("missing");
        let now = Permissions::of(folder.path()).unwrap();
        assert!(now.save(&missing, &[]).is_err());
        assert!(now.save_only_here(&missing, &[]).is_err());
    }

    #[test]
    fn entries_reach_what_they_should() {
        let folder = tempfile::tempdir().unwrap();
        let (folder, file) = (folder.path(), folder.path().join("file"));
        fs::write(&file, "").unwrap();
        let who = &Sid::new(SOMEONE).unwrap();
        let may = READ | EXECUTE;
        let allow = |path: &Path, wanted, inside| {
            let now = Permissions::of(path).unwrap();
            now.allow(who, wanted, inside).unwrap()
        };
        assert!(!allow(folder, READ, false));

        let entry = |reach| [Entry { who, may, reach }];
        let now = Permissions::of(folder).unwrap();
        now.save_only_here(folder, &entry(Reach::Itself)).unwrap();
        assert!(allow(folder, may, false) && !allow(folder, may, true));
        assert!(!allow(&file, READ, false));

        now.save(folder, &entry(Reach::Inside)).unwrap();
        assert!(!allow(folder, READ, false) && allow(folder, may, true));
        assert!(allow(&file, may, false) && !allow(&file, DELETE, false));

        now.save(folder, &entry(Reach::Both)).unwrap();
        assert!(allow(folder, may, false) && allow(folder, may, true));
        now.save(folder, &[]).unwrap();
        assert!(!allow(folder, READ, false) && !allow(&file, READ, false));
    }
}
