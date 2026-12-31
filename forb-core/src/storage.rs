//! Where Forb's files are, and how much space they take.

use std::{
    cmp::Reverse,
    fs, io,
    path::{Path, PathBuf},
};

use tracing::{error, info, warn};

use crate::{
    Forb, ForbError, ForbResult, InstanceId, dir::MOVED, game::copy_with_links, if_there::IfThere,
    walk::size_of, write::replace,
};

/// Files that Forb can download again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoragePart {
    /// Lists from the internet.
    Lists,
    /// Mods and packs that were installed, also the old versions of updated ones.
    Downloads,
    /// Minecraft itself, with its libraries and sounds.
    Minecraft,
    Java,
}

impl StoragePart {
    pub const ALL: [Self; 4] = [Self::Minecraft, Self::Java, Self::Downloads, Self::Lists];
}

/// How much space everything takes, in bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Storage {
    pub instances: Vec<(InstanceId, u64)>,
    pub parts: Vec<(StoragePart, u64)>,
}

/// Deletes a file or folder, blocking.
fn delete(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// What stays where it was when everything else moves.
const LEFT_BEHIND: [&str; 3] = ["forb.lock", "staging", MOVED];

/// What moved from one folder to another, as pairs of the old and the new place.
#[derive(Default)]
struct Moved {
    renamed: Vec<(PathBuf, PathBuf)>,
    /// What's in both places while moving to another disk.
    copied: Vec<(PathBuf, PathBuf)>,
}

impl Moved {
    /// Moves what's in `from` to the empty folder `to`, blocking.
    fn move_all(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let name = entry.file_name();
            if LEFT_BEHIND.iter().any(|it| name == *it) {
                continue;
            }
            let (old, new) = (entry.path(), to.join(name));
            if fs::rename(&old, &new).is_ok() {
                self.renamed.push((old, new));
                continue;
            }
            self.copied.push((old.clone(), new.clone()));
            if old.is_dir() {
                copy_with_links(&old, &new)?;
            } else {
                fs::copy(&old, &new)?;
            }
        }
        Ok(())
    }

    /// Moves everything back, blocking.
    fn undo(self) {
        for (old, new) in self.renamed {
            if let Err(error) = fs::rename(&new, &old) {
                error!("'{}' can't move back: {error}", new.display());
            }
        }
        for (_, new) in self.copied {
            let _ = delete(&new);
        }
    }

    /// Deletes what was only copied, blocking.
    fn finish(self) {
        for (old, _) in self.copied {
            if let Err(error) = delete(&old) {
                warn!("'{}' stays: {error}", old.display());
            }
        }
    }
}

/// Moves everything from `from` to `to` and writes down in the folder `default_root` where it is
/// now, or changes nothing if that fails, blocking.
fn move_to(from: &Path, to: &Path, default_root: &Path) -> io::Result<()> {
    let mut moved = Moved::default();
    let result = moved.move_all(from, to).and_then(|()| {
        fs::create_dir_all(default_root)?;
        let pointer = default_root.join(MOVED);
        if to == default_root {
            fs::remove_file(pointer).if_there().map(drop)
        } else {
            replace(&pointer, to.display().to_string().as_bytes())
        }
    });
    match result {
        Ok(()) => moved.finish(),
        Err(_) => moved.undo(),
    }
    result
}

/// Fails if somebody else has files in `to`, where `default_root` can have what Forb left behind when
/// it moved away, blocking.
fn ensure_empty(to: &Path, default_root: &Path) -> ForbResult<()> {
    for entry in fs::read_dir(to)? {
        let name = entry?.file_name();
        let is_own = to == default_root && LEFT_BEHIND.iter().any(|it| name == *it);
        if name != ".DS_Store" && !is_own {
            return Err(ForbError::NameTaken(to.display().to_string()));
        }
    }
    Ok(())
}

impl Forb {
    /// The folder with all of Forb's files.
    pub fn data_folder(&self) -> &Path {
        self.inner.dir.root()
    }

    /// The folder with what Forb itself did, newest file first by name.
    pub fn logs_folder(&self) -> PathBuf {
        self.inner.dir.logs()
    }

    /// The file with Forb's settings, missing until something was changed.
    pub fn settings_file(&self) -> PathBuf {
        self.inner.dir.settings()
    }

