//! What the description in a mod's jar says, for every mod loader.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

use serde::{Deserialize, de::IgnoredAny};
use serde_json::Value;
use zip::ZipArchive;

use super::range::{in_fabric_range, in_maven_range};
use crate::{
    LoaderKind,
    archive::{ZipFile, read_zip},
};

/// Descriptions that are bigger aren't read.
const MAX_BYTES: u64 = 1024 * 1024;
/// Bigger pictures aren't read either.
const MAX_ICON_BYTES: u64 = 8 * 1024 * 1024;
/// Mods inside of mods are read in memory.
const MAX_INNER_BYTES: u64 = 32 * 1024 * 1024;

/// What a mod's makers say about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModInfo {
    /// What other mods call it, e.g., "sodium".
    pub(crate) id: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) description: Option<String>,
    /// The mod loaders that it says it's for.
    pub(crate) loaders: Vec<LoaderKind>,
    /// Whether servers can't load it.
    pub(crate) is_only_for_players: bool,
    /// Whether it says nothing but can be opened, like a library.
    pub(super) is_library: bool,
    /// The other IDs that it has, also from mods inside of it.
    pub(crate) provides: Vec<String>,
    /// The IDs of mods that it doesn't work without.
    pub(crate) needs: Vec<String>,
    /// The versions of other mods that it needs, by ID, where one of them has to fit.
    pub(super) wants: Vec<(String, Vec<Range>)>,
    /// The versions of other mods that it doesn't work with, by ID.
    pub(super) breaks: Vec<(String, Vec<Range>)>,
    /// The versions of Minecraft that it works with, where one of them has to fit.
    pub(super) minecraft: Vec<Range>,
    /// What it needs with each of its mod loaders, if that's more than one.
    pub(super) by_loader: Vec<(LoaderKind, Vec<String>, Vec<Range>)>,
    /// The path of its picture inside of the jar.
    pub(super) icon: Option<String>,
}

/// Versions of Minecraft, in the words of a mod loader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Range {
    Fabric(String),
    Maven(String),
}

impl Range {
    /// Whether the range has `version`, or `None` if Forb can't tell.
    fn has(&self, version_id: &str) -> Option<bool> {
        match self {
            Self::Fabric(range) => in_fabric_range(version_id, range),
            Self::Maven(range) => in_maven_range(version_id, range),
        }
    }
}

/// `fabric.mod.json`.
#[derive(Deserialize)]
struct FabricMod {
    id: String,
    name: Option<String>,
    version: Option<String>,
    /// A path, or paths by their width.
    #[serde(default)]
    icon: Value,
    description: Option<String>,
    environment: Option<Value>,
    #[serde(default)]
    provides: Vec<String>,
    /// Ranges of versions by ID.
    #[serde(default)]
    depends: BTreeMap<String, Value>,
    #[serde(default)]
    breaks: BTreeMap<String, Value>,
}

/// `quilt.mod.json`, only what's different.
#[derive(Deserialize)]
struct QuiltMod {
    quilt_loader: QuiltPart,
}

#[derive(Deserialize)]
struct QuiltPart {
    id: String,
    version: Option<String>,
    metadata: Option<QuiltAbout>,
    #[serde(default)]
    provides: Vec<QuiltProvided>,
    #[serde(default)]
    depends: Vec<QuiltNeed>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum QuiltProvided {
    Id(String),
    Full { id: String },
    Other(IgnoredAny),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum QuiltNeed {
    Id(String),
    Full {
        id: String,
        #[serde(default)]
        optional: bool,
    },
    /// One of several, or something newer.
    Other(IgnoredAny),
}

#[derive(Deserialize)]
struct QuiltAbout {
    name: Option<String>,
    description: Option<String>,
    #[serde(default)]
    icon: Value,
}

/// `mcmod.info` of mods for Forge before 1.13.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldMod {
    modid: String,
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    logo_file: Option<String>,
}

/// Whether one of `ranges` has `version`, or `None` if Forb can't tell.
pub(super) fn any_has(ranges: &[Range], version: &str) -> Option<bool> {
    let fits: Vec<_> = ranges.iter().map(|it| it.has(version)).collect();
    if fits.is_empty() || fits.contains(&Some(true)) {
        Some(true)
    } else if fits.contains(&None) {
        None
    } else {
        Some(false)
    }
}

/// One range or a list of them.
fn fabric_ranges(value: &Value) -> Vec<Range> {
    let ranges = match value {
        Value::Array(ranges) => ranges.iter().filter_map(Value::as_str).collect(),
        range => Vec::from_iter(range.as_str()),
    };
    let ranges = ranges.into_iter().map(|it| Range::Fabric(it.into()));
    ranges.collect()
}

/// The path of the biggest picture.
fn icon_of(icon: &Value) -> Option<String> {
    let icon = match icon {
        Value::Object(by_width) => {
            let width = |(width, _): &(&String, &Value)| width.parse::<u32>().ok();
            by_width.iter().max_by_key(width).map(|(_, path)| path)
        }
        path => Some(path),
    };
    icon.and_then(Value::as_str).map(str::to_owned)
}

impl ModInfo {
    /// What stays the same when the mod in `file` gets another version.
    pub(crate) fn identity<'a>(&'a self, file: &'a str) -> &'a str {
        self.id.as_deref().unwrap_or(file)
    }

