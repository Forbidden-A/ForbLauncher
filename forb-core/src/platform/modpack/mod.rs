//! Modpacks: making instances from them, moving to another version, and adding one to an
//! instance that has other mods.

mod added;
mod change;
mod choices;
#[cfg(test)]
mod test_modpack;

use std::{
    collections::{BTreeSet, HashMap},
    fs, mem,
    path::{Path, PathBuf},
};

use futures::try_join;
use tracing::info;

use super::{
    ContentFile, InstalledProject, Platform, Project, ProjectKind,
    install::add,
    pack::{self, PackContents},
    record::ContentRecord,
};
use crate::{
    Dir, Forb, ForbError, ForbResult, GameSettings, Instance, ProjectVersion, TaskKind,
    content::{ModInfo, jars},
    counted::counted,
    defaults,
    game::GameFolder,
    instance::name,
    system::total_memory_mb,
    task::TaskHandle,
};

/// A modpack that's downloaded.
pub(super) struct ReadyPack {
    pub(super) version_id: String,
    pub(super) files: Vec<ContentFile>,
    pub(super) overrides: Vec<String>,
    /// The pack itself.
    pub(super) zip: PathBuf,
}

impl ReadyPack {
    /// A pack whose files are in the store.
    fn new(contents: PackContents, zip: PathBuf) -> Self {
        Self {
            version_id: contents.version_id,
            files: contents.files,
            overrides: contents.overrides,
            zip,
        }
    }
}

impl Forb {
    /// Makes an instance from a modpack in its newest version or in `version`.
    pub async fn install_modpack(
        &self,
        project: &Project,
        version: Option<&str>,
        name: &str,
    ) -> ForbResult<Instance> {
        let name = name::checked(name)?;
        let task = self.start_task(TaskKind::InstallProject {
            name: project.name.clone(),
        });

        let version = match version {
            Some(version) => version.to_owned(),
            None => self.newest_version(project).await?,
        };
        let origin = InstalledProject {
            platform: project.platform,
            project: project.id.clone(),
            version,
        };
        let (contents, zip) = self.pack_contents(&task, &origin, &project.name).await?;
        let icon = match &project.icon {
            // The instance gets its own flower instead.
            Some(icon) => self.fetch_picture(icon).await.ok(),
            None => None,
        };
        let instance = self
            .make_from_pack(&task, contents, zip, name, Some(origin), icon)
            .await?;
        task.finish();
        info!("made '{name}' from '{}'", project.name);
        Ok(instance)
    }

    /// Makes an instance from a modpack that the player has as a file.
    pub(crate) async fn install_pack_file(&self, file: &Path) -> ForbResult<Instance> {
        let contents = blocking::unblock({
            let file = file.to_path_buf();
            move || PackContents::read(&file)
        })
        .await?;
        let contents = self.with_curseforge_files(contents).await?;
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let name = contents.name.clone().unwrap_or_else(|| stem.into_owned());
        let name = name::checked(&name).unwrap_or("Modpack").to_owned();
        let task = self.start_task(TaskKind::InstallProject { name: name.clone() });
        let instance = self
            .make_from_pack(&task, contents, file.to_path_buf(), &name, None, None)
            .await?;
        task.finish();
        info!("made '{name}' from '{}'", file.display());
        Ok(instance)
    }

    /// Makes an instance from a pack that was read.
    async fn make_from_pack(
        &self,
        task: &TaskHandle,
        contents: PackContents,
        zip: PathBuf,
        name: &str,
        origin: Option<InstalledProject>,
        icon: Option<Vec<u8>>,
    ) -> ForbResult<Instance> {
        let (version_id, loader) = (contents.version_id.clone(), contents.loader.clone());
        let loader = loader.as_ref();
        let global = self.settings().await?.game;
        let settings = GameSettings {
            memory_mb: contents.memory_mb.map(fitting_memory),
            ..GameSettings::default()
        };
        let (_, pack) = try_join!(
            self.prepare(&version_id, loader, &global),
            self.ready_pack(task, contents, zip),
        )?;

        let fill = {
            let dir = self.inner.dir.clone();
            move |folder: &GameFolder| fill(&dir, folder, pack, origin, icon)
        };
        self.add_filled_instance(name, &version_id, loader, &settings, fill)
            .await
    }

