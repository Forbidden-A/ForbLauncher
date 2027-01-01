//! The folder of one instance: where everything in it is, its lock, and copying it.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use tracing::warn;

use crate::{
    AccountId, CopyParts, ForbError, ForbResult,
    if_there::IfThere,
    write::{create_link, remove_link},
};

/// The pictures that an instance's icon can be.
pub(crate) const ICON_KINDS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

/// Everything one instance can write.
#[derive(Debug, Clone)]
pub(crate) struct GameFolder {
    root: PathBuf,
}

/// Whether `name` is what Mojang's launcher keeps next to a game's files, e.g., who's
/// signed in, which is nobody else's business.
pub(crate) fn is_launchers(name: &str) -> bool {
    name.starts_with("launcher_")
}

/// Whether a file is the instance's own picture, e.g., "icon.png".
fn is_icon(path: &Path) -> bool {
    let is_named_so = path.file_stem().is_some_and(|stem| {
        let name = stem.to_string_lossy();
        name == "icon" || name.starts_with("icon-")
    });
    let kind = path.extension().map(|it| it.to_string_lossy());
    is_named_so && kind.is_some_and(|it| ICON_KINDS.contains(&it.as_ref()))
}

/// Deletes whatever is at `path`, without following links.
fn delete(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path).if_there()? {
        Some(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Some(_) => remove_link(path),
        None => Ok(()),
    }
}

/// Makes sure `path` is a folder, replacing a link to one.
fn real_folder(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
        return Ok(());
    }
    delete(path)?;
    fs::create_dir_all(path)
}

/// Copies the folder `from` to the new folder `to` with its links, as clones where the disk
/// supports them.
fn copy_folder(from: &Path, to: &Path, left_out: &[PathBuf]) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        if left_out.contains(&source) {
            continue;
        }

        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_folder(&source, &target, left_out)?;
        } else if kind.is_symlink() {
            copy_link(&source, &target)?;
        } else if kind.is_file() {
            fs::copy(source, target)?;
        }
    }

    Ok(())
}

/// Copies the folder `from` to the new folder `to` with what its links point to, blocking.
pub(crate) fn copy_with_links(from: &Path, to: &Path) -> io::Result<()> {
    copy_with_links_except(from, to, &[])
}

/// Like `copy_with_links`, without what's called like one of `left_out`, blocking.
pub(crate) fn copy_with_links_except(
    from: &Path,
    to: &Path,
    left_out: &[String],
) -> io::Result<()> {
    copy_linked_folder(from, to, left_out, &mut Vec::new())
}

/// Copies the folder `from` with what its links point to, where `parents` are the folders that it's
/// in, to notice links that go in circles.
fn copy_linked_folder(
    from: &Path,
    to: &Path,
    left_out: &[String],
    parents: &mut Vec<PathBuf>,
) -> io::Result<()> {
    fs::create_dir(to)?;
    let Some(real) = fs::canonicalize(from).if_there()? else {
        return Ok(());
    };
    if parents.contains(&real) {
        warn!("'{}' links to its own parent, skipping it", from.display());
        return Ok(());
    }

    parents.push(real);
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if left_out.iter().any(|it| name == it.as_str()) {
            continue;
        }
        let (source, target) = (entry.path(), to.join(name));
        // This follows links, unlike the entry's own.
        match fs::metadata(&source).if_there()? {
            Some(kind) if kind.is_dir() => copy_linked_folder(&source, &target, &[], parents)?,
            Some(kind) if kind.is_file() => drop(fs::copy(&source, &target)?),
            Some(_) => {}
            None => warn!("'{}' links to nothing, skipping it", source.display()),
        }
    }
    parents.pop();
    Ok(())
}

/// Copies a link itself, not what it points to.
#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

/// Copies a link itself, not what it points to.
#[cfg(windows)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    junction::create(fs::read_link(from)?, to)
}

impl GameFolder {
    /// The instance folder at `root`, which doesn't have to exist.
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The instance's name, version and settings.
    pub(crate) fn config(&self) -> PathBuf {
        self.root.join("instance.kdl")
    }

    /// When and how long it was played.
    pub(crate) fn played(&self) -> PathBuf {
        self.root.join("played.json")
    }

    /// The game that has the lock, and when it started.
    pub(crate) fn running(&self) -> PathBuf {
        self.root.join("running.json")
    }

    /// How its last game went.
    pub(crate) fn session(&self) -> PathBuf {
        self.root.join("session.json")
    }

    /// What the player set for a server here.
    pub(crate) fn server_setup(&self) -> PathBuf {
        self.root.join("setup.json")
    }

