use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::ForbResult;

/// Moves the file or folder at `path` to the OS's Trash, blocking.
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn move_to_trash(path: &Path) -> ForbResult<Option<PathBuf>> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSFileManager, NSURL};

    use crate::ForbError;

    autoreleasepool(|_| {
        let url = if path.is_dir() {
            NSURL::from_directory_path(path)
        } else {
            NSURL::from_file_path(path)
        };
        let url = url.ok_or_else(|| ForbError::UnsafePath(path.display().to_string()))?;

        let mut trashed = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut trashed))
            .map_err(|error| io::Error::other(error.localizedDescription().to_string()))?;
        Ok(trashed.and_then(|url| url.to_file_path()))
    })
}

/// Moves the file or folder at `path` to the Trash that desktops on Linux share, blocking.
#[cfg(all(target_os = "linux", not(test)))]
pub(crate) fn move_to_trash(path: &Path) -> ForbResult<Option<PathBuf>> {
    let home = directories::BaseDirs::new().ok_or(crate::ForbError::NoHomeDir)?;
    linux::move_to(&home.data_local_dir().join("Trash"), path).map(Some)
}

/// Moves the file or folder at `path` to the Recycle Bin, blocking.
#[cfg(all(windows, not(test)))]
pub(crate) fn move_to_trash(path: &Path) -> ForbResult<Option<PathBuf>> {
    recycle_bin::move_to(path)
}

/// Tests leave the player's own Trash alone, blocking.
#[cfg(test)]
pub(crate) fn move_to_trash(path: &Path) -> ForbResult<Option<PathBuf>> {
    let trash = std::env::temp_dir().join("forb-test-trash");
    fs::create_dir_all(&trash)?;
    let folder = tempfile::tempdir_in(trash)?.keep();
    let trashed = folder.join(path.file_name().unwrap_or_default());
    fs::rename(path, &trashed)?;
    Ok(Some(trashed))
}

/// Moves what `move_to_trash` put to `trashed` back to `path`, blocking.
pub(crate) fn take_out(trashed: &Path, path: &Path) -> io::Result<()> {
    fs::rename(trashed, path)?;
    #[cfg(target_os = "linux")]
    linux::forget(trashed);
    #[cfg(windows)]
    recycle_bin::forget(trashed);
    Ok(())
}

#[cfg(windows)]
mod recycle_bin {
    use std::{
        cell::RefCell,
        fs, io,
        path::{Path, PathBuf, absolute},
        rc::Rc,
        thread,
    };

