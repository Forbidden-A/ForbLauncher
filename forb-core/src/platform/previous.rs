//! What an instance had before its modpack changed, to go back to it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::{
    Forb, ForbError, ForbResult, Instance, InstanceId, Loader, LoaderKind,
    game::{GameFolder, copy_with_links},
    if_there::IfThere,
    instance::config::with_version,
    metadata::parse_json,
};

const PREVIOUS_VERSION: u32 = 1;
/// The file that says what the version from before was.
const ABOUT: &str = "previous.json";
/// What belongs to the player, whichever version the modpack has.
pub(super) const STAYS: [&str; 8] = [
    "backups",
    "command_history.txt",
    "crash-reports",
    "logs",
    "saves",
    "screenshots",
    "usercache.json",
    "usernamecache.json",
];

/// What the player goes on changing while playing, so that going back leaves it alone.
const PLAYED_WITH: [&str; 8] = [
    "XaeroWaypoints",
    "XaeroWorldMap",
    "journeymap",
    "options.txt",
    "optionsof.txt",
    "optionsshaders.txt",
    "schematics",
    "xaero",
];

/// Whether going back means the older or the newer version of the modpack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PreviousPack {
    Older,
    /// The player went back to the older one already.
    Newer,
}

/// `previous.json`, next to the files.
#[derive(Debug, Serialize, Deserialize)]
struct About {
    version: u32,
    is: PreviousPack,
    version_id: String,
    /// The mod loader and its version.
    loader: Option<(String, String)>,
}

impl About {
    /// What `instance` plays right now.
    fn of(instance: &Instance, is: PreviousPack) -> Self {
        let loader = instance.loader.as_ref();
        Self {
            version: PREVIOUS_VERSION,
            is,
            version_id: instance.version_id.clone(),
            loader: loader.map(|it| (it.kind.id().to_owned(), it.version.clone())),
        }
    }

    /// Reads what was saved, blocking.
    fn load(folder: &GameFolder) -> ForbResult<Self> {
        parse_json(&folder.previous().join(ABOUT))
    }

    /// The mod loader from before, if there was one.
    fn loader(&self) -> ForbResult<Option<Loader>> {
        let Some((kind, version)) = &self.loader else {
            return Ok(None);
        };
        let unknown = || ForbError::UnsupportedLoader(kind.clone());
        let kind = LoaderKind::from_id(kind).ok_or_else(unknown)?;
        let version = version.clone();
        Ok(Some(Loader { kind, version }))
    }
}

/// What `Forb::undo_pack_update` would do, or `None` if there's nothing to go back to,
/// blocking.
pub(crate) fn previous_pack(folder: &GameFolder) -> Option<PreviousPack> {
    About::load(folder).ok().map(|it| it.is)
}

/// The names of everything in `minecraft` that a modpack can have, without links to a preset,
/// blocking.
fn pack_parts(minecraft: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(minecraft)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let stays = STAYS.iter().chain(&PLAYED_WITH).any(|it| *it == name);
        if !entry.file_type()?.is_symlink() && !stays {
            names.push(name);
        }
    }
    Ok(names)
}

/// Makes a new folder next to the previous version, blocking.
fn staged(folder: &GameFolder) -> ForbResult<tempfile::TempDir> {
    let previous = folder.previous();
    let staged = tempfile::Builder::new()
        .prefix(".previous.")
        .tempdir_in(previous.parent().unwrap_or(&previous))?;
    fs::create_dir(staged.path().join("minecraft"))?;
    Ok(staged)
}

/// Writes `previous.json` into the folder `to`, blocking.
fn write_about(about: &About, to: &Path) -> ForbResult<()> {
    Ok(fs::write(
        to.join(ABOUT),
        serde_json::to_vec_pretty(about)?,
    )?)
}

/// Makes the folder `staged` the previous version, blocking.
fn make_previous(folder: &GameFolder, staged: &Path) -> ForbResult<()> {
    fs::remove_dir_all(folder.previous()).if_there()?;
    Ok(fs::rename(staged, folder.previous())?)
}

