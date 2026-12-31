//! What's in an instance: mods, packs, worlds, screenshots and servers.

use std::{
    collections::HashMap,
    fs, mem,
    path::{Path, PathBuf},
    time::SystemTime,
};

use rayon::prelude::*;

use crate::{
    Forb, ForbResult, InstalledProject, Instance, InstanceId,
    platform::{AddedPack, KnownContent, known_content},
};
use files::entries;

pub(crate) use cache::{JarCache, ModCache};
pub(crate) use files::{Jar, count_mods, jars, off_path, on_path, switch, zips};
pub use logs::{LogFile, LogKind};
pub(crate) use mod_info::ModInfo;
pub use mod_view::{ModLine, ModSort, ModView, ShownMods};
pub(crate) use packs::free_path;
pub use packs::{AddedFiles, FileKind, Pack, WhereTo};
pub use places::LastPlace;
pub(crate) use places::next_note;
pub(crate) use problem_search::problem_search;
pub use problem_search::{BadMod, ProblemSearch};
pub use problems::ModProblem;
pub(crate) use screenshots::list as screenshots_in;
pub use screenshots::{ScreenshotSort, arrange_screenshots};
pub(crate) use servers::{DEFAULT_PORT, host_and_port};
pub use servers::{Server, ServerStatus};
pub use suspect::NamedMod;
pub(crate) use suspect::{Suspects, mod_naming};
pub use worlds::{GameMode, World, WorldBackup};
pub(crate) use worlds::{LEVEL, back_up_all};

mod cache;
mod files;
mod logs;
mod mod_info;
mod mod_view;
mod nbt;
mod packs;
mod places;
mod problem_search;
mod problems;
mod range;
mod screenshots;
mod servers;
mod suspect;
#[cfg(test)]
mod test_content;
mod worlds;

/// A mod in an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mod {
    /// The name of its file while it's switched on, which a copy that's switched off
    /// can share.
    pub file: String,
    /// What its makers call it, or the file's name if they don't say.
    pub name: String,
    pub version: Option<String>,
    pub on: bool,
    /// What other mods call it.
    pub id: Option<String>,
    pub description: Option<String>,
    /// Where Forb or the player got it from, if that's known.
    pub origin: Option<InstalledProject>,
    /// Whether updates leave it alone.
    pub locked: bool,
    /// The modpack that brought it, if that was added to the instance.
    pub pack: Option<String>,
    /// Whether it belongs to the modpack that the instance was made from.
    pub is_from_modpack: bool,
    /// What the player keeps it together with.
    pub group: Option<String>,
    pub problems: Vec<ModProblem>,
    /// The names of the instance's mods that it doesn't work without.
    pub needs: Vec<String>,
    /// The names of the mods that don't work without it.
    pub needed_by: Vec<String>,
    pub changed_at: SystemTime,
    pub size: u64,
}

/// A picture that the player took in the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub path: PathBuf,
    pub taken_at: SystemTime,
}

/// What the player has in an instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstanceContent {
    /// Sorted by name.
    pub mods: Vec<Mod>,
    /// The one played last comes first.
    pub worlds: Vec<World>,
    pub resource_packs: Vec<Pack>,
    pub shaders: Vec<Pack>,
    /// Newest first.
    pub screenshots: Vec<Screenshot>,
    /// How many files the last update replaced, if it can be undone.
    pub last_update: Option<usize>,
    /// The modpack that the instance was made from.
    pub modpack: Option<InstalledProject>,
    /// Whether Forb knows which mods the player added.
    pub knows_own_mods: bool,
    /// Modpacks that were added later.
    pub added_packs: Vec<AddedPack>,
    /// Whether the game can start right in one of the worlds.
    pub starts_in_worlds: bool,
}

impl Mod {
    /// Its path in the `minecraft` folder while it's switched on.
    pub fn path(&self) -> String {
        format!("mods/{}", self.file)
    }
}

impl InstanceContent {
    /// The mods that don't work without the one in `file`, also through others.
    pub fn needing(&self, file: &str) -> Vec<&Mod> {
        let mut needing: Vec<&Mod> = Vec::new();
        let mut unchecked: Vec<_> = self.mods.iter().filter(|it| it.file == file).collect();
        while let Some(needed) = unchecked.pop() {
            let direct = self.mods.iter();
            for one in direct.filter(|it| needed.needed_by.contains(&it.name)) {
                if one.file != file && needing.iter().all(|it| it.file != one.file) {
                    needing.push(one);
                    unchecked.push(one);
                }
            }
        }
        needing
    }
}