    use windows::{
        Win32::{
            Foundation::E_ABORT,
            System::Com::{
                CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FOF_ALLOWUNDO, FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation,
                IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
                IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
                TSF_DELETE_RECYCLE_IF_POSSIBLE,
            },
        },
        core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement},
    };

    use crate::ForbResult;

    /// What the names of things in the Recycle Bin start with.
    const THING: &str = "$R";
    /// What the names of the notes about them start with.
    const NOTE: &str = "$I";

    /// Moves `path` to the Recycle Bin, returning where it is now.
    pub(super) fn move_to(path: &Path) -> ForbResult<Option<PathBuf>> {
        // The shell deletes what's missing without a word.
        fs::symlink_metadata(path)?;
        let path = absolute(path)?;
        // A thread of its own can choose how it uses the shell.
        let moved = thread::spawn(move || {
            // SAFETY: Everything from the shell is gone before it's closed on this thread.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
                let moved = recycle(&path);
                CoUninitialize();
                moved
            }
        });
        let failed = || io::Error::other("the thread for the Recycle Bin crashed");
        let moved = moved.join().map_err(|_| failed())?;
        Ok(moved.map_err(io::Error::from)?)
    }

    /// Needs a thread that uses the shell.
    unsafe fn recycle(path: &Path) -> Result<Option<PathBuf>> {
        let trashed = Rc::new(RefCell::new(None));
        let watcher: IFileOperationProgressSink = Watcher(trashed.clone()).into();
        // SAFETY: The caller opened the shell, and everything is only used here.
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let how = FOF_ALLOWUNDO | FOF_NO_UI | FOFX_EARLYFAILURE | FOFX_RECYCLEONDELETE;
            work.SetOperationFlags(how)?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
            work.DeleteItem(&item, &watcher)?;
            work.PerformOperations()?;
            if work.GetAnyOperationsAborted()?.as_bool() {
                return Err(E_ABORT.into());
            }
        }
        Ok(trashed.take())
    }

    /// Hears where something went, and stops what would be deleted for good.
    #[implement(IFileOperationProgressSink)]
    struct Watcher(Rc<RefCell<Option<PathBuf>>>);

    impl IFileOperationProgressSink_Impl for Watcher_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
            // Some drives have no Recycle Bin.
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                return Err(E_ABORT.into());
            }
            Ok(())
        }

        fn PostDeleteItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            result: HRESULT,
            new: Ref<IShellItem>,
        ) -> Result<()> {
            result.ok()?;
            if let Some(new) = new.as_ref() {
                // SAFETY: The shell makes a text that's freed once after it was copied.
                unsafe {
                    let text = new.GetDisplayName(SIGDN_FILESYSPATH)?;
                    let path = text.to_string();
                    CoTaskMemFree(Some(text.0.cast_const().cast()));
                    *self.0.borrow_mut() = path.ok().map(PathBuf::from);
                }
            }
            Ok(())
        }

        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }

        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }

        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }

        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }

        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }

        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }

        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }

        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }

        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }

    /// Removes the note about something that isn't in the Recycle Bin anymore.
    pub(super) fn forget(trashed: &Path) {
        let name = trashed.file_name().and_then(|it| it.to_str());
        if let Some(rest) = name.and_then(|it| it.strip_prefix(THING)) {
            let _ = fs::remove_file(trashed.with_file_name(format!("{NOTE}{rest}")));
        }
    }

    #[cfg(test)]
    mod test_recycle_bin {
        use std::fs;

        use super::{NOTE, THING, move_to};
        use crate::trash::take_out;

        #[test]
        fn a_folder_goes_and_comes_back() {
            let root = tempfile::tempdir().unwrap();
            let world = root.path().join("My world");
            fs::create_dir(&world).unwrap();
            fs::write(world.join("level.dat"), "mine").unwrap();
            let trashed = move_to(&world).unwrap().unwrap();
            assert!(!world.exists() && trashed.join("level.dat").is_file());
            let name = trashed.file_name().unwrap().to_str().unwrap();
            let note = trashed.with_file_name(name.replacen(THING, NOTE, 1));
            assert!(note.is_file());

            take_out(&trashed, &world).unwrap();
            assert_eq!(fs::read_to_string(world.join("level.dat")).unwrap(), "mine");
            assert!(!trashed.exists() && !note.exists());
            assert!(move_to(&root.path().join("missing")).is_err());
        }
    }
}

