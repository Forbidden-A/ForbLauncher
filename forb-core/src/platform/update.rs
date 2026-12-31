//! Newer versions of an instance's mods and packs: finding, installing and undoing them.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::Path,
};

use futures::{join, try_join};
use tracing::{debug, info};

use super::{
    ContentFile, InstalledProject, Newer, Platform, ProjectKind, ProjectVersion, Release,
    install::{
        Needed, add, copy_safe, delete, delete_both, mod_id, mod_ids, placed_data_packs,
        placed_files,
    },
    record::{AddedPack, ContentRecord, Replaced, Undo, world_of},
};
use crate::{
    Channel, Dir, Forb, ForbResult, InstanceId, LoaderKind, TaskKind,
    content::{Jar, off_path},
    counted::counted,
    dir::inside,
    download::sha1_of,
    game::GameFolder,
    options::keep_using,
};

/// How many updates can be undone, one after the other.
const MAX_UNDOS: usize = 10;

/// A newer version of a mod in an instance.
#[derive(Debug, Clone)]
pub struct Update {
    /// The path of the file in the `minecraft` folder while it's switched on.
    pub path: String,
    pub installed: InstalledProject,
    release: Release,
}

impl Update {
    /// The version that the update brings.
    pub fn version(&self) -> &ProjectVersion {
        &self.release.version
    }
}

/// What a search for updates found.
#[derive(Debug, Clone, Default)]
pub struct FoundUpdates {
    pub updates: Vec<Update>,
    /// Betas for stable mods, newer than the ones in `updates`, which can have the same
    /// mod.
    pub betas: Vec<Update>,
    /// Without data packs, which are often made by the player.
    pub unknown: Vec<Unchecked>,
}

/// A file that no platform said anything about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unchecked {
    /// Its path in the `minecraft` folder while it's switched on.
    pub path: String,
    /// Where it's from, if that's known.
    pub origin: Option<InstalledProject>,
}

impl FoundUpdates {
    /// Adds what a platform said about the file `present`, or that nobody knows it.
    fn add(&mut self, present: PresentMod, newer: Option<Newer>) {
        let world = world_of(&present.path);
        let (Some(Newer { update, beta }), Some(installed)) = (newer, present.origin.clone())
        else {
            if world.is_none() {
                self.unknown.push(Unchecked {
                    path: present.path,
                    origin: present.origin,
                });
            }
            return;
        };
        // Some platforms list the same file under several versions.
        let is_new = |it: &Release| {
            let project = it.file.origin.as_ref().map(InstalledProject::key);
            it.file.sha1 != present.sha1 && project == Some(installed.key())
        };
        let kind = ProjectKind::of(&present.path);
        let update_to = |mut release: Release| {
            release.file.path = match world {
                Some(world) => format!("saves/{world}/datapacks/{}", release.file.name()),
                None => kind.path_of(release.file.name()),
            };
            Update {
                path: present.path.clone(),
                installed: installed.clone(),
                release,
            }
        };
        self.updates.extend(update.filter(is_new).map(update_to));
        self.betas.extend(beta.filter(is_new).map(update_to));
    }

    /// `update` with the updates of everything it needs, which are only betas if it needs
    /// exactly those.
    pub fn with_needs(&self, update: &Update) -> Vec<Update> {
        let mut found = vec![update];
        let mut index = 0;
        while let Some(next) = found.get(index).copied() {
            for need in &next.release.needs {
                let is_exact = |it: &&Update| need.version.as_ref() == Some(&it.version().id);
                let is_it = |it: &&Update| {
                    let installed = &it.installed;
                    need.platform == installed.platform
                        && need.project.as_ref() == Some(&installed.project)
                };
                let needed = self
                    .updates
                    .iter()
                    .chain(&self.betas)
                    .find(is_exact)
                    .or_else(|| self.updates.iter().find(is_it));
                let is_new = |it: &&Update| found.iter().all(|known| known.path != it.path);
                if let Some(needed) = needed.filter(is_new) {
                    found.push(needed);
                }
            }
            index += 1;
        }
        found.into_iter().cloned().collect()
    }
}

/// A mod that's in an instance right now.
pub(super) struct PresentMod {
    pub(super) path: String,
    pub(super) sha1: String,
    pub(super) on: bool,
    origin: Option<InstalledProject>,
}

/// Mods by how their platforms look them up.
pub(super) struct Known {
    /// The hashes of the ones that Modrinth could know.
    pub(super) sha1: Vec<String>,
    /// The hashes and file numbers of the ones from CurseForge.
    curseforge: Vec<(String, String)>,
}

