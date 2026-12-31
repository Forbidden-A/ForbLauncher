//! Instances of other launchers: finding and copying them.

use std::{
    fmt,
    fs::{self, File},
    io, mem,
    path::{Path, PathBuf},
};

use tracing::{info, warn};
use zip::result::ZipError;

mod ini;
mod others;
mod prism;
#[cfg(test)]
mod test_import;

use prism::{Details, Prism};

use crate::{
    Forb, ForbError, ForbResult, GameSettings, Instance, InstanceId, Loader, LoaderKind, StartIn,
    archive::{ZipFile, read_zip, unzip},
    game::copy_with_links_except,
    instance::{Played, name},
    platform::{NewFiles, remember_mods},
};

/// The name of the instance of Prism Launcher in `archive`, where `None` means that there's
/// none, blocking.
pub(crate) fn shared_name(archive: &mut ZipFile) -> ForbResult<Option<Option<String>>> {
    let broken = |it: ZipError| ForbError::BrokenPack(it.to_string());
    let Some(config) = config_in(archive) else {
        return Ok(None);
    };
    let text = io::read_to_string(archive.by_name(&config).map_err(broken)?)?;
    Ok(Some(ini::parse(&text).remove("name")))
}

/// Where the settings of an instance of Prism Launcher are in `archive`, or `None` if it's a
/// modpack, which can bring such a file for the game's folder.
fn config_in(archive: &ZipFile) -> Option<String> {
    let mut names = archive.file_names().flatten();
    if names.any(|it| it == "modrinth.index.json" || it == "manifest.json") {
        return None;
    }
    let names = archive.file_names().flatten();
    // It can be in a folder of its own.
    let mut configs = names.filter(|it| it.ends_with("instance.cfg"));
    let config = configs.find(|it| it.matches('/').count() <= 1)?;
    Some(config.into_owned())
}

/// Why an instance of another launcher can't be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportProblem {
    /// Forb doesn't have this mod loader yet, e.g., "Forge".
    Loader(String),
    /// The player added a part that Forb doesn't know, e.g., "org.example.agent".
    OwnPart(String),
    /// Its files are missing or broken.
    Unreadable,
}

impl ImportProblem {
    /// Why Forb can't use `loader`, e.g., the first NeoForge, which was still a version of Forge.
    fn of(version_id: &str, loader: Option<&Loader>) -> Option<Self> {
        let is_neoforge = loader.is_some_and(|it| it.kind == LoaderKind::NeoForge);
        (is_neoforge && version_id == "1.20.1").then(|| Self::Loader("NeoForge 1.20.1".into()))
    }
}

/// A launcher that Forb can import from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OtherLauncher {
    Prism,
    MultiMc,
    ModrinthApp,
    CurseForge,
    GdLauncher,
    AtLauncher,
    /// Mojang's own one.
    Official,
}

impl OtherLauncher {
    pub const ALL: [Self; 7] = [
        Self::Prism,
        Self::MultiMc,
        Self::ModrinthApp,
        Self::CurseForge,
        Self::GdLauncher,
        Self::AtLauncher,
        Self::Official,
    ];
}

impl fmt::Display for OtherLauncher {
    /// Writes the launcher's own name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Prism => "Prism Launcher",
            Self::MultiMc => "MultiMC",
            Self::ModrinthApp => "Modrinth App",
            Self::CurseForge => "CurseForge",
            Self::GdLauncher => "GDLauncher",
            Self::AtLauncher => "ATLauncher",
            Self::Official => "Minecraft Launcher",
        })
    }
}

/// An instance of another launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportableInstance {
    pub launcher: OtherLauncher,
    /// The name of its folder, which no other instance of the launcher has.
    pub folder: String,
    pub name: String,
    pub version_id: String,
    pub loader: Option<Loader>,
    pub problem: Option<ImportProblem>,
}

