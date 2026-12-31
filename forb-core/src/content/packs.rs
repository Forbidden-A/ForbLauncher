//! Resource packs, shaders and data packs, and files that the player brings along.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::Deserialize;
use serde_json::Value;
use tracing::info;

use super::{ModCache, ModInfo, entries, jars, off_path, on_path, switch, worlds};
use crate::{
    Forb, ForbError, ForbResult, InstanceId, ProjectKind, archive::read_zip,
    dir::ensure_is_relative, download::sha1_of, game::copy_with_links, platform::copy_safe,
    trash::move_to_trash,
};

/// The rest of a bigger file in a pack isn't read.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// What a file can be for Minecraft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Mod,
    ResourcePack,
    Shader,
    DataPack,
    World,
    /// A modpack, or a whole instance.
    Modpack,
}

/// Where a file from the player goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WhereTo {
    /// What the file is, where `None` lets Forb look.
    pub kind: Option<FileKind>,
    /// The folder of the world that a data pack is for.
    pub world: Option<String>,
}

/// A resource pack, shader or data pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    /// Its path in the `minecraft` folder while it's switched on.
    pub path: String,
    /// Its file's name without the ending.
    pub name: String,
    pub description: Option<String>,
    pub on: bool,
    pub changed_at: SystemTime,
}

/// What came of adding several files.
#[derive(Debug)]
pub struct AddedFiles {
    /// The modpacks among them, which weren't added.
    pub modpacks: Vec<PathBuf>,
    /// What each file was that was added.
    pub added: Vec<FileKind>,
    /// What went wrong, although the other files were added.
    pub result: ForbResult<()>,
}

/// `pack.mcmeta`.
#[derive(Deserialize)]
struct PackMeta {
    pack: PackAbout,
}

/// What a pack says about itself.
#[derive(Deserialize)]
struct PackAbout {
    #[serde(default)]
    description: Value,
}

impl From<ProjectKind> for FileKind {
    /// What a project's files are.
    fn from(kind: ProjectKind) -> Self {
        match kind {
            ProjectKind::Mod => Self::Mod,
            ProjectKind::Modpack => Self::Modpack,
            ProjectKind::ResourcePack => Self::ResourcePack,
            ProjectKind::Shader => Self::Shader,
            ProjectKind::DataPack => Self::DataPack,
        }
    }
}

impl FileKind {
    /// Its folder in the `minecraft` folder, or in a world for a data pack.
    pub(crate) fn folder(self) -> &'static str {
        match self {
            Self::Mod | Self::Modpack => "mods",
            Self::ResourcePack => "resourcepacks",
            Self::Shader => "shaderpacks",
            Self::DataPack => "datapacks",
            Self::World => "saves",
        }
    }

    /// What the file or folder at `path` is, or `None` if it's nothing for Minecraft, blocking.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        if path.is_dir() {
            return Self::of_folder(path);
        }
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with(".mrpack") {
            return Some(Self::Modpack);
        }
        if name.ends_with(".jar") || name.ends_with(".jar.disabled") {
            return Some(Self::Mod);
        }
        Self::of_zip(path)
    }

    /// What `folder` is, by the files in it, blocking.
    fn of_folder(folder: &Path) -> Option<Self> {
        let has = |name: &str| folder.join(name).exists();
        if has("level.dat") {
            Some(Self::World)
        } else if has("shaders") {
            Some(Self::Shader)
        } else if has("pack.mcmeta") {
            Some(if has("assets") {
                Self::ResourcePack
            } else {
                Self::DataPack
            })
        } else if has("instance.cfg") {
            Some(Self::Modpack)
        } else {
            None
        }
    }

    /// What the zip at `path` is, by the files in it, blocking.
    fn of_zip(path: &Path) -> Option<Self> {
        let archive = read_zip(File::open(path).ok()?).ok()?;
        let names: Vec<_> = archive
            .file_names()
            .flatten()
            .map(|it| it.into_owned())
            .collect();
        let has = |wanted: &str| {
            names
                .iter()
                .any(|name| name == wanted || name.starts_with(&format!("{wanted}/")))
        };
        // A world or instance is often in a folder inside of the zip.
        let has_inside = |wanted: &str| {
            let mut paths = names.iter().map(|it| it.split('/').collect::<Vec<_>>());
            paths.any(|it| it.len() <= 2 && it.last() == Some(&wanted))
        };
        if has("modrinth.index.json") || has("manifest.json") || has_inside("instance.cfg") {
            Some(Self::Modpack)
        } else if has_inside("level.dat") {
            Some(Self::World)
        } else if has("shaders") {
            Some(Self::Shader)
        } else if has("pack.mcmeta") && has("assets") {
            Some(Self::ResourcePack)
        } else if has("pack.mcmeta") && has("data") {
            Some(Self::DataPack)
        } else if has("pack.mcmeta") {
            Some(Self::ResourcePack)
        } else {
            None
        }
    }
}

/// `text` without codes for colours and styles, like "§4".
pub(super) fn without_formats(text: &str) -> String {
    let mut plain = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter == '§' {
            letters.next();
        } else {
            plain.push(letter);
        }
    }
    plain
}