    /// Whether it works with this version of Minecraft, or `None` if Forb can't tell.
    pub(super) fn fits_minecraft(&self, version_id: &str) -> Option<bool> {
        any_has(&self.minecraft, version_id)
    }

    /// Reads the description in a jar, which is empty if that fails, blocking.
    pub(crate) fn read(jar: &Path) -> Self {
        let Some(mut archive) = open(jar) else {
            return Self::default();
        };
        let mut read = |name: &str| {
            let mut text = String::new();
            let file = archive.by_name(name).ok()?;
            file.take(MAX_BYTES).read_to_string(&mut text).ok()?;
            Some(text)
        };

        let descriptions = [
            ("META-INF/neoforge.mods.toml", LoaderKind::NeoForge),
            ("META-INF/mods.toml", LoaderKind::Forge),
            ("fabric.mod.json", LoaderKind::Fabric),
            ("quilt.mod.json", LoaderKind::Quilt),
            ("mcmod.info", LoaderKind::Forge),
        ];
        let mut found: Vec<Self> = Vec::new();
        for (name, loader) in descriptions {
            let Some(text) = read(name) else {
                continue;
            };
            let mut info = match name {
                "fabric.mod.json" => Self::from_fabric(&text),
                "quilt.mod.json" => Self::from_quilt(&text),
                "mcmod.info" => Self::from_old(&text),
                _ => Self::from_toml(&text),
            };
            if info.name.is_some() {
                info.loaders.push(loader);
                found.push(info);
            }
        }

        let loaders: Vec<_> = found.iter().flat_map(|it| it.loaders.clone()).collect();
        let is_only_for_players = found.iter().any(|it| it.is_only_for_players);
        let mut by_loader = Vec::new();
        if found.len() > 1 {
            by_loader.extend(
                found
                    .iter()
                    .map(|it| (it.loaders[0], it.needs.clone(), it.minecraft.clone())),
            );
        }
        let Some(mut info) = found.into_iter().next() else {
            return Self {
                is_library: true,
                ..Self::default()
            };
        };
        info.loaders = loaders;
        info.is_only_for_players = is_only_for_players;
        info.by_loader = by_loader;
        info.provides.extend(ids_inside(&mut archive));
        info
    }

    /// The same mod with what it needs on `loader`.
    pub(super) fn on_loader(mut self, loader: Option<LoaderKind>) -> Self {
        // These also run mods for the older one.
        let other = match loader {
            Some(LoaderKind::Quilt) => Some(LoaderKind::Fabric),
            Some(LoaderKind::NeoForge) => Some(LoaderKind::Forge),
            _ => None,
        };
        let of = |wanted| self.by_loader.iter().position(|it| Some(it.0) == wanted);
        if let Some(index) = of(loader).or_else(|| of(other)) {
            (_, self.needs, self.minecraft) = self.by_loader.swap_remove(index);
        }
        self
    }

