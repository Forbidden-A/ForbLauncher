//! Presets, which are folders with a `preset.json` and files that several instances share.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::{
    Forb, ForbError, ForbResult, Instance, InstanceId,
    dir::inside,
    game::copy_with_links,
    if_there::IfThere,
    instance::name,
    options::OPTIONS,
    settings::writer::quoted,
    trash::move_to_trash,
    write::{create_link, remove_link, replace, write_safe},
};

/// The file that says what a preset shares.
const PRESET: &str = "preset.json";
const PRESET_VERSION: u32 = 1;
/// Options that only make sense in one instance.
const OWN_OPTIONS: [&str; 5] = [
    "version",
    "resourcePacks",
    "incompatibleResourcePacks",
    "lastServer",
    "startedCleanly",
];

/// Something that a preset can share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SharedPart {
    /// Options and keys.
    Options,
    Servers,
    ResourcePacks,
    Shaders,
    Worlds,
    ModSettings,
}

impl SharedPart {
    pub const ALL: [Self; 6] = [
        Self::Options,
        Self::Servers,
        Self::ResourcePacks,
        Self::Shaders,
        Self::Worlds,
        Self::ModSettings,
    ];

    /// Its files, which are copied before and after a game.
    fn files(self) -> &'static [&'static str] {
        match self {
            Self::Options => &[OPTIONS, "optionsof.txt", "optionsshaders.txt"],
            Self::Servers => &["servers.dat"],
            _ => &[],
        }
    }

    /// Its folder, which is a link to the preset's.
    fn folder(self) -> Option<&'static str> {
        match self {
            Self::Options | Self::Servers => None,
            Self::ResourcePacks => Some("resourcepacks"),
            Self::Shaders => Some("shaderpacks"),
            Self::Worlds => Some("saves"),
            Self::ModSettings => Some("config"),
        }
    }

    /// Whether sharing it between different versions of Minecraft can break something.
    fn needs_same_version(self) -> bool {
        matches!(self, Self::Worlds | Self::ModSettings | Self::Options)
    }
}

/// Files that several instances have together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    /// Also the name of its folder.
    pub name: String,
    pub parts: Vec<SharedPart>,
}

/// `preset.json`.
#[derive(Serialize, Deserialize)]
struct PresetFile {
    version: u32,
    parts: Vec<SharedPart>,
}

/// Instances that share a part although their versions are different.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareConflict {
    pub part: SharedPart,
    pub instances: Vec<ConflictingInstance>,
}

/// An instance in a `ShareConflict`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictingInstance {
    pub name: String,
    pub version_id: String,
}

impl Preset {
    /// The conflicts between the `instances` that use it.
    pub fn conflicts<'a>(
        &self,
        instances: impl IntoIterator<Item = &'a Instance>,
    ) -> Vec<ShareConflict> {
        let users: Vec<_> = instances
            .into_iter()
            .filter(|it| it.preset.as_ref() == Some(&self.name))
            .collect();
        let is_different = |part: SharedPart| {
            let first = users.first();
            users.iter().any(|it| {
                first.is_some_and(|first| {
                    first.version_id != it.version_id
                        || (part == SharedPart::ModSettings
                            && first.loader_kind() != it.loader_kind())
                })
            })
        };
        let parts = self
            .parts
            .iter()
            .copied()
            .filter(|it| it.needs_same_version() && is_different(*it));
        let conflicts = parts.map(|part| ShareConflict {
            part,
            instances: users
                .iter()
                .map(|it| ConflictingInstance {
                    name: it.name.clone(),
                    version_id: it.version_id.clone(),
                })
                .collect(),
        });
        conflicts.collect()
    }
}

/// The lines of `options.txt` by name, in their order.
fn options(text: &str) -> Vec<(&str, &str)> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .collect()
}