/// The text of Minecraft's formatted text, without its formats.
pub(super) fn plain_text(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(plain_text).collect(),
        Value::Object(parts) => {
            let start = ["text", "fallback"]
                .iter()
                .find_map(|it| parts.get(*it))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            start + &parts.get("extra").map(plain_text).unwrap_or_default()
        }
        _ => String::new(),
    };
    without_formats(&text)
}

/// The bytes of the file `name` in the pack at `path`, or `None` if it can't be read, blocking.
fn read_inside(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    if path.is_dir() {
        let file = File::open(path.join(name)).ok()?;
        file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    } else {
        let mut archive = read_zip(File::open(path).ok()?).ok()?;
        let file = archive.by_name(name).ok()?;
        file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    }
    Some(bytes)
}

/// The packs of one kind in a `minecraft` folder, blocking.
pub(super) fn list(minecraft: &Path, kind: FileKind) -> ForbResult<Vec<Pack>> {
    list_in(&minecraft.join(kind.folder()), kind.folder())
}

/// What the pack at `path` says about itself, without formats, or `None` if that's nothing,
/// blocking.
fn description_of(path: &Path) -> Option<String> {
    let bytes = read_inside(path, "pack.mcmeta")?;
    let text = String::from_utf8_lossy(&bytes);
    let meta: PackMeta = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let description = plain_text(&meta.pack.description);
    (!description.trim().is_empty()).then_some(description)
}

/// The packs in `folder`, whose path in the `minecraft` folder is `path`, sorted by name,
/// blocking.
pub(super) fn list_in(folder: &Path, path: &str) -> ForbResult<Vec<Pack>> {
    let mut packs = Vec::new();
    for (file, name) in entries(folder)? {
        let on = on_path(&name);
        // Links can point to nothing.
        let Ok(metadata) = fs::metadata(&file) else {
            continue;
        };
        let is_pack = on.ends_with(".zip") || on.ends_with(".jar") || metadata.is_dir();
        if !is_pack {
            continue;
        }
        let title = on.strip_suffix(".zip").or(on.strip_suffix(".jar"));
        packs.push(Pack {
            path: format!("{path}/{on}"),
            name: title.unwrap_or(on).to_owned(),
            description: description_of(&file),
            on: on == name,
            changed_at: metadata.modified()?,
        });
    }
    packs.sort_by_cached_key(|it| it.name.to_lowercase());
    Ok(packs)
}

/// Where the file `path` of a `minecraft` folder is while it's on, and while it's off, failing
/// for a path outside of the folders for mods, packs and worlds.
fn both_paths(minecraft: &Path, path: &str) -> ForbResult<(PathBuf, PathBuf)> {
    ensure_is_relative(path)?;
    let folder = path.split('/').next().unwrap_or_default();
    if !["mods", "resourcepacks", "shaderpacks", "saves"].contains(&folder) {
        return Err(ForbError::UnsafePath(path.into()));
    }
    Ok((minecraft.join(path), minecraft.join(off_path(path))))
}

impl Forb {
    /// Switches a mod or pack on or off for the next start, by its path in the `minecraft`
    /// folder, failing during a search for the mod that causes a problem.
    pub async fn switch_file(&self, id: &InstanceId, path: &str, on: bool) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        let (as_on, as_off) = both_paths(&folder.minecraft(), path)?;
        let state = if on { "on" } else { "off" };
        info!("switching {state} '{path}' in '{id}'");
        let path = path.to_owned();
        blocking::unblock(move || {
            folder.ensure_no_search()?;
            // One of them has to be there.
            fs::metadata(&as_on).or_else(|_| fs::metadata(&as_off))?;
            Ok(switch(&folder.minecraft(), &path, on)?)
        })
        .await
    }

    /// Switches several files on or off, one after the other.
    pub async fn switch_files(
        &self,
        id: &InstanceId,
        paths: &[String],
        on: bool,
    ) -> ForbResult<()> {
        for path in paths {
            self.switch_file(id, path, on).await?;
        }
        Ok(())
    }

    /// Moves several files to the Trash, one after the other.
    pub async fn remove_files(&self, id: &InstanceId, paths: &[String]) -> ForbResult<()> {
        for path in paths {
            self.remove_file(id, path).await?;
        }
        Ok(())
    }

    /// Moves a mod or pack to the OS's Trash, by its path in the `minecraft` folder, failing
    /// during a search for the mod that causes a problem.
    pub async fn remove_file(&self, id: &InstanceId, path: &str) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        let (as_on, as_off) = both_paths(&folder.minecraft(), path)?;
        info!("moving '{path}' of '{id}' to the Trash");
        blocking::unblock(move || {
            folder.ensure_no_search()?;
            move_to_trash(if as_on.exists() { &as_on } else { &as_off }).map(drop)
        })
        .await
    }

    /// What a file of the player is for Minecraft.
    async fn kind_of_file(&self, path: &Path) -> Option<FileKind> {
        let path = path.to_path_buf();
        blocking::unblock(move || FileKind::of(&path)).await
    }

    /// Copies files of the player into the instance, except for modpacks, which make instances
    /// of their own, see `import_file`.
    pub async fn add_files(&self, id: &InstanceId, files: Vec<PathBuf>) -> AddedFiles {
        let (mut modpacks, mut added, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for file in files {
            if self.kind_of_file(&file).await == Some(FileKind::Modpack) {
                modpacks.push(file);
            } else {
                match self.add_file(id, &file, &WhereTo::default()).await {
                    Ok(kind) => added.push(kind),
                    Err(error) => {
                        let name = file.file_name().unwrap_or_default().to_string_lossy();
                        failed.push((name.into_owned(), error));
                    }
                }
            }
        }
        let names = failed.iter().map(|it| it.0.clone()).collect();
        let result = match failed.pop() {
            None => Ok(()),
            // It says more about a single one.
            Some((_, error)) if failed.is_empty() => Err(error),
            Some(_) => Err(ForbError::SomeNotAdded(names)),
        };
        AddedFiles {
            modpacks,
            added,
            result,
        }
    }

    /// Copies a file of the player into the instance, returning what it was, or fails for a
    /// modpack.
    pub async fn add_file(
        &self,
        id: &InstanceId,
        file: &Path,
        to: &WhereTo,
    ) -> ForbResult<FileKind> {
        let minecraft = self.find_instance(id).await?.minecraft_folder();
        info!("adding '{}' to '{id}'", file.display());
        let (forb, file, to) = (self.clone(), file.to_path_buf(), to.clone());
        blocking::unblock(move || add(&forb.inner.mods, &minecraft, &file, &to)).await
    }
}

