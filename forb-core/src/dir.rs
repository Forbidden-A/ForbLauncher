//! Every folder and file that Forb uses, in one place.

use std::{
    env, fs,
    path::{self, Component, Path, PathBuf},
};

use directories::BaseDirs;

use crate::{AccountId, ForbError, ForbResult, Loader, if_there::IfThere, write::replace};

/// Says where the player moved the files.
pub(crate) const MOVED: &str = "moved-to.txt";
/// A folder with this name next to Forb makes it portable.
const PORTABLE: &str = "Forb data";

/// Every path Forb can read or write, sharing one root.
#[derive(Debug, Clone)]
pub struct Dir {
    root: PathBuf,
}

impl Dir {
    /// Uses `root` as the data root, creating it if missing.
    pub fn at(root: impl Into<PathBuf>) -> ForbResult<Self> {
        // A relative one would break once the game runs in its own folder.
        let root = path::absolute(root.into())?;
        fs::create_dir_all(&root)?;

        Ok(Self { root })
    }

    /// Where Forb's files are: next to a portable Forb, where the player moved them, or
    /// the OS's default place.
    pub fn installed() -> ForbResult<Self> {
        let default_root = Self::default_root()?;
        match fs::read_to_string(default_root.join(MOVED)) {
            Ok(moved) if Path::new(moved.trim()).is_dir() => Self::at(moved.trim()),
            Ok(moved) => Err(ForbError::NoDataFolder(moved.trim().into())),
            Err(_) => Self::at(default_root),
        }
    }

    /// Looks for Forb's files in `folder` from the next start on, or in the default place.
    pub fn use_folder(folder: Option<&Path>) -> ForbResult<()> {
        let pointer = Self::default_root()?.join(MOVED);
        match folder {
            Some(folder) => replace(&pointer, folder.display().to_string().as_bytes())?,
            None => {
                fs::remove_file(pointer).if_there()?;
            }
        }
        Ok(())
    }

    /// Where Forb's files are unless the player moved them: the folder next to a portable
    /// Forb, or the OS's default data root, e.g., ~/Library/Application Support/Forb.
    pub(crate) fn default_root() -> ForbResult<PathBuf> {
        if let Some(portable) = portable() {
            return Ok(portable);
        }
        let dirs = BaseDirs::new().ok_or(ForbError::NoHomeDir)?;
        Ok(dirs.data_dir().join("Forb"))
    }

    /// The folder that everything is in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What mod loaders need, except their libraries.
    pub(crate) fn loader_cache(&self) -> PathBuf {
        self.cache().join("loaders")
    }

    /// What a version of a mod loader changes about Minecraft.
    pub(crate) fn loader_profile(&self, loader: &Loader, version_id: &str) -> PathBuf {
        let Loader { kind, version } = loader;
        let name = format!("{}-{version_id}-{version}.json", kind.id());
        self.loader_cache().join(name)
    }

    /// What Forb itself writes down, a file for each run.
    pub(crate) fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// Forb's log from `age` runs ago.
    pub(crate) fn own_log(&self, age: usize) -> PathBuf {
        self.logs().join(format!("forb-{age}.log"))
    }

    /// What the player set for every game.
    pub(crate) fn settings(&self) -> PathBuf {
        self.root.join("settings.kdl")
    }

    /// Who can play, without the tokens in the keychain.
    pub(crate) fn accounts(&self) -> PathBuf {
        self.root.join("accounts.json")
    }

    /// Downloads in progress, emptied on start and quit.
    pub(crate) fn staging(&self) -> PathBuf {
        self.root.join("staging")
    }

    /// Everything about the game.
    pub(crate) fn minecraft(&self) -> PathBuf {
        self.root.join("minecraft")
    }

    /// Files that can be reused and used offline.
    pub(crate) fn cache(&self) -> PathBuf {
        self.minecraft().join("cache")
    }

