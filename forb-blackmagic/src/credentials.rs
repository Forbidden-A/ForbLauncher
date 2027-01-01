//! Entries in Windows' Credential Manager.

use std::{
    io::{self, ErrorKind},
    ptr, slice,
};

use windows::{
    Win32::{
        Foundation::ERROR_NOT_FOUND,
        Security::Credentials::{
            CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
            CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
        },
    },
    core::{Error, PWSTR},
};

use crate::{windows_error, windows_text::wide};

/// How many bytes fit into one entry.
pub const MOST_BYTES: usize = CRED_MAX_CREDENTIAL_BLOB_SIZE as usize;

/// An entry of the system, freed on drop.
struct Entry(*mut CREDENTIALW);

impl Drop for Entry {
    /// Frees the entry.
    fn drop(&mut self) {
        // SAFETY: The system made it, and nothing uses it afterwards.
        unsafe { CredFree(self.0.cast_const().cast()) };
    }
}

/// The secret in the entry `name`, or `None` if there's no such entry, blocking.
pub fn read(name: &str) -> io::Result<Option<Vec<u8>>> {
    let name = wide(name)?;
    let mut entry = ptr::null_mut();
    // SAFETY: The name ends with a zero, and the system only writes where its entry is.
    match unsafe { CredReadW(&name, CRED_TYPE_GENERIC, None, &raw mut entry) } {
        Ok(()) => {}
        Err(error) if is_missing(&error) => return Ok(None),
        Err(error) => return Err(failed(error)),
    }
    let entry = Entry(entry);
    // SAFETY: The call worked, so the entry is there until `entry` is dropped.
    let about = unsafe { &*entry.0 };
    if about.CredentialBlob.is_null() || about.CredentialBlobSize == 0 {
        return Ok(Some(Vec::new()));
    }
    // SAFETY: The secret isn't null, and has as many bytes as the entry says.
    let secret =
        unsafe { slice::from_raw_parts(about.CredentialBlob, about.CredentialBlobSize as usize) };
    Ok(Some(secret.to_vec()))
}

/// Saves `secret` in the entry `name` on this computer, replacing what's there, blocking.
pub fn write(name: &str, user: &str, secret: &[u8]) -> io::Result<()> {
    if secret.len() > MOST_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "the secret is too long for one entry",
        ));
    }
    let (name, user) = (wide(name)?, wide(user)?);
    let entry = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr().cast_mut()),
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_ptr().cast_mut()),
        ..CREDENTIALW::default()
    };
    // SAFETY: The system only reads the entry, whose texts end with a zero and whose secret has
    // as many bytes as it says.
    unsafe { CredWriteW(&raw const entry, 0) }.map_err(failed)
}

/// Deletes the entry `name`, returning whether there was one, blocking.
pub fn delete(name: &str) -> io::Result<bool> {
    let name = wide(name)?;
    // SAFETY: The system only reads the name, which ends with a zero.
    match unsafe { CredDeleteW(&name, CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(true),
        Err(error) if is_missing(&error) => Ok(false),
        Err(error) => Err(failed(error)),
    }
}

/// Whether there's no such entry.
fn is_missing(error: &Error) -> bool {
    error.code() == ERROR_NOT_FOUND.to_hresult()
}

/// The error with only the words of the system, as players read it.
fn failed(error: Error) -> io::Error {
    let words = error.message();
    io::Error::new(windows_error::failed(error).kind(), words)
}

#[cfg(test)]
mod test_credentials {
    use std::{io::ErrorKind, process};

    use super::{MOST_BYTES, delete, read, write};

    fn name(about: &str) -> String {
        format!("Blackmagic test {about} {}", process::id())
    }

    #[test]
    fn an_entry_comes_and_goes() {
        let name = name("entry");
        assert_eq!(read(&name).unwrap(), None);
        for secret in [&[0, 1, 0, 255][..], &[7; MOST_BYTES], b""] {
            write(&name, "ünïcode", secret).unwrap();
            assert_eq!(read(&name).unwrap().unwrap(), secret);
        }
        assert!(delete(&name).unwrap());
        assert!(!delete(&name).unwrap());
        assert_eq!(read(&name).unwrap(), None);
    }

    #[test]
    fn bad_values_only_fail() {
        let name = name("bad");
        let kind = |it: std::io::Error| it.kind();
        let long = [0; MOST_BYTES + 1];
        assert_eq!(
            write(&name, "", &long).map_err(kind),
            Err(ErrorKind::InvalidInput)
        );
        assert_eq!(
            write("a\0b", "", b"").map_err(kind),
            Err(ErrorKind::InvalidInput)
        );
        assert_eq!(read("a\0b").map_err(kind), Err(ErrorKind::InvalidInput));
        assert_eq!(delete("a\0b").map_err(kind), Err(ErrorKind::InvalidInput));
        let endless = "a".repeat(100_000);
        assert!(write(&endless, "", b"").is_err() && write("", "", b"").is_err());
        assert!(!matches!(read(&endless), Ok(Some(_))));
        assert_eq!(read(&name).unwrap(), None);
    }
}