/// What `file` is, or `None` if that's nothing for Minecraft or can't be the kind that the player
/// `wanted`, blocking.
fn kind_for(file: &Path, wanted: Option<FileKind>) -> Option<FileKind> {
    let found = FileKind::of(file);
    // Many resource packs and data packs look alike, but not the others.
    let others = [FileKind::Modpack, FileKind::World, FileKind::Shader];
    if wanted == Some(FileKind::DataPack) && found.is_none_or(|it| others.contains(&it)) {
        return None;
    }
    wanted.or(found)
}

/// Copies `file` into a `minecraft` folder, returning what it was, blocking.
fn add(cache: &ModCache, minecraft: &Path, file: &Path, to: &WhereTo) -> ForbResult<FileKind> {
    let unknown = || ForbError::UnknownFile(file.display().to_string());
    let kind = kind_for(file, to.kind).ok_or_else(unknown)?;
    let name = file.file_name().ok_or_else(unknown)?;
    let folder = match (kind, &to.world) {
        (FileKind::World, _) => {
            worlds::add(minecraft, file)?;
            return Ok(kind);
        }
        (FileKind::DataPack, Some(world)) => {
            ensure_is_relative(world)?;
            minecraft.join("saves").join(world).join(kind.folder())
        }
        (FileKind::DataPack, None) | (FileKind::Modpack, _) => return Err(unknown()),
        _ => minecraft.join(kind.folder()),
    };
    fs::create_dir_all(&folder)?;
    let mut dest = folder.join(name);
    // Dropped from its own folder.
    if fs::canonicalize(&dest).ok() == fs::canonicalize(file).ok() && dest.exists() {
        return Ok(kind);
    }
    // A mod takes the place of the same one instead.
    if kind != FileKind::Mod && dest.exists() {
        if file.is_file() && dest.is_file() && sha1_of(file)? == sha1_of(&dest)? {
            return Ok(kind);
        }
        dest = free_path(&dest);
    }
    if file.is_dir() {
        copy_with_links(file, &dest)?;
        return Ok(kind);
    }
    let replaced = match kind {
        FileKind::Mod => same_mods(cache, &folder, file)?,
        _ => Vec::new(),
    };
    copy_safe(file, &dest)?;
    for old in replaced.iter().filter(|it| **it != dest) {
        move_to_trash(old).or_else(|_| fs::remove_file(old).map(|()| None))?;
    }
    Ok(kind)
}

/// The first free path like `path`, e.g., "Stone-2.zip" if there's a "Stone.zip", blocking.
pub(crate) fn free_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) if !path.is_dir() => (stem, format!(".{ending}")),
        _ => (&*name, String::new()),
    };
    let mut paths = (2..).map(|it| path.with_file_name(format!("{stem}-{it}{ending}")));
    let free = paths.find(|path| {
        // It could also be there switched off.
        let off = off_path(&path.to_string_lossy());
        !path.exists() && !Path::new(&off).exists()
    });
    free.unwrap_or_else(|| path.to_path_buf())
}

/// The files in `folder` that have the mod in `file` too, in any version, blocking.
fn same_mods(cache: &ModCache, folder: &Path, file: &Path) -> ForbResult<Vec<PathBuf>> {
    let Some(id) = ModInfo::read(file).id else {
        return Ok(Vec::new());
    };
    let mut same = Vec::new();
    for jar in jars(folder)? {
        if cache.info(&jar)?.id.as_ref() == Some(&id) {
            same.push(jar.path);
        }
    }
    Ok(same)
}