    /// Where a cached file's fetch time and ETag are saved.
    pub(crate) fn sidecar(cache_file: &Path) -> PathBuf {
        cache_file.with_added_extension("meta")
    }

    /// Mojang's JSON files.
    pub(crate) fn mojang_cache(&self) -> PathBuf {
        self.cache().join("mojang")
    }

    /// Version manifest.
    pub(crate) fn manifest(&self) -> PathBuf {
        self.mojang_cache().join("version_manifest_v2.json")
    }

    /// Version JSONs.
    pub(crate) fn versions(&self) -> PathBuf {
        self.mojang_cache().join("versions")
    }

    /// Path to a specific version's JSON.
    pub(crate) fn version_json(&self, version_id: &str) -> PathBuf {
        self.versions().join(format!("{version_id}.json"))
    }

    /// Maven-style stored libraries.
    pub(crate) fn libraries(&self) -> PathBuf {
        self.minecraft().join("libraries")
    }

    /// Path to a specific library.
    pub(crate) fn library(&self, path: &str) -> ForbResult<PathBuf> {
        inside(&self.libraries(), path)
    }

    /// Path to a version's client jar.
    pub(crate) fn client_jar(&self, version_id: &str) -> PathBuf {
        self.libraries().join(format!(
            "net/minecraft/client/{version_id}/client-{version_id}.jar"
        ))
    }

    /// The assets of every version.
    pub(crate) fn assets(&self) -> PathBuf {
        self.minecraft().join("assets")
    }

    /// Path to an asset index, by hash since different indexes can share an id.
    pub(crate) fn asset_index(&self, sha1: &str) -> PathBuf {
        self.assets().join("indexes").join(format!("{sha1}.json"))
    }

    /// Path to a version's log config, by hash like the asset indexes.
    pub(crate) fn log_config(&self, sha1: &str) -> PathBuf {
        self.assets()
            .join("log_configs")
            .join(format!("{sha1}.xml"))
    }

    /// The assets themselves, named by their hashes.
    pub(crate) fn asset_objects(&self) -> PathBuf {
        self.assets().join("objects")
    }

    /// Path to an asset object, in a folder named after its first 2 characters.
    pub(crate) fn asset_object(&self, hash: &str) -> PathBuf {
        let parent = hash.get(..2).unwrap_or(hash);

        self.asset_objects().join(parent).join(hash)
    }

    /// Copies of mods and other files that instances share, by their SHA-1.
    pub(crate) fn store(&self) -> PathBuf {
        self.minecraft().join("store")
    }

