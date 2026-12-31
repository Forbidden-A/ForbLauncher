//! NeoForge's and Forge's installers, which patch Minecraft with the small Java programs
//! that `install_profile.json` calls processors.

use std::{
    collections::{HashMap, HashSet},
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use async_process::{Command, Stdio};
use serde::{Deserialize, de::DeserializeOwned};
use tracing::{debug, info};

use crate::{
    Dir, Forb, ForbError, ForbResult, MetadataKind,
    archive::{ZipFile, read_zip},
    dir::{ensure_is_relative, inside, text},
    download::{RemoteFile, sha1_of},
    java,
    loader::{
        Loader, LoaderKind, LoaderVersion, broken, library_id,
        profile::{LoaderLibrary, LoaderProfile, MadeFile},
    },
    metadata::MetadataItem,
    task::TaskHandle,
    walk::files_in,
    write::sync_folder,
};

/// NeoForge's Maven repository.
const MAVEN: &str = "https://maven.neoforged.net";
/// How long the saved list is used without asking again.
const MAX_AGE: Duration = Duration::from_mins(30);
/// The side of the game that Forb installs.
const SIDE: &str = "client";
/// Where the processors make files inside the staged folder, called `{ROOT}/libraries/` by
/// them.
const MADE: &str = "libraries";
/// How much of a failed processor's output to show.
const SHOWN_OUTPUT: usize = 2_000;

/// The list of all versions of NeoForge.
pub(super) struct NeoForgeVersionsItem;

#[derive(Debug, Deserialize)]
pub(super) struct NeoForgeVersions {
    /// Oldest first.
    versions: Vec<String>,
}

/// The installer's `install_profile.json`, about how to install it.
#[derive(Debug, Deserialize)]
struct InstallProfile {
    /// The version of Minecraft that it's for.
    minecraft: String,
    /// By the names that the processors' arguments use.
    #[serde(default)]
    data: HashMap<String, Data>,
    #[serde(default)]
    processors: Vec<Processor>,
    /// What the processors need.
    #[serde(default)]
    libraries: Vec<InstallerLibrary>,
}

/// A value for the processors: "[a Maven coordinate]", "'text'", or "/a/file/in/the/installer".
#[derive(Debug, Deserialize)]
struct Data {
    client: String,
}

/// A program that makes one of the loader's files.
#[derive(Debug, Deserialize)]
struct Processor {
    /// The client, the server or both, where missing means both.
    sides: Option<Vec<String>>,
    /// The Maven coordinate of the program.
    jar: String,
    /// The Maven coordinates of its libraries.
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
}

/// The installer's `version.json`, on top of Mojang's.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NeoForgeJson {
    id: String,
    main_class: String,
    /// Only Forge for 1.12.2 has these.
    minecraft_arguments: Option<String>,
    #[serde(default)]
    arguments: NeoForgeArguments,
    libraries: Vec<InstallerLibrary>,
}

#[derive(Debug, Default, Deserialize)]
struct NeoForgeArguments {
    #[serde(default)]
    game: Vec<String>,
    #[serde(default)]
    jvm: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct InstallerLibrary {
    name: String,
    downloads: InstallerDownloads,
}

#[derive(Debug, Clone, Deserialize)]
struct InstallerDownloads {
    artifact: InstallerArtifact,
}

#[derive(Debug, Clone, Deserialize)]
struct InstallerArtifact {
    path: String,
    /// Empty if the installer has the file, or makes it.
    #[serde(default)]
    url: String,
    sha1: String,
    size: Option<u64>,
}

impl InstallProfile {
    /// The libraries to download, without those that the installer has or makes.
    fn downloads(&self) -> impl Iterator<Item = &InstallerLibrary> {
        let libraries = self.libraries.iter();
        libraries.filter(|it| !it.downloads.artifact.url.is_empty())
    }
}

impl From<InstallerLibrary> for LoaderLibrary {
    /// Takes the parts that Forb needs from the installer's own format.
    fn from(InstallerLibrary { name, downloads }: InstallerLibrary) -> Self {
        let artifact = downloads.artifact;
        Self {
            name,
            path: artifact.path,
            url: artifact.url,
            sha1: artifact.sha1,
            size: artifact.size,
        }
    }
}

impl MetadataItem for NeoForgeVersionsItem {
    type Output = NeoForgeVersions;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::LoaderVersions(LoaderKind::NeoForge)
    }

    /// The list of all versions.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        let name = "neoforge-versions.json";
        let origin = format!("{MAVEN}/api/maven/versions/releases/net/neoforged/neoforge");
        RemoteFile::new(name, origin, dir.loader_cache().join(name))
    }

    /// How long the saved list is used without asking again.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

