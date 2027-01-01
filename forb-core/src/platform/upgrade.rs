//! Whether mods are ready for another version, and what else could go with them.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use futures::join;

use super::{
    InstalledProject, Platform, Project, ProjectKey, known_content,
    update::{Known, present_mods},
};
use crate::{
    Forb, ForbResult, InstanceId, LoaderKind,
    content::{Mod, ModInfo},
};

/// Whether a mod has a version for another version of Minecraft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ready {
    Yes,
    /// Only a beta or an alpha.
    OnlyTest,
    No,
}

/// How many of an instance's mods are there for another version of Minecraft.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Readiness {
    pub ready: usize,
    /// The names of the ones that only have a beta or an alpha.
    pub only_test: Vec<String>,
    /// The names of the ones that aren't there yet.
    pub waiting: Vec<String>,
    /// How many are from an unknown place and can't be checked.
    pub unknown: usize,
}

impl Readiness {
    /// How many mods there are.
    pub fn count(&self) -> usize {
        self.ready + self.only_test.len() + self.waiting.len() + self.unknown
    }
}

/// A project that mods work better with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggested {
    pub project: Project,
    /// The names of the mods that say so.
    pub by: Vec<String>,
}

/// Where to support the makers of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportLinks {
    pub project: Project,
    /// How long the instances with it were played.
    pub played: Duration,
    pub links: Vec<String>,
}

impl Forb {
    /// Looks how many of an instance's mods that are switched on are there for another
    /// version of Minecraft.
    pub async fn readiness(
        &self,
        id: &InstanceId,
        version_id: &str,
        loader: LoaderKind,
    ) -> ForbResult<Readiness> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        let record = self.content_record(&folder).await?;
        let mods = blocking::unblock(move || {
            let mods = present_mods(&folder, &record)?.into_iter();
            let mods = mods.filter_map(|found| {
                let file = found.path.strip_prefix("mods/").filter(|_| found.on)?;
                let name = ModInfo::read(&folder.minecraft().join(&found.path)).name;
                let name = name.unwrap_or_else(|| file.trim_end_matches(".jar").to_owned());
                Some((name, found))
            });
            ForbResult::Ok(mods.collect::<Vec<_>>())
        })
        .await?;

        let origins = Known::of(mods.iter().map(|(_, it)| it));
        let numbers = origins.numbers();
        let (known, curseforge) = join!(
            self.modrinth_ready(&origins.sha1, version_id, loader),
            self.curseforge_ready(&numbers, version_id, loader),
        );
        let mut known = known?;
        known.extend(origins.by_hash(&curseforge));

