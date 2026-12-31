//! How full a drive of Windows is.

use std::{io, path::Path};

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

use crate::{windows_error::failed, windows_text::wide};

/// How many bytes this user can still put into `folder`, blocking.
pub fn free_space(folder: &Path) -> io::Result<u64> {
    let folder = wide(folder)?;
    let mut free = 0;
    // SAFETY: The path ends with a zero, and the system only writes the number.
    unsafe { GetDiskFreeSpaceExW(&folder, Some(&raw mut free), None, None) }.map_err(failed)?;
    Ok(free)
}

#[cfg(test)]
mod test_disk {
    use std::{env, io::ErrorKind, path::Path};

    use super::free_space;

    #[test]
    fn only_folders_have_space() {
        assert!(free_space(&env::temp_dir()).unwrap() > 0);
        assert!(free_space(&env::temp_dir().join("not there")).is_err());
        assert!(free_space(Path::new(&"a".repeat(100_000))).is_err());
        let error = free_space(Path::new("C:\\\0")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}