impl Known {
    /// Sorts mods by the platform that has to be asked about them.
    pub(super) fn of<'a>(mods: impl IntoIterator<Item = &'a PresentMod>) -> Self {
        let (mut sha1, mut curseforge) = (Vec::new(), Vec::new());
        for it in mods {
            match &it.origin {
                Some(origin) if origin.platform == Platform::CurseForge => {
                    curseforge.push((it.sha1.clone(), origin.version.clone()));
                }
                _ => sha1.push(it.sha1.clone()),
            }
        }
        Self { sha1, curseforge }
    }

    /// The numbers of files on CurseForge.
    pub(super) fn numbers(&self) -> Vec<String> {
        self.curseforge.iter().map(|(_, it)| it.clone()).collect()
    }

    /// What was found by the numbers of files, by their hashes.
    pub(super) fn by_hash<T: Clone>(&self, found: &HashMap<String, T>) -> Vec<(String, T)> {
        let found = self
            .curseforge
            .iter()
            .filter_map(|(sha1, number)| Some((sha1.clone(), found.get(number)?.clone())));
        found.collect()
    }
}

impl Forb {
    /// Looks for newer versions of an instance's mods and packs, also of the ones that are
    /// switched off.
    pub async fn find_updates(&self, id: &InstanceId) -> ForbResult<FoundUpdates> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        let record = self.content_record(&folder).await?;
        let (mods, record) =
            blocking::unblock(move || ForbResult::Ok((present_mods(&folder, &record)?, record)))
                .await?;

        let version_id = &instance.version_id;
        let (data_packs, others): (Vec<_>, Vec<_>) = mods
            .iter()
            .filter(|it| it.origin.is_some())
            .partition(|it| world_of(&it.path).is_some());
        let (loader, channel) = (instance.loader_kind(), instance.channel);
        let (newer, newer_packs) = try_join!(
            self.newer(&others, version_id, loader, channel),
            self.newer(&data_packs, version_id, None, channel),
        )?;

        let mut found = FoundUpdates::default();
        for present in mods {
            if record.locked.contains(&present.path) {
                continue;
            }
            let newer = if world_of(&present.path).is_some() {
                &newer_packs
            } else {
                &newer
            };
            // Several worlds can have the same data pack.
            let newer = newer.get(&present.sha1).cloned();
            found.add(present, newer);
        }
        let count = counted(found.updates.len(), "update");
        debug!("found {count} for '{}'", instance.name);
        Ok(found)
    }

    /// Newer releases that fit, by the SHA-1 hash of each of `mods` that a platform knows.
    async fn newer(
        &self,
        mods: &[&PresentMod],
        version_id: &str,
        // What mods are for, or `None` for data packs.
        loader: Option<LoaderKind>,
        channel: Channel,
    ) -> ForbResult<HashMap<String, Newer>> {
        let known = Known::of(mods.iter().copied());
        let modrinth = self.modrinth_updates(&known.sha1, version_id, loader, channel);
        let files = known.numbers();
        let curseforge = self.curseforge_updates(&files, version_id, loader, channel);
        let (newer, curseforge) = join!(modrinth, curseforge);
        let mut newer = newer?;
        newer.extend(known.by_hash(&curseforge));
        Ok(newer)
    }

    /// Replaces mods with newer versions that stay off if they were, adding what those
    /// need, until `undo_update`.
    pub async fn install_updates(&self, id: &InstanceId, updates: Vec<Update>) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        let task = self.start_task(TaskKind::UpdateMods {
            instance_id: id.clone(),
            count: updates.len(),
        });

        let record = self.content_record(&folder).await?;
        let mut needed = Needed::new(&instance, &record);
        for update in &updates {
            let needs = update.release.needs.clone();
            let kind = ProjectKind::of(&update.path);
            self.add_needs(&mut needed, kind, needs).await?;
        }
        let needed = needed.files;
        let files = updates.iter().map(|it| &it.release.file);
        self.download(&task, files.chain(&needed)).await?;
        self.back_up_before_changes(&folder).await?;

        let count = updates.len();
        let put_in = |forb: &Self, folder: &GameFolder, record: &mut ContentRecord| {
            replace(forb, folder, record, updates, needed)
        };
        self.change_record(&folder, put_in).await?;
        task.finish();
        info!("updated {} in '{}'", counted(count, "file"), instance.name);
        Ok(())
    }

    /// Puts the versions back that the last update replaced, if there was one.
    pub async fn undo_update(&self, id: &InstanceId) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        self.change_record(&folder, |forb, folder, record| {
            undo(&forb.inner.dir, folder, record)
        })
        .await?;
        info!("undid the last update of '{}'", instance.name);
        Ok(())
    }
}

/// What Forb remembers about an instance's files.
pub(crate) struct KnownContent {
    pub(crate) files: BTreeMap<String, InstalledProject>,
    pub(crate) locked: BTreeSet<String>,
    pub(crate) added_packs: Vec<AddedPack>,
    pub(crate) modpack: Option<InstalledProject>,
    /// How many files the last update replaced, if it can be undone.
    pub(crate) last_update: Option<usize>,
    pub(crate) groups: BTreeMap<String, String>,
    pub(crate) pack_mods: Option<BTreeSet<String>>,
}

