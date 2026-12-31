//! What Forb chooses when the player didn't.

use std::{
    fs,
    path::{Path, PathBuf},
};

use directories::BaseDirs;

use crate::{
    Forb, ForbResult, GameSettings, GameSwitch, InstanceId, JavaChoice, JavaVendor, Loader,
    content::count_mods, mojang::models::JavaVersion, system::total_memory_mb,
};

/// Java 25 has everything that Forb wants, and Minecraft 26.1 needs it.
const MODERN: u32 = 25;
const MODERN_COMPONENT: &str = "java-runtime-epsilon";
/// Low pauses, smaller objects, and memory that's ready before the game needs it.
const MODERN_ARGUMENTS: [&str; 6] = [
    "-Xms2G",
    "-XX:+UseZGC",
    "-XX:+UseCompactObjectHeaders",
    "-XX:+AlwaysPreTouch",
    "-XX:+UseStringDeduplication",
    "-XX:+PerfDisableSharedMem",
];
/// Java 21's ZGC has short pauses only with generations.
const JAVA_21_ARGUMENTS: [&str; 6] = [
    "-Xms2G",
    "-XX:+UseZGC",
    "-XX:+ZGenerational",
    "-XX:+AlwaysPreTouch",
    "-XX:+UseStringDeduplication",
    "-XX:+PerfDisableSharedMem",
];
/// Short pauses, as far as older Javas can.
const OLD_ARGUMENTS: [&str; 4] = [
    "-XX:+UseG1GC",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:G1NewSizePercent=20",
    "-XX:MaxGCPauseMillis=50",
];
/// How much memory a game gets up to how many mods, in MB.
const MEMORY: [(usize, u32); 3] = [(0, 4096), (100, 6144), (250, 8192)];
/// How much it gets with more mods than that.
const MOST_MEMORY: u32 = 10240;

/// Why Forb chose a Java that Mojang didn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaReason {
    /// Mojang made it for this version.
    Mojang,
    /// It's newer, and works better.
    Newer,
}

/// What Forb uses for everything that the player didn't set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opinions {
    pub java: u32,
    pub java_reason: JavaReason,
    pub java_arguments: Vec<String>,
    pub memory_mb: u32,
    /// How many mods the memory is for.
    pub mods: usize,
}

/// The Java that Forb prefers for a version that Mojang made for `wanted`.
pub(crate) fn preferred_java(wanted: &JavaVersion, loader: Option<&Loader>) -> JavaVersion {
    if wanted.major_version == 21 && loader.is_none_or(Loader::runs_on_java_25) {
        JavaVersion {
            component: MODERN_COMPONENT.into(),
            major_version: MODERN,
        }
    } else {
        wanted.clone()
    }
}

/// The Java that Forb downloads if the player made `choice`, and who it's from.
pub(crate) fn java_to_download(
    wanted: &JavaVersion,
    loader: Option<&Loader>,
    choice: Option<&JavaChoice>,
) -> (JavaVersion, JavaVendor) {
    match choice {
        Some(JavaChoice::From(vendor)) => (wanted.clone(), *vendor),
        _ => (preferred_java(wanted, loader), JavaVendor::Mojang),
    }
}

/// What Java `major_version` runs best with.
pub(crate) fn arguments(major_version: u32) -> Vec<String> {
    let arguments: &[&str] = match major_version {
        MODERN.. => &MODERN_ARGUMENTS,
        21.. => &JAVA_21_ARGUMENTS,
        _ => &OLD_ARGUMENTS,
    };
    arguments.iter().map(|it| (*it).to_owned()).collect()
}

/// How much memory a game with this many mods gets, never more than half of all.
pub(crate) fn memory_mb(mods: usize) -> u32 {
    let step = MEMORY.iter().find(|(most, _)| mods <= *most);
    let memory = step.map_or(MOST_MEMORY, |(_, memory)| *memory);
    let half = total_memory_mb().and_then(|it| u32::try_from(it / 2).ok());
    half.map_or(memory, |half| memory.min(half))
}

impl Forb {
    /// What Forb uses for an instance where nobody set anything.
    pub async fn opinions(&self, id: &InstanceId) -> ForbResult<Opinions> {
        let instance = self.find_instance(id).await?;
        let minecraft = instance.minecraft_folder();
        let version = self.version_json(&instance.version_id).await?;
        let preferred = preferred_java(&version.java_version, instance.loader.as_ref());
        let java = preferred.major_version;
        let mods = blocking::unblock(move || count_mods(&minecraft)).await;
        Ok(Opinions {
            java,
            java_reason: if java == version.java_version.major_version {
                JavaReason::Mojang
            } else {
                JavaReason::Newer
            },
            java_arguments: arguments(java),
            memory_mb: memory_mb(mods),
            mods,
        })
    }
}

