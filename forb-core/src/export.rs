//! Instances as files that others can use.

use std::{
    collections::{BTreeMap, HashMap},
    fs::{self},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use tracing::info;

use crate::{
    Forb, ForbError, ForbResult, InstalledProject, Instance, InstanceId, LoaderKind, TaskKind,
    archive::Archive,
    content::{ModInfo, on_path},
    dir::inside,
    download::sha1_of,
    game::{GameFolder, is_launchers},
    instance::name,
    platform::{PackFile, Platform},
    walk::{files_in, size_of},
};

/// What an exported file can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportKind {
    /// A `.mrpack` that every launcher with modpacks from Modrinth opens.
    Modrinth,
    /// A `.zip` for CurseForge's app and other launchers with its modpacks.
    CurseForge,
    /// The whole instance, which Prism Launcher opens too.
    Instance,
}

impl ExportKind {
    pub const ALL: [Self; 3] = [Self::Instance, Self::Modrinth, Self::CurseForge];

    /// How the file's name ends.
    fn extension(self) -> &'static str {
        match self {
            Self::Modrinth => "mrpack",
            Self::CurseForge | Self::Instance => "zip",
        }
    }
}

/// What to write into an exported file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    pub kind: ExportKind,
    pub name: String,
    /// The modpack's own version, e.g., "1.0.0".
    pub version: String,
    pub author: String,
    pub summary: String,
    /// The names of everything to take from the `minecraft` folder.
    pub parts: Vec<String>,
    /// Whether a whole instance has what the player wrote about it.
    pub notes: bool,
}

impl Export {
    /// A name for the file.
    pub fn file_name(&self) -> String {
        format!("{}.{}", name::file_name(&self.name), self.kind.extension())
    }
}

/// Something in the `minecraft` folder that can be exported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPart {
    pub name: String,
    pub is_folder: bool,
    /// In bytes, with everything that's inside.
    pub size: u64,
    /// Whether modpacks usually have it.
    pub is_usual: bool,
}

/// What modpacks usually have.
const USUAL_PARTS: [&str; 9] = [
    "config",
    "defaultconfigs",
    "kubejs",
    "mods",
    "options.txt",
    "resourcepacks",
    "scripts",
    "servers.dat",
    "shaderpacks",
];
/// Folders with files that can be on a platform.
const PLATFORM_FOLDERS: [&str; 4] = ["mods", "resourcepacks", "shaderpacks", "datapacks"];
/// What's only useful on this computer.
const LEFT_OUT: [&str; 8] = [
    ".DS_Store",
    ".fabric",
    ".mixin.out",
    "command_history.txt",
    "crash-reports",
    "debug",
    "logs",
    "usercache.json",
];

/// A file to export, and where it is.
struct Exported {
    /// Its path in the `minecraft` folder.
    path: String,
    file: PathBuf,
    /// Whether a server can't use it.
    is_for_players: bool,
}

impl Exported {
    /// Its path while it's switched on, and whether it is.
    fn on(&self) -> (&str, bool) {
        let path = on_path(&self.path);
        (path, path == self.path)
    }

    /// Whether it's in a folder whose files can come from a platform.
    fn can_be_on_platform(&self) -> bool {
        let folder = self.path.split_once('/').map(|(folder, _)| folder);
        folder.is_some_and(|it| PLATFORM_FOLDERS.contains(&it))
    }
}

/// The files of the `parts` of a `minecraft` folder, blocking.
fn files_to_export(minecraft: &Path, parts: &[String]) -> ForbResult<Vec<Exported>> {
    let mut all = Vec::new();
    for part in parts {
        let path = inside(minecraft, part)?;
        let files = if path.is_dir() {
            files_in(&path)?
        } else {
            vec![path]
        };
        for file in files {
            let Some(path) = file.strip_prefix(minecraft).ok().and_then(Path::to_str) else {
                return Err(ForbError::UnsafePath(file.display().to_string()));
            };
            // Finder leaves these everywhere.
            if !path.ends_with(".DS_Store") {
                let path = path.replace('\\', "/");
                let folder = path.split('/').next().unwrap_or_default();
                let is_for_players = match folder {
                    "resourcepacks" | "shaderpacks" => true,
                    "mods" => ModInfo::read(&file).is_only_for_players,
                    _ => false,
                };
                all.push(Exported {
                    path,
                    file,
                    is_for_players,
                });
            }
        }
    }
    Ok(all)
}