        let mut readiness = Readiness::default();
        for (name, it) in mods {
            match known.get(&it.sha1) {
                Some(Ready::Yes) => readiness.ready += 1,
                Some(Ready::OnlyTest) => readiness.only_test.push(name),
                Some(Ready::No) => readiness.waiting.push(name),
                None => readiness.unknown += 1,
            }
        }
        readiness.waiting.sort_by_key(|it| it.to_lowercase());
        readiness.only_test.sort_by_key(|it| it.to_lowercase());
        Ok(readiness)
    }

    /// Projects that the instance's mods work better with, and that it doesn't have, the
    /// most suggested ones first.
    pub async fn suggested_projects(&self, id: &InstanceId) -> ForbResult<Vec<Suggested>> {
        let instance = self.find_instance(id).await?;
        let Some(loader) = instance.loader_kind() else {
            return Ok(Vec::new());
        };
        let content = self.instance_content(id).await?;
        let files = self.installed_files(id).await?;
        let installed = self.installed_projects(id).await?;
        let there: HashSet<_> = installed.iter().map(InstalledProject::key).collect();
        let mut by = self.optional_projects(&content.mods, &files).await?;
        by.retain(|project, _| !there.contains(project));
        let ids = |platform: Platform| {
            let ids = by.keys().filter(|(it, _)| *it == platform);
            ids.map(|(_, id)| id.clone()).collect::<Vec<_>>()
        };
        let (modrinth, curseforge) = (ids(Platform::Modrinth), ids(Platform::CurseForge));
        let (fitting, others) = join!(
            self.modrinth_fitting(&modrinth, &instance.version_id, loader),
            self.curseforge_fitting(&curseforge, &instance.version_id, loader),
        );
        let mut fitting = fitting?;
        // Both can have the same one.
        for it in others {
            if fitting.iter().all(|known| known.name != it.name) {
                fitting.push(it);
            }
        }
        // One from somewhere else is there under its name.
        let fitting = fitting
            .into_iter()
            .filter(|it| content.mods.iter().all(|known| known.name != it.name));
        let mut found: Vec<_> = fitting
            .map(|project| Suggested {
                by: by.remove(&project.key()).unwrap_or_default(),
                project,
            })
            .collect();
        for it in &mut found {
            it.by.sort_by_key(|it| it.to_lowercase());
            it.by.dedup();
        }
        found.sort_by_key(|it| (Reverse(it.by.len()), it.project.name.to_lowercase()));
        Ok(found)
    }

    /// The projects that the `mods` that are switched on work better with, by the names of those
    /// mods, where `files` say where the mods are from.
    async fn optional_projects(
        &self,
        mods: &[Mod],
        files: &HashMap<String, InstalledProject>,
    ) -> ForbResult<BTreeMap<ProjectKey, Vec<String>>> {
        let mut names = HashMap::new();
        let (mut versions, mut numbers) = (Vec::new(), Vec::new());
        for it in mods.iter().filter(|it| it.on) {
            if let Some(origin) = files.get(&it.path()) {
                names.insert(origin.key(), it.name.as_str());
                let versions = match origin.platform {
                    Platform::Modrinth => &mut versions,
                    Platform::CurseForge => &mut numbers,
                };
                versions.push(origin.version.clone());
            }
        }

        let (modrinth, curseforge) = join!(
            self.modrinth_optional(&versions),
            self.curseforge_optional(&numbers),
        );
        let optional = [
            (Platform::Modrinth, modrinth?),
            (Platform::CurseForge, curseforge),
        ];
        let mut by: BTreeMap<ProjectKey, Vec<String>> = BTreeMap::new();
        for (platform, optional) in optional {
            for (project, optional) in optional {
                if let Some(name) = names.get(&(platform, project)) {
                    let suggesting = by.entry((platform, optional)).or_default();
                    suggesting.push((*name).to_owned());
                }
            }
        }
        Ok(by)
    }

    /// Where to support the makers of what's from Modrinth in every instance, the most
    /// played ones first.
    pub async fn support_links(&self) -> ForbResult<Vec<SupportLinks>> {
        let mut folders = Vec::new();
        for instance in self.instances().instances {
            folders.push((instance.time_played, instance.game_folder()));
        }
        let played = blocking::unblock(move || {
            let mut played: HashMap<String, Duration> = HashMap::new();
            for (time, folder) in folders {
                let known = known_content(&folder);
                let origins = known.files.into_values().chain(known.modpack);
                // CurseForge doesn't say where to give money.
                let origins = origins.filter(|it| it.platform == Platform::Modrinth);
                let projects: HashSet<_> = origins.map(|it| it.project).collect();
                for project in projects {
                    *played.entry(project).or_default() += time;
                }
            }
            played
        })
        .await;

        let ids: Vec<_> = played.keys().cloned().collect();
        let mut found: Vec<_> = self
            .modrinth_support(&ids)
            .await?
            .into_iter()
            .filter(|(_, links)| !links.is_empty())
            .map(|(project, links)| SupportLinks {
                played: played.get(&project.id).copied().unwrap_or_default(),
                project,
                links,
            })
            .collect();
        found.sort_by_key(|it| (Reverse(it.played), it.project.name.to_lowercase()));
        Ok(found)
    }
}
