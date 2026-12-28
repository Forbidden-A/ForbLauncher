//! Where files that Forb didn't install are from.

use std::{fs, path::PathBuf, time::SystemTime};

use tracing::warn;

use super::{
    super::record::ContentRecord,
    place::{load, placed_files},
};
use crate::{Forb, ForbResult, download::sha1_of, game::GameFolder, lock::lock};

/// A mod that Forb didn't install.
struct UnknownMod {
    /// Where it is right now.
    file: PathBuf,
    /// Its path in the `minecraft` folder while it's switched on.
    path: String,
    sha1: String,
    changed_at: SystemTime,
}

impl Forb {
    /// What's known about the instance's files, asking Modrinth about new ones.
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
        let origins = match self.modrinth_origins(&hashes).await {
            Ok(origins) => origins,
            // Offline, for example, where their mod IDs still prevent copies.
            Err(error) => {
                warn!("can't look up mods on Modrinth: {error}");
                return Ok(record);
            }
        };

        self.change_record(folder, move |forb, _, record| {
            for jar in unknown {
                if let Some(origin) = origins.get(&jar.sha1) {
                    record.files.insert(jar.path, origin.clone());
                } else {
                    let nobodys = &forb.inner.platforms.unknown_mods;
                    lock(nobodys).insert(jar.file, jar.changed_at);
                }
            }
            Ok(record.clone())
        })
        .await
    }

    /// Mods that aren't in `record`, without the ones that Modrinth doesn't know, blocking.
    fn unknown_mods(
        &self,
        folder: &GameFolder,
        record: &ContentRecord,
    ) -> ForbResult<Vec<UnknownMod>> {
        let mut unknown = Vec::new();
        for jar in placed_files(&folder.minecraft())? {
            let path = jar.key();
            let changed_at = fs::metadata(&jar.path)?.modified()?;
            let nobodys = lock(&self.inner.platforms.unknown_mods);
            let is_nobodys = nobodys.get(&jar.path) == Some(&changed_at);
            drop(nobodys);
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