impl Forb {
    /// Looks at what's in the instance right now.
    pub async fn instance_content(&self, id: &InstanceId) -> ForbResult<InstanceContent> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        let forb = self.clone();
        blocking::unblock(move || {
            let minecraft = folder.minecraft();
            let known = known_content(&folder);
            Ok(InstanceContent {
                mods: mods(&minecraft.join("mods"), &forb.inner.mods, &instance, &known)?,
                worlds: worlds::list(&minecraft)?,
                resource_packs: packs::list(&minecraft, FileKind::ResourcePack)?,
                shaders: packs::list(&minecraft, FileKind::Shader)?,
                screenshots: screenshots::list(&minecraft)?,
                last_update: known.last_update,
                knows_own_mods: known.pack_mods.is_some() || !known.added_packs.is_empty(),
                modpack: known.modpack,
                added_packs: known.added_packs,
                starts_in_worlds: places::starts_in_worlds(&forb.inner.dir, &instance.version_id),
            })
        })
        .await
    }

    /// The bytes of the pictures of the mods in `files`, by `Mod::file`, without those that have
    /// none.
    pub async fn mod_icons(
        &self,
        id: &InstanceId,
        files: Vec<String>,
    ) -> ForbResult<HashMap<String, Vec<u8>>> {
        let folder = self.find_instance(id).await?.game_folder();
        let forb = self.clone();
        blocking::unblock(move || {
            let mut icons = HashMap::new();
            for jar in jars(&folder.minecraft().join("mods"))? {
                if files.contains(&jar.file)
                    && let Some(icon) = forb.inner.mods.info(&jar)?.read_icon(&jar.path)
                {
                    icons.insert(jar.file, icon);
                }
            }
            Ok(icons)
        })
        .await
    }

    /// The settings files that are called like the mod with this ID, e.g., "a-client.toml".
    pub async fn mod_settings_files(
        &self,
        id: &InstanceId,
        mod_id: &str,
    ) -> ForbResult<Vec<PathBuf>> {
        let config = self
            .find_instance(id)
            .await?
            .minecraft_folder()
            .join("config");
        // Many write it in another way.
        let plain = |text: &str| text.to_lowercase().replace(['-', '_', ' '], "");
        let wanted = plain(mod_id);
        blocking::unblock(move || {
            let mut files = Vec::new();
            for (path, name) in entries(&config)? {
                let stem = plain(name.split('.').next().unwrap_or(&name));
                let is_its = stem == wanted
                    || stem.strip_prefix(&wanted).is_some_and(|rest| {
                        ["client", "common", "server", "options", "config"].contains(&rest)
                    });
                if is_its {
                    files.push(path);
                }
            }
            files.sort();
            Ok(files)
        })
        .await
    }
}

/// What every mod in the folder `mods` says about itself for the instance's mod loader, blocking.
fn read_mods(
    folder: &Path,
    cache: &ModCache,
    instance: &Instance,
) -> ForbResult<Vec<(Jar, ModInfo)>> {
    let jars = jars(folder)?.into_par_iter();
    let mods = jars.map(|jar| {
        let info = cache.info(&jar)?.on_loader(instance.loader_kind());
        Ok((jar, info))
    });
    mods.collect()
}

/// Every mod in the folder `mods` with its problems, links and groups, sorted by name, blocking.
fn mods(
    folder: &Path,
    cache: &ModCache,
    instance: &Instance,
    known: &KnownContent,
) -> ForbResult<Vec<Mod>> {
    let read = read_mods(folder, cache, instance)?;
    let problems = problems::find(&read, &instance.version_id, instance.loader.as_ref());
    let mut links = problems::links(&read);

    let mut mods = Vec::new();
    for (index, ((jar, info), problems)) in read.into_iter().zip(problems).enumerate() {
        let problems::ModLinks { needs, needed_by } = mem::take(&mut links[index]);
        let metadata = fs::metadata(&jar.path)?;
        let path = jar.key();
        let pack = known.added_packs.iter().find(|it| it.files.contains(&path));
        let key = info.identity(&jar.file);
        let group = known.groups.get(key).cloned();
        let pack_mods = known.pack_mods.as_ref();
        let is_from_modpack = pack_mods.is_some_and(|it| it.contains(key));
        mods.push(Mod {
            name: shown_name(&jar, &info),
            version: info.version,
            id: info.id,
            description: info.description.filter(|it| !it.trim().is_empty()),
            origin: known.files.get(&path).cloned(),
            locked: known.locked.contains(&path),
            pack: pack.map(|it| it.name.clone()),
            is_from_modpack,
            group,
            problems,
            needs,
            needed_by,
            changed_at: metadata.modified()?,
            size: metadata.len(),
            file: jar.file,
            on: jar.on,
        });
    }

    mods.sort_by_cached_key(|it| (it.name.to_lowercase(), it.file.clone()));
    Ok(mods)
}

/// What the makers of a mod call it, or its file's name if they don't say.
fn shown_name(jar: &Jar, info: &ModInfo) -> String {
    let stem = || jar.file.trim_end_matches(".jar").to_owned();
    info.name.clone().unwrap_or_else(stem)
}

#[cfg(test)]
mod test_packs;
#[cfg(test)]
mod test_worlds;