/// `base` with the values of `newer`, without the ones that belong to one instance.
pub(crate) fn merged(base: &str, newer: &str) -> String {
    let newer: Vec<_> = options(newer)
        .into_iter()
        .filter(|(name, _)| !OWN_OPTIONS.contains(name))
        .collect();
    let mut left: HashMap<_, _> = newer.iter().copied().collect();
    let mut text = String::new();
    for (name, value) in options(base) {
        let value = left.remove(name).unwrap_or(value);
        text.push_str(&format!("{name}:{value}\n"));
    }
    for (name, value) in newer {
        if left.contains_key(name) {
            text.push_str(&format!("{name}:{value}\n"));
        }
    }
    text
}

/// Copies the files of `parts`, blocking.
fn copy_files(parts: &[SharedPart], from: &Path, to: &Path) -> ForbResult<()> {
    for file in parts.iter().flat_map(|it| it.files()) {
        let (source, target) = (from.join(file), to.join(file));
        if *file == OPTIONS {
            if let Some(newer) = fs::read_to_string(&source).if_there()? {
                let base = fs::read_to_string(&target).if_there()?.unwrap_or_default();
                replace(&target, merged(&base, &newer).as_bytes())?;
            }
        } else if source.is_file() {
            fs::copy(source, target)?;
        }
    }
    Ok(())
}

/// The name of a file or folder that came from the instance `owner`, e.g., "a (Mine).zip".
fn named_after(file: &Path, owner: &str) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match name.rsplit_once('.') {
        Some((stem, ending)) if file.is_file() => format!("{stem} ({owner}).{ending}"),
        _ => format!("{name} ({owner})"),
    }
}

/// Like `named_after`, with a number if `folder` has a file with that name, blocking.
fn free_name_after(folder: &Path, file: &Path, owner: &str) -> io::Result<String> {
    let mut name = named_after(file, owner);
    let mut number = 2;
    while fs::symlink_metadata(folder.join(&name))
        .if_there()?
        .is_some()
    {
        name = named_after(file, &format!("{owner} {number}"));
        number += 1;
    }
    Ok(name)
}

/// Makes a folder of an instance a link to the preset's, moving over what's in there,
/// blocking.
fn link_folder(minecraft: &Path, shared: &Path, folder: &str, owner: &str) -> ForbResult<()> {
    let (own, shared) = (minecraft.join(folder), shared.join(folder));
    fs::create_dir_all(&shared)?;
    match fs::symlink_metadata(&own).if_there()? {
        Some(metadata) if metadata.is_symlink() => {
            if fs::read_link(&own)? == shared {
                return Ok(());
            }
            remove_link(&own)?;
        }
        Some(_) => {
            for entry in fs::read_dir(&own)? {
                let entry = entry?;
                let (path, name) = (entry.path(), entry.file_name());
                if name == ".DS_Store" {
                    continue;
                }
                let mut dest = shared.join(&name);
                if dest.exists() {
                    // Both stay.
                    dest = shared.join(free_name_after(&shared, &path, owner)?);
                }
                if fs::rename(&path, &dest).is_err() {
                    // Another disk.
                    if path.is_dir() {
                        copy_with_links(&path, &dest)?;
                    } else {
                        fs::copy(&path, &dest)?;
                    }
                }
            }
            // Everything is in the shared folder now.
            fs::remove_dir_all(&own)?;
        }
        None => {}
    }
    create_link(&shared, &own)
}

/// Gives an instance its own copies of what's linked to a preset, except for the parts that
/// are `still_shared`, blocking.
fn unlink(minecraft: &Path, shared: &Path, still_shared: &[SharedPart]) -> ForbResult<()> {
    let parts = SharedPart::ALL.iter();
    let left = parts.filter(|it| !still_shared.contains(it));
    for folder in left.filter_map(|it| it.folder()) {
        let own = minecraft.join(folder);
        // The link is from before Forb's files moved, if they did.
        let preset = Path::new(shared.file_name().unwrap_or_default());
        let is_linked = fs::read_link(&own).is_ok_and(|it| it.ends_with(preset.join(folder)));
        if is_linked {
            remove_link(&own)?;
            if shared.join(folder).is_dir() {
                copy_with_links(&shared.join(folder), &own)?;
            }
        }
    }
    Ok(())
}