impl NeoForgeVersions {
    /// The ones for Minecraft `version_id`, newest first, without those for its snapshots.
    pub(super) fn listed(&self, version_id: &str) -> Vec<LoaderVersion> {
        let Some(prefix) = version_prefix(version_id) else {
            return Vec::new();
        };
        let fitting = self.versions.iter().rev().filter(|version| {
            // "+" is for a snapshot of Minecraft.
            version.starts_with(&prefix) && !version.contains('+')
        });
        let versions = fitting.map(|version| LoaderVersion {
            version: version.clone(),
            stable: !version.contains('-'),
        });
        versions.collect()
    }
}

/// What NeoForge's versions for `version_id` start with, e.g., "21.1." for 1.21.1, or `None` if
/// it has none for it.
fn version_prefix(version_id: &str) -> Option<String> {
    let numbers: Vec<u32> = version_id
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match numbers[..] {
        [1, minor, patch] if minor >= 20 => Some(format!("{minor}.{patch}.")),
        [1, minor] if minor >= 21 => Some(format!("{minor}.0.")),
        [year, drop] if year >= 26 => Some(format!("{year}.{drop}.0.")),
        [year, drop, hotfix] if year >= 26 => Some(format!("{year}.{drop}.{hotfix}.")),
        _ => None,
    }
}

/// An installer of NeoForge or Forge, ready to run once the files it needs are there.
pub(crate) struct Installer {
    loader: Loader,
    version_id: String,
    /// The installer itself.
    jar: PathBuf,
    install: InstallProfile,
    /// The paths of `library_files`, which are there before the processors run.
    downloaded: HashSet<String>,
    /// What the game needs afterwards.
    pub(crate) profile: LoaderProfile,
}

impl Forb {
    /// Downloads the installer of one version of NeoForge, and reads what it needs.
    pub(super) async fn neoforge_installer(
        &self,
        loader: &Loader,
        version_id: &str,
    ) -> ForbResult<Installer> {
        let jar = self.neoforge_installer_jar(loader).await?;
        Installer::read(loader.clone(), version_id, jar).await
    }

    /// Downloads the installer of one version of NeoForge.
    pub(super) async fn neoforge_installer_jar(&self, loader: &Loader) -> ForbResult<PathBuf> {
        let version = &loader.version;
        let name = format!("neoforge-{version}-installer.jar");
        let origin = format!("{MAVEN}/releases/net/neoforged/neoforge/{version}/{name}");
        self.download_installer(&name, &origin).await
    }
}

impl Installer {
    /// Reads the installer `jar`, failing if it's for another version of Minecraft.
    pub(super) async fn read(loader: Loader, version_id: &str, jar: PathBuf) -> ForbResult<Self> {
        let version_id = version_id.to_owned();
        blocking::unblock(move || {
            let mut archive = open_jar(&jar, &loader)?;
            let install: InstallProfile = jar_json(&mut archive, "install_profile.json", &loader)?;
            let version: NeoForgeJson = jar_json(&mut archive, "version.json", &loader)?;
            if install.minecraft != version_id {
                let reason = format!("it's for Minecraft {}", install.minecraft);
                return Err(broken(&loader, reason));
            }

            let mut profile = LoaderProfile::new(version.id, version.main_class);
            profile.game_arguments = version.arguments.game;
            profile.java_arguments = version.arguments.jvm;
            profile.libraries = version.libraries.into_iter().map(Into::into).collect();
            profile.old_arguments = version.minecraft_arguments;
            let downloaded = install.downloads();
            Ok(Self {
                downloaded: downloaded
                    .map(|it| it.downloads.artifact.path.clone())
                    .collect(),
                loader,
                version_id,
                jar,
                install,
                profile,
            })
        })
        .await
    }

    /// The files to download for the processors, some of which the game needs too.
    pub(crate) fn library_files(&self, dir: &Dir) -> ForbResult<Vec<RemoteFile>> {
        let libraries = self.install.downloads().cloned();
        let artifacts = libraries.map(|it| LoaderLibrary::from(it).to_artifact());
        artifacts.map(|it| it.remote_file(dir)).collect()
    }