impl Forb {
    /// What an instance has that can be exported.
    pub async fn export_parts(&self, id: &InstanceId) -> ForbResult<Vec<ExportPart>> {
        let minecraft = self.find_instance(id).await?.minecraft_folder();
        blocking::unblock(move || {
            let mut parts = Vec::new();
            for entry in fs::read_dir(minecraft)?.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if !LEFT_OUT.contains(&name.as_str()) && !is_launchers(&name) {
                    parts.push(ExportPart {
                        is_folder: entry.path().is_dir(),
                        size: size_of(&fs::canonicalize(entry.path()).unwrap_or(entry.path())),
                        is_usual: USUAL_PARTS.contains(&name.as_str()),
                        name,
                    });
                }
            }
            parts.sort_by_key(|it| (!it.is_usual, !it.is_folder, it.name.to_lowercase()));
            Ok(parts)
        })
        .await
    }

    /// Writes an instance to the file `to`.
    pub async fn export(&self, id: &InstanceId, export: &Export, to: &Path) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let folder = instance.game_folder();
        self.ensure_no_search(&folder).await?;
        let task = self.start_task(TaskKind::Export {
            name: instance.name.clone(),
        });
        let files = blocking::unblock({
            let (minecraft, parts) = (folder.minecraft(), export.parts.clone());
            move || files_to_export(&minecraft, &parts)
        })
        .await?;

        match export.kind {
            ExportKind::Instance => {
                let (export, to) = (export.clone(), to.to_path_buf());
                blocking::unblock(move || write_instance(&instance, &folder, &export, files, &to))
                    .await?;
            }
            ExportKind::Modrinth => self.export_mrpack(&instance, export, files, to).await?,
            ExportKind::CurseForge => {
                let known = self.installed_files(id).await?;
                let (export, to) = (export.clone(), to.to_path_buf());
                blocking::unblock(move || write_manifest(&instance, &export, files, &known, &to))
                    .await?;
            }
        }
        task.finish();
        info!("exported '{id}' to '{}'", to.display());
        Ok(())
    }

    /// Writes a modpack for Modrinth, in the format from
    /// <https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack>.
    async fn export_mrpack(
        &self,
        instance: &Instance,
        export: &Export,
        files: Vec<Exported>,
        to: &Path,
    ) -> ForbResult<()> {
        let (files, hashes) = blocking::unblock(move || {
            let mut hashes = Vec::new();
            for file in &files {
                let hash = file.can_be_on_platform().then(|| sha1_of(&file.file));
                hashes.push(hash.transpose()?);
            }
            ForbResult::Ok((files, hashes))
        })
        .await?;
        let wanted: Vec<_> = hashes.iter().flatten().cloned().collect();
        let known = self.modrinth_pack_files(&wanted).await?;

        let (index, packed) = mrpack_index(instance, export, files, &hashes, &known);
        let to = to.to_path_buf();
        blocking::unblock(move || {
            let mut archive = Archive::new(&to)?;
            archive.json("modrinth.index.json", &index)?;
            add_overrides(&mut archive, &packed)?;
            archive.finish()
        })
        .await
    }

    /// The instance's mods with links to their pages, as Markdown.
    pub async fn mod_list(&self, id: &InstanceId) -> ForbResult<String> {
        let content = self.instance_content(id).await?;
        let files = self.installed_files(id).await?;
        let mut list = String::new();
        for it in content.mods.iter().filter(|it| it.on) {
            let page = files.get(&it.path()).map(InstalledProject::page);
            let version = it
                .version
                .as_ref()
                .map(|it| format!(" {it}"))
                .unwrap_or_default();
            match page {
                Some(page) => list.push_str(&format!("- [{}]({page}){version}\n", it.name)),
                None => list.push_str(&format!("- {}{version}\n", it.name)),
            }
        }
        Ok(list)
    }
}

/// Adds what a pack can't list to its own files.
fn add_overrides(archive: &mut Archive, files: &[Exported]) -> ForbResult<()> {
    for file in files {
        archive.file(&format!("overrides/{}", file.path), &file.file)?;
    }
    Ok(())
}