impl Forb {
    /// The folder of a preset, failing if `name` would leave the one for presets.
    fn preset_folder(&self, name: &str) -> ForbResult<PathBuf> {
        inside(&self.inner.dir.presets(), name)
    }

    /// Every preset, sorted by name.
    pub async fn presets(&self) -> ForbResult<Vec<Preset>> {
        let folder = self.inner.dir.presets();
        blocking::unblock(move || {
            let mut presets = Vec::new();
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if let Ok(bytes) = fs::read(entry.path().join(PRESET)) {
                    let file: PresetFile = match serde_json::from_slice(&bytes) {
                        Ok(file) => file,
                        Err(error) => {
                            warn!("can't read the preset '{name}': {error}");
                            continue;
                        }
                    };
                    presets.push(Preset {
                        name,
                        parts: file.parts,
                    });
                }
            }
            presets.sort_by_key(|it| it.name.to_lowercase());
            Ok(presets)
        })
        .await
    }

    /// Creates a preset, failing if there's one with this name.
    pub async fn create_preset(&self, preset: &Preset) -> ForbResult<()> {
        let name = name::checked(&preset.name)?;
        // It's also the name of a folder.
        if name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return Err(ForbError::InvalidName(name.into()));
        }
        let folder = self.inner.dir.presets();
        let wanted = name.to_lowercase();
        let is_taken = blocking::unblock(move || {
            let mut entries = fs::read_dir(folder).into_iter().flatten().flatten();
            entries.any(|it| it.file_name().to_string_lossy().to_lowercase() == wanted)
        });
        if is_taken.await {
            return Err(ForbError::NameTaken(name.into()));
        }
        self.save_preset(preset).await
    }

    /// Changes what a preset shares.
    pub async fn save_preset(&self, preset: &Preset) -> ForbResult<()> {
        let name = name::checked(&preset.name)?;
        let folder = self.preset_folder(name)?;
        async_fs::create_dir_all(&folder).await?;
        let file = PresetFile {
            version: PRESET_VERSION,
            parts: preset.parts.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&file)?;
        write_safe(&self.inner.dir, &folder.join(PRESET), bytes).await?;

        info!("saved the preset '{name}'");

        // What isn't shared anymore becomes everyone's own.
        for instance in self.instances().instances {
            if instance.preset.as_deref() == Some(name) {
                self.leave_folders(&instance, &folder, &preset.parts)
                    .await?;
            }
        }
        Ok(())
    }

    /// Gives an instance its own copies of what it doesn't share anymore.
    async fn leave_folders(
        &self,
        instance: &Instance,
        shared: &Path,
        still_shared: &[SharedPart],
    ) -> ForbResult<()> {
        let folder = instance.game_folder();
        let (shared, still_shared) = (shared.to_path_buf(), still_shared.to_vec());
        blocking::unblock(move || {
            folder.while_unused(|| unlink(&folder.minecraft(), &shared, &still_shared))
        })
        .await
    }

    /// Lets an instance use a preset or none, keeping copies of what it had, failing while
    /// a game runs in it.
    pub async fn set_preset(&self, id: &InstanceId, preset: Option<&str>) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        if let Some(old) = &instance.preset {
            let shared = self.preset_folder(old)?;
            self.leave_folders(&instance, &shared, &[]).await?;
        }
        if let Some(new) = preset {
            // The first one brings its files along.
            let known = self.presets().await?;
            let parts = known
                .into_iter()
                .find(|it| it.name == new)
                .ok_or_else(|| ForbError::UnknownPreset(new.into()))?;
            let (shared, folder) = (self.preset_folder(new)?, instance.game_folder());
            blocking::unblock(move || {
                let is_new = |file: &&&str| !shared.join(file).exists();
                let files = parts.parts.iter().flat_map(|it| it.files());
                for file in files.filter(is_new) {
                    let own = folder.minecraft().join(file);
                    if own.is_file() {
                        fs::copy(own, shared.join(file))?;
                    }
                }
                ForbResult::Ok(())
            })
            .await?;
        }
        self.change_line(id, "preset", preset.map(quoted)).await
    }

    /// Moves a preset to the Trash, leaving copies in its instances.
    pub async fn delete_preset(&self, name: &str) -> ForbResult<()> {
        for instance in self.instances().instances {
            if instance.preset.as_deref() == Some(name) {
                self.set_preset(&instance.id, None).await?;
            }
        }
        let folder = self.preset_folder(name)?;
        blocking::unblock(move || move_to_trash(&folder).map(drop)).await?;
        info!("deleted the preset '{name}'");
        Ok(())
    }

    /// The preset that an instance uses and its folder, or `None` if it's gone or never was there.
    async fn preset_of(&self, instance: &Instance) -> ForbResult<Option<(Preset, PathBuf)>> {
        let Some(name) = &instance.preset else {
            return Ok(None);
        };
        let presets = self.presets().await?;
        match presets.into_iter().find(|it| it.name == *name) {
            Some(preset) => Ok(Some((preset, self.preset_folder(name)?))),
            None => Ok(None),
        }
    }

    /// Gives an instance what its preset shares, before a game, returning the folder that
    /// the game needs in addition.
    pub(crate) async fn bring_shared(&self, instance: &Instance) -> ForbResult<Option<PathBuf>> {
        let Some((preset, shared)) = self.preset_of(instance).await? else {
            return Ok(None);
        };
        let folder = instance.game_folder();
        let owner = instance.name.replace(['/', '\\', ':'], " ");
        blocking::unblock(move || {
            let minecraft = folder.minecraft();
            fs::create_dir_all(&minecraft)?;
            copy_files(&preset.parts, &shared, &minecraft)?;
            for folder in preset.parts.iter().filter_map(|it| it.folder()) {
                link_folder(&minecraft, &shared, folder, &owner)?;
            }
            Ok(Some(shared))
        })
        .await
    }

    /// Gives the preset what changed in a game.
    pub(crate) async fn take_shared(&self, instance: &Instance) -> ForbResult<()> {
        if let Some((preset, shared)) = self.preset_of(instance).await? {
            let folder = instance.game_folder();
            blocking::unblock(move || copy_files(&preset.parts, &folder.minecraft(), &shared))
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod test_sharing {
    use std::{fs, path::Path};

    use futures::executor::block_on;

    use super::{Preset, SharedPart, merged};
    use crate::{
        Forb, ForbError, Instance,
        testing::{add, forb},
    };

    #[test]
    fn merges_options() {
        let base = "version:4325\nfov:0.5\nresourcePacks:[a]\n";
        let newer = "version:4000\nfov:1.0\nresourcePacks:[b]\nkey_key.jump:key.keyboard.j\n";
        let expected = "version:4325\nfov:1.0\nresourcePacks:[a]\nkey_key.jump:key.keyboard.j\n";
        assert_eq!(merged(base, newer), expected);
    }

    /// An instance with a world and a resource pack that say whose they are.
    fn instance(forb: &Forb, name: &'static str, fov: &'static str) -> Instance {
        add(forb, name, move |to| {
            fs::create_dir_all(to.join("saves/v1.2 world"))?;
            fs::create_dir(to.join("resourcepacks"))?;
            fs::write(to.join("saves/v1.2 world/level.dat"), name)?;
            fs::write(to.join("saves/.DS_Store"), "")?;
            fs::write(to.join("resourcepacks/a.zip"), name)?;
            Ok(fs::write(to.join("options.txt"), fov)?)
        })
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    #[test]
    fn new_presets_replace_nothing() {
        let (_root, forb) = forb();
        let create = |name: &str, parts: &[SharedPart]| {
            let (name, parts) = (name.into(), parts.to_vec());
            block_on(forb.create_preset(&Preset { name, parts }))
        };
        create("Main", &[SharedPart::Worlds]).unwrap();
        for name in ["Main", "main", " MAIN "] {
            let taken = create(name, &[]);
            assert!(matches!(taken, Err(ForbError::NameTaken(_))), "{name}");
        }
        for name in ["", "PvP / Main", "a\\b", "a:b", ".hidden"] {
            let invalid = create(name, &[]);
            assert!(matches!(invalid, Err(ForbError::InvalidName(_))), "{name}");
        }

        // One that can't be read doesn't take the others along.
        create("Broken", &[]).unwrap();
        let broken = forb.preset_folder("Broken").unwrap().join(super::PRESET);
        fs::write(broken, "{").unwrap();
        let presets = block_on(forb.presets()).unwrap();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].parts, [SharedPart::Worlds]);
    }

    #[test]
    fn instances_share_and_part_again() {
        let (_root, forb) = forb();
        let first = instance(&forb, "First", "fov:0.1\n");
        let second = instance(&forb, "Second", "fov:0.2\n");
        let preset = Preset {
            name: "Mine".into(),
            parts: vec![
                SharedPart::Options,
                SharedPart::ResourcePacks,
                SharedPart::Worlds,
            ],
        };
        block_on(forb.save_preset(&preset)).unwrap();
        let start = |instance: &Instance| {
            block_on(forb.set_preset(&instance.id, Some("Mine"))).unwrap();
            let shared = block_on(forb.find_instance(&instance.id)).unwrap();
            block_on(forb.bring_shared(&shared)).unwrap().unwrap();
            shared
        };
        let first = start(&first);
        let second = start(&second);

        // The first one brought its options, and everything else stays.
        let folder = |it: &Instance| it.minecraft_folder();
        let (one, two) = (folder(&first), folder(&second));
        assert_eq!(read(&two.join("options.txt")), "fov:0.1\n");
        for (path, owner) in [
            ("saves/v1.2 world/level.dat", "First"),
            ("saves/v1.2 world (Second)/level.dat", "Second"),
            ("resourcepacks/a.zip", "First"),
            ("resourcepacks/a (Second).zip", "Second"),
        ] {
            assert_eq!(read(&one.join(path)), owner);
            assert_eq!(read(&two.join(path)), owner);
        }
        assert!(!one.join("saves/.DS_Store").exists());

        // What changes in a game is there for the other one.
        fs::write(two.join("options.txt"), "fov:0.9\n").unwrap();
        block_on(forb.take_shared(&second)).unwrap();
        block_on(forb.bring_shared(&first)).unwrap();
        assert_eq!(read(&one.join("options.txt")), "fov:0.9\n");

        // They keep copies of what they had, also if only one part isn't shared anymore.
        let only_packs = Preset {
            parts: vec![SharedPart::ResourcePacks],
            ..preset
        };
        block_on(forb.save_preset(&only_packs)).unwrap();
        block_on(forb.delete_preset("Mine")).unwrap();
        assert!(block_on(forb.presets()).unwrap().is_empty());
        for minecraft in [&one, &two] {
            for folder in ["saves", "resourcepacks"] {
                let folder = minecraft.join(folder);
                assert!(!folder.is_symlink());
                assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
            }
        }
        fs::write(one.join("resourcepacks/a.zip"), "changed").unwrap();
        assert_eq!(read(&two.join("resourcepacks/a.zip")), "First");
        let first = block_on(forb.find_instance(&first.id)).unwrap();
        assert_eq!(first.preset, None);
    }

    #[test]
    fn changing_a_preset_copies_nothing_that_stays_shared() {
        let (_root, forb) = forb();
        let mut preset = Preset {
            name: "Mine".into(),
            parts: vec![SharedPart::Worlds, SharedPart::ResourcePacks],
        };
        block_on(forb.save_preset(&preset)).unwrap();
        let instances = ["First", "Second"].map(|name| instance(&forb, name, ""));
        for it in &instances {
            block_on(forb.set_preset(&it.id, Some("Mine"))).unwrap();
        }
        let start_all = || {
            for it in &instances {
                let it = block_on(forb.find_instance(&it.id)).unwrap();
                block_on(forb.bring_shared(&it)).unwrap().unwrap();
            }
        };
        let is_linked = |folder: &str| {
            let mut all = instances.iter();
            all.all(|it| it.minecraft_folder().join(folder).is_symlink())
        };
        let count = |folder: &str| {
            let shared = forb.preset_folder("Mine").unwrap().join(folder);
            fs::read_dir(shared).unwrap().count()
        };
        start_all();
        assert_eq!((count("saves"), count("resourcepacks")), (2, 2));

        preset.parts.push(SharedPart::Shaders);
        block_on(forb.save_preset(&preset)).unwrap();
        assert!(is_linked("saves") && is_linked("resourcepacks"));
        start_all();
        assert_eq!((count("saves"), count("resourcepacks")), (2, 2));

        preset.parts.retain(|it| *it != SharedPart::ResourcePacks);
        block_on(forb.save_preset(&preset)).unwrap();
        assert!(is_linked("saves") && !is_linked("resourcepacks"));
    }

    #[test]
    fn taken_names_keep_their_ending() {
        let root = tempfile::tempdir().unwrap();
        let (own, shared) = (root.path().join("own"), root.path().join("shared"));
        fs::create_dir_all(own.join("saves/v1.2 world")).unwrap();
        fs::create_dir_all(&shared).unwrap();
        fs::write(own.join("a.zip"), "").unwrap();
        for (file, expected) in [
            (
                "a.zip",
                ["a (Mine).zip", "a (Mine 2).zip", "a (Mine 3).zip"],
            ),
            (
                "saves/v1.2 world",
                [
                    "v1.2 world (Mine)",
                    "v1.2 world (Mine 2)",
                    "v1.2 world (Mine 3)",
                ],
            ),
        ] {
            for name in expected {
                let free = super::free_name_after(&shared, &own.join(file), "Mine").unwrap();
                assert_eq!(free, name);
                fs::write(shared.join(free), "").unwrap();
            }
        }
    }

    /// Presets are in Forb's own folder, which players can't allow themselves.
    #[cfg(unix)]
    #[test]
    fn sandboxed_games_reach_what_they_share() {
        let (_root, forb) = forb();
        let mine = instance(&forb, "Mine", "");
        let preset = Preset {
            name: "Mine".into(),
            parts: vec![SharedPart::Worlds],
        };
        block_on(forb.save_preset(&preset)).unwrap();
        block_on(forb.set_preset(&mine.id, Some("Mine"))).unwrap();
        let mine = block_on(forb.find_instance(&mine.id)).unwrap();
        let shared = block_on(forb.bring_shared(&mine)).unwrap().unwrap();
        let settings = crate::GameSettings::default();
        let java = Path::new("/not/there/bin/java");
        let folder = mine.game_folder();
        let sandbox = forb.sandbox(&mine.id, &folder, &settings, java, vec![shared]);
        let sandbox = block_on(sandbox);
        let sandbox = sandbox.unwrap().unwrap();
        let mut command = crate::sandbox::command(
            Some(&sandbox),
            Path::new("/bin/sh"),
            &std::collections::BTreeMap::new(),
        )
        .unwrap();
        command
            .args(["-c", "echo x > 'saves/v1.2 world/new'"])
            .current_dir(mine.minecraft_folder());
        assert!(block_on(command.status()).unwrap().success());
    }
}