/// Everything that Forb takes over from another launcher.
struct Candidate {
    instance: ImportableInstance,
    /// The folder with its worlds and mods.
    minecraft: PathBuf,
    /// What's in there that isn't the game's, by name.
    left_out: Vec<String>,
    settings: GameSettings,
    icon: Option<PathBuf>,
    details: Details,
}

impl Candidate {
    /// Keeps only the settings and details that are fine to take from a stranger, as their commands
    /// and programs could do anything on this computer.
    fn leave_out_risks(&mut self) {
        let settings = mem::take(&mut self.settings);
        self.settings = GameSettings {
            memory_mb: settings.memory_mb,
            window: settings.window,
            // Nor should the first start lead to a stranger's server.
            start_in: settings
                .start_in
                .filter(|it| matches!(it, StartIn::World(_))),
            ..GameSettings::default()
        };
        let notes = mem::take(&mut self.details.notes);
        self.details = Details {
            notes,
            ..Details::default()
        };
    }
}

/// The instances of a launcher, sorted by name, blocking.
fn candidates(launcher: OtherLauncher) -> ForbResult<Vec<Candidate>> {
    let mut found = match launcher {
        OtherLauncher::Prism | OtherLauncher::MultiMc => match Prism::find(launcher) {
            Some(prism) => prism.candidates(launcher)?,
            None => Vec::new(),
        },
        launcher => others::candidates(launcher)?,
    };
    found.sort_by_key(|it| it.instance.name.to_lowercase());
    Ok(found)
}

/// The instance of `launcher` in `folder`, failing if it can't be imported.
async fn find(launcher: OtherLauncher, folder: &str) -> ForbResult<Candidate> {
    let not_there = ForbError::NotImportable(folder.into());
    let folder = folder.to_owned();
    let found = blocking::unblock(move || {
        let mut found = candidates(launcher)?.into_iter();
        let is_it = |it: &Candidate| it.instance.folder == folder && it.instance.problem.is_none();
        ForbResult::Ok(found.find(is_it))
    });
    found.await?.ok_or(not_there)
}

impl Forb {
    /// Every instance of a launcher, empty if it isn't installed.
    pub async fn importable_instances(
        &self,
        launcher: OtherLauncher,
    ) -> ForbResult<Vec<ImportableInstance>> {
        blocking::unblock(move || {
            let found = candidates(launcher)?.into_iter();
            Ok(found.map(|it| it.instance).collect())
        })
        .await
    }

    /// The instances of every launcher that can be read.
    pub async fn all_importable(&self) -> Vec<ImportableInstance> {
        let mut all = Vec::new();
        for launcher in OtherLauncher::ALL {
            match self.importable_instances(launcher).await {
                Ok(found) => all.extend(found),
                // The others still work.
                Err(error) => warn!("can't read what {launcher} has: {error}"),
            }
        }
        all
    }

    /// Copies the instance of another launcher in `folder`, which stays as it is.
    pub async fn import_instance(
        &self,
        launcher: OtherLauncher,
        folder: &str,
    ) -> ForbResult<Instance> {
        let candidate = find(launcher, folder).await?;
        let instance = self.import_candidate(candidate, None).await?;
        info!("imported '{}' from {launcher}", instance.name);
        Ok(instance)
    }

