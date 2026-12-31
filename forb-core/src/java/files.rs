//! The files of a Java from Mojang, and putting them in place.

use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};

use crate::{
    ForbError, ForbResult,
    dir::inside,
    download::{Hash, RemoteFile},
    if_there::IfThere,
    mojang::models::{JavaFile, JavaFiles},
    write::create_link,
};

/// A runtime's file list as paths on disk, where none of them leaves the runtime's folder.
#[derive(Debug, Clone, Default)]
pub(super) struct RuntimeFiles {
    root: PathBuf,
    folders: HashSet<PathBuf>,
    files: HashSet<PathBuf>,
    executables: Vec<PathBuf>,
    /// Links and their targets, which are relative to the link's own folder.
    links: Vec<(PathBuf, String)>,
}

impl RuntimeFiles {
    /// Splits `list` into what to put in place and what to download, failing if a path in it
    /// leaves `root`.
    pub(super) fn new(root: PathBuf, list: JavaFiles) -> ForbResult<(Self, Vec<RemoteFile>)> {
        let mut on_disk = Self {
            root,
            ..Self::default()
        };
        let mut downloads = Vec::new();

        for (relative, entry) in list.files {
            let path = inside(&on_disk.root, &relative)?;
            on_disk.add_parents(&path);
            match entry {
                JavaFile::Directory => {
                    on_disk.folders.insert(path);
                }
                JavaFile::File {
                    downloads: forms,
                    executable,
                } => {
                    on_disk.files.insert(path.clone());
                    if executable {
                        on_disk.executables.push(path.clone());
                    }
                    downloads.push(RemoteFile {
                        expected_hash: Some(Hash::sha1(forms.raw.sha1)),
                        expected_size: Some(forms.raw.size),
                        ..RemoteFile::new(relative, forms.raw.url, path)
                    });
                }
                JavaFile::Link { target } => {
                    ensure_link_stays_inside(&relative, &target)?;
                    on_disk.links.push((path, target));
                }
                JavaFile::Unknown => {}
            }
        }

        Ok((on_disk, downloads))
    }

    /// Adds the folders that `path` is in, up to the runtime's own one.
    fn add_parents(&mut self, path: &Path) {
        let parents = path
            .ancestors()
            .skip(1)
            .take_while(|parent| *parent != self.root);
        self.folders.extend(parents.map(Path::to_path_buf));
    }

    /// Deletes everything that isn't listed or has the wrong type, returning whether or not
    /// there was something, blocking.
    pub(super) fn delete_leftovers(&self) -> ForbResult<bool> {
        let links: HashSet<_> = self.links.iter().map(|(path, _)| path).collect();
        let mut deleted = false;
        let mut to_visit = vec![self.root.clone()];

        while let Some(folder) = to_visit.pop() {
            for entry in fs::read_dir(&folder).if_there()?.into_iter().flatten() {
                let entry = entry?;
                let path = entry.path();
                let kind = entry.file_type()?; // Doesn't follow links.

                if kind.is_dir() {
                    if self.folders.contains(&path) {
                        to_visit.push(path);
                        continue;
                    }
                    fs::remove_dir_all(path)?;
                } else {
                    let listed = if kind.is_symlink() {
                        links.contains(&path)
                    } else {
                        self.files.contains(&path)
                    };
                    if listed {
                        continue;
                    }
                    fs::remove_file(path)?;
                }
                deleted = true;
            }
        }

        Ok(deleted)
    }

    /// Creates missing folders and links and makes programs executable, returning whether
    /// or not it changed something, blocking.
    pub(super) fn put_in_place(&self) -> ForbResult<bool> {
        let mut changed = false;

        for folder in &self.folders {
            if !folder.is_dir() {
                fs::create_dir_all(folder)?;
                changed = true;
            }
        }
        for (path, target) in &self.links {
            if fs::read_link(path).is_ok_and(|current| current == Path::new(target)) {
                continue;
            }
            fs::remove_file(path).if_there()?;
            create_link(Path::new(target), path)?;
            changed = true;
        }
        for path in &self.executables {
            changed |= make_executable(path)?;
        }

        Ok(changed)
    }
}

/// Fails if following `target` from `link` leaves the runtime's folder.
fn ensure_link_stays_inside(link: &str, target: &str) -> ForbResult<()> {
    let mut depth = Path::new(link).components().count() - 1;
    for component in Path::new(target).components() {
        depth = match component {
            Component::Normal(_) => depth + 1,
            Component::CurDir => depth,
            Component::ParentDir if depth > 0 => depth - 1,
            _ => return Err(ForbError::UnsafePath(target.into())),
        };
    }

    Ok(())
}