    /// The mods that Forb put into a server here.
    pub(crate) fn server_mods(&self) -> PathBuf {
        self.root.join("mods.json")
    }

    /// The settings of mods that a server got from its instance.
    pub(crate) fn server_settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// Where its files came from.
    pub(crate) fn content(&self) -> PathBuf {
        self.root.join("content.json")
    }

    /// What the sandbox blocked.
    pub(crate) fn blocked(&self) -> PathBuf {
        self.root.join("blocked.json")
    }

    /// The graphics to put back after a game on a battery.
    pub(crate) fn battery(&self) -> PathBuf {
        self.root.join("battery.json")
    }

    /// What a modpack had before its version changed.
    pub(crate) fn previous(&self) -> PathBuf {
        self.root.join("previous")
    }

    /// What a search for the mod that causes a problem needs.
    pub(crate) fn problem_search(&self) -> PathBuf {
        self.root.join("problem-search")
    }

    /// The instance's picture, if there's one.
    pub(crate) fn icon(&self) -> Option<PathBuf> {
        fs::read_dir(&self.root)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| is_icon(path))
    }

    /// Where a new picture of this kind goes, e.g., "png".
    pub(crate) fn new_icon(&self, kind: &str) -> PathBuf {
        // Another name each time, for frontends that keep pictures by their path.
        let name = format!("icon-{}.{kind}", fastrand::u32(..));
        self.root.join(name)
    }

    /// Makes a copy of `picture` the instance's own one, or removes it, blocking.
    pub(crate) fn set_icon(&self, picture: Option<&Path>) -> ForbResult<()> {
        let kind = picture
            .and_then(Path::extension)
            .map(|it| it.to_string_lossy())
            .map(|it| it.to_ascii_lowercase());
        let not_a_picture = |picture: &Path| ForbError::NotAPicture(picture.display().to_string());
        if let (Some(picture), Some(kind)) = (picture, &kind)
            && !ICON_KINDS.contains(&kind.as_str())
        {
            return Err(not_a_picture(picture));
        }
        if let Some(picture) = picture
            && kind.as_deref() != Some("svg")
            && image::ImageReader::open(picture)?
                .with_guessed_format()?
                .into_dimensions()
                .is_err()
        {
            return Err(not_a_picture(picture));
        }

        let old = self.icon();
        if let (Some(picture), Some(kind)) = (picture, kind) {
            fs::copy(picture, self.new_icon(&kind))?;
        }
        if let Some(old) = old {
            fs::remove_file(old)?;
        }
        Ok(())
    }

    /// What the player wrote about it.
    pub(crate) fn notes(&self) -> PathBuf {
        self.root.join("notes.md")
    }

    /// Where the games that other accounts play next to the instance's own one are.
    fn all_beside(&self) -> PathBuf {
        self.root.join("accounts")
    }

    /// What the game of `account` has for itself when it's played next to the instance's own
    /// one.
    pub(crate) fn of_account(&self, account: &AccountId) -> Self {
        Self::new(self.all_beside().join(account.to_string()))
    }

    /// Every folder that `of_account` made, blocking.
    pub(crate) fn beside(&self) -> io::Result<Vec<(AccountId, Self)>> {
        let folders = fs::read_dir(self.all_beside()).if_there()?;
        let ids = folders
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|it| AccountId::from_text(it.file_name().into_string().ok()?));
        Ok(ids.map(|id| (id.clone(), self.of_account(&id))).collect())
    }

    /// The folder's own name, without where it is.
    pub(crate) fn name(&self) -> String {
        let name = self.root.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// The instance's folder itself.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Worlds, options and the game's own logs.
    pub(crate) fn minecraft(&self) -> PathBuf {
        self.root.join("minecraft")
    }

    /// What a sandboxed game takes for the player's home folder.
    pub(crate) fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// Where the game unpacks its natives.
    pub(crate) fn natives(&self) -> PathBuf {
        self.root.join("natives")
    }

    /// Where a sandboxed game puts temporary files.
    pub(crate) fn temp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// The file that's locked while a game runs.
    fn lock_file(&self) -> PathBuf {
        self.root.join("forb.lock")
    }

    /// Links to the shared assets, plus the game's skin cache.
    pub(crate) fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }

    /// Links to assets by their names, for old versions.
    pub(crate) fn named_assets(&self) -> PathBuf {
        self.assets().join("virtual/legacy")
    }

    /// The skins of other players, saved by the game.
    pub(crate) fn skins(&self) -> PathBuf {
        self.assets().join("skins")
    }

    /// Takes the lock that the game keeps until it's gone, failing if a game already runs
    /// here, blocking.
    #[cfg(windows)]
    pub(crate) fn lock(&self) -> ForbResult<File> {
        use std::os::windows::fs::OpenOptionsExt;

        use windows::Win32::Foundation::ERROR_SHARING_VIOLATION;

        // Windows ends its other locks with Forb, even if the game still has the file.
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(self.lock_file());
        lock.map_err(|error| match error.raw_os_error() {
            Some(code) if code as u32 == ERROR_SHARING_VIOLATION.0 => self.in_use(),
            _ => error.into(),
        })
    }

    /// Takes the lock that the game keeps until it's gone, failing if a game already runs
    /// here, blocking.
    #[cfg(unix)]
    pub(crate) fn lock(&self) -> ForbResult<File> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.lock_file())?;

        match lock.try_lock() {
            Ok(()) => Ok(lock),
            Err(fs::TryLockError::WouldBlock) => Err(self.in_use()),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// Runs `work` while no game can start here, failing during a search for the mod that
    /// causes a problem, blocking.
    pub(crate) fn while_unused<T>(&self, work: impl FnOnce() -> ForbResult<T>) -> ForbResult<T> {
        self.while_no_game(|| {
            self.ensure_no_search()?;
            work()
        })
    }

    /// Runs `work` while no game can start here, or next to it with another account,
    /// blocking.
    pub(crate) fn while_no_game<T>(&self, work: impl FnOnce() -> ForbResult<T>) -> ForbResult<T> {
        let mut locks = vec![self.lock()?];
        let mut failed = None;
        for (_, beside) in self.beside()? {
            match beside.lock() {
                Ok(lock) => locks.push(lock),
                // It uses the mods and packs of this one.
                Err(ForbError::InstanceInUse(_)) => failed = Some(self.in_use()),
                Err(error) => failed = Some(error),
            }
        }
        let result = match failed {
            Some(error) => Err(error),
            None => work(),
        };
        // A program that's just being started can still hold a copy.
        for lock in locks {
            let _ = lock.unlock();
        }
        result
    }

    /// The error for an instance that can't be changed while its game runs.
    pub(crate) fn in_use(&self) -> ForbError {
        ForbError::InstanceInUse(self.name())
    }

    /// Copies everything the player would miss to a new folder at `to`, but not the config,
    /// blocking.
    pub(crate) fn copy_to(&self, to: &Path, parts: CopyParts) -> io::Result<()> {
        let mut left_out = vec![
            self.config(),
            self.blocked(),
            self.lock_file(),
            self.running(),
            self.natives(),
            self.temp(),
            self.assets(),
            self.previous(),
            self.problem_search(),
            self.all_beside(),
        ];
        if !parts.playtime {
            left_out.extend([self.played(), self.session()]);
        }
        for (wanted, names) in [
            (parts.worlds, &["saves", "backups"][..]),
            (parts.mods, &["mods"]),
            (parts.resource_packs, &["resourcepacks", "texturepacks"]),
            (parts.shaders, &["shaderpacks"]),
            (
                parts.options,
                &["options.txt", "optionsof.txt", "optionsshaders.txt"],
            ),
            (parts.servers, &["servers.dat", "servers.dat_old"]),
            (parts.screenshots, &["screenshots"]),
        ] {
            if !wanted {
                left_out.extend(names.iter().map(|name| self.minecraft().join(name)));
            }
        }
        let files = fs::read_dir(self.minecraft()).if_there()?;
        let launchers = files.into_iter().flatten().flatten().filter(|entry| {
            let name = entry.file_name();
            is_launchers(&name.to_string_lossy())
        });
        left_out.extend(launchers.map(|it| it.path()));
        copy_folder(&self.root, to, &left_out)
    }

    /// Creates the folders that a server needs, blocking.
    pub(crate) fn prepare_server(&self) -> ForbResult<()> {
        let folders = [self.minecraft(), self.home(), self.natives(), self.temp()];
        for folder in folders.iter().chain([&self.assets(), &self.skins()]) {
            real_folder(folder)?;
        }
        Ok(())
    }

    /// Creates the folders and links that a game needs, with the shared `index` and
    /// `objects`, blocking.
    pub(crate) fn prepare(&self, index_id: &str, index: &Path, objects: &Path) -> ForbResult<()> {
        real_folder(&self.minecraft())?;
        real_folder(&self.home())?;
        for folder in [self.natives(), self.temp()] {
            delete(&folder)?;
            fs::create_dir(folder)?;
        }

        let assets = self.assets();
        real_folder(&assets)?;
        real_folder(&self.skins())?;
        let indexes = assets.join("indexes");
        delete(&indexes)?;
        fs::create_dir(&indexes)?;
        create_link(index, &indexes.join(format!("{index_id}.json")))?;

        let own_objects = assets.join("objects");
        delete(&own_objects)?;
        create_link(objects, &own_objects)
    }
}

