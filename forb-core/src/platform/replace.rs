//! Gives an instance the files that the same modpack has in another launcher.

use std::{
    collections::{BTreeSet, HashMap},
    fs, io,
    path::{Path, PathBuf},
};

use tracing::{info, warn};

use super::{
    modpack::mod_keys,
    previous::{self, STAYS},
    record::ContentRecord,
};
use crate::{
    Forb, ForbResult, Instance, Loader,
    content::{ModInfo, jars, off_path},
    game::{GameFolder, copy_with_links},
    if_there::IfThere,
    instance::config::with_version,
};

/// What the player changes while playing, which is only copied if it isn't there yet.
const OWN: [&str; 12] = [
    "XaeroWaypoints",
    "XaeroWorldMap",
    "journeymap",
    "options.txt",
    "optionsof.txt",
    "optionsshaders.txt",
    "resourcepacks",
    "schematics",
    "servers.dat",
    "servers.dat_old",
    "shaderpacks",
    "xaero",
];

/// Folders where the player's own mods have files too.
const CONFIGS: [&str; 2] = ["config", "defaultconfigs"];

/// The files of an instance in another launcher.
pub(crate) struct NewFiles {
    /// Its folder with the worlds and mods.
    pub(crate) minecraft: PathBuf,
    /// What's in there that isn't the game's, by name.
    pub(crate) left_out: Vec<String>,
    pub(crate) version_id: String,
    pub(crate) loader: Option<Loader>,
}

/// Copies a file or folder, blocking.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        copy_with_links(from, to)
    } else {
        fs::copy(from, to).map(drop)
    }
}

/// Deletes a file or folder if it's there, blocking.
fn remove(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path).if_there().map(drop)
    }
}

/// Copies what `from` has and `to` doesn't, only looking at the first level of a folder.
fn add_missing(from: &Path, to: &Path) -> io::Result<()> {
    if !to.exists() {
        return copy(from, to);
    }
    if !(from.is_dir() && to.is_dir()) {
        return Ok(());
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if !to.exists() {
            copy(&entry.path(), &to)?;
        }
    }
    Ok(())
}