/// The Trash as freedesktop.org describes it.
#[cfg(target_os = "linux")]
mod linux {
    use std::{
        fmt::Write as _,
        fs::{self, File},
        io::{self, ErrorKind, Write as _},
        os::unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, MetadataExt},
        },
        path::{Path, PathBuf},
    };

    use chrono::Local;
    use rustix::process::getuid;

    use crate::{ForbError, ForbResult};

    const STICKY: u32 = 0o1000;

    /// Moves `path` to the Trash in the folder `home`, or to the one of its own drive,
    /// returning where it is now, blocking.
    pub(super) fn move_to(home: &Path, path: &Path) -> ForbResult<PathBuf> {
        let unsafe_path = || ForbError::UnsafePath(path.display().to_string());
        let name = path.file_name().ok_or_else(unsafe_path)?;
        // The last part can be a link, which is what has to go.
        let folder = fs::canonicalize(path.parent().ok_or_else(unsafe_path)?)?;
        let path = folder.join(name);

        make_private(home)?;
        let drive = fs::metadata(&folder)?.dev();
        if fs::metadata(home)?.dev() == drive {
            return Ok(put(home, &path, &path)?);
        }
        let top = folder
            .ancestors()
            .take_while(|it| fs::metadata(it).is_ok_and(|it| it.dev() == drive))
            .last()
            .unwrap_or(&folder);
        let trash = of_drive(top)?;
        Ok(put(&trash, &path, path.strip_prefix(top).unwrap_or(&path))?)
    }

    /// The player's own Trash on the drive that starts at `top`.
    fn of_drive(top: &Path) -> io::Result<PathBuf> {
        let player = getuid().as_raw();
        let shared = top.join(".Trash");
        let is_safe =
            fs::symlink_metadata(&shared).is_ok_and(|it| it.is_dir() && it.mode() & STICKY != 0);
        if is_safe {
            let own = shared.join(player.to_string());
            if make_private(&own).is_ok() {
                return Ok(own);
            }
        }
        let own = top.join(format!(".Trash-{player}"));
        make_private(&own)?;
        Ok(own)
    }

    /// Makes a folder that only the player can open, unless it's there.
    fn make_private(folder: &Path) -> io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700).create(folder)?;
        // Someone else could've left a link there.
        if fs::metadata(folder)?.uid() == getuid().as_raw() {
            Ok(())
        } else {
            Err(ErrorKind::PermissionDenied.into())
        }
    }

    /// Moves `path` into `trash`, which remembers it as `known_as`.
    fn put(trash: &Path, path: &Path, known_as: &Path) -> io::Result<PathBuf> {
        let (files, notes) = (trash.join("files"), trash.join("info"));
        make_private(&files)?;
        make_private(&notes)?;
        let deleted_at = Local::now().format("%Y-%m-%dT%H:%M:%S");
        let note = format!(
            "[Trash Info]\nPath={}\nDeletionDate={deleted_at}\n",
            encoded(known_as)
        );

        for number in 1_u32.. {
            let mut name = path.file_name().unwrap_or_default().to_owned();
            if number > 1 {
                name.push(format!(".{number}"));
            }
            let trashed = files.join(&name);
            name.push(".trashinfo");
            let note_path = notes.join(name);
            // Whoever makes the note first owns the name.
            let mut file = match File::create_new(&note_path) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                file => file?,
            };
            if fs::symlink_metadata(&trashed).is_ok() {
                fs::remove_file(note_path)?;
                continue;
            }
            let moved = file
                .write_all(note.as_bytes())
                .and_then(|()| fs::rename(path, &trashed));
            if let Err(error) = moved {
                fs::remove_file(note_path)?;
                return Err(error);
            }
            return Ok(trashed);
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    /// Removes the note about something that isn't in the Trash anymore.
    pub(super) fn forget(trashed: &Path) {
        let folders = trashed.parent().and_then(Path::parent);
        if let (Some(trash), Some(name)) = (folders, trashed.file_name()) {
            let mut name = name.to_owned();
            name.push(".trashinfo");
            let _ = fs::remove_file(trash.join("info").join(name));
        }
    }

    /// `path` as in an address, where only the slashes stay special.
    fn encoded(path: &Path) -> String {
        let mut text = String::new();
        for &byte in path.as_os_str().as_bytes() {
            if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
                text.push(byte.into());
            } else {
                let _ = write!(text, "%{byte:02X}");
            }
        }
        text
    }

    #[cfg(test)]
    mod test_linux {
        use std::{fs, os::unix::fs::symlink};

        use super::{move_to, of_drive};
        use crate::trash::take_out;

        #[test]
        fn remembers_where_things_were() {
            let root = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(root.path()).unwrap();
            let trash = root.join("Trash");
            let world = root.join("My world");
            for number in ["1", "2"] {
                fs::create_dir(&world).unwrap();
                fs::write(world.join("level.dat"), number).unwrap();
                let trashed = move_to(&trash, &world).unwrap();
                assert!(!world.exists());
                let kept = fs::read_to_string(trashed.join("level.dat")).unwrap();
                assert_eq!(kept, number);
            }
            assert!(trash.join("files/My world.2").is_dir());
            let note = fs::read_to_string(trash.join("info/My world.2.trashinfo")).unwrap();
            let start = format!(
                "[Trash Info]\nPath={}/My%20world\nDeletionDate=20",
                root.display()
            );
            assert!(note.starts_with(&start), "{note}");

            take_out(&trash.join("files/My world.2"), &world).unwrap();
            assert!(world.is_dir());
            assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 1);
        }

        #[test]
        fn moves_a_link_and_not_what_it_points_to() {
            let root = tempfile::tempdir().unwrap();
            let (file, link) = (root.path().join("file"), root.path().join("link"));
            fs::write(&file, "").unwrap();
            symlink(&file, &link).unwrap();
            let trashed = move_to(&root.path().join("Trash"), &link).unwrap();
            assert!(trashed.is_symlink() && file.exists());
            assert!(fs::symlink_metadata(link).is_err());
        }

        #[test]
        fn a_missing_file_leaves_no_note() {
            let root = tempfile::tempdir().unwrap();
            let trash = root.path().join("Trash");
            assert!(move_to(&trash, &root.path().join("missing")).is_err());
            assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 0);
        }

        #[test]
        fn another_drive_has_its_own() {
            let top = tempfile::tempdir().unwrap();
            let name = of_drive(top.path()).unwrap();
            let name = name.file_name().unwrap().to_string_lossy();
            assert!(name.starts_with(".Trash-"));
        }
    }
}