#[cfg(all(test, unix))]
mod test_folder {
    use std::{fs, os::unix::fs::symlink, path::PathBuf};

    use tempfile::TempDir;

    use super::GameFolder;
    use crate::ForbError;

    /// Shared assets and an instance next to them.
    fn setup() -> (TempDir, PathBuf, PathBuf, GameFolder) {
        let root = tempfile::tempdir().unwrap();
        let index = root.path().join("shared/indexes/aa.json");
        let objects = root.path().join("shared/objects");
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        fs::create_dir_all(&objects).unwrap();
        fs::write(&index, "index").unwrap();
        fs::write(objects.join("sound"), "sound").unwrap();
        let folder = GameFolder::new(root.path().join("instances/test"));
        fs::create_dir_all(root.path().join("instances/test")).unwrap();
        (root, index, objects, folder)
    }

    #[test]
    fn links_the_shared_assets() {
        let (_root, index, objects, folder) = setup();
        drop(folder.lock().unwrap());
        folder.prepare("30", &index, &objects).unwrap();

        let read = |path: &str| fs::read_to_string(folder.assets().join(path)).unwrap();
        assert_eq!(read("indexes/30.json"), "index");
        assert_eq!(read("objects/sound"), "sound");
    }

    #[test]
    fn keeps_what_the_player_needs() {
        let (_root, index, objects, folder) = setup();
        drop(folder.lock().unwrap());
        folder.prepare("30", &index, &objects).unwrap();
        fs::write(folder.minecraft().join("options.txt"), "fov").unwrap();
        fs::write(folder.skins().join("skin"), "skin").unwrap();
        fs::write(folder.natives().join("old.dylib"), "old").unwrap();
        fs::write(folder.temp().join("old"), "old").unwrap();

        folder.prepare("31", &index, &objects).unwrap();
        assert!(folder.minecraft().join("options.txt").is_file());
        assert!(folder.skins().join("skin").is_file());
        assert!(!folder.natives().join("old.dylib").exists());
        assert!(!folder.temp().join("old").exists());
        assert!(!folder.assets().join("indexes/30.json").exists());
        assert!(objects.join("sound").is_file());
    }