/// Copies everything in `from`, leaving other files in `to`.
fn overlay(from: &Path, to: &Path) -> io::Result<()> {
    if !(from.is_dir() && to.is_dir()) {
        remove(to)?;
        return copy(from, to);
    }
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        overlay(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

/// Brings back mods from `old` that aren't in the modpack, switched off if nobody knows which
/// ones it had, blocking.
fn keep_own_mods(
    old: &Path,
    minecraft: &Path,
    pack_mods: Option<&BTreeSet<String>>,
) -> ForbResult<()> {
    let mods = minecraft.join("mods");
    if mods.is_symlink() {
        return Ok(());
    }
    let mut new = HashMap::new();
    for jar in jars(&mods)? {
        let key = ModInfo::read(&jar.path).identity(&jar.file).to_owned();
        new.insert(key, jar);
    }
    for jar in jars(&old.join("mods"))? {
        let info = ModInfo::read(&jar.path);
        let key = info.identity(&jar.file);
        if let Some(new) = new.get(key) {
            if new.on && !jar.on {
                fs::rename(&new.path, mods.join(off_path(&new.file)))?;
            }
        } else if pack_mods.is_none_or(|it| !it.contains(key)) {
            let is_on = jar.on && pack_mods.is_some();
            let file = if is_on { jar.file } else { off_path(&jar.file) };
            let to = mods.join(file);
            if !to.exists() {
                fs::create_dir_all(&mods)?;
                fs::copy(&jar.path, to)?;
            }
        }
    }
    Ok(())
}

/// Remembers that every mod in a new instance is from its modpack, blocking.
pub(crate) fn remember_mods(folder: &GameFolder) -> ForbResult<()> {
    let record = ContentRecord {
        pack_mods: Some(mod_keys(&folder.minecraft(), |_| true)?),
        ..ContentRecord::default()
    };
    Ok(fs::write(folder.content(), record.into_json()?)?)
}

/// Puts the new files into `minecraft`, blocking.
fn replace(minecraft: &Path, new: &NewFiles) -> ForbResult<()> {
    let mods = minecraft.join("mods");
    if !mods.is_symlink() {
        remove(&mods)?;
    }
    for entry in fs::read_dir(&new.minecraft)? {
        let entry = entry?;
        let (from, name) = (entry.path(), entry.file_name());
        let is_one = |names: &[&str]| names.iter().any(|it| name == *it);
        let to = minecraft.join(&name);
        // A link leads to the files of a preset, which other instances use too.
        let is_skipped = new.left_out.iter().any(|it| name == it.as_str())
            || is_one(&STAYS)
            || to.is_symlink()
            || !from.exists();
        if is_skipped {
            continue;
        }
        if is_one(&OWN) {
            add_missing(&from, &to)?;
        } else if is_one(&CONFIGS) {
            overlay(&from, &to)?;
        } else {
            remove(&to)?;
            copy(&from, &to)?;
        }
    }
    Ok(())
}

impl Forb {
    /// Replaces the modpack and version of an instance, keeping the files from before to go
    /// back to.
    pub(crate) async fn replace_files(&self, instance: &Instance, new: NewFiles) -> ForbResult<()> {
        let folder = instance.game_folder();
        let settings = self.merged_settings(&instance.id).await?;
        self.prepare(&new.version_id, new.loader.as_ref(), &settings)
            .await?;
        self.back_up_before_changes(&folder).await?;

        let (version_id, loader) = (new.version_id.clone(), new.loader.clone());
        let before = instance.clone();
        self.change_record(&folder, move |_, folder: &GameFolder, record| {
            let minecraft = folder.minecraft();
            let mods = folder.while_unused(|| {
                previous::keep(folder, &before)?;
                let replaced = replace(&minecraft, &new).and_then(|()| {
                    let mods = mod_keys(&minecraft, |_| true)?;
                    let old = folder.previous().join("minecraft");
                    keep_own_mods(&old, &minecraft, record.pack_mods.as_ref())?;
                    Ok(mods)
                });
                replaced.inspect_err(|_| {
                    if let Err(error) = previous::go_back(folder, &before) {
                        warn!("can't take the change back: {error}");
                    }
                })
            })?;
            record.pack = None;
            record.pack_mods = Some(mods);
            record.undos.clear();
            record.added_packs.clear();
            record.forget_missing(&minecraft);
            Ok(())
        })
        .await?;
        self.change_config(&instance.id, |text| {
            with_version(text, &version_id, loader.as_ref())
        })
        .await?;
        info!("replaced the files of '{}'", instance.name);
        Ok(())
    }
}

#[cfg(test)]
mod test_replace {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::{NewFiles, keep_own_mods, replace};

    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    #[test]
    fn keeps_what_the_player_has() {
        let (ours, theirs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(
            ours.path(),
            &[
                ("mods/old.jar", "old"),
                ("config/a.toml", "old"),
                ("config/own.toml", "ours"),
                ("saves/World/level.dat", "ours"),
                ("options.txt", "ours"),
                ("resourcepacks/own.zip", "ours"),
                ("notes/own.txt", "ours"),
            ],
        );
        write(
            theirs.path(),
            &[
                ("mods/new.jar", "new"),
                ("config/a.toml", "new"),
                ("saves/World/level.dat", "theirs"),
                ("options.txt", "theirs"),
                ("resourcepacks/pack.zip", "new"),
                ("kubejs/script.js", "new"),
                ("launcher.json", "new"),
            ],
        );
        let new = NewFiles {
            minecraft: theirs.path().into(),
            left_out: vec!["launcher.json".into()],
            version_id: "26.1.2".into(),
            loader: None,
        };
        replace(ours.path(), &new).unwrap();
        for (path, text) in [
            ("mods/new.jar", "new"),
            ("config/a.toml", "new"),
            ("config/own.toml", "ours"),
            ("saves/World/level.dat", "ours"),
            ("options.txt", "ours"),
            ("resourcepacks/own.zip", "ours"),
            ("resourcepacks/pack.zip", "new"),
            ("notes/own.txt", "ours"),
            ("kubejs/script.js", "new"),
        ] {
            assert_eq!(
                fs::read_to_string(ours.path().join(path)).unwrap(),
                text,
                "{path}"
            );
        }
        for path in ["mods/old.jar", "launcher.json"] {
            assert!(!ours.path().join(path).exists(), "{path}");
        }
    }

    #[test]
    fn keeps_mods_that_the_player_added() {
        let names = |folder: &Path| {
            let files = fs::read_dir(folder.join("mods")).unwrap();
            let names = files.map(|it| it.unwrap().file_name().into_string().unwrap());
            names.collect::<BTreeSet<_>>()
        };
        let old = tempfile::tempdir().unwrap();
        // "a.jar" was a part of the modpack, and "same.jar" still is.
        let mods = ["mods/a.jar", "mods/own.jar", "mods/same.jar.disabled"];
        write(old.path(), &mods.map(|it| (it, "old")));
        let pack: BTreeSet<_> = ["a.jar".into(), "same.jar".into()].into();
        for (known, expected) in [
            (
                Some(&pack),
                ["b.jar", "own.jar", "same.jar.disabled"].as_slice(),
            ),
            (
                None,
                &[
                    "a.jar.disabled",
                    "b.jar",
                    "own.jar.disabled",
                    "same.jar.disabled",
                ],
            ),
        ] {
            let new = tempfile::tempdir().unwrap();
            write(
                new.path(),
                &["mods/b.jar", "mods/same.jar"].map(|it| (it, "new")),
            );
            keep_own_mods(old.path(), new.path(), known).unwrap();
            let expected: BTreeSet<_> = expected.iter().map(|it| (*it).to_owned()).collect();
            assert_eq!(names(new.path()), expected);
        }
    }
}