    /// The bytes of its picture in `jar`, blocking.
    pub(super) fn read_icon(&self, jar: &Path) -> Option<Vec<u8>> {
        let path = self.icon.as_ref()?.trim_start_matches("./");
        let mut archive = open(jar)?;
        let file = archive.by_name(path.trim_start_matches('/')).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_ICON_BYTES).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    /// Reads `fabric.mod.json`, or returns nothing about the mod if that fails.
    pub(super) fn from_fabric(text: &str) -> Self {
        // Fabric allows line breaks inside of texts, which JSON doesn't.
        let text = text.replace(['\n', '\r', '\t'], " ");
        let Ok(found) = serde_json::from_str::<FabricMod>(&text) else {
            return Self::default();
        };
        let ranges = |of: &BTreeMap<String, Value>| {
            let ranges = of.iter().map(|(id, it)| (id.clone(), fabric_ranges(it)));
            ranges.collect::<Vec<_>>()
        };
        let minecraft = found.depends.get("minecraft").map(fabric_ranges);
        Self {
            icon: icon_of(&found.icon),
            name: Some(found.name.unwrap_or_else(|| found.id.clone())),
            id: Some(found.id),
            version: found.version.filter(|it| is_filled(it)),
            description: found.description,
            is_only_for_players: found.environment.is_some_and(|it| it == "client"),
            provides: found.provides,
            minecraft: minecraft.unwrap_or_default(),
            wants: ranges(&found.depends),
            breaks: ranges(&found.breaks),
            needs: found.depends.into_keys().collect(),
            ..Self::default()
        }
    }

    /// Reads `quilt.mod.json`, or returns nothing about the mod if that fails.
    fn from_quilt(text: &str) -> Self {
        let Ok(QuiltMod { quilt_loader: it }) = serde_json::from_str(text) else {
            return Self::default();
        };
        let (name, description, icon) = match it.metadata {
            Some(about) => (about.name, about.description, icon_of(&about.icon)),
            None => (None, None, None),
        };
        let needs = it.depends.into_iter().filter_map(|need| match need {
            QuiltNeed::Id(id)
            | QuiltNeed::Full {
                id,
                optional: false,
            } => Some(id),
            QuiltNeed::Full { .. } | QuiltNeed::Other(_) => None,
        });
        let provides = it
            .provides
            .into_iter()
            .filter_map(|provided| match provided {
                QuiltProvided::Id(id) | QuiltProvided::Full { id } => Some(id),
                QuiltProvided::Other(_) => None,
            });
        // "org.example:mod" is the mod "mod".
        let short = |id: String| id.rsplit(':').next().unwrap_or(&id).to_owned();
        Self {
            needs: needs.map(short).collect(),
            provides: provides.map(short).collect(),
            name: Some(name.unwrap_or_else(|| it.id.clone())),
            id: Some(it.id),
            version: it.version.filter(|it| is_filled(it)),
            description,
            icon,
            ..Self::default()
        }
    }

    /// Reads `mcmod.info`, or returns nothing about the mod if that fails.
    fn from_old(text: &str) -> Self {
        let text = text.replace(['\n', '\r', '\t'], " ");
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        // Some have a list, others an object with a list in it.
        let list = value.get("modList").unwrap_or(&value);
        let first = list.get(0).cloned().unwrap_or_default();
        let Ok(found) = serde_json::from_value::<OldMod>(first) else {
            return Self::default();
        };
        Self {
            name: Some(found.name.unwrap_or_else(|| found.modid.clone())),
            id: Some(found.modid),
            version: found.version.filter(|it| is_filled(it)),
            description: found.description,
            icon: found.logo_file.filter(|it| !it.is_empty()),
            ..Self::default()
        }
    }

    /// The first mod in the file, read with just enough TOML for that.
    fn from_toml(text: &str) -> Self {
        const MOD: &str = "[[mods]]";
        const NEED: &str = "[[dependencies.";
        let mut info = Self::default();
        let mut needs: Vec<TomlNeed> = Vec::new();
        let mut mods = 0;
        let mut logo = None;
        let mut section = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line.split('#').next().unwrap_or_default().trim_end();
                if section == MOD {
                    mods += 1;
                } else if section.starts_with(NEED) {
                    needs.push(TomlNeed::default());
                }
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            if section.starts_with(NEED)
                && let Some(need) = needs.last_mut()
            {
                need.read(key.trim(), value);
                continue;
            }
            let quote = value.chars().next().filter(|it| matches!(it, '"' | '\''));
            let value = quote.and_then(|quote| value[1..].split(quote).next());
            let Some(value) = value.filter(|it| is_filled(it)).map(str::to_owned) else {
                continue;
            };
            match (key.trim(), section) {
                ("modId", MOD) if mods > 1 => info.provides.push(value),
                (_, MOD) if mods > 1 => {}
                ("modId", MOD) => info.id = Some(value),
                ("displayName", MOD) => info.name = Some(value),
                ("version", MOD) => info.version = Some(value),
                // A mod can have these on its own, or the file for all of them.
                ("iconFile", MOD | "") => info.icon = Some(value),
                ("logoFile", MOD | "") => logo = Some(value),
                _ => {}
            }
        }
        // A logo is often a wide banner.
        info.icon = info.icon.or(logo);
        for need in needs.into_iter().filter(|it| !it.is_optional) {
            if need.id == "minecraft" {
                info.minecraft = Vec::from_iter(need.range.map(Range::Maven));
            }
            info.needs.push(need.id);
        }
        info
    }
}

