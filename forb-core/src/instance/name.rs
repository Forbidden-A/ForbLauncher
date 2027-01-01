//! Names of instances, and folder names that work on every system.

use std::{fs, io, path::Path};

use crate::{ForbError, ForbResult, InstanceId, if_there::IfThere};

/// How many letters a readable folder name can have, before "-2" and so on.
const MAX_FOLDER_NAME: usize = 40;

/// `name` without spaces around it, failing if it's empty or has line breaks and the like.
pub(crate) fn checked(name: &str) -> ForbResult<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_control) {
        return Err(ForbError::InvalidName(name.into()));
    }

    Ok(trimmed)
}

/// A folder name like "all-the-mods-10" for "All the Mods 10", or `None` if `name` has letters
/// that aren't ASCII, or none at all.
fn readable(name: &str) -> Option<String> {
    if name.contains(|c: char| c.is_alphanumeric() && !c.is_ascii()) {
        return None;
    }

    let mut words = name
        .replace(['\'', '’'], "")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    words.truncate(MAX_FOLDER_NAME);
    let folder = words.trim_end_matches('-');
    (!folder.is_empty()).then(|| folder.into())
}

/// The folder name for an instance, before "-2" and so on, which is the start of its ID if `name`
/// can't be one.
pub(super) fn folder_name(name: &str, id: &InstanceId) -> String {
    readable(name).unwrap_or_else(|| id.short().into())
}

/// A name that nothing in `folder` has, which is `base`, or else `base` with a number, blocking.
pub(crate) fn free_name(folder: &Path, base: &str) -> io::Result<String> {
    let mut name = base.to_owned();
    let mut number = 2;
    loop {
        if fs::symlink_metadata(folder.join(&name))
            .if_there()?
            .is_none()
        {
            return Ok(name);
        }
        name = format!("{base}-{number}");
        number += 1;
    }
}

/// `name` without what a file can't have in its name, for files that the player gets to see.
pub(crate) fn file_name(name: &str) -> String {
    // Windows allows fewer than others.
    let allowed = name.replace(['/', '\\', ':', '"', '?', '*', '<', '>', '|'], " ");
    // It also drops dots at the end.
    let plain = allowed.trim().trim_matches('.');
    if plain.is_empty() { "Forb" } else { plain }.to_owned()
}

#[cfg(test)]
mod test_name {
    use std::fs;

    use super::{MAX_FOLDER_NAME, checked, folder_name, free_name};
    use crate::InstanceId;

    #[test]
    fn readable_names() {
        let id = InstanceId::random();
        let cases = [
            ("All the Mods 10", "all-the-mods-10"),
            ("26.1.2", "26-1-2"),
            ("  Don't -- panic! 🕊 ", "dont-panic"),
            ("../../evil", "evil"),
            ("عالم 2", id.short()),
            ("Überleben", id.short()),
            ("🕊", id.short()),
            ("...", id.short()),
        ];
        for (name, folder) in cases {
            assert_eq!(folder_name(name, &id), folder, "{name}");
        }

        let long = folder_name(&"long name ".repeat(20), &id);
        assert!(long.len() <= MAX_FOLDER_NAME && !long.ends_with('-'));
    }

    #[test]
    fn taken_names_get_a_number() {
        let folder = tempfile::tempdir().unwrap();
        let free = || free_name(folder.path(), "world").unwrap();
        assert_eq!(free(), "world");
        fs::create_dir(folder.path().join("world")).unwrap();
        fs::write(folder.path().join("world-2"), "").unwrap();
        assert_eq!(free(), "world-3");
    }

    #[test]
    fn checks_names() {
        assert_eq!(checked(" عالم ").unwrap(), "عالم");
        for name in ["", "  ", "two\nlines", "null\0"] {
            assert!(checked(name).is_err(), "{name:?}");
        }
    }
}
