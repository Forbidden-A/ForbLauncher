//! What Forb knows about an instance's files: which project each one is from, and how to undo
//! updates.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::Path,
    slice,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::warn;

use super::{Platform, Project, ProjectKey, install::load};
use crate::{
    Forb, ForbResult, content::off_path, dir::ensure_is_relative, game::GameFolder,
    if_there::IfThere, write::write_safe,
};

const RECORD_VERSION: u32 = 1;

/// Which release of a project something is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InstalledProject {
    pub platform: Platform,
    pub project: String,
    pub version: String,
}

impl InstalledProject {
    /// The project's page on the website.
    pub fn page(&self) -> String {
        let project = &self.project;
        match self.platform {
            Platform::Modrinth => format!("https://modrinth.com/project/{project}"),
            Platform::CurseForge => format!("https://www.curseforge.com/projects/{project}"),
        }
    }

    /// Whether it's a release of `project`.
    pub fn is_of(&self, project: &Project) -> bool {
        self.platform == project.platform && self.project == project.id
    }

    /// The project without its version.
    pub(crate) fn key(&self) -> ProjectKey {
        (self.platform, self.project.clone())
    }
}

/// `content.json`: where an instance's files came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ContentRecord {
    pub(super) version: u32,
    /// The modpack that the instance was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pack: Option<InstalledProject>,
    /// By their path in the `minecraft` folder, as if they were switched on.
    pub(super) files: BTreeMap<String, InstalledProject>,
    /// What some of `files` are on the other platform.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) twins: Vec<Twin>,
    /// How to undo updates, the last one at the end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) undos: Vec<Undo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) added_packs: Vec<AddedPack>,
    /// The paths of mods that updates leave alone.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) locked: BTreeSet<String>,
    /// The player's groups of mods, by `ModInfo::identity`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) groups: BTreeMap<String, String>,
    /// The mods that the modpack brought, by `ModInfo::identity`, or `None` if nobody
    /// knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) pack_mods: Option<BTreeSet<String>>,
}

/// The same file on two platforms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Twin {
    pub(super) origin: InstalledProject,
    pub(super) other: InstalledProject,
}

/// A modpack that was added to an instance that has others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedPack {
    pub name: String,
    pub origin: Option<InstalledProject>,
    /// The paths of its files in the `minecraft` folder, as if they were switched on.
    pub files: Vec<String>,
    /// Whether its mods are switched on.
    pub on: bool,
}

/// How to undo an update, with paths like in `ContentRecord::files`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Undo {
    pub(super) replaced: Vec<Replaced>,
    /// What the new versions needed in addition.
    pub(super) added: Vec<String>,
}

/// A file that an update replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Replaced {
    pub(super) path: String,
    /// Its name in the store.
    pub(super) sha1: String,
    pub(super) origin: InstalledProject,
    /// The path of the file that took its place.
    pub(super) by: String,
}

/// The folder of the world that the data pack at `path` in a `minecraft` folder is for.
pub(super) fn world_of(path: &str) -> Option<&str> {
    let (world, _) = path.strip_prefix("saves/")?.split_once('/')?;
    Some(world)
}

/// Whether an instance was made from a modpack that Forb knows, blocking.
pub(crate) fn is_modpack(folder: &GameFolder) -> bool {
    ContentRecord::load(&folder.content()).pack.is_some()
}

/// Whether a saved project is from a platform that Forb knows.
fn is_known(origin: &Value) -> bool {
    Platform::deserialize(&origin["platform"]).is_ok()
}

/// Forgets projects from platforms that Forb doesn't know, but not their files.
fn forget_unknown(record: &mut Value) {
    let files = record.get_mut("files").and_then(Value::as_object_mut);
    if let Some(files) = files {
        files.retain(|_, origin| is_known(origin));
    }
    if let Some(twins) = record.get_mut("twins").and_then(Value::as_array_mut) {
        twins.retain(|it| is_known(&it["origin"]) && is_known(&it["other"]));
    }
    if let Some(pack) = record.get_mut("pack").filter(|it| !is_known(it)) {
        *pack = Value::Null;
    }
    let packs = record.get_mut("added_packs").and_then(Value::as_array_mut);
    let origins = packs.into_iter().flatten();
    for origin in origins.filter_map(|pack| pack.get_mut("origin")) {
        if !is_known(origin) {
            *origin = Value::Null;
        }
    }
    let undos = record.get_mut("undos").and_then(Value::as_array_mut);
    if let Some(undos) = undos {
        undos.retain(|undo| {
            undo["replaced"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|it| is_known(&it["origin"]))
        });
    }
}

impl ContentRecord {
    /// Reads `content.json`, where a missing or broken one means that nothing is known, blocking.
    pub(super) fn load(path: &Path) -> Self {
        let Some(read) = fs::read(path).if_there().transpose() else {
            return Self::default();
        };
        let record = read.and_then(|bytes| {
            let mut record: Value = serde_json::from_slice(&bytes)?;
            forget_unknown(&mut record);
            let mut record: Self = serde_json::from_value(record)?;
            record.forget_outside();
            Ok(record)
        });
        record.unwrap_or_else(|error| {
            warn!("can't read '{}': {error}", path.display());
            Self::default()
        })
    }

    /// Forgets files outside of the `minecraft` folder, which a shared instance could bring
    /// along.
    fn forget_outside(&mut self) {
        let is_inside = |path: &String| ensure_is_relative(path).is_ok();
        self.files.retain(|path, _| is_inside(path));
        for pack in &mut self.added_packs {
            pack.files.retain(is_inside);
        }
        self.undos.retain(|undo| {
            let replaced = undo.replaced.iter().flat_map(|it| [&it.path, &it.by]);
            undo.added.iter().chain(replaced).all(is_inside)
        });
    }

