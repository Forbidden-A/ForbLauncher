//! What the player decides about single mods.

use std::collections::HashSet;
use tracing::info;

use super::super::{InstalledProject, Platform, Project, ProjectKey, ProjectKind};
use crate::{
    Forb, ForbResult, InstanceId, ModProblem, content::jars, counted::counted, instance::name,
};

impl Forb {
    /// Lets updates leave the mod at `path` in the `minecraft` folder alone, or not
    /// anymore.
    pub async fn lock_file(&self, id: &InstanceId, path: &str, locked: bool) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        let state = if locked { "keeps" } else { "updates" };
        info!("'{id}' {state} '{path}' from now on");
        let path = path.to_owned();
        self.change_record(&folder, move |_, _, record| {
            if locked {
                record.locked.insert(path);
            } else {
                record.locked.remove(&path);
            }
            Ok(())
        })
        .await
    }

    /// Puts the mods at `paths` in the `minecraft` folder into a group of the player, or
    /// takes them out of theirs.
    pub async fn group_mods(
        &self,
        id: &InstanceId,
        paths: Vec<String>,
        group: Option<&str>,
    ) -> ForbResult<()> {
        let group = group.map(name::checked).transpose()?.map(str::to_owned);
        info!(
            "changing the group of {} in '{id}'",
            counted(paths.len(), "mod")
        );
        let folder = self.find_instance(id).await?.game_folder();
        self.change_record(&folder, move |forb, folder, record| {
            for jar in jars(&folder.minecraft().join("mods"))? {
                if !paths.contains(&jar.key()) {
                    continue;
                }
                let info = forb.inner.mods.info(&jar)?;
                let key = info.identity(&jar.file).to_owned();
                match &group {
                    Some(group) => record.groups.insert(key, group.clone()),
                    None => record.groups.remove(&key),
                };
            }
            Ok(())
        })
        .await
    }

    /// The projects that the instance's mods need, and that it doesn't have.
    pub async fn missing_projects(&self, id: &InstanceId) -> ForbResult<Vec<Project>> {
        let content = self.instance_content(id).await?;
        let files = self.installed_files(id).await?;
        let mut wanted = HashSet::new();
        for it in &content.mods {
            let missing = it.problems.iter().filter_map(|problem| match problem {
                ModProblem::Missing(id) => Some(id),
                _ => None,
            });
            let missing: Vec<_> = missing.collect();
            if missing.is_empty() {
                continue;
            }
            let origin = files.get(&it.path());
            let needs = match origin {
                Some(origin) => self.needs_of(origin).await?,
                None => Vec::new(),
            };
            if needs.is_empty() {
                // Many projects are named like the ID of their mod.
                let names = missing.into_iter().map(|it| it.replace('_', "-"));
                wanted.extend(names.map(|it| (Platform::Modrinth, it)));
            }
            wanted.extend(needs);
        }

        let there = self.installed_projects(id).await?;
        let is_there = |project: &ProjectKey| there.iter().any(|it| it.key() == *project);
        let wanted = wanted.into_iter().filter(|it| !is_there(it));
        let mut found = self.projects_of(wanted).await?;
        found.retain(|it| !is_there(&it.key()));
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found.dedup_by(|a, b| a.name == b.name);
        Ok(found)
    }

    /// The projects that a release needs.
    async fn needs_of(&self, origin: &InstalledProject) -> ForbResult<Vec<ProjectKey>> {
        // A missing key shouldn't hide what Modrinth knows.
        if origin.platform == Platform::CurseForge && !self.has_curseforge_key() {
            return Ok(Vec::new());
        }
        let release = self.release(origin.platform, &origin.version, ProjectKind::Mod);
        let needs = release.await?.map(|it| it.needs).unwrap_or_default();
        Ok(needs
            .into_iter()
            .filter_map(|it| Some((it.platform, it.project?)))
            .collect())
    }
}
