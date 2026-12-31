//! Installing projects with everything that they need.

mod needs;
mod origins;
mod place;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use futures::{StreamExt, TryStreamExt, stream, try_join};
use tracing::{info, warn};

use super::{
    ContentFile, InstalledProject, Platform, Project, ProjectKind, Release, record::ContentRecord,
};
use crate::{
    Dir, Forb, ForbError, ForbResult, Instance, InstanceId, TaskKind, TaskPartKind,
    content::off_path,
    counted::counted,
    dir::{file_name, inside},
    download::RemoteFile,
    game::GameFolder,
    task::{TaskFile, TaskHandle},
};
use place::place;

pub(crate) use needs::Needed;
pub(crate) use place::{
    add, copy_safe, delete, delete_both, load, mod_id, mod_ids, placed_data_packs, placed_files,
};

impl ContentFile {
    /// The name of the file, without its folder.
    pub(super) fn name(&self) -> &str {
        file_name(&self.path)
    }

    /// Where the file comes from, and its place in the store.
    fn remote_file(&self, url: &str, dir: &Dir) -> ForbResult<RemoteFile> {
        Ok(RemoteFile {
            expected_hash: Some(self.hash.clone()),
            expected_size: Some(self.size),
            mirrors: self.mirrors.clone(),
            ..RemoteFile::new(self.name(), url, dir.store_file(&self.sha1)?)
        })
    }

    /// Where it goes in the `minecraft` folder.
    fn dest(&self, minecraft: &Path) -> ForbResult<PathBuf> {
        if self.off {
            inside(minecraft, &off_path(&self.path))
        } else {
            inside(minecraft, &self.path)
        }
    }
}

impl Forb {
    /// The projects in an instance, looking up mods that Forb didn't install itself, on both
    /// platforms if `find_twins` found that.
    pub async fn installed_projects(&self, id: &InstanceId) -> ForbResult<Vec<InstalledProject>> {
        let folder = self.find_instance(id).await?.game_folder();
        let record = self.content_record(&folder).await?;
        let twins = record.files.values().filter_map(|it| record.twin_of(it));
        Ok(record.files.values().chain(twins).cloned().collect())
    }

    /// Where the files of an instance are from, by their path in the `minecraft` folder.
    pub(crate) async fn installed_files(
        &self,
        id: &InstanceId,
    ) -> ForbResult<HashMap<String, InstalledProject>> {
        let folder = self.find_instance(id).await?.game_folder();
        let record = self.content_record(&folder).await?;
        Ok(record.files.into_iter().collect())
    }

    /// Installs a project with everything it needs in the newest version that works or in
    /// `version`, replacing an older one, and a data pack into the folder `world`.
    pub async fn install_project(
        &self,
        id: &InstanceId,
        project: &Project,
        version: Option<&str>,
        world: Option<&str>,
    ) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        let task = self.start_task(TaskKind::InstallProject {
            name: project.name.clone(),
        });