    /// The game can replace its folders with links to anywhere.
    #[test]
    fn planted_links_are_not_followed() {
        let (root, index, objects, folder) = setup();
        let outside = root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("precious"), "text").unwrap();
        for planted in [
            folder.minecraft(),
            folder.home(),
            folder.natives(),
            folder.temp(),
            folder.assets(),
        ] {
            symlink(&outside, planted).unwrap();
        }

        folder.prepare("30", &index, &objects).unwrap();
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        assert!(!folder.minecraft().is_symlink() && !folder.assets().is_symlink());
    }

    #[test]
    fn one_game_at_a_time() {
        let (_root, _, _, folder) = setup();
        let first = folder.lock().unwrap();
        let error = folder.lock().unwrap_err();
        assert!(matches!(&error, ForbError::InstanceInUse(name) if name == "test"));

        first.unlock().unwrap();
        folder.while_unused(|| Ok(())).unwrap();
        folder.while_unused(|| Ok(())).unwrap();
    }

    #[test]
    fn a_missing_folder_is_not_created() {
        let root = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(root.path().join("gone"));
        assert!(matches!(folder.lock().unwrap_err(), ForbError::Io(_)));
        assert!(!root.path().join("gone").exists());
    }

    #[test]
    fn copies_what_the_player_needs() {
        let (root, index, objects, folder) = setup();
        folder.prepare("30", &index, &objects).unwrap();
        folder.while_unused(|| Ok(())).unwrap();
        let world = folder.minecraft().join("saves/world");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), "level").unwrap();
        fs::write(folder.config(), "config").unwrap();
        fs::write(root.path().join("instances/test/notes.md"), "notes").unwrap();
        symlink("world", folder.minecraft().join("saves/link")).unwrap();

        let copy = root.path().join("copy");
        folder.copy_to(&copy, crate::CopyParts::default()).unwrap();
        let mut names: Vec<_> = fs::read_dir(&copy)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["home", "minecraft", "notes.md"]);

        let saves = copy.join("minecraft/saves");
        assert_eq!(
            fs::read_to_string(saves.join("world/level.dat")).unwrap(),
            "level"
        );
        assert_eq!(
            fs::read_link(saves.join("link")).unwrap(),
            PathBuf::from("world")
        );
    }
}