    /// Lets the pack that brought the file `old` have `new` instead.
    pub(super) fn follow(&mut self, old: &str, new: &str) {
        let files = self.added_packs.iter_mut().flat_map(|it| &mut it.files);
        for path in files.filter(|it| *it == old) {
            new.clone_into(path);
        }
    }

    /// Forgets files that aren't in the `minecraft` folder anymore, blocking.
    pub(super) fn forget_missing(&mut self, minecraft: &Path) {
        let is_there = |path: &String| {
            minecraft.join(path).exists() || minecraft.join(off_path(path)).exists()
        };
        self.files.retain(|path, _| is_there(path));
        self.locked.retain(is_there);
        let origins: HashSet<_> = self.files.values().collect();
        self.twins.retain(|it| origins.contains(&it.origin));
    }

    /// The text of `content.json`.
    pub(super) fn into_json(mut self) -> serde_json::Result<Vec<u8>> {
        self.version = RECORD_VERSION;
        serde_json::to_vec_pretty(&self)
    }

    /// What a file from `origin` is on the other platform, if that's known.
    pub(super) fn twin_of(&self, origin: &InstalledProject) -> Option<&InstalledProject> {
        let twin = self.twins.iter().find(|it| it.origin == *origin)?;
        Some(&twin.other)
    }

    /// Whether a file from `origin` belongs to one of `projects` on any platform.
    pub(super) fn is_of(&self, origin: &InstalledProject, projects: &[ProjectKey]) -> bool {
        let is_its = |it: &InstalledProject| projects.contains(&it.key());
        is_its(origin) || self.twin_of(origin).is_some_and(is_its)
    }

    /// Whether the instance has it, where data packs don't count since they're only for one
    /// world.
    pub(super) fn has(&self, project: &ProjectKey) -> bool {
        !self.paths_of(slice::from_ref(project), None).is_empty()
    }

    /// Where the files of `projects` are, only data packs with a `world` and none without.
    pub(super) fn paths_of(&self, projects: &[ProjectKey], world: Option<&str>) -> Vec<String> {
        let files = self.files.iter();
        let files = files.filter(|(path, it)| world_of(path) == world && self.is_of(it, projects));
        files.map(|(path, _)| path.clone()).collect()
    }
}

impl Forb {
    /// Changes what's known about an instance's files, one change after the other, saving
    /// nothing if `change` fails.
    pub(super) async fn change_record<T: Send + 'static>(
        &self,
        folder: &GameFolder,
        change: impl FnOnce(&Self, &GameFolder, &mut ContentRecord) -> ForbResult<T> + Send + 'static,
    ) -> ForbResult<T> {
        let _lock = self.acquire_path_lock(folder.content()).await;
        let changed = blocking::unblock({
            let (forb, folder) = (self.clone(), folder.clone());
            move || {
                let mut record = load(&folder);
                let result = change(&forb, &folder, &mut record)?;
                ForbResult::Ok((record, result))
            }
        });
        let (record, result) = changed.await?;
        write_safe(&self.inner.dir, &folder.content(), record.into_json()?).await?;
        Ok(result)
    }
}

#[cfg(test)]
mod test_record {
    use std::fs;

    use super::ContentRecord;

    #[test]
    fn forgets_platforms_that_are_gone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("content.json");
        let origin =
            |platform: &str| format!(r#"{{"platform":"{platform}","project":"a","version":"1"}}"#);
        let (known, gone) = (origin("modrinth"), origin("planetminecraft"));
        let undo = |origin: &str| {
            let replaced = format!(r#"{{"path":"a","sha1":"b","origin":{origin},"by":"c"}}"#);
            format!(r#"{{"replaced":[{replaced}],"added":[]}}"#)
        };
        let text = format!(
            r#"{{"version":1,"pack":{gone},"files":{{"mods/a.jar":{known},"mods/b.jar":{gone}}},
            "undos":[{},{}],"locked":["mods/b.jar"],
            "twins":[{{"origin":{known},"other":{gone}}},{{"origin":{known},"other":{known}}}],
            "added_packs":[{{"name":"p","origin":{gone},"files":[],"on":true}}]}}"#,
            undo(&known),
            undo(&gone),
        );
        fs::write(&path, text).unwrap();
        let record = ContentRecord::load(&path);
        assert_eq!(record.pack, None);
        assert_eq!(Vec::from_iter(record.files.keys()), ["mods/a.jar"]);
        assert_eq!((record.undos.len(), record.twins.len()), (1, 1));
        assert_eq!(record.added_packs[0].origin, None);
        assert!(record.locked.contains("mods/b.jar"));

        // Somebody else could have written it.
        let text = format!(
            r#"{{"version":1,"files":{{"../../a":{known},"/etc/hosts":{known},"mods/a.jar":{known}}},
            "undos":[{{"replaced":[],"added":["../a"]}}],
            "added_packs":[{{"name":"p","origin":null,"files":["../../b","mods/c.jar"],"on":true}}]}}"#
        );
        fs::write(&path, text).unwrap();
        let record = ContentRecord::load(&path);
        assert_eq!(Vec::from_iter(record.files.keys()), ["mods/a.jar"]);
        assert_eq!(record.added_packs[0].files, ["mods/c.jar"]);
        assert!(record.undos.is_empty());

        // A file without any of these still works.
        fs::write(&path, r#"{"version":1,"files":{}}"#).unwrap();
        assert_eq!(ContentRecord::load(&path).version, 1);
    }
}