        let Project { kind, id, .. } = project;
        if *kind == ProjectKind::Mod && instance.loader.is_none() {
            return Err(ForbError::NoLoader);
        }
        let releases = self.fitting(project.platform, *kind, id, &instance).await?;
        let release = match version {
            Some(version) => releases.into_iter().find(|it| it.version.id == version),
            None => newest(releases),
        };
        let Some(mut release) = release else {
            return Err(ForbError::NothingFits(project.name.clone()));
        };
        if *kind == ProjectKind::DataPack {
            let world = world.ok_or(ForbError::NoWorld)?;
            release.file.path = format!("saves/{world}/datapacks/{}", release.file.name());
        }
        let record = self.content_record(&folder).await?;
        let mut needed = Needed::new(&instance, &record);
        needed.seen.insert(project.key());
        self.add_needs(&mut needed, *kind, release.needs).await?;
        self.install_files(&task, &folder, vec![release.file], needed)
            .await?;
        task.finish();
        info!("installed '{}' in '{}'", project.name, instance.name);
        Ok(())
    }

    /// Installs the missing ones of several projects with everything they need, as `name`,
    /// failing at the end if some don't fit.
    pub(crate) async fn install_projects(
        &self,
        id: &InstanceId,
        name: &str,
        projects: &[Project],
    ) -> ForbResult<()> {
        /// How many projects to ask about at once.
        const AT_ONCE: usize = 8;

        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        let task = self.start_task(TaskKind::InstallProject { name: name.into() });
        let record = self.content_record(&folder).await?;

        let mut asked = Vec::new();
        for project in projects {
            if !record.has(&project.key()) {
                asked.push(self.newest_for(project.clone(), &instance));
            }
        }
        let found: Vec<_> = stream::iter(asked).buffered(AT_ONCE).try_collect().await?;

        let mut needed = Needed::new(&instance, &record);
        let fitting = found.iter().filter(|(_, release)| release.is_some());
        needed.seen.extend(fitting.map(|(it, _)| it.key()));
        let (mut files, mut unfitting) = (Vec::new(), Vec::new());
        for (project, release) in found {
            let Some(release) = release else {
                unfitting.push(project.name);
                continue;
            };
            files.push(release.file);
            self.add_needs(&mut needed, project.kind, release.needs)
                .await?;
        }
        let count = files.len();
        self.install_files(&task, &folder, files, needed).await?;
        task.finish();
        info!(
            "installed {} in '{}'",
            counted(count, "project"),
            instance.name
        );
        if unfitting.is_empty() {
            Ok(())
        } else {
            Err(ForbError::SomeDontFit(unfitting))
        }
    }

    /// The best release of a project for an instance, if it has one.
    async fn newest_for(
        &self,
        project: Project,
        instance: &Instance,
    ) -> ForbResult<(Project, Option<Release>)> {
        let can_have = match project.kind {
            ProjectKind::Mod => instance.loader.is_some(),
            ProjectKind::ResourcePack | ProjectKind::Shader => true,
            // These need a world, or an instance of their own.
            ProjectKind::Modpack | ProjectKind::DataPack => false,
        };
        let releases = if can_have {
            self.fitting(project.platform, project.kind, &project.id, instance)
                .await?
        } else {
            Vec::new()
        };
        Ok((project, newest(releases)))
    }

    /// Downloads `files` and what they need, and puts them into an instance.
    async fn install_files(
        &self,
        task: &TaskHandle,
        folder: &GameFolder,
        files: Vec<ContentFile>,
        needed: Needed<'_>,
    ) -> ForbResult<()> {
        let Needed {
            files: needed,
            used,
            ..
        } = needed;
        self.download(task, needed.iter().chain(&files)).await?;

        let put_in = |forb: &Self, folder: &GameFolder, record: &mut ContentRecord| {
            place(forb, folder, record, files, needed, used)
        };
        self.change_record(folder, put_in).await
    }

    /// The releases of a project that work in `instance`, newest first.
    async fn fitting(
        &self,
        platform: Platform,
        kind: ProjectKind,
        project: &str,
        instance: &Instance,
    ) -> ForbResult<Vec<Release>> {
        // Resource packs and shaders don't care about the mod loader.
        let loader = instance.loader_kind();
        let loader = loader.filter(|_| kind == ProjectKind::Mod);
        let version_id = Some(instance.version_id.as_str());
        self.releases(platform, project, kind, version_id, loader)
            .await
    }

    /// Gets every file into the store, waiting for the player with those that only a
    /// browser may download.
    pub(super) async fn download(
        &self,
        task: &TaskHandle,
        files: impl IntoIterator<Item = &ContentFile>,
    ) -> ForbResult<()> {
        let mut seen = HashSet::new();
        let files = files.into_iter().filter(|file| seen.insert(&file.sha1));
        let (mut remote, mut blocked) = (Vec::new(), Vec::new());
        for file in files {
            match &file.url {
                Some(url) => remote.push(file.remote_file(url, &self.inner.dir)?),
                None => blocked.push(file.clone()),
            }
        }
        for (url, file) in self.on_modrinth(&mut blocked).await {
            remote.push(file.remote_file(&url, &self.inner.dir)?);
        }
        let remote = TaskFile::all(TaskPartKind::Content, remote).collect();
        try_join!(task.ensure_all(remote), self.wait_for_blocked(blocked))?;
        Ok(())
    }

    /// Takes the ones out of `files` that their authors also put on Modrinth, together with
    /// their addresses there.
    async fn on_modrinth(&self, files: &mut Vec<ContentFile>) -> Vec<(String, ContentFile)> {
        let sha1: Vec<_> = files.iter().map(|it| it.sha1.clone()).collect();
        let mut known = self
            .modrinth_pack_files(&sha1)
            .await
            .unwrap_or_else(|error| {
                warn!("can't look for blocked files on Modrinth: {error}");
                HashMap::new()
            });
        let mut found = Vec::new();
        files.retain(|file| match known.remove(&file.sha1) {
            Some(there) => {
                found.push((there.url, file.clone()));
                false
            }
            None => true,
        });
        found
    }
}

/// The newest release that isn't a beta, or the newest one if there's none.
fn newest(releases: Vec<Release>) -> Option<Release> {
    let index = releases.iter().position(|it| it.version.stable);
    releases.into_iter().nth(index.unwrap_or(0))
}