    /// Runs every processor for the client, moves what they made into `libraries/` and saves the
    /// profile, where cancelling stops the running processor.
    pub(crate) async fn run(
        mut self,
        forb: &Forb,
        java: &Path,
        task: &TaskHandle,
    ) -> ForbResult<()> {
        let _lock = forb.inner.installing_loader.lock().await;
        let dir = &forb.inner.dir;
        // Files in `libraries/` can belong to a running game.
        let folder = tempfile::tempdir_in(dir.staging())?;
        let values = self.values(dir, folder.path()).await?;
        self.unpack_libraries(folder.path()).await?;

        let on_client = |processor: &&Processor| {
            let sides = processor.sides.as_ref();
            sides.is_none_or(|sides| sides.iter().any(|side| side == SIDE))
        };
        let processors: Vec<_> = self.install.processors.iter().filter(on_client).collect();
        task.start_steps(processors.len());
        info!("installing {}", self.loader);
        for processor in processors {
            self.run_processor(processor, dir, java, folder.path(), &values)
                .await?;
            task.finish_step();
        }

        let (made, libraries) = (folder.path().join(MADE), dir.libraries());
        self.profile.made = blocking::unblock(move || move_made_files(&made, &libraries)).await?;
        if let Some(missing) = self.missing_library() {
            let reason = format!("its installer didn't make '{missing}'");
            return Err(broken(&self.loader, reason));
        }
        forb.save_profile(&self.loader, &self.version_id, &self.profile)
            .await?;
        info!("{} installed", self.loader);
        Ok(())
    }

    /// The path of a library that the game needs, but that can't be downloaded and wasn't made.
    fn missing_library(&self) -> Option<&str> {
        let is_made = |path: &str| self.profile.made.iter().any(|it| it.path == path);
        let mut libraries = self.profile.libraries.iter();
        let missing = libraries.find(|it| it.url.is_empty() && !is_made(&it.path));
        missing.map(|it| it.path.as_str())
    }

    /// Unpacks the libraries that are in the installer itself into `folder`.
    async fn unpack_libraries(&self, folder: &Path) -> ForbResult<()> {
        let for_processors = self
            .install
            .libraries
            .iter()
            .map(|it| &it.downloads.artifact)
            .filter(|it| it.url.is_empty())
            .map(|it| &it.path);
        let for_game = self
            .profile
            .libraries
            .iter()
            .filter(|it| it.url.is_empty())
            .map(|it| &it.path);
        let paths: HashSet<_> = for_processors.chain(for_game).cloned().collect();
        let (jar, loader, made) = (self.jar.clone(), self.loader.clone(), folder.join(MADE));
        blocking::unblock(move || {
            let mut archive = open_jar(&jar, &loader)?;
            for path in paths {
                // The others are made by a processor.
                let Ok(mut file) = archive.by_name(&format!("maven/{path}")) else {
                    continue;
                };
                ensure_is_relative(&path)?;
                let dest = made.join(&path);
                fs::create_dir_all(dest.parent().unwrap_or(&made))?;
                io::copy(&mut file, &mut File::create(dest)?)?;
            }
            Ok(())
        })
        .await
    }

    /// What the `{NAMES}` in the processors' arguments stand for, unpacking the files among them
    /// into `folder`.
    async fn values(&self, dir: &Dir, folder: &Path) -> ForbResult<HashMap<String, String>> {
        let mut values = HashMap::from([
            ("SIDE".into(), SIDE.into()),
            ("MINECRAFT_VERSION".into(), self.version_id.clone()),
            (
                "MINECRAFT_JAR".into(),
                text(&dir.client_jar(&self.version_id))?,
            ),
            ("ROOT".into(), text(folder)?),
            ("INSTALLER".into(), text(&self.jar)?),
            ("LIBRARY_DIR".into(), text(&dir.libraries())?),
        ]);

        let mut to_unpack = Vec::new();
        for (index, (name, Data { client: value })) in self.install.data.iter().enumerate() {
            let value = if let Some(id) = between(value, '[', ']') {
                text(&self.library(dir, folder, id)?)?
            } else if let Some(literal) = between(value, '\'', '\'') {
                literal.to_owned()
            } else {
                let dest = folder.join(format!("data-{index}"));
                to_unpack.push((value.trim_start_matches('/').to_owned(), dest.clone()));
                text(&dest)?
            };
            values.insert(name.clone(), value);
        }

        let (jar, loader) = (self.jar.clone(), self.loader.clone());
        blocking::unblock(move || {
            let mut archive = open_jar(&jar, &loader)?;
            for (name, dest) in to_unpack {
                let mut file = jar_entry(&mut archive, &name, &loader)?;
                io::copy(&mut file, &mut File::create_new(dest)?)?;
            }
            ForbResult::Ok(())
        })
        .await?;
        Ok(values)
    }

