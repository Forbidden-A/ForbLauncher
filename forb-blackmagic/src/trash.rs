//! Windows' Recycle Bin.

use std::{
    cell::Cell,
    ffi::OsString,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf, absolute},
    rc::Rc,
    thread,
};

use windows::{
    Win32::{
        Foundation::{E_ABORT, E_FAIL},
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
        UI::Shell::{
            FOF_ALLOWUNDO, FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation,
            IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
            IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
            TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
    core::{HRESULT, HSTRING, PCWSTR, PWSTR, Ref, Result, implement},
};

use crate::{caught::caught, windows_error::failed, windows_text::wide};

/// Moves the file or folder at `path` to the Recycle Bin, returning where it is now if the
/// system says it, blocking.
pub fn recycle(path: &Path) -> io::Result<Option<PathBuf>> {
    // The shell deletes what's missing without a word.
    fs::symlink_metadata(path)?;
    let path = wide(absolute(path)?)?;
    // A thread of its own can choose how it uses the shell.
    let work = move || {
        let shell = Shell::open()?;
        shell.recycle(&path)
    };
    let moving = thread::Builder::new().spawn(work)?;
    let crashed = |_| io::Error::other("the thread for the Recycle Bin crashed");
    moving.join().map_err(crashed)?.map_err(failed)
}

/// The shell for the thread that opened it, closed on drop.
struct Shell {
    /// Keeps it on its thread.
    _thread: Rc<()>,
}

impl Shell {
    /// Opens the shell on this thread.
    fn open() -> Result<Self> {
        // SAFETY: Every call that works is followed by one `CoUninitialize` on this thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self {
            _thread: Rc::default(),
        })
    }

    /// Moves `path` to the Recycle Bin, returning where it is now.
    fn recycle(&self, path: &HSTRING) -> Result<Option<PathBuf>> {
        let trashed = Rc::new(Cell::new(None));
        let watcher: IFileOperationProgressSink = Watcher(trashed.clone()).into();
        // SAFETY: The shell is open on this thread, also for the calls below.
        let work: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }?;
        let how = FOF_ALLOWUNDO | FOF_NO_UI | FOFX_EARLYFAILURE | FOFX_RECYCLEONDELETE;
        // SAFETY: `work` is alive, and only gets flags.
        unsafe { work.SetOperationFlags(how) }?;
        // SAFETY: The path ends with a zero.
        let item: IShellItem = unsafe { SHCreateItemFromParsingName(path, None) }?;
        // SAFETY: All three are alive, and `work` keeps the other two as long as it needs them.
        unsafe { work.DeleteItem(&item, &watcher) }?;
        // SAFETY: `work` is alive.
        unsafe { work.PerformOperations() }?;
        // SAFETY: `work` is alive.
        if unsafe { work.GetAnyOperationsAborted() }?.as_bool() {
            return Err(E_ABORT.into());
        }
        Ok(trashed.take())
    }
}

impl Drop for Shell {
    /// Closes the shell on this thread.
    fn drop(&mut self) {
        // SAFETY: It was opened on this thread, and nothing from it lives longer than a method.
        unsafe { CoUninitialize() };
    }
}

/// A text that the shell made, freed on drop.
struct ShellText(PWSTR);

impl ShellText {
    /// The path of an item.
    fn path_of(item: &IShellItem) -> Result<PathBuf> {
        // SAFETY: `item` is alive, and the text is freed on drop.
        let text = Self(unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }?);
        if text.0.is_null() {
            return Err(E_FAIL.into());
        }
        // SAFETY: The text isn't null, and the shell ends it with a zero.
        let path = unsafe { text.0.as_wide() };
        Ok(OsString::from_wide(path).into())
    }
}

impl Drop for ShellText {
    /// Frees the text.
    fn drop(&mut self) {
        // SAFETY: The shell made it this way, and nothing uses it afterwards.
        unsafe { CoTaskMemFree(Some(self.0.0.cast_const().cast())) };
    }
}

/// Hears where something went, and stops what would be deleted for good.
#[implement(IFileOperationProgressSink)]
struct Watcher(Rc<Cell<Option<PathBuf>>>);

// Only `PostDeleteItem` does something that could panic.
impl IFileOperationProgressSink_Impl for Watcher_Impl {
    /// Stops if the item would be deleted for good.
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        // Some drives have no Recycle Bin.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    /// Notes where the item is now.
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        result.ok()?;
        let Some(new) = new.as_ref() else {
            return Ok(());
        };
        let path = caught(|| ShellText::path_of(new)).unwrap_or(Err(E_FAIL.into()))?;
        self.0.set(Some(path));
        Ok(())
    }

    /// Does nothing.
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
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

    /// Does nothing.
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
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

    /// Does nothing.
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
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

    /// Does nothing.
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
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

    /// Does nothing.
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }

    /// Does nothing.
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod test_trash {
    use std::{fs, io::ErrorKind, path::Path};

    use super::recycle;

    #[test]
    fn a_file_goes_and_can_come_back() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("Wörld \u{1f30d}.txt");
        fs::write(&file, "mine").unwrap();
        let trashed = recycle(&file).unwrap().unwrap();
        assert!(!file.exists());
        fs::rename(&trashed, &file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
        // The Recycle Bin keeps a note about it, whose name only starts differently.
        let name = trashed.file_name().unwrap().to_str().unwrap();
        fs::remove_file(trashed.with_file_name(name.replacen("$R", "$I", 1))).unwrap();
    }

    #[test]
    fn bad_paths_only_fail() {
        let root = tempfile::tempdir().unwrap();
        let error = recycle(&root.path().join("missing")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        for path in ["", "a\0b", &"a".repeat(100_000)] {
            assert!(recycle(Path::new(path)).is_err());
        }
    }
}
