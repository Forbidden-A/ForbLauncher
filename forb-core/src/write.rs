//! Writing files so that a crash never leaves half of one, and links.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use tempfile::NamedTempFile;

use crate::{Dir, ForbError, ForbResult};

/// A new file in `staging` that can become `dest` and has its name at the start, deleted on drop,
/// blocking.
pub(crate) fn staged_file(staging: &Path, dest: &Path) -> io::Result<NamedTempFile> {
    let mut prefix = dest.file_name().unwrap_or_default().to_os_string();
    prefix.push(".");
    tempfile::Builder::new()
        .prefix(&prefix)
        .tempfile_in(staging)
}

/// Writes `bytes` to `dest` in one step, so that a crash never leaves half a file.
pub(crate) async fn write_safe(dir: &Dir, dest: &Path, bytes: Vec<u8>) -> ForbResult<()> {
    let staging = dir.staging();
    let dest = dest.to_path_buf();

    blocking::unblock(move || {
        let mut staged = staged_file(&staging, &dest)?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;

        let parent = dest.parent();
        if let Some(parent) = parent {
            fs::create_dir_all(parent)?;
        }
        staged.persist(&dest).map_err(|e| e.error)?;

        if let Some(parent) = parent {
            sync_folder(parent)?;
        }

        Ok::<_, ForbError>(())
    })
    .await
}

/// Like `write_safe`, for files that have a folder already, blocking.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut staged = NamedTempFile::new_in(path.parent().unwrap_or(path))?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|it| it.error)?;
    Ok(())
}

/// Whether both paths lead to the same file that's there, as "A.png" is "a.png" on most Macs,
/// blocking.
pub(crate) fn is_same_file(one: &Path, other: &Path) -> bool {
    let (one, other) = (fs::canonicalize(one), fs::canonicalize(other));
    one.is_ok_and(|one| other.is_ok_and(|other| one == other))
}

/// Makes the disk keep a rename inside `folder`, which a crash could undo otherwise, blocking.
#[cfg_attr(not(unix), expect(unused_variables))]
pub(crate) fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(folder)?.sync_all()?;

    Ok(())
}

/// Creates a link at `path` that points to `target`.
#[cfg(unix)]
pub(crate) fn create_link(target: &Path, path: &Path) -> ForbResult<()> {
    Ok(std::os::unix::fs::symlink(target, path)?)
}

/// Creates a link at `path` to the folder `target`, or copies a file, as Windows wants special
/// rights for links to files.
#[cfg(windows)]
pub(crate) fn create_link(target: &Path, path: &Path) -> ForbResult<()> {
    if target.is_dir() {
        junction::create(target, path)?;
    } else {
        // With a hard link, a game could change the shared file.
        fs::copy(target, path)?;
    }
    Ok(())
}

/// Deletes the link at `path`, and never what it points to.
pub(crate) fn remove_link(path: &Path) -> io::Result<()> {
    // Windows sees a link to a folder as an empty folder.
    if cfg!(windows) && fs::symlink_metadata(path)?.is_symlink() {
        return fs::remove_dir(path).or_else(|_| fs::remove_file(path));
    }
    fs::remove_file(path)
}

#[cfg(test)]
mod test_write {
    use crate::testing::forb;
    use std::fs;

    use futures::executor::block_on;

    use crate::write::write_safe;

    #[test]
    fn creates_folders_and_replaces() {
        let (root, forb) = forb();
        let dir = &forb.inner.dir;
        let dest = root.path().join("new/folder/file.json");

        block_on(write_safe(dir, &dest, b"first".into())).unwrap();
        block_on(write_safe(dir, &dest, b"second".into())).unwrap();

        assert_eq!(fs::read_to_string(&dest).unwrap(), "second");
        assert_eq!(fs::read_dir(dir.staging()).unwrap().count(), 0);
    }

    /// A failed write leaves nothing in staging.
    #[test]
    fn failed_write_cleans_up() {
        let (root, forb) = forb();
        let dir = &forb.inner.dir;
        let dest = root.path().join("folder");
        fs::create_dir(&dest).unwrap();

        assert!(block_on(write_safe(dir, &dest, b"text".into())).is_err());
        assert!(dest.is_dir());
        assert_eq!(fs::read_dir(dir.staging()).unwrap().count(), 0);
    }
}