    /// Runs one of the installer's programs, failing with the end of its output.
    async fn run_processor(
        &self,
        processor: &Processor,
        dir: &Dir,
        java: &Path,
        folder: &Path,
        values: &HashMap<String, String>,
    ) -> ForbResult<()> {
        let jar = self.library(dir, folder, &processor.jar)?;
        let main_class = blocking::unblock({
            let (jar, loader) = (jar.clone(), self.loader.clone());
            move || main_class(&jar, &loader)
        })
        .await?;

        let mut classpath = vec![jar];
        for id in &processor.classpath {
            classpath.push(self.library(dir, folder, id)?);
        }
        let classpath =
            env::join_paths(classpath).map_err(|error| ForbError::UnsafePath(error.to_string()))?;
        let mut command = Command::from(java::command(java));
        command.arg("-cp").arg(classpath).arg(&main_class);
        for argument in &processor.args {
            command.arg(match between(argument, '[', ']') {
                Some(id) => text(&self.library(dir, folder, id)?)?,
                None => filled(argument, values),
            });
        }

        debug!("running '{}'", processor.jar);
        let output = command
            .current_dir(folder)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await?;
        if output.status.success() {
            return Ok(());
        }

        let mut output = [output.stdout, output.stderr].concat();
        output.drain(..output.len().saturating_sub(SHOWN_OUTPUT));
        let output = String::from_utf8_lossy(&output);
        let reason = format!("{} failed: {}", processor.jar, output.trim());
        Err(broken(&self.loader, reason))
    }

    /// Where the library `id` was downloaded to, or its place inside `folder` if a processor
    /// makes it or the installer has it, creating the folders for that, blocking.
    fn library(&self, dir: &Dir, folder: &Path, id: &str) -> ForbResult<PathBuf> {
        let path = library_id(&self.loader, id)?.path();
        if self.downloaded.contains(&path) {
            return dir.library(&path);
        }

        let made = inside(&folder.join(MADE), &path)?;
        if let Some(parent) = made.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(made)
    }
}

/// Moves every file in `made` to the same place in `libraries` unless it's there already,
/// returning all of them, blocking.
fn move_made_files(made: &Path, libraries: &Path) -> ForbResult<Vec<MadeFile>> {
    // Not every installer makes something.
    if !made.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for file in files_in(made)? {
        let relative = file.strip_prefix(made).unwrap_or(&file);
        let dest = libraries.join(relative);
        let sha1 = sha1_of(&file)?;
        if sha1_of(&dest).ok().as_ref() != Some(&sha1) {
            let parent = dest.parent().unwrap_or(libraries);
            fs::create_dir_all(parent)?;
            fs::rename(&file, &dest)?;
            sync_folder(parent)?;
        }
        let path = text(relative)?;
        files.push(MadeFile { path, sha1 });
    }
    Ok(files)
}

/// What's between `start` and `end` if `text` is wrapped in them.
fn between(text: &str, start: char, end: char) -> Option<&str> {
    text.strip_prefix(start)?.strip_suffix(end)
}

/// Replaces every `{NAME}` in `argument` that has a value.
fn filled(argument: &str, values: &HashMap<String, String>) -> String {
    let mut filled = String::new();
    let mut rest = argument;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let known = after
            .split_once('}')
            .and_then(|(name, after_name)| Some((values.get(name)?, after_name)));
        if let Some((value, after_name)) = known {
            filled.push_str(value);
            rest = after_name;
        } else {
            filled.push('{');
            rest = after;
        }
    }

    filled + rest
}

/// Opens an installer or one of its programs, blocking.
pub(super) fn open_jar(jar: &Path, loader: &Loader) -> ForbResult<ZipFile> {
    let file = fs::File::open(jar)?;
    read_zip(file).map_err(|error| broken(loader, error.to_string()))
}

/// The file `name` in a jar of `loader`, failing if it isn't there, blocking.
fn jar_entry<'a>(
    archive: &'a mut ZipFile,
    name: &str,
    loader: &Loader,
) -> ForbResult<impl Read + 'a> {
    let file = archive.by_name(name);
    file.map_err(|error| broken(loader, format!("'{name}': {error}")))
}

/// Reads the JSON file `name` in a jar of `loader`, blocking.
pub(super) fn jar_json<T: DeserializeOwned>(
    archive: &mut ZipFile,
    name: &str,
    loader: &Loader,
) -> ForbResult<T> {
    let mut text = String::new();
    jar_entry(archive, name, loader)?.read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text)?)
}

/// The class that `java -jar` would start, blocking.
fn main_class(jar: &Path, loader: &Loader) -> ForbResult<String> {
    let mut archive = open_jar(jar, loader)?;
    let manifest = jar_entry(&mut archive, "META-INF/MANIFEST.MF", loader)?;
    for line in BufReader::new(manifest).lines() {
        if let Some(class) = line?.strip_prefix("Main-Class:") {
            return Ok(class.trim().to_owned());
        }
    }

    let reason = format!("'{}' has no main class", jar.display());
    Err(broken(loader, reason))
}

#[cfg(all(test, unix))]
mod test_neoforge;