/// An entry of `[[dependencies.<mod>]]`.
#[derive(Debug, Default)]
struct TomlNeed {
    id: String,
    range: Option<String>,
    is_optional: bool,
}

impl TomlNeed {
    /// Takes over one line of the entry.
    fn read(&mut self, key: &str, value: &str) {
        let value = value
            .split('#')
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches(['"', '\'']);
        match key {
            "modId" => self.id = value.into(),
            "versionRange" => self.range = Some(value.into()),
            // Forge and older versions of NeoForge.
            "mandatory" => self.is_optional |= value == "false",
            "type" => self.is_optional |= !value.eq_ignore_ascii_case("required"),
            // The player's game doesn't need it.
            "side" => self.is_optional |= value.eq_ignore_ascii_case("server"),
            _ => {}
        }
    }
}

/// The IDs of the mods that are packed into a jar.
fn ids_inside(archive: &mut ZipFile) -> Vec<String> {
    let names: Vec<_> = archive
        .file_names()
        .flatten()
        .map(|it| it.into_owned())
        .collect();
    let is_mod = |name: &&String| {
        let folders = ["META-INF/jars/", "META-INF/jarjar/"];
        name.ends_with(".jar") && folders.iter().any(|it| name.starts_with(it))
    };
    let mut ids = Vec::new();
    for name in names.iter().filter(is_mod) {
        let mut bytes = Vec::new();
        let Ok(file) = archive.by_name(name) else {
            continue;
        };
        if file.take(MAX_INNER_BYTES).read_to_end(&mut bytes).is_err() {
            continue;
        }
        let Ok(mut inner) = ZipArchive::new(Cursor::new(bytes)) else {
            continue;
        };
        for name in [
            "fabric.mod.json",
            "quilt.mod.json",
            "META-INF/neoforge.mods.toml",
            "META-INF/mods.toml",
        ] {
            let mut text = String::new();
            let read = inner.by_name(name).is_ok_and(|file| {
                let read = file.take(MAX_BYTES).read_to_string(&mut text);
                read.is_ok()
            });
            if read {
                let info = match name {
                    "fabric.mod.json" => ModInfo::from_fabric(&text),
                    "quilt.mod.json" => ModInfo::from_quilt(&text),
                    _ => ModInfo::from_toml(&text),
                };
                ids.extend(info.id);
                ids.extend(info.provides);
                break;
            }
        }
    }
    ids
}

/// Opens a jar, blocking.
fn open(jar: &Path) -> Option<ZipFile> {
    read_zip(File::open(jar).ok()?).ok()
}

/// Some mods ship with placeholders, e.g., "${file.jarVersion}".
fn is_filled(text: &str) -> bool {
    !text.is_empty() && !text.contains("${")
}

#[cfg(test)]
mod test_mod_info {
    use std::{
        fs::File,
        io::{Cursor, Write},
    };

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::ModInfo;
    use crate::LoaderKind;

    #[test]
    fn knows_what_quilt_mods_provide() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("outer.jar");
        let jar = |files: &[(&str, &[u8])]| {
            let mut jar = ZipWriter::new(Cursor::new(Vec::new()));
            for (name, bytes) in files {
                jar.start_file(*name, SimpleFileOptions::default()).unwrap();
                jar.write_all(bytes).unwrap();
            }
            jar.finish().unwrap().into_inner()
        };
        let inner = jar(&[(
            "quilt.mod.json",
            br#"{"quilt_loader":{"id":"inner","provides":["org.example:old_inner",7]}}"#,
        )]);
        let outer = jar(&[
            (
                "quilt.mod.json",
                br#"{"quilt_loader":{"id":"outer","provides":[{"id":"lib","version":"1.0.0"},"flamingo"]}}"#,
            ),
            ("META-INF/jars/inner.jar", &inner),
        ]);
        std::fs::write(&path, outer).unwrap();