    /// The folders that a part is in.
    fn folders_of(&self, part: StoragePart) -> Vec<PathBuf> {
        let dir = &self.inner.dir;
        match part {
            StoragePart::Lists => vec![dir.cache()],
            StoragePart::Downloads => vec![dir.store()],
            StoragePart::Minecraft => vec![dir.libraries(), dir.assets(), dir.versions()],
            StoragePart::Java => vec![dir.java()],
        }
    }

    /// Looks how much space everything takes, which can take some seconds.
    pub async fn storage(&self) -> ForbResult<Storage> {
        let instances: Vec<_> = self
            .instances()
            .instances
            .into_iter()
            .map(|it| (it.id, it.path))
            .collect();
        let parts = StoragePart::ALL.map(|part| (part, self.folders_of(part)));
        blocking::unblock(move || {
            let sizes = instances.into_iter().map(|(id, path)| (id, size_of(&path)));
            let mut instances: Vec<_> = sizes.collect();
            instances.sort_by_key(|(_, size)| Reverse(*size));
            let parts = parts.into_iter().map(|(part, folders)| {
                let size = folders.iter().map(|it| size_of(it)).sum();
                (part, size)
            });
            Ok(Storage {
                instances,
                parts: parts.collect(),
            })
        })
        .await
    }

    /// Deletes files that Forb downloads again when it needs them, failing while a game
    /// runs.
    pub async fn free_storage(&self, part: StoragePart) -> ForbResult<()> {
        self.ensure_idle()?;
        let folders = self.folders_of(part);
        info!("deleting {part:?} to free space");
        blocking::unblock(move || {
            for folder in folders {
                fs::remove_dir_all(folder).if_there()?;
            }
            Ok(())
        })
        .await
    }

    /// Fails while something uses Forb's files.
    fn ensure_idle(&self) -> ForbResult<()> {
        let is_busy = !self.games().games.is_empty()
            || !self.tasks().tasks.is_empty()
            || !self.running_servers().is_empty();
        if is_busy {
            Err(ForbError::Busy)
        } else {
            Ok(())
        }
    }

    /// Moves all of Forb's files into the empty folder `to`, after which Forb has to
    /// restart.
    pub async fn move_data_folder(&self, to: &Path) -> ForbResult<()> {
        self.ensure_idle()?;
        let (from, to) = (self.inner.dir.root().to_path_buf(), to.to_path_buf());
        let default_root = crate::Dir::default_root()?;
        blocking::unblock(move || {
            if to.starts_with(&from) || from.starts_with(&to) {
                return Err(ForbError::OwnFolder);
            }
            fs::create_dir_all(&to)?;
            ensure_empty(&to, &default_root)?;
            move_to(&from, &to, &default_root)?;
            info!("moved everything to '{}'", to.display());
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod test_storage {
    use std::fs;

    use super::{MOVED, ensure_empty, move_to};

    #[test]
    fn moves_everything_or_nothing() {
        let root = tempfile::tempdir().unwrap();
        let [default_root, other] = ["usual", "other"].map(|it| root.path().join(it));
        fs::create_dir_all(default_root.join("minecraft/instances")).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(default_root.join("settings.kdl"), "mine").unwrap();
        fs::write(default_root.join("forb.lock"), "").unwrap();

        move_to(&default_root, &other, &default_root).unwrap();
        assert!(other.join("minecraft/instances").is_dir());
        assert!(other.join("settings.kdl").is_file());
        assert!(!default_root.join("settings.kdl").exists());
        assert!(default_root.join("forb.lock").exists());
        let pointer = default_root.join(MOVED);
        let place = fs::read_to_string(&pointer).unwrap();
        assert_eq!(place, other.to_str().unwrap());

        // There's no folder to move them to.
        assert!(move_to(&other, &root.path().join("missing"), &default_root).is_err());
        assert!(other.join("minecraft/instances").is_dir());
        assert_eq!(
            fs::read_to_string(other.join("settings.kdl")).unwrap(),
            "mine"
        );

        // Nobody could find them there.
        let third = root.path().join("third");
        fs::create_dir(&third).unwrap();
        assert!(move_to(&other, &third, &default_root.join("forb.lock")).is_err());
        assert!(other.join("settings.kdl").is_file());
        assert_eq!(fs::read_dir(&third).unwrap().count(), 0);

        // Only what Forb left there is fine.
        assert!(ensure_empty(&default_root, &default_root).is_ok());
        assert!(ensure_empty(&default_root, &other).is_err());
        assert!(ensure_empty(&other, &default_root).is_err());
        move_to(&other, &default_root, &default_root).unwrap();
        assert!(default_root.join("settings.kdl").is_file());
        assert!(!pointer.exists());
    }
}
