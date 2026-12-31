//! Files that Minecraft loads: mods and packs, on or off.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{ForbResult, if_there::IfThere};

/// What a mod's file ends with while it's switched off.
const OFF: &str = ".disabled";

/// Where the file at `path` is while it's switched off.
pub(crate) fn off_path(path: &str) -> String {
    format!("{path}{OFF}")
}

/// Where the file at `path` is while it's switched on.
pub(crate) fn on_path(path: &str) -> &str {
    path.strip_suffix(OFF).unwrap_or(path)
}

/// The file of a mod, or of a pack that's a zip.
pub(crate) struct Jar {
    pub(crate) path: PathBuf,
    /// Its name while it's switched on.
    pub(crate) file: String,
    pub(crate) on: bool,
}

impl Jar {
    /// Its path in the `minecraft` folder while it's switched on.
    pub(crate) fn key(&self) -> String {
        let name = |path: Option<&Path>| {
            let name = path.and_then(Path::file_name).unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let folder = name(self.path.parent());
        if folder == "datapacks" {
            // Those are in the folder of a world.
            let world = name(self.path.ancestors().nth(2));
            return format!("saves/{world}/{folder}/{}", self.file);
        }
        format!("{folder}/{}", self.file)
    }
}

/// How many mods are switched on in a `minecraft` folder, blocking.
pub(crate) fn count_mods(minecraft: &Path) -> usize {
    let jars = jars(&minecraft.join("mods")).unwrap_or_default();
    jars.iter().filter(|it| it.on).count()
}

/// Every mod in `folder`, on or off, blocking.
pub(crate) fn jars(folder: &Path) -> ForbResult<Vec<Jar>> {
    files(folder, ".jar")
}

/// Every pack in `folder` that's a zip, on or off, blocking.
pub(crate) fn zips(folder: &Path) -> ForbResult<Vec<Jar>> {
    files(folder, ".zip")
}

/// The files in `folder` that end with `ending`, also those that are switched off, blocking.
pub(super) fn files(folder: &Path, ending: &str) -> ForbResult<Vec<Jar>> {
    let jars = entries(folder)?.into_iter().filter_map(|(path, name)| {
        let file = on_path(&name);
        // An unpacked one is a folder.
        (file.ends_with(ending) && !path.is_dir()).then(|| Jar {
            on: file == name,
            file: file.to_owned(),
            path,
        })
    });
    Ok(jars.collect())
}

/// Switches the file at `path` in a `minecraft` folder on or off, if that's possible,
/// blocking.
pub(crate) fn switch(minecraft: &Path, path: &str, on: bool) -> io::Result<()> {
    let (as_on, as_off) = (minecraft.join(path), minecraft.join(off_path(path)));
    let (from, to) = if on { (as_off, as_on) } else { (as_on, as_off) };
    // Someone else switched it already, or there are two copies.
    if to.exists() || !from.exists() {
        return Ok(());
    }
    fs::rename(from, to)
}

/// The path and name of everything visible in `folder`, or nothing if it's missing, blocking.
pub(super) fn entries(folder: &Path) -> ForbResult<Vec<(PathBuf, String)>> {
    let mut visible = Vec::new();
    for entry in fs::read_dir(folder).if_there()?.into_iter().flatten() {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') {
            visible.push((entry.path(), name));
        }
    }
    Ok(visible)
}