        let info = ModInfo::read(&path);
        assert_eq!(info.id.as_deref(), Some("outer"));
        assert_eq!(info.provides, ["lib", "flamingo", "inner", "old_inner"]);
    }

    #[test]
    fn knows_the_needs_of_each_loader() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("both.jar");
        let mut jar = ZipWriter::new(File::create(&path).unwrap());
        for (name, text) in [
            (
                "fabric.mod.json",
                r#"{"id":"a","environment":"client","depends":{"architectury":"*","minecraft":"~26.4"}}"#,
            ),
            (
                "META-INF/neoforge.mods.toml",
                "[[mods]]\nmodId=\"a\"\ndisplayName=\"A\"\n[[dependencies.a]]\nmodId=\"neo\"\ntype=\"required\"",
            ),
        ] {
            jar.start_file(name, SimpleFileOptions::default()).unwrap();
            jar.write_all(text.as_bytes()).unwrap();
        }
        jar.finish().unwrap();

        let on = |loader| ModInfo::read(&path).on_loader(Some(loader));
        assert!(on(LoaderKind::Fabric).is_only_for_players);
        assert_eq!(on(LoaderKind::Fabric).needs, ["architectury", "minecraft"]);
        assert_eq!(on(LoaderKind::Fabric).fits_minecraft("26.3"), Some(false));
        assert_eq!(on(LoaderKind::Quilt).needs, ["architectury", "minecraft"]);
        assert_eq!(on(LoaderKind::NeoForge).needs, ["neo"]);
        assert_eq!(on(LoaderKind::NeoForge).fits_minecraft("26.3"), Some(true));
    }

    #[test]
    fn reads_what_quilt_mods_need() {
        let text = r#"{"quilt_loader":{"id":"a","depends":["b",{"id":"org.c:c","versions":"*"},
            {"id":"d","optional":true},[{"id":"e"}]]}}"#;
        assert_eq!(ModInfo::from_quilt(text).needs, ["b", "c"]);
    }

    fn info(id: Option<&str>, name: &str, version: Option<&str>) -> ModInfo {
        ModInfo {
            id: id.map(Into::into),
            name: Some(name.into()),
            version: version.map(Into::into),
            ..ModInfo::default()
        }
    }

    #[test]
    fn finds_icons() {
        let fabric = |icon: &str| {
            let text = format!(r#"{{"id":"a","icon":{icon}}}"#);
            ModInfo::from_fabric(&text).icon
        };
        assert_eq!(fabric(r#""a.png""#).unwrap(), "a.png");
        let several = r#"{"16":"small.png","128":"big.png","32":"middle.png"}"#;
        assert_eq!(fabric(several).unwrap(), "big.png");
        assert_eq!(fabric("7"), None);

        let toml = |text: &str| ModInfo::from_toml(text).icon;
        let logo = "[[mods]]\nmodId=\"a\"\nlogoFile=\"logo.png\"\n";
        assert_eq!(toml(logo).unwrap(), "logo.png");
        assert_eq!(toml(&format!("iconFile='i.png'\n{logo}")).unwrap(), "i.png");
        assert_eq!(toml("[other]\nlogoFile=\"x.png\"\n[[mods]]\n"), None);
    }

    #[test]
    fn reads_fabric_mods() {
        let text = "{\"id\":\"sodium\",\"name\":\"Sodium\",\"version\":\"0.6.13\",\"description\":\"two\nlines\"}";
        assert_eq!(
            ModInfo::from_fabric(text),
            ModInfo {
                description: Some("two lines".into()),
                ..info(Some("sodium"), "Sodium", Some("0.6.13"))
            }
        );
        assert_eq!(
            ModInfo::from_fabric(r#"{"id":"a","version":"${version}"}"#),
            info(Some("a"), "a", None)
        );
        assert_eq!(ModInfo::from_fabric("nope"), ModInfo::default());
    }

    #[test]
    fn reads_neoforge_mods() {
        let text = "modLoader = \"javafml\"\nversion = \"wrong\"\n\n[[mods]] # first\nmodId=\"ae2\"\n\
                    version = \"19.2.1\" #mandatory\ndisplayName = 'Applied Energistics 2'\n\
                    description = '''\nversion = nonsense\n'''\n[[dependencies.ae2]]\nversion = \"9\"\n";
        assert_eq!(
            ModInfo::from_toml(text).name.as_deref(),
            Some("Applied Energistics 2")
        );
        let text = "[[mods]]\nversion=\"${file.jarVersion}\"\ndisplayName=\"JEI\"";
        assert_eq!(ModInfo::from_toml(text), info(None, "JEI", None));
        assert_eq!(ModInfo::from_toml(""), ModInfo::default());
    }
}