/// Reads what Forb remembers about an instance's files, blocking.
pub(crate) fn known_content(folder: &GameFolder) -> KnownContent {
    let record = ContentRecord::load(&folder.content());
    KnownContent {
        last_update: record.undos.last().map(|it| it.replaced.len()),
        files: record.files,
        locked: record.locked,
        added_packs: record.added_packs,
        modpack: record.pack,
        groups: record.groups,
        pack_mods: record.pack_mods,
    }
}

/// Everything in a `minecraft` folder that can have updates, blocking.
fn every_file(minecraft: &Path) -> ForbResult<Vec<Jar>> {
    let mut files = placed_files(minecraft)?;
    files.extend(placed_data_packs(minecraft)?);
    Ok(files)
}

/// Every mod with its hash and where it's from, blocking.
pub(super) fn present_mods(
    folder: &GameFolder,
    record: &ContentRecord,
) -> ForbResult<Vec<PresentMod>> {
    let mods = every_file(&folder.minecraft())?.into_iter().map(|jar| {
        Ok(PresentMod {
            sha1: sha1_of(&jar.path)?,
            on: jar.on,
            origin: record.files.get(&jar.key()).cloned(),
            path: jar.key(),
        })
    });
    mods.collect()
}

/// Puts new versions in the place of old ones, and adds what they need, blocking.
fn replace(
    forb: &Forb,
    folder: &GameFolder,
    record: &mut ContentRecord,
    updates: Vec<Update>,
    needed: Vec<ContentFile>,
) -> ForbResult<()> {
    let dir = &forb.inner.dir;
    let minecraft = folder.minecraft();
    let mods = every_file(&minecraft)?;
    let ids = mod_ids(&forb.inner.mods, &mods)?;
    let mut undo = Undo::default();
    let mut old = Vec::new();

    for Update { path, release, .. } in updates {
        let mut new = release.file;
        // The player could have removed it in the meantime.
        let (Some(jar), Some(origin)) = (file_at(&mods, &path), record.files.remove(&path)) else {
            continue;
        };
        undo.replaced.push(Replaced {
            path: path.clone(),
            sha1: keep_in_store(dir, &jar.path)?,
            origin,
            by: new.path.clone(),
        });
        keep_using(&minecraft, &path, &new.path)?;
        record.follow(&path, &new.path);
        if new.path != path {
            old.push(&jar.path);
        }
        new.off = !jar.on;
        add(dir, &minecraft, record, new)?;
    }

    for file in needed {
        if mod_id(dir, &file)?.is_none_or(|id| !ids.contains_key(&id)) {
            undo.added.push(file.path.clone());
            add(dir, &minecraft, record, file)?;
        }
    }

    // Last, in case copying fails.
    for path in old {
        delete(path)?;
    }
    if !undo.replaced.is_empty() {
        record.undos.push(undo);
        let too_many = record.undos.len().saturating_sub(MAX_UNDOS);
        record.undos.drain(..too_many);
    }
    Ok(())
}

/// Takes the last update back, blocking.
fn undo(dir: &Dir, folder: &GameFolder, record: &mut ContentRecord) -> ForbResult<()> {
    let Some(undo) = record.undos.pop() else {
        return Ok(());
    };
    let minecraft = folder.minecraft();
    // Fails before anything changes if a file isn't there anymore.
    for old in &undo.replaced {
        fs::metadata(dir.store_file(&old.sha1)?)?;
    }

    let mods = every_file(&minecraft)?;
    let mut unwanted: HashSet<String> = undo.added.into_iter().collect();
    for old in &undo.replaced {
        let new = mods.iter().find(|it| it.key() == old.by);
        let path = if new.is_some_and(|it| !it.on) {
            off_path(&old.path)
        } else {
            old.path.clone()
        };
        copy_safe(&dir.store_file(&old.sha1)?, &inside(&minecraft, &path)?)?;
        keep_using(&minecraft, &old.by, &old.path)?;
        record.follow(&old.by, &old.path);
        unwanted.insert(old.by.clone());
    }
    for old in undo.replaced {
        unwanted.remove(&old.path);
        record.files.remove(&old.by);
        record.files.insert(old.path, old.origin);
    }

    for path in unwanted {
        record.files.remove(&path);
        delete_both(&minecraft, &path)?;
    }
    Ok(())
}

/// The file at `path` in the `minecraft` folder, the one that's switched on if there are two.
fn file_at<'a>(mods: &'a [Jar], path: &str) -> Option<&'a Jar> {
    let found = mods.iter().filter(|it| it.key() == path);
    found.max_by_key(|it| it.on)
}

/// Makes sure that the store has a copy of `file`, and returns its name there, blocking.
fn keep_in_store(dir: &Dir, file: &Path) -> ForbResult<String> {
    let sha1 = sha1_of(file)?;
    let stored = dir.store_file(&sha1)?;
    if !stored.exists() {
        copy_safe(file, &stored)?;
    }
    Ok(sha1)
}
