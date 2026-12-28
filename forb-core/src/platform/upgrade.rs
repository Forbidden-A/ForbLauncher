//! Whether mods are ready for another version, and what else could go with them.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use super::{Project, known_content, update::present_mods};
use crate::{Forb, ForbResult, InstanceId, LoaderKind, content::ModInfo};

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
            let mods = mods.filter_map(|it| {
                let file = it.path.strip_prefix("mods/").filter(|_| it.on)?;
                let name = ModInfo::read(&folder.minecraft().join(&it.path)).name;
                let name = name.unwrap_or_else(|| file.trim_end_matches(".jar").to_owned());
                Some((name, it))
            });
            ForbResult::Ok(mods.collect::<Vec<_>>())
        })
        .await?;

        let sha1: Vec<_> = mods.iter().map(|(_, it)| it.sha1.clone()).collect();
        let known = self.modrinth_ready(&sha1, version_id, loader).await?;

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
        let there: HashSet<_> = files.values().map(|it| it.project.as_str()).collect();
        let mut names = HashMap::new();
        let mut versions = Vec::new();
        for it in content.mods.iter().filter(|it| it.on) {
            if let Some(origin) = files.get(&it.path()) {
                names.insert(origin.project.as_str(), it.name.as_str());
                versions.push(origin.version.clone());
            }
        }

        let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (project, optional) in self.modrinth_optional(&versions).await? {
            if !there.contains(optional.as_str())
                && let Some(name) = names.get(project.as_str())
            {
                by.entry(optional).or_default().push((*name).to_owned());
            }
        }
        let ids: Vec<_> = by.keys().cloned().collect();
        let fitting = self
            .modrinth_fitting(&ids, &instance.version_id, loader)
            .await?
            .into_iter();
        // One that didn't come from Modrinth is there under its name.
        let fitting = fitting.filter(|it| content.mods.iter().all(|known| known.name != it.name));
        let mut found: Vec<_> = fitting
            .map(|project| Suggested {
                by: by.remove(&project.id).unwrap_or_default(),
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