/// What was moved from where, to put it back if something fails.
#[derive(Debug, Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    /// Moves something and remembers it, blocking.
    fn rename(&mut self, from: PathBuf, to: PathBuf) -> io::Result<()> {
        fs::rename(&from, &to)?;
        self.0.push((from, to));
        Ok(())
    }

    /// Moves everything back, the last one first, blocking.
    fn undo(self) {
        for (from, to) in self.0.into_iter().rev() {
            if let Err(error) = fs::rename(&to, &from) {
                warn!("'{}' stays in '{}': {error}", from.display(), to.display());
            }
        }
    }
}

/// Copies what an instance has before its modpack changes, as clones where the disk
/// supports them, blocking.
pub(super) fn keep(folder: &GameFolder, instance: &Instance) -> ForbResult<()> {
    let staged = staged(folder)?;
    let minecraft = folder.minecraft();
    for name in pack_parts(&minecraft)? {
        let (from, to) = (
            minecraft.join(&name),
            staged.path().join("minecraft").join(&name),
        );
        if from.is_dir() {
            copy_with_links(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    if folder.content().is_file() {
        fs::copy(folder.content(), staged.path().join("content.json"))?;
    }
    write_about(&About::of(instance, PreviousPack::Older), staged.path())?;
    make_previous(folder, &staged.keep())
}

/// Puts the previous version in the place of the current one, which `now` describes, or
/// changes nothing if that fails, blocking.
fn swap(folder: &GameFolder, now: &About) -> ForbResult<()> {
    // It has the player's files soon and must not delete itself.
    let staged = staged(folder)?.keep();
    let mut moves = Moves::default();
    if let Err(error) = exchange(folder, now, &staged, &mut moves) {
        moves.undo();
        if fs::remove_dir(staged.join("minecraft")).is_ok() {
            fs::remove_dir_all(staged)?;
        }
        return Err(error);
    }
    make_previous(folder, &staged)
}

/// Swaps the instance's files with the ones from before, blocking.
fn exchange(folder: &GameFolder, now: &About, staged: &Path, moves: &mut Moves) -> ForbResult<()> {
    let (minecraft, previous) = (folder.minecraft(), folder.previous());
    write_about(now, staged)?;
    for name in pack_parts(&minecraft)? {
        moves.rename(minecraft.join(&name), staged.join("minecraft").join(&name))?;
    }
    let content = folder.content();
    if content.is_file() {
        moves.rename(content.clone(), staged.join("content.json"))?;
    }

    for entry in fs::read_dir(previous.join("minecraft"))? {
        let entry = entry?;
        let to = minecraft.join(entry.file_name());
        // A preset can have taken the place of a folder.
        if !to.exists() {
            moves.rename(entry.path(), to)?;
        }
    }
    let old_content = previous.join("content.json");
    if old_content.is_file() {
        moves.rename(old_content, content)?;
    }
    Ok(())
}

/// Goes back to the files from before without keeping the current ones, blocking.
fn go_back(folder: &GameFolder, instance: &Instance) -> ForbResult<()> {
    swap(folder, &About::of(instance, PreviousPack::Newer))?;
    Ok(fs::remove_dir_all(folder.previous())?)
}

/// Takes back a change of the modpack that failed, or warns if that fails too, where `before` is
/// the instance without the change, blocking.
pub(super) fn take_back(folder: &GameFolder, before: &Instance) {
    if let Err(error) = go_back(folder, before) {
        warn!("can't take the change back: {error}");
    }
}

impl Forb {
    /// Goes back to what the instance had before its modpack changed, or forward again,
    /// leaving worlds as they are now.
    pub async fn undo_pack_update(&self, id: &InstanceId) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        let _lock = self.acquire_path_lock(folder.content()).await;
        let before = blocking::unblock({
            let (folder, instance) = (folder.clone(), instance.clone());
            move || {
                folder.while_unused(|| {
                    let before = About::load(&folder)?;
                    let loader = before.loader()?;
                    let is = match before.is {
                        PreviousPack::Older => PreviousPack::Newer,
                        PreviousPack::Newer => PreviousPack::Older,
                    };
                    swap(&folder, &About::of(&instance, is))?;
                    Ok((before.version_id, loader))
                })
            }
        });
        let (version_id, loader) = before.await?;
        self.change_config(id, |text| with_version(text, &version_id, loader.as_ref()))
            .await?;
        info!("'{}' has its previous files again", instance.name);
        Ok(())
    }
}

#[cfg(test)]
mod test_previous {
    use crate::testing::forb;
    use std::{fs, path::Path};

    use futures::executor::block_on;

    use super::{PreviousPack, go_back, keep, previous_pack, with_version};
    use crate::{GameSettings, Loader, LoaderKind};

    #[test]
    fn goes_back_and_forth() {
        let (_root, forb) = forb();
        let loader = |version: &str| Loader {
            kind: LoaderKind::Fabric,
            version: version.into(),
        };
        let settings = GameSettings::default();
        let old = loader("0.1");
        let instance =
            forb.add_filled_instance("Mine", "1.21.1", Some(&old), &settings, |folder| {
                let to = &folder.minecraft();
                fs::create_dir_all(to.join("mods"))?;
                fs::create_dir_all(to.join("saves/World"))?;
                fs::write(to.join("mods/old.jar"), "old")?;
                Ok(fs::write(to.with_file_name("content.json"), "old")?)
            });
        let instance = block_on(instance).unwrap();
        let folder = instance.game_folder();
        let minecraft = folder.minecraft();
        let update = |minecraft: &Path| {
            fs::remove_file(minecraft.join("mods/old.jar")).unwrap();
            fs::write(minecraft.join("mods/new.jar"), "new").unwrap();
            fs::write(minecraft.join("saves/World/played"), "").unwrap();
            fs::write(folder.content(), "new").unwrap();
        };
        let has = |name: &str| minecraft.join("mods").join(name).exists();
        assert_eq!(previous_pack(&folder), None);

        // An update that fails leaves nothing behind.
        keep(&folder, &instance).unwrap();
        fs::remove_file(minecraft.join("mods/old.jar")).unwrap();
        go_back(&folder, &instance).unwrap();
        assert!(has("old.jar"));
        assert_eq!(previous_pack(&folder), None);

        keep(&folder, &instance).unwrap();
        update(&minecraft);
        let new = loader("0.2");
        let change = |text: &str| with_version(text, "26.1.2", Some(&new));
        block_on(forb.change_config(&instance.id, change)).unwrap();
        assert_eq!(previous_pack(&folder), Some(PreviousPack::Older));

        for (is, version_id, loader, file) in [
            (PreviousPack::Newer, "1.21.1", &old, "old.jar"),
            (PreviousPack::Older, "26.1.2", &new, "new.jar"),
        ] {
            block_on(forb.undo_pack_update(&instance.id)).unwrap();
            let now = block_on(forb.find_instance(&instance.id)).unwrap();
            assert_eq!(
                (&*now.version_id, now.loader.as_ref()),
                (version_id, Some(loader))
            );
            assert_eq!(now.previous_pack, Some(is));
            assert!(has(file));
            assert_ne!(has("old.jar"), has("new.jar"));
            let content = fs::read_to_string(folder.content()).unwrap();
            assert_eq!(format!("{content}.jar"), file);
            assert!(minecraft.join("saves/World/played").exists());
        }
    }

    #[test]
    fn a_failed_swap_changes_nothing() {
        let (_root, forb) = forb();
        let settings = GameSettings::default();
        let instance = forb.add_filled_instance("Mine", "1.21.1", None, &settings, |folder| {
            let to = &folder.minecraft();
            fs::create_dir_all(to.join("mods"))?;
            fs::write(to.join("mods/a.jar"), "a")?;
            Ok(fs::write(to.with_file_name("content.json"), "a")?)
        });
        let instance = block_on(instance).unwrap();
        let folder = instance.game_folder();
        keep(&folder, &instance).unwrap();
        fs::remove_dir_all(folder.previous().join("minecraft")).unwrap();

        assert!(block_on(forb.undo_pack_update(&instance.id)).is_err());
        assert!(folder.minecraft().join("mods/a.jar").exists());
        assert_eq!(fs::read_to_string(folder.content()).unwrap(), "a");
        let left = fs::read_dir(&instance.path)
            .unwrap()
            .flatten()
            .filter(|it| it.file_name().to_string_lossy().starts_with('.'));
        assert_eq!(left.count(), 0);
    }
}