impl GameSettings {
    /// Fills in what nobody set, for a game with the mods in `minecraft` that runs on Java
    /// `java`, blocking.
    pub(crate) fn with_opinions(mut self, minecraft: &Path, java: u32) -> Self {
        let own = self.java_arguments.take();
        let has_memory = own.iter().flatten().any(|it| it.starts_with("-Xmx"));
        if self.memory_mb.is_none() && !has_memory {
            self.memory_mb = Some(memory_mb(count_mods(minecraft)));
        }
        let mut arguments = own.unwrap_or_else(|| arguments(java));
        // Java doesn't start if it may use less than it starts with.
        if self.memory_mb.is_some_and(|it| it < 2048) {
            arguments.retain(|it| it != "-Xms2G");
        }
        if self.is_on(GameSwitch::KosmicKrisp, None)
            && let Some(driver) = KosmicKrisp::find()
        {
            driver.add_to(&mut self, &mut arguments);
        }
        for (name, path) in self.libraries.all() {
            let Some(path) = path else {
                continue;
            };
            arguments.push(format!("-Dorg.lwjgl.{name}.libname={}", path.display()));
            self.sandbox.read.push(path.clone());
        }
        if let Some(port) = self.debug_port {
            arguments.push(format!(
                "-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:{port}"
            ));
        }
        self.java_arguments = Some(arguments);
        self
    }
}

/// Apple's Vulkan driver by Mesa, from an installed Vulkan SDK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KosmicKrisp {
    /// e.g., "1.4.370.0".
    pub version: String,
    driver: PathBuf,
    loader: PathBuf,
}

impl KosmicKrisp {
    /// The one that this version of Minecraft can use, if it's installed, blocking.
    pub fn for_version(version_id: &str) -> Option<Self> {
        // Older ones don't draw with Vulkan.
        is_at_least(version_id, 26, 4).then(Self::find).flatten()
    }

    /// The newest one in `~/VulkanSDK`, blocking.
    fn find() -> Option<Self> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        Self::in_folder(&BaseDirs::new()?.home_dir().join("VulkanSDK"))
    }

    /// The newest driver in a folder with Vulkan SDKs, blocking.
    fn in_folder(folder: &Path) -> Option<Self> {
        let sdks = fs::read_dir(folder).ok()?.flatten().filter_map(|entry| {
            let version = entry.file_name().into_string().ok()?;
            let root = entry.path().join("macOS");
            let found = Self {
                driver: root.join("share/vulkan/icd.d/libkosmickrisp_icd.json"),
                loader: root.join("lib/libvulkan.1.dylib"),
                version,
            };
            (found.driver.is_file() && found.loader.is_file()).then_some(found)
        });
        sdks.max_by_key(|sdk| {
            let numbers = sdk.version.split('.').map(|it| it.parse().unwrap_or(0));
            numbers.collect::<Vec<u32>>()
        })
    }

    /// Lets a game draw with it, unless the player's own variables or arguments say something else.
    fn add_to(&self, settings: &mut GameSettings, arguments: &mut Vec<String>) {
        const LIBRARY: &str = "-Dorg.lwjgl.vulkan.libname=";
        let variables = &mut settings.environment;
        if !variables.contains_key("VK_ICD_FILENAMES") {
            let driver = self.driver.display().to_string();
            variables.entry("VK_DRIVER_FILES".into()).or_insert(driver);
        }
        if !arguments.iter().any(|it| it.starts_with(LIBRARY)) {
            arguments.push(format!("{LIBRARY}{}", self.loader.display()));
        }
        // The sandbox only sees what a variable points to.
        let loader = self.loader.clone();
        let folder = loader.parent().map(Path::to_path_buf);
        settings.sandbox.read.extend(folder);
    }
}

/// Whether `version_id` is at least `year`.`drop`, e.g., 26.4 for "26.4-snapshot-2".
pub(crate) fn is_at_least(version_id: &str, year: u32, drop: u32) -> bool {
    let mut numbers = version_id.split(['.', '-']).map(str::parse::<u32>);
    match (numbers.next(), numbers.next()) {
        (Some(Ok(own_year)), Some(Ok(own_drop))) => (own_year, own_drop) >= (year, drop),
        _ => false,
    }
}

