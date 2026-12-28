//! What's in a folder with everything inside.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{if_there::IfThere, write::remove_link};

/// Every file in `folder` and the folders inside, where links count as what they point to,
/// blocking.
pub(crate) fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => folders.push(path),
                Ok(metadata) if metadata.is_file() => files.push(path),
                // Links to nothing, and sockets.
                _ => {}
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Every file in `folder` and the folders inside, without links, which a game could have made
/// to something that it can't read itself, blocking.
pub(crate) fn real_files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if fs::symlink_metadata(&folder)?.is_symlink() {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Copies the files in `from` that `to` doesn't have, without links like `real_files_in`,
/// blocking.
pub(crate) fn copy_missing(from: &Path, to: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to).is_ok_and(|it| it.is_symlink()) {
        remove_link(to)?;
    }
    for file in real_files_in(from)? {
        let dest = to.join(file.strip_prefix(from).unwrap_or(&file));
        if fs::symlink_metadata(&dest).if_there()?.is_none() {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(file, dest)?;
        }
    }
    Ok(())
}

/// How many bytes `path` has with everything inside, blocking.
pub(crate) fn size_of(path: &Path) -> u64 {
    let size = |path: &Path| fs::symlink_metadata(path).map_or(0, |it| it.len());
    if !path.is_dir() {
        return size(path);
    }
    let mut total = 0;
    let mut folders = vec![path.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                Ok(kind) if kind.is_file() => total += size(&entry.path()),
                _ => {}
            }
        }
    }
    total
}