    /// Path to a file in the store, in a folder named after its first 2 characters.
    pub(crate) fn store_file(&self, sha1: &str) -> ForbResult<PathBuf> {
        if sha1.len() != 40 || !sha1.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ForbError::UnsafePath(sha1.into()));
        }
        let sha1 = sha1.to_ascii_lowercase();
        Ok(self.store().join(&sha1[..2]).join(&sha1))
    }

    /// The player's instances.
    pub(crate) fn instances(&self) -> PathBuf {
        self.minecraft().join("instances")
    }

    /// Mojang's list of Javas.
    pub(crate) fn mojang_runtimes(&self) -> PathBuf {
        self.mojang_cache().join("java_runtimes.json")
    }

    /// The Javas that Forb downloaded.
    pub(crate) fn java(&self) -> PathBuf {
        self.root.join("java")
    }

    /// Themes that the player made.
    pub(crate) fn themes(&self) -> PathBuf {
        self.root.join("themes")
    }

    /// What every new instance gets.
    pub(crate) fn defaults(&self) -> PathBuf {
        self.root.join("defaults")
    }

    /// Mods to start with.
    pub(crate) fn kits(&self) -> PathBuf {
        self.root.join("kits.json")
    }

    /// The downloaded list of known malware.
    pub(crate) fn malware_list(&self) -> PathBuf {
        self.cache().join("malware.json")
    }

    /// The player's collection of skins.
    pub(crate) fn skins(&self) -> PathBuf {
        self.root.join("skins")
    }

    /// The skin that an account had when Forb looked last.
    pub(crate) fn known_skin(&self, account: &AccountId) -> PathBuf {
        self.cache().join("skins").join(format!("{account}.png"))
    }

    /// Pictures of instances' windows, which Forb can always draw again.
    pub(crate) fn windows(&self) -> PathBuf {
        self.cache().join("windows")
    }

    /// Files that several instances have together.
    pub(crate) fn presets(&self) -> PathBuf {
        self.minecraft().join("presets")
    }

    /// Lists and archives of Javas.
    pub(crate) fn java_cache(&self) -> PathBuf {
        self.cache().join("java")
    }

    /// The Javas from one vendor.
    pub(crate) fn java_vendor(&self, vendor: &str) -> PathBuf {
        self.java().join(vendor)
    }

    /// Where another Forb hands over what it should open.
    pub fn socket(&self) -> PathBuf {
        self.root().join("forb.sock")
    }

    /// Folder of an installed Java runtime.
    pub(crate) fn java_runtime(&self, vendor: &str, name: &str) -> ForbResult<PathBuf> {
        inside(&self.java_vendor(vendor), name)
    }

    /// Path to a runtime's file list, next to its folder.
    pub(crate) fn java_file_list(&self, vendor: &str, name: &str) -> ForbResult<PathBuf> {
        Ok(self
            .java_runtime(vendor, name)?
            .with_added_extension("json"))
    }

    /// Where it's saved that a runtime passed its check.
    pub(crate) fn java_check_record(&self, vendor: &str, name: &str) -> ForbResult<PathBuf> {
        Ok(self
            .java_runtime(vendor, name)?
            .with_added_extension("checked.json"))
    }
}

/// The folder of a portable Forb, e.g., on a USB stick.
fn portable() -> Option<PathBuf> {
    let app = app().or_else(|| env::current_exe().ok())?;
    let folder = app.parent()?.join(PORTABLE);
    folder.is_dir().then_some(folder)
}

/// The Forb.app, AppImage or forb.exe that Forb runs from, or `None` while it's being
/// developed.
pub fn app() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    if cfg!(target_os = "linux") {
        // Programs that another AppImage started have these too.
        let opened_at = env::var_os("APPDIR")?;
        let is_own = program.starts_with(fs::canonicalize(opened_at).ok()?);
        return is_own.then(|| env::var_os("APPIMAGE").map(Into::into))?;
    }
    if cfg!(windows) {
        return program.ends_with("forb.exe").then_some(program);
    }
    let mut parents = program.ancestors();
    parents
        .find(|it| it.extension() == Some("app".as_ref()))
        .map(Path::to_path_buf)
}

/// Whether macOS runs Forb from a copy that can't change, as it does with an app that's still
/// where a browser put it, so that Forb doesn't know where it really is.
pub fn runs_as_copy() -> bool {
    let program = env::current_exe().unwrap_or_default();
    let mut folders = program.components();
    cfg!(target_os = "macos") && folders.any(|it| it.as_os_str() == "AppTranslocation")
}

/// Fails unless `path` stays inside the folder it is joined to.
pub(crate) fn ensure_is_relative(path: &str) -> ForbResult<()> {
    let safe = !path.is_empty()
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)));

    safe.ok_or_else(|| ForbError::UnsafePath(path.into()))
}

/// Joins `path` to `folder`, failing if it would leave it.
pub(crate) fn inside(folder: &Path, path: &str) -> ForbResult<PathBuf> {
    ensure_is_relative(path).map(|()| folder.join(path))
}

/// The last part of a path or address.
pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A path for an argument, which has to be text.
pub(crate) fn text(path: &Path) -> ForbResult<String> {
    let text = path.to_str().map(str::to_owned);
    text.ok_or_else(|| ForbError::UnsafePath(path.display().to_string()))
}
