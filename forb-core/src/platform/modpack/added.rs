//! Packs that were added to an instance.

use std::path::Path;

use tracing::info;

use super::{
    super::{AddedPack, InstalledProject, Project, install::delete_both, record::ContentRecord},
    change::join_in,
};
use crate::{Forb, ForbError, ForbResult, InstanceId, TaskKind, content::switch};

impl Forb {
    /// Adds a modpack to an instance that keeps its own mods, which win if both have one.
    pub async fn add_pack(
        &self,
        id: &InstanceId,
        project: &Project,
        version: &str,
    ) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        let task = self.start_task(TaskKind::InstallProject {
            name: project.name.clone(),
        });
        let origin = InstalledProject {
            platform: project.platform,
            project: project.id.clone(),
            version: version.into(),
        };
        let (contents, zip) = self.pack_contents(&task, &origin, &project.name).await?;
        let loader = contents.loader.as_ref().map(|it| it.kind);
        let same_loader = loader.is_none() || loader == instance.loader_kind();
        if contents.version_id != instance.version_id || !same_loader {
            return Err(ForbError::PackDoesntFit {
                version_id: contents.version_id,
                loader,
            });
        }
        let pack = self.ready_pack(&task, contents, zip).await?;
        // So its files are known, and none comes twice.
        self.content_record(&folder).await?;

        let name = project.name.clone();
        self.change_record(&folder, |forb, folder, record| {
            let new = join_in(
                &forb.inner.dir,
                &forb.inner.mods,
                &folder.minecraft(),
                record,
                pack,
            )?;
            // It has files already if it was added before.
            let before = record.added_packs.extract_if(.., |it| it.name == name);
            let mut files: Vec<_> = before.flat_map(|it| it.files).collect();
            files.retain(|it| !new.contains(it));
            files.extend(new);
            record.added_packs.push(AddedPack {
                name,
                origin: Some(origin),
                files,
                on: true,
            });
            Ok(())
        })
        .await?;
        task.finish();
        info!("added '{}' to '{}'", project.name, instance.name);
        Ok(())
    }

    /// Changes one of the packs that were added to an instance.
    async fn change_added_pack(
        &self,
        id: &InstanceId,
        name: &str,
        change: impl FnOnce(&Path, &mut ContentRecord, usize) -> ForbResult<()> + Send + 'static,
    ) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        self.ensure_no_search(&folder).await?;
        let name = name.to_owned();
        self.change_record(&folder, move |_, folder, record| {
            match record.added_packs.iter().position(|it| it.name == name) {
                Some(index) => change(&folder.minecraft(), record, index),
                None => Ok(()),
            }
        })
        .await
    }

    /// Switches all mods of a pack that was added on or off.
    pub async fn switch_added_pack(&self, id: &InstanceId, name: &str, on: bool) -> ForbResult<()> {
        let state = if on { "on" } else { "off" };
        info!("switching {state} the pack '{name}' in '{id}'");
        self.change_added_pack(id, name, move |minecraft, record, index| {
            let pack = &mut record.added_packs[index];
            pack.on = on;
            for path in pack.files.iter().filter(|it| it.ends_with(".jar")) {
                switch(minecraft, path, on)?;
            }
            Ok(())
        })
        .await
    }

    /// Takes a pack that was added out again, with its files.
    pub async fn remove_added_pack(&self, id: &InstanceId, name: &str) -> ForbResult<()> {
        self.change_added_pack(id, name, |minecraft, record, index| {
            let pack = record.added_packs.remove(index);
            for path in pack.files {
                delete_both(minecraft, &path)?;
                record.files.remove(&path);
            }
            Ok(())
        })
        .await?;
        info!("removed the pack '{name}' from '{id}'");
        Ok(())
    }
}