#[cfg(test)]
mod test_opinions {
    use std::{fs, path::Path};

    use super::{KosmicKrisp, MODERN, arguments, is_at_least, memory_mb, preferred_java};
    use crate::{GameSettings, Loader, LoaderKind, mojang::models::JavaVersion};

    #[test]
    fn takes_a_newer_java_where_that_is_safe() {
        let java = |major_version| JavaVersion {
            component: "mojangs".into(),
            major_version,
        };
        let loader = |kind, version: &str| Loader {
            kind,
            version: version.into(),
        };
        let chosen = |wanted, loader: Option<Loader>| {
            preferred_java(&java(wanted), loader.as_ref()).major_version
        };
        assert_eq!(chosen(21, None), MODERN);
        let chosen_with = |kind, version| chosen(21, Some(loader(kind, version)));
        assert_eq!(chosen_with(LoaderKind::Fabric, "0.16.14"), MODERN);
        assert_eq!(chosen_with(LoaderKind::Fabric, "0.16.9"), 21);
        assert_eq!(chosen_with(LoaderKind::Quilt, "0.30.2"), MODERN);
        assert_eq!(chosen_with(LoaderKind::Quilt, "0.31.0-beta.9"), MODERN);
        assert_eq!(chosen_with(LoaderKind::Quilt, "0.24.0"), 21);
        assert_eq!(chosen_with(LoaderKind::NeoForge, "21.1.268"), 21);
        assert_eq!(chosen_with(LoaderKind::Forge, "52.1.0"), 21);
        assert_eq!(chosen(8, None), 8);
        assert_eq!(chosen(17, Some(loader(LoaderKind::Forge, "47.4.0"))), 17);
    }

    #[test]
    fn what_the_player_set_wins() {
        let none = Path::new("/missing");
        let filled = GameSettings::default().with_opinions(none, 25);
        assert_eq!(filled.java_arguments, Some(arguments(25)));
        assert_eq!(filled.memory_mb, Some(memory_mb(0)));

        let own = GameSettings {
            java_arguments: Some(vec!["-Xmx3G".into()]),
            debug_port: Some(5005),
            ..GameSettings::default()
        };
        let filled = own.with_opinions(none, 25);
        assert_eq!(filled.memory_mb, None);
        let list = filled.java_arguments.unwrap();
        assert_eq!(list[0], "-Xmx3G");
        assert!(list[1].ends_with("address=127.0.0.1:5005"));
        assert_eq!(list.len(), 2);

        // Java doesn't start with more than it may use.
        let small = GameSettings {
            memory_mb: Some(1024),
            ..GameSettings::default()
        };
        let list = small.with_opinions(none, 25).java_arguments.unwrap();
        assert!(!list.iter().any(|it| it.starts_with("-Xms")));
    }

    #[test]
    fn finds_the_newest_driver() {
        let root = tempfile::tempdir().unwrap();
        for version in ["1.4.9.0", "1.4.350.0", "broken"] {
            let sdk = root.path().join(version).join("macOS");
            fs::create_dir_all(sdk.join("share/vulkan/icd.d")).unwrap();
            fs::create_dir_all(sdk.join("lib")).unwrap();
            fs::write(sdk.join("lib/libvulkan.1.dylib"), "").unwrap();
            if version != "broken" {
                let driver = "share/vulkan/icd.d/libkosmickrisp_icd.json";
                fs::write(sdk.join(driver), "").unwrap();
            }
        }
        let found = KosmicKrisp::in_folder(root.path()).unwrap();
        assert_eq!(found.version, "1.4.350.0");

        let mut settings = GameSettings::default();
        let mut arguments = vec!["-Dorg.lwjgl.vulkan.libname=mine".to_owned()];
        settings
            .environment
            .insert("VK_DRIVER_FILES".into(), "mine".into());
        found.add_to(&mut settings, &mut arguments);
        assert_eq!(settings.environment["VK_DRIVER_FILES"], "mine");
        assert_eq!(arguments.len(), 1);
    }

    #[test]
    fn compares_versions() {
        for version in ["26.4", "26.4-snapshot-2", "26.10.1", "27.1"] {
            assert!(is_at_least(version, 26, 4), "{version}");
        }
        for version in ["26.3.2", "1.21.11", "25w05a", "b1.7.3"] {
            assert!(!is_at_least(version, 26, 4), "{version}");
        }
    }
}
