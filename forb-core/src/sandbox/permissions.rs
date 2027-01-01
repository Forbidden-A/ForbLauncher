//! Windows' permissions for files, which decide what a sandboxed game can use.

use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use forb_blackmagic::permissions::{
    DELETE, EXECUTE, Entry, LIST_FOLDER, Permissions, READ, READ_ATTRIBUTES, Reach, SYNCHRONIZE,
    Sid, TRAVERSE_FOLDER, WRITE,
};
use tracing::{debug, warn};

/// Every app in a container, which can already read programs and the system.
const EVERY_CONTAINER: &str = "S-1-15-2-1";

/// What Java needs of the folders above its own.
const SEE_NAMES: u32 = LIST_FOLDER | TRAVERSE_FOLDER | READ_ATTRIBUTES | SYNCHRONIZE;

/// Lets `who` see the names in `folder`, but nothing inside of what's there, blocking.
pub(super) fn show_names(folder: &Path, who: &Sid) -> io::Result<()> {
    let entry = Entry {
        who,
        may: SEE_NAMES,
        reach: Reach::Itself,
    };
    Permissions::of(folder)?.save_only_here(folder, &[entry])
}

/// Whether `who` sees the names in `folder` already, blocking.
pub(super) fn sees_names(folder: &Path, who: &Sid) -> io::Result<bool> {
    let now = Permissions::of(folder)?;
    let everyone = Sid::new(EVERY_CONTAINER)?;
    Ok(now.allow(who, SEE_NAMES, false)? || now.allow(&everyone, SEE_NAMES, false)?)
}

/// Lets `who` use `path` and everything inside, but never move or delete `path` itself,
/// blocking.
pub(super) fn grant(path: &Path, who: &Sid, write: bool) -> io::Result<()> {
    let read = READ | EXECUTE;
    let is_folder = path.is_dir();
    let now = Permissions::of(path)?;
    if !write {
        let everyone = Sid::new(EVERY_CONTAINER)?;
        if now.allow(&everyone, read, false)? && (!is_folder || now.allow(&everyone, read, true)?) {
            return Ok(());
        }
    }

    let itself = if write { read | WRITE } else { read };
    let inside = if write { itself | DELETE } else { itself };
    let has_all = now.allow(who, itself, false)? && (!is_folder || now.allow(who, inside, true)?);
    if !has_all {
        debug!("changing the permissions of '{}'", path.display());
        let mut entries = vec![Entry {
            who,
            may: itself,
            reach: Reach::Itself,
        }];
        if is_folder {
            entries.push(Entry {
                who,
                may: inside,
                reach: Reach::Inside,
            });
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

/// Whether Windows refused something.
pub(super) fn is_denied(error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
}

/// Gives what was moved into `folder` its permissions, as Windows keeps those of the folder
/// before, blocking.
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

/// Lets `who` do `may` with `path`, unless they already can, blocking.
fn fix(path: &Path, who: &Sid, may: u32) -> io::Result<()> {
    let now = Permissions::of(path)?;
    if now.allow(who, may, false)? {
        return Ok(());
    }
    now.save(path, &[])?;
    if Permissions::of(path)?.allow(who, may, false)? {
        return Ok(());
    }
    // It doesn't take those of its folder.
    let reach = if path.is_dir() {
        Reach::Both
    } else {
        Reach::Itself
    };
    now.save(path, &[Entry { who, may, reach }])
}