/// Lets the program at `path` run, returning whether the file had to be changed, blocking.
#[cfg(unix)]
fn make_executable(path: &Path) -> ForbResult<bool> {
    use std::os::unix::fs::PermissionsExt;

    let mode = fs::metadata(path)?.permissions().mode();
    if mode & 0o111 == 0o111 {
        return Ok(false);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;

    Ok(true)
}

/// Changes nothing, as Windows has no such permission.
#[cfg(not(unix))]
fn make_executable(_path: &Path) -> ForbResult<bool> {
    Ok(false)
}

#[cfg(all(test, unix))]
mod test_files {
    use std::{assert_matches, fs, os::unix::fs::PermissionsExt, path::Path};

    use serde_json::json;
    use tempfile::TempDir;

    use super::{RuntimeFiles, ensure_link_stays_inside};
    use crate::{ForbError, ForbResult, mojang::models::JavaFiles};

    fn raw() -> serde_json::Value {
        json!({ "raw": { "sha1": "aa", "size": 4, "url": "https://forb.invalid" } })
    }

    fn list() -> serde_json::Value {
        json!({ "files": {
            "bin": { "type": "directory" },
            "bin/java": { "type": "file", "executable": true, "downloads": raw() },
            "legal/base/LICENSE": { "type": "file", "executable": false, "downloads": raw() },
            "legal/xml/LICENSE": { "type": "link", "target": "../base/LICENSE" },
            "odd": { "type": "added_later", "something": 1 },
        }})
    }

    fn runtime(root: &TempDir, list: serde_json::Value) -> ForbResult<RuntimeFiles> {
        let list: JavaFiles = serde_json::from_value(list).unwrap();
        RuntimeFiles::new(root.path().join("runtime"), list).map(|(files, _)| files)
    }

    /// Writes the listed files, as the downloader would.
    fn install(root: &Path) {
        for file in ["bin/java", "legal/base/LICENSE"] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "text").unwrap();
        }
    }

    #[test]
    fn puts_everything_in_place_once() {
        let temp = tempfile::tempdir().unwrap();
        let files = runtime(&temp, list()).unwrap();
        let root = temp.path().join("runtime");
        install(&root);

        assert!(files.put_in_place().unwrap());
        let mode = |file: &str| fs::metadata(root.join(file)).unwrap().permissions().mode();
        assert_eq!(mode("bin/java") & 0o111, 0o111);
        assert_eq!(mode("legal/base/LICENSE") & 0o111, 0);
        assert_eq!(
            fs::read_to_string(root.join("legal/xml/LICENSE")).unwrap(),
            "text"
        );

        assert!(!files.put_in_place().unwrap());
        assert!(!files.delete_leftovers().unwrap());
    }

    #[test]
    fn repairs_links_and_executables() {
        let temp = tempfile::tempdir().unwrap();
        let files = runtime(&temp, list()).unwrap();
        let root = temp.path().join("runtime");
        install(&root);
        files.put_in_place().unwrap();

        let link = root.join("legal/xml/LICENSE");
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", &link).unwrap();
        fs::set_permissions(root.join("bin/java"), fs::Permissions::from_mode(0o600)).unwrap();

        assert!(files.put_in_place().unwrap());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("../base/LICENSE"));
        assert!(!files.put_in_place().unwrap());
    }

    /// Leftovers go, links are deleted without touching what they point to.
    #[test]
    fn deletes_leftovers() {
        let temp = tempfile::tempdir().unwrap();
        let files = runtime(&temp, list()).unwrap();
        let root = temp.path().join("runtime");
        install(&root);
        files.put_in_place().unwrap();

        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("precious"), "text").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("bin/sneaky")).unwrap();
        fs::write(root.join("bin/old"), "text").unwrap();
        fs::create_dir_all(root.join("old/folder")).unwrap();

        assert!(files.delete_leftovers().unwrap());
        assert!(!root.join("bin/sneaky").exists());
        assert!(!root.join("bin/old").exists());
        assert!(!root.join("old").exists());
        assert!(root.join("bin/java").is_file());
        assert!(root.join("legal/xml/LICENSE").is_symlink());
        assert!(outside.join("precious").is_file());
    }

    /// A folder where a file belongs would block its download forever.
    #[test]
    fn deletes_wrong_types() {
        let temp = tempfile::tempdir().unwrap();
        let files = runtime(&temp, list()).unwrap();
        let root = temp.path().join("runtime");
        fs::create_dir_all(root.join("bin/java")).unwrap();
        fs::write(root.join("legal"), "text").unwrap();

        assert!(files.delete_leftovers().unwrap());
        assert!(root.join("bin").is_dir());
        assert!(!root.join("bin/java").exists());
        assert!(!root.join("legal").exists());
    }

    #[test]
    fn missing_runtime_has_no_leftovers() {
        let temp = tempfile::tempdir().unwrap();
        assert!(!runtime(&temp, list()).unwrap().delete_leftovers().unwrap());
    }

    #[test]
    fn unsafe_paths_fail() {
        let temp = tempfile::tempdir().unwrap();
        for list in [
            json!({ "files": { "../evil": { "type": "directory" } } }),
            json!({ "files": { "/evil": { "type": "file", "downloads": raw() } } }),
            json!({ "files": { "bin/a": { "type": "link", "target": "../../evil" } } }),
            json!({ "files": { "bin/a": { "type": "link", "target": "/evil" } } }),
        ] {
            assert_matches!(runtime(&temp, list), Err(ForbError::UnsafePath(_)));
        }
    }

    #[test]
    fn links_may_go_up_inside_the_runtime() {
        assert!(ensure_link_stays_inside("a/b/c", "../../d").is_ok());
        assert!(ensure_link_stays_inside("a/b/c", "../../../d").is_err());
        assert!(ensure_link_stays_inside("a/b", "x/../../../d").is_err());
    }
}