    /// Gives the instance `id` the mods, configs and version that an instance of another
    /// launcher has now, leaving worlds and options as they are.
    pub async fn reimport_instance(
        &self,
        id: &InstanceId,
        launcher: OtherLauncher,
        folder: &str,
    ) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let candidate = find(launcher, folder).await?;
        let new = NewFiles {
            version_id: self.real_version(&candidate.instance.version_id).await?,
            loader: candidate.instance.loader,
            minecraft: candidate.minecraft,
            left_out: candidate.left_out,
        };
        self.replace_files(&instance, new).await?;
        info!("imported '{}' from {launcher} again", instance.name);
        Ok(())
    }

    /// The version that's meant by a name like "latest-release".
    async fn real_version(&self, version_id: &str) -> ForbResult<String> {
        Ok(match version_id {
            "latest-release" => self.game_versions().await?.latest_release,
            "latest-snapshot" => self.game_versions().await?.latest_snapshot,
            version_id => version_id.to_owned(),
        })
    }

    /// Makes an instance from a file that somebody shared: a modpack, or a whole
    /// instance in the format of Prism Launcher.
    pub async fn import_file(&self, file: &Path) -> ForbResult<Instance> {
        let unpacked = blocking::unblock({
            let (file, staging) = (file.to_path_buf(), self.inner.dir.staging());
            move || shared_instance(&file, &staging)
        });
        let Some((staged, mut candidate)) = unpacked.await? else {
            return self.install_pack_file(file).await;
        };
        candidate.leave_out_risks();
        if let Some(problem) = &candidate.instance.problem {
            return Err(match problem {
                ImportProblem::Loader(name) => ForbError::UnsupportedLoader(name.clone()),
                _ => ForbError::NotImportable(candidate.instance.name),
            });
        }
        let instance = self.import_candidate(candidate, Some(staged)).await?;
        info!("imported '{}' from '{}'", instance.name, file.display());
        Ok(instance)
    }

    /// Makes an instance from `candidate`, whose unpacked files in `staged` are deleted once they're
    /// copied.
    async fn import_candidate(
        &self,
        candidate: Candidate,
        staged: Option<tempfile::TempDir>,
    ) -> ForbResult<Instance> {
        let Candidate {
            instance: found,
            minecraft,
            left_out,
            settings,
            icon,
            details,
        } = candidate;
        let version_id = self.real_version(&found.version_id).await?;
        let loader = found.loader.as_ref();
        let global = self.settings().await?.game;
        self.prepare(&version_id, loader, &global).await?;

        let instance = self
            .add_filled_instance(
                // Others allow a few names that Forb doesn't.
                name::checked(&found.name).unwrap_or("Imported"),
                &version_id,
                loader,
                &settings,
                move |to| {
                    copy_with_links_except(&minecraft, &to.minecraft(), &left_out)?;
                    // A shared instance also has where its files are from.
                    let record = minecraft.with_file_name("content.json");
                    if staged.is_some() && record.is_file() {
                        fs::copy(record, to.content())?;
                    } else {
                        remember_mods(to)?;
                    }
                    to.set_icon(icon.as_deref())?;
                    if !details.notes.trim().is_empty() {
                        fs::write(to.notes(), details.notes)?;
                    }
                    let played = Played {
                        last: details.last_played,
                        time: details.time_played,
                        ..Played::default()
                    };
                    if played.last.is_some() {
                        fs::write(to.played(), played.to_json()?)?;
                    }
                    Ok(())
                },
            )
            .await?;
        if let Some(group) = &details.group {
            self.set_group(&instance.id, Some(group)).await?;
        }
        Ok(instance)
    }
}

/// Unpacks a whole instance, if that's what's in the zip, blocking.
fn shared_instance(
    file: &Path,
    staging: &Path,
) -> ForbResult<Option<(tempfile::TempDir, Candidate)>> {
    if file.is_dir() {
        return Err(ForbError::UnknownFile(file.display().to_string()));
    }
    let opened = read_zip(File::open(file)?);
    let archive = opened.map_err(|it| ForbError::BrokenPack(it.to_string()))?;
    let Some(config) = config_in(&archive) else {
        return Ok(None);
    };
    let is_inside = config.contains('/');

    let staged = tempfile::tempdir_in(staging)?;
    let instances = staged.path().join("instances");
    let folder = instances.join("shared");
    unzip(file, if is_inside { &instances } else { &folder })?;
    // Prism puts the icon next to the config when it exports.
    let candidate = Prism::at(staged.path().to_path_buf(), "prismlauncher.cfg")
        .candidates(OtherLauncher::Prism)?
        .into_iter()
        .next();
    let Some(mut candidate) = candidate else {
        return Ok(None);
    };
    let folder = instances.join(&candidate.instance.folder);
    candidate.icon = prism::exported_icon(&folder);
    Ok(Some((staged, candidate)))
}
