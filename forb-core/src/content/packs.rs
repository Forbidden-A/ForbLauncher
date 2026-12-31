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

/// Bigger descriptions and pictures aren't read.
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

/// `pack.mcmeta`.
#[derive(Deserialize)]
struct PackMeta {
    pack: PackAbout,
}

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

    /// What the file at `path` is, blocking.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let has = |name: &str| path.join(name).exists();
        if path.is_dir() {
            return if has("level.dat") {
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
            };
        }

        let name = path.file_name()?.to_string_lossy().to_lowercase();
        if name.ends_with(".mrpack") {
            return Some(Self::Modpack);
        }
        if name.ends_with(".jar") || name.ends_with(".jar.disabled") {
            return Some(Self::Mod);
        }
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
            let mut names = names.iter().map(|it| it.split('/').collect::<Vec<_>>());
            names.any(|it| it.len() <= 2 && it.last() == Some(&wanted))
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
            let own = ["text", "fallback"]
                .iter()
                .find_map(|it| parts.get(*it))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            own + &parts.get("extra").map(plain_text).unwrap_or_default()
        }
        _ => String::new(),
    };
    without_formats(&text)
}

/// The bytes of a file in the pack at `path`, blocking.
fn inside(path: &Path, name: &str) -> Option<Vec<u8>> {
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

/// The packs in `folder`, whose path in the `minecraft` folder is `path`, blocking.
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
        let about = inside(&file, "pack.mcmeta").and_then(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            serde_json::from_str::<PackMeta>(text.trim_start_matches('\u{feff}')).ok()
        });
        let description = about.map(|it| plain_text(&it.pack.description));
        let title = on.strip_suffix(".zip").or(on.strip_suffix(".jar"));
        packs.push(Pack {
            path: format!("{path}/{on}"),
            name: title.unwrap_or(on).to_owned(),
            description: description.filter(|it| !it.trim().is_empty()),
            on: on == name,
            changed_at: metadata.modified()?,
        });
    }
    packs.sort_by_cached_key(|it| it.name.to_lowercase());
    Ok(packs)
}

/// Where the file `path` of a `minecraft` folder is while it's on, and while it's off.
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
    /// folder.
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

    /// Moves a mod or pack to the OS's Trash, by its path in the `minecraft` folder.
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

    /// Copies files of the player into the instance, returning the modpacks among them,
    /// which make their own instances, see `import_file`, then what the others were, and what
    /// went wrong.
    pub async fn add_files(
        &self,
        id: &InstanceId,
        files: Vec<PathBuf>,
    ) -> (Vec<PathBuf>, Vec<FileKind>, ForbResult<()>) {
        let (mut packs, mut added, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for file in files {
            if self.kind_of_file(&file).await == Some(FileKind::Modpack) {
                packs.push(file);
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
        (packs, added, result)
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
        blocking::unblock(move || {
            let unknown = || ForbError::UnknownFile(file.display().to_string());
            let found = FileKind::of(&file);
            // Many resource packs and data packs look alike, but not the others.
            let is_other = |wanted: FileKind| {
                let others = [FileKind::Modpack, FileKind::World, FileKind::Shader];
                wanted == FileKind::DataPack && found.is_none_or(|it| others.contains(&it))
            };
            if to.kind.is_some_and(is_other) {
                return Err(unknown());
            }
            let kind = to.kind.or(found).ok_or_else(unknown)?;
            let name = file.file_name().ok_or_else(unknown)?;
            let folder = match (kind, &to.world) {
                (FileKind::World, _) => {
                    worlds::add(&minecraft, &file)?;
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
            if fs::canonicalize(&dest).ok() == fs::canonicalize(&file).ok() && dest.exists() {
                return Ok(kind);
            }
            // The mod below knows better which one is the same.
            if kind != FileKind::Mod && dest.exists() {
                if file.is_file() && dest.is_file() && sha1_of(&file)? == sha1_of(&dest)? {
                    return Ok(kind);
                }
                dest = free_path(&dest)?;
            }
            if file.is_dir() {
                copy_with_links(&file, &dest)?;
                return Ok(kind);
            }
            let same = match kind {
                FileKind::Mod => same_mods(&forb.inner.mods, &folder, &file)?,
                _ => Vec::new(),
            };
            copy_safe(&file, &dest)?;
            for old in same.iter().filter(|it| **it != dest) {
                move_to_trash(old).or_else(|_| fs::remove_file(old).map(|()| None))?;
            }
            Ok(kind)
        })
        .await
    }
}

/// "Stone-2.zip" next to the other "Stone.zip" at `path`, blocking.
pub(crate) fn free_path(path: &Path) -> ForbResult<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) if !path.is_dir() => (stem, format!(".{ending}")),
        _ => (&*name, String::new()),
    };
    let names = (2..).map(|it| path.with_file_name(format!("{stem}-{it}{ending}")));
    for path in names {
        // It could also be there switched off.
        let off = off_path(&path.to_string_lossy());
        if !path.exists() && !Path::new(&off).exists() {
            return Ok(path);
        }
    }
    Ok(path.to_path_buf())
}

/// The files in `folder` that have the same mod as `file`, blocking.
fn same_mods(cache: &ModCache, folder: &Path, file: &Path) -> ForbResult<Vec<PathBuf>> {
    let Some(new) = ModInfo::read(file).id else {
        return Ok(Vec::new());
    };
    let mut same = Vec::new();
    for jar in jars(folder)? {
        if cache.info(&jar)?.id.as_ref() == Some(&new) {
            same.push(jar.path);
        }
    }
    Ok(same)
}
