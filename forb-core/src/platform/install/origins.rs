//! Where files that Forb didn't install are from.

use std::{collections::HashMap, fs, path::PathBuf, time::SystemTime};

use futures::join;
use tracing::warn;

use super::{
    super::{
        InstalledProject, Platform,
        record::{ContentRecord, Twin},
    },
    place::{load, placed_files},
};
use crate::{Forb, ForbResult, InstanceId, download::sha1_of, game::GameFolder, lock::lock};

/// A mod that Forb didn't install.
struct UnknownMod {
    /// Where it is right now.
    file: PathBuf,
    /// Its path in the `minecraft` folder while it's switched on.
    path: String,
    sha1: String,
    changed_at: SystemTime,
}

/// A file that Forb only knows from one platform.
struct OnOnePlatform {
    origin: InstalledProject,
    file: PathBuf,
    sha1: String,
}

impl Forb {
    /// What's known about the instance's files, asking Modrinth about new ones, and then
    /// CurseForge if there's a key.
    pub(in crate::platform) async fn content_record(
        &self,
        folder: &GameFolder,
    ) -> ForbResult<ContentRecord> {
        let read = blocking::unblock({
            let (forb, folder) = (self.clone(), folder.clone());
            move || {
                let record = load(&folder);
                let unknown = forb.unknown_mods(&folder, &record)?;
                ForbResult::Ok((record, unknown))
            }
        });
        let (record, unknown) = read.await?;
        if unknown.is_empty() {
            return Ok(record);
        }

        let hashes: Vec<_> = unknown.iter().map(|it| it.sha1.clone()).collect();
        let mut origins = match self.modrinth_origins(&hashes).await {
            Ok(origins) => origins,
            // Offline, for example, where their mod IDs still prevent copies.
            Err(error) => {
                warn!("can't look up mods on Modrinth: {error}");
                return Ok(record);
            }
        };

        let unfound = unknown.iter().filter(|it| !origins.contains_key(&it.sha1));
        let unfound = unfound.map(|it| it.file.clone()).collect();
        let curseforge = self.curseforge_origins(unfound).await;
        let asked_both = curseforge.is_ok();
        match curseforge {
            Ok(found) => origins.extend(found),
            Err(error) => warn!("can't look up mods on CurseForge: {error}"),
        }

        self.change_record(folder, move |forb, _, record| {
            for jar in unknown {
                if let Some(origin) = origins.get(&jar.sha1) {
                    record.files.insert(jar.path, origin.clone());
                } else if asked_both {
                    let unknown_mods = &forb.inner.platforms.unknown_mods;
                    lock(unknown_mods).insert(jar.file, jar.changed_at);
                }
            }
            Ok(record.clone())
        })
        .await
    }

    /// Looks up what the instance's files are on the platform that they aren't from,
    /// returning everything that it has on both.
    pub async fn find_twins(&self, id: &InstanceId) -> ForbResult<Vec<InstalledProject>> {
        let folder = self.find_instance(id).await?.game_folder();
        let record = self.content_record(&folder).await?;
        let read = blocking::unblock({
            let (forb, folder) = (self.clone(), folder.clone());
            move || forb.without_twin(&folder, &record)
        });
        let (modrinth, curseforge): (Vec<_>, Vec<_>) = read
            .await?
            .into_iter()
            .partition(|it| it.origin.platform == Platform::Modrinth);

        let files = modrinth.iter().map(|it| it.file.clone()).collect();
        let hashes: Vec<_> = curseforge.iter().map(|it| it.sha1.clone()).collect();
        let on_modrinth = async {
            if hashes.is_empty() {
                return Ok(HashMap::new());
            }
            self.modrinth_origins(&hashes).await
        };
        let (on_curseforge, on_modrinth) = join!(self.curseforge_origins(files), on_modrinth);
        let mut twins = Vec::new();
        for (files, found) in [(modrinth, on_curseforge), (curseforge, on_modrinth)] {
            let found = match found {
                Ok(found) => found,
                Err(error) => {
                    warn!("can't look for the same files elsewhere: {error}");
                    continue;
                }
            };
            for OnOnePlatform { origin, sha1, .. } in files {
                if let Some(other) = found.get(&sha1).cloned() {
                    twins.push(Twin { origin, other });
                } else {
                    lock(&self.inner.platforms.without_twin).insert(origin);
                }
            }
        }
        if !twins.is_empty() {
            self.change_record(&folder, |_, _, record| {
                record.twins.retain(|it| !twins.contains(it));
                record.twins.extend(twins);
                Ok(())
            })
            .await?;
        }
        self.installed_projects(id).await
    }

    /// Files that could be on another platform too, without the ones that aren't, blocking.
    fn without_twin(
        &self,
        folder: &GameFolder,
        record: &ContentRecord,
    ) -> ForbResult<Vec<OnOnePlatform>> {
        let has_key = self.has_curseforge_key();
        let mut found = Vec::new();
        for jar in placed_files(&folder.minecraft())? {
            let Some(origin) = record.files.get(&jar.key()) else {
                continue;
            };
            let can_ask = origin.platform == Platform::CurseForge || has_key;
            let is_done = record.twin_of(origin).is_some()
                || lock(&self.inner.platforms.without_twin).contains(origin);
            if can_ask && !is_done {
                found.push(OnOnePlatform {
                    origin: origin.clone(),
                    sha1: sha1_of(&jar.path)?,
                    file: jar.path,
                });
            }
        }
        Ok(found)
    }

    /// Mods that aren't in `record`, without the ones that nobody knows, blocking.
    fn unknown_mods(
        &self,
        folder: &GameFolder,
        record: &ContentRecord,
    ) -> ForbResult<Vec<UnknownMod>> {
        let mut unknown = Vec::new();
        for jar in placed_files(&folder.minecraft())? {
            let path = jar.key();
            let changed_at = fs::metadata(&jar.path)?.modified()?;
            let unknown_mods = lock(&self.inner.platforms.unknown_mods);
            let is_nobodys = unknown_mods.get(&jar.path) == Some(&changed_at);
            drop(unknown_mods);
            if !is_nobodys && !record.files.contains_key(&path) {
                unknown.push(UnknownMod {
                    sha1: sha1_of(&jar.path)?,
                    file: jar.path,
                    path,
                    changed_at,
                });
            }
        }
        Ok(unknown)
    }
}