    /// Downloads everything that a pack lists.
    async fn ready_pack(
        &self,
        task: &TaskHandle,
        contents: PackContents,
        zip: PathBuf,
    ) -> ForbResult<ReadyPack> {
        self.download(task, &contents.files).await?;
        Ok(ReadyPack::new(contents, zip))
    }

    /// The ID of the pack's best version.
    async fn newest_version(&self, project: &Project) -> ForbResult<String> {
        let versions = self.project_versions(project, None, None).await?;
        let nothing = || ForbError::NothingFits(project.name.clone());
        let best = ProjectVersion::best(&versions).ok_or_else(nothing)?;
        Ok(versions[best].id.clone())
    }

    /// What's in the pack, and where its file is.
    async fn pack_contents(
        &self,
        task: &TaskHandle,
        origin: &InstalledProject,
        name: &str,
    ) -> ForbResult<(PackContents, PathBuf)> {
        let kind = ProjectKind::Modpack;
        let release = match origin.platform {
            Platform::Modrinth => self
                .modrinth_releases(&origin.project, kind, None, None)
                .await?
                .into_iter()
                .find(|it| it.version.id == origin.version),
            Platform::CurseForge => self.curseforge_release(&origin.version).await?,
        };
        let Some(release) = release else {
            return Err(ForbError::NothingFits(name.into()));
        };
        let path = self.inner.dir.store_file(&release.file.sha1)?;
        self.download(task, &[release.file]).await?;
        let contents = blocking::unblock({
            let path = path.clone();
            move || PackContents::read(&path)
        });
        Ok((self.with_curseforge_files(contents.await?).await?, path))
    }

    /// Looks up the files that a pack only lists as numbers.
    pub(super) async fn with_curseforge_files(
        &self,
        mut contents: PackContents,
    ) -> ForbResult<PackContents> {
        let listed_files = mem::take(&mut contents.listed_files);
        if listed_files.is_empty() {
            return Ok(contents);
        }
        let is_on: HashMap<_, _> = listed_files
            .iter()
            .map(|it| (it.id.to_string(), it.on))
            .collect();
        let ids: Vec<_> = listed_files.iter().map(|it| it.id).collect();
        let found = self.curseforge_files(&ids).await?;
        if found.len() < is_on.len() {
            let missing = counted(is_on.len() - found.len(), "file");
            let reason = format!("{missing} missing on CurseForge");
            return Err(ForbError::BrokenPack(reason));
        }
        contents
            .files
            .extend(found.into_iter().map(|release| ContentFile {
                off: is_on.get(&release.version.id) == Some(&false),
                ..release.file
            }));
        Ok(contents)
    }
}

/// At most three quarters of what the computer has, in MB.
fn fitting_memory(wanted: u32) -> u32 {
    match total_memory_mb() {
        Some(total) => wanted.min((total * 3 / 4) as u32),
        None => wanted,
    }
}

/// Fills the folder of a new instance, blocking.
pub(super) fn fill(
    dir: &Dir,
    folder: &GameFolder,
    pack: ReadyPack,
    origin: Option<InstalledProject>,
    icon: Option<Vec<u8>>,
) -> ForbResult<()> {
    let minecraft = &folder.minecraft();
    fs::create_dir(minecraft)?;
    let mut record = ContentRecord {
        pack: origin,
        ..ContentRecord::default()
    };
    for file in pack.files {
        add(dir, minecraft, &mut record, file)?;
    }
    pack::unpack(&pack.zip, &pack.overrides, minecraft)?;
    record.pack_mods = Some(mod_keys(minecraft, |_| true)?);
    defaults::apply(dir, minecraft, &pack.version_id)?;

    fs::write(folder.content(), record.into_json()?)?;
    if let Some(icon) = icon
        && let Some(kind) = icon_kind(&icon)
    {
        fs::write(folder.new_icon(kind), icon)?;
    }
    Ok(())
}

/// What stays the same about the mods whose path in the `minecraft` folder `is_wanted`,
/// blocking.
pub(super) fn mod_keys(
    minecraft: &Path,
    is_wanted: impl Fn(&str) -> bool,
) -> ForbResult<BTreeSet<String>> {
    let wanted = jars(&minecraft.join("mods"))?
        .into_iter()
        .filter(|it| is_wanted(&it.key()));
    let keys = wanted.map(|it| ModInfo::read(&it.path).identity(&it.file).to_owned());
    Ok(keys.collect())
}

/// The kind of picture that starts with these bytes, if an instance can have it.
fn icon_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}