/// The `modrinth.index.json` of a modpack, which lists what's `known` on Modrinth by the `hashes` of
/// the `files`, and the files that the pack has to bring itself.
fn mrpack_index(
    instance: &Instance,
    export: &Export,
    files: Vec<Exported>,
    hashes: &[Option<String>],
    known: &HashMap<String, PackFile>,
) -> (Value, Vec<Exported>) {
    let mut dependencies = BTreeMap::from([("minecraft", instance.version_id.clone())]);
    if let Some(loader) = &instance.loader {
        let name = match loader.kind {
            LoaderKind::Fabric => "fabric-loader",
            LoaderKind::Quilt => "quilt-loader",
            LoaderKind::NeoForge => "neoforge",
            LoaderKind::Forge => "forge",
        };
        dependencies.insert(name, loader.version.clone());
    }
    let mut listed = Vec::new();
    let mut packed = Vec::new();
    for (file, hash) in files.into_iter().zip(hashes) {
        let Some(found) = hash.as_ref().and_then(|it| known.get(it)) else {
            packed.push(file);
            continue;
        };
        let PackFile {
            url,
            sha1,
            sha512,
            size,
        } = found;
        let (path, on) = file.on();
        let side = if on { "required" } else { "optional" };
        // Servers have no use for looks, and some mods for them even crash one.
        let server = if file.is_for_players {
            "unsupported"
        } else {
            side
        };
        listed.push(json!({
            "path": path,
            "hashes": { "sha1": sha1, "sha512": sha512 },
            "env": { "client": side, "server": server },
            "downloads": [url],
            "fileSize": size,
        }));
    }
    let index = json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": export.version,
        "name": export.name,
        "summary": export.summary,
        "files": listed,
        "dependencies": dependencies,
    });
    (index, packed)
}

/// Writes a modpack for CurseForge, which only lists what's `known` to be from there,
/// blocking.
fn write_manifest(
    instance: &Instance,
    export: &Export,
    files: Vec<Exported>,
    known: &HashMap<String, InstalledProject>,
    to: &Path,
) -> ForbResult<()> {
    let loader = instance.loader.as_ref();
    let loader_id = loader.map(|it| format!("{}-{}", it.kind.id(), it.version));
    let loader = loader_id.map(|id| json!({ "id": id, "primary": true }));
    let numbers = |it: &InstalledProject| {
        let (project, file) = (
            it.project.parse::<u64>().ok()?,
            it.version.parse::<u64>().ok()?,
        );
        (it.platform == Platform::CurseForge).then_some((project, file))
    };
    let (mut listed, mut packed) = (Vec::new(), Vec::new());
    for file in files {
        let (path, on) = file.on();
        match known.get(path).and_then(numbers) {
            Some((project, file)) => listed.push(json!({
                "projectID": project,
                "fileID": file,
                "required": on,
            })),
            None => packed.push(file),
        }
    }
    let manifest = json!({
        "minecraft": {
            "version": instance.version_id,
            "modLoaders": Vec::from_iter(loader),
        },
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "name": export.name,
        "version": export.version,
        "author": export.author,
        "files": listed,
        "overrides": "overrides",
    });

    let mut archive = Archive::new(to)?;
    archive.json("manifest.json", &manifest)?;
    add_overrides(&mut archive, &packed)?;
    archive.finish()
}

/// Writes everything, in the layout of Prism Launcher, blocking.
fn write_instance(
    instance: &Instance,
    folder: &GameFolder,
    export: &Export,
    files: Vec<Exported>,
    to: &Path,
) -> ForbResult<()> {
    let line = |text: &str| text.replace('\\', "\\\\").replace('\n', "\\n");
    let notes = export.notes.then(|| fs::read_to_string(folder.notes()));
    let notes = notes.and_then(Result::ok).unwrap_or_default();
    let mut config = format!(
        "[General]\nConfigVersion=1.3\nInstanceType=OneSix\nname={}\nnotes={}\n",
        line(&export.name),
        line(&notes)
    );
    let mut parts = vec![json!({
        "uid": "net.minecraft",
        "version": instance.version_id,
        "important": true,
    })];
    if let Some(loader) = &instance.loader {
        parts.push(json!({ "uid": loader.kind.uid(), "version": loader.version }));
    }

    let mut archive = Archive::new(to)?;
    if let Some(icon) = &instance.icon
        && let Some(kind) = icon.extension().and_then(|it| it.to_str())
    {
        config.push_str("iconKey=forb\n");
        archive.file(&format!("forb.{kind}"), icon)?;
    }
    archive.text("instance.cfg", &config)?;
    archive.json(
        "mmc-pack.json",
        &json!({ "formatVersion": 1, "components": parts }),
    )?;
    if folder.content().is_file() {
        archive.file("content.json", &folder.content())?;
    }
    for file in files {
        archive.file(&format!("minecraft/{}", file.path), &file.file)?;
    }
    archive.finish()
}
