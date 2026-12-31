//! What a project needs in addition.

use std::collections::{HashSet, VecDeque};

use tracing::warn;

use super::{
    super::{ContentFile, Need, Platform, ProjectKey, ProjectKind, Release, record::ContentRecord},
    newest,
};
use crate::{Forb, ForbResult, Instance};

/// What an instance needs in addition.
pub(crate) struct Needed<'a> {
    instance: &'a Instance,
    record: &'a ContentRecord,
    /// Projects that are already taken care of.
    pub(crate) seen: HashSet<ProjectKey>,
    pub(in crate::platform) files: Vec<ContentFile>,
    /// Projects that the instance already has, maybe switched off.
    pub(super) used: Vec<ProjectKey>,
}

impl<'a> Needed<'a> {
    /// Starts with nothing needed.
    pub(in crate::platform) fn new(instance: &'a Instance, record: &'a ContentRecord) -> Self {
        Self {
            instance,
            record,
            seen: HashSet::new(),
            files: Vec::new(),
            used: Vec::new(),
        }
    }

    /// Whether nothing is left to do for a project that's needed, noting it as used if the instance
    /// has it.
    fn has(&mut self, project: &ProjectKey) -> bool {
        if self.seen.contains(project) {
            return true;
        }
        let is_there = self.record.has(project);
        if is_there {
            self.used.push(project.clone());
        }
        is_there
    }
}

impl Forb {
    /// The best release of a project that something of `kind` needs.
    async fn needed_release(
        &self,
        platform: Platform,
        kind: ProjectKind,
        project: &str,
        instance: &Instance,
    ) -> ForbResult<Option<Release>> {
        // Resource packs and shaders can need mods too.
        if instance.loader.is_some() {
            let mods = self
                .fitting(platform, ProjectKind::Mod, project, instance)
                .await?;
            if kind == ProjectKind::Mod || !mods.is_empty() {
                return Ok(newest(mods));
            }
        }
        Ok(newest(
            self.fitting(platform, kind, project, instance).await?,
        ))
    }

    /// Adds everything in `needs` to `to`, and what that needs in turn.
    pub(in crate::platform) async fn add_needs(
        &self,
        to: &mut Needed<'_>,
        kind: ProjectKind,
        needs: Vec<Need>,
    ) -> ForbResult<()> {
        let mut needs = VecDeque::from(needs);
        while let Some(need) = needs.pop_front() {
            let Need {
                platform,
                project,
                version,
            } = need;
            let key = project.clone().map(|it| (platform, it));
            if key.is_some_and(|it| to.has(&it)) {
                continue;
            }

            let found = match (version, project) {
                (Some(version), _) => self.release(platform, &version, kind).await?,
                (None, Some(project)) => {
                    self.needed_release(platform, kind, &project, to.instance)
                        .await?
                }
                (None, None) => None,
            };
            let Some(found) = found else {
                // Some mods list things that only another mod loader needs.
                warn!("leaving out something that a mod needs, since nothing fits");
                continue;
            };

            // Some only name a version and not its project.
            if let Some(origin) = &found.file.origin {
                if to.has(&origin.key()) {
                    continue;
                }
                to.seen.insert(origin.key());
            }
            to.files.push(found.file);
            needs.extend(found.needs);
        }
        Ok(())
    }
}
