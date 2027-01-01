//! Every error of core, as data that the window turns into texts.

use std::{fs::TryLockError, io, sync::Arc, time::Duration};

use crate::{
    AccountId, Hash, InstanceId, Loader, NetworkError, RemoteProvider, SettingsProblem, SignInError,
};

/// What most of Forb returns.
pub type ForbResult<T> = std::result::Result<T, ForbError>;

/// Every way that Forb can fail.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ForbError {
    #[error("network error: {0}")]
    Network(#[from] NetworkError),
    #[error("unsupported OS")]
    UnsupportedOs,
    #[error("no home folder")]
    NoHomeDir,
    #[error("the sandbox needs bubblewrap")]
    NoBubblewrap,
    #[error("can't set up the sandbox: {0}")]
    Sandbox(String),
    #[error("no game may use '{0}'")]
    OffLimits(String),
    #[error("path '{0}' escapes its supposed parent")]
    UnsafePath(String),
    #[error("Forb's folder can't move into itself")]
    OwnFolder,
    #[error("path '{0}' is a directory")]
    NotAFile(String),
    #[error("io error: {0}")]
    Io(#[from] Arc<io::Error>),
    #[error("hash mismatch: '{path}' was expected to be '{expected}' but it's '{actual}'")]
    HashMismatch {
        expected: Hash,
        actual: Hash,
        path: String,
    },
    #[error("invalid content: '{path}' from '{origin}' failed its check")]
    InvalidContent { origin: String, path: String },
    #[error("another forb process is already running!")]
    AlreadyRunning,
    #[error("no Java {major_version} for this system")]
    JavaUnavailable { major_version: u32 },
    #[error("java at '{path}' doesn't work: {reason}")]
    BrokenJava { path: String, reason: String },
    #[error("this version needs Java {wanted}, not Java {found}")]
    WrongJava { found: u32, wanted: u32 },
    #[error("this computer is low on memory: {free} bytes are free")]
    LowMemory { free: u64 },
    #[error("the command '{command}' failed: {reason}")]
    CommandFailed { command: String, reason: String },
    #[error("instance '{0}' is in use, e.g., by a running game")]
    InstanceInUse(String),
    #[error("no instance with the ID '{0}'")]
    UnknownInstance(InstanceId),
    #[error("two instances have the ID '{0}'")]
    RepeatedInstance(InstanceId),
    #[error("'{0}' isn't a picture that Forb can show")]
    NotAPicture(String),
    #[error("'{0}' doesn't lead to a project on Modrinth or CurseForge")]
    NotAProject(String),
    #[error("'{0}' doesn't lead to a collection on Modrinth that everyone can see")]
    NotACollection(String),
    #[error("this instance isn't from a modpack that Forb knows")]
    NoModpack,
    #[error("there's no player with this name, or they have no skin")]
    NoSkin,
    #[error("the system doesn't let Forb take '{0}' out of the Trash")]
    StaysInTrash(String),
    #[error("this mod has no settings file")]
    NoSettingsFile,
    #[error("'{file}' is known malware: {name}, see {report}")]
    Malware {
        file: String,
        name: String,
        report: String,
    },
    #[error("can't add {}", .0.join(", "))]
    SomeNotAdded(Vec<String>),
    #[error("can't download '{name}': {reason}")]
    FileFailed {
        name: String,
        /// Whether something else arrived.
        is_damaged: bool,
        reason: String,
    },
    #[error("the session of an account ended")]
    SessionEnded { id: AccountId, name: String },
    #[error("macOS runs a copy of Forb that can't change")]
    RunsAsCopy,
    #[error("nothing fits for {}", .0.join(", "))]
    SomeDontFit(Vec<String>),
    #[error("there's nothing in the instance that a kit could have")]
    EmptyKit,
    #[error("the instance has no options yet")]
    NoOptions,
    #[error("the signature isn't right: {0}")]
    BadSignature(String),
    #[error("can't use the update: {0}")]
    BrokenUpdate(String),
    #[error("the server stopped: {0}")]
    ServerFailed(String),
    #[error("there's no preset called '{0}'")]
    UnknownPreset(String),
    #[error("a game or a download still needs it")]
    Busy,
    #[error("Forb's files should be in '{0}', which isn't there")]
    NoDataFolder(String),
    #[error("Forb is still looking for the mod that causes a problem here")]
    SearchRunning,
    #[error("no mod is switched on")]
    NoModsToSearch,
    #[error("mods need a mod loader")]
    NoLoader,
    #[error("a data pack needs a world")]
    NoWorld,
    #[error("the pack is for Minecraft {version_id}")]
    PackDoesntFit {
        version_id: String,
        loader: Option<crate::LoaderKind>,
    },
    #[error("can't tell what '{0}' is")]
    UnknownFile(String),
    #[error("'{0}' is already there")]
    NameTaken(String),
    #[error("too many changes in a short time")]
    TooManyChanges,
    #[error("Minecraft refused it: {0}")]
    MinecraftRefused(String),
    #[error("the website refused it: {0}")]
    UploadRefused(String),
    #[error("'{address}' doesn't answer: {reason}")]
    NoAnswer { address: String, reason: String },
    #[error("'{0}' can't be an instance's name")]
    InvalidName(String),
    #[error("'{path}', line {line}: {problem}")]
    InvalidSettings {
        path: String,
        line: usize,
        problem: SettingsProblem,
    },
    #[error("can't play version '{0}' yet")]
    UnsupportedVersion(String),
    #[error("version '{0}' has no server")]
    NoServer(String),
    #[error("can't sign in: {0}")]
    SignIn(#[from] SignInError),
    #[error("nobody is signed in")]
    NotSignedIn,
    #[error("can't use the system's keychain: {0}")]
    Keychain(String),
    #[error("a newer Forb made '{0}'")]
    TooNew(String),
    #[error("{loader} can't be installed: {reason}")]
    BrokenLoader { loader: Loader, reason: String },
    #[error("can't import '{0}'")]
    NotImportable(String),
    #[error("there's no key for CurseForge")]
    NoCurseForgeKey,
    #[error("CurseForge doesn't accept the key")]
    WrongCurseForgeKey,
    #[error("'{0}' has no version that fits")]
    NothingFits(String),
    #[error("can't use the modpack: {0}")]
    BrokenPack(String),
    #[error("can't use the theme: {0}")]
    BrokenTheme(String),
    #[error("Forb doesn't have the mod loader '{0}' yet")]
    UnsupportedLoader(String),
    #[error("unknown version: '{0}'")]
    UnknownVersion(String),
    #[error("failed to parse json: {0}")]
    Json(#[from] Arc<serde_json::Error>),
    #[error("{provider} is down, try again in {} min", (.retry_in.as_secs_f64() / 60.0).ceil())]
    ProviderDown {
        provider: RemoteProvider,
        retry_in: Duration,
    },
    #[error("can't reach {provider}, try again in {} s", .retry_in.as_secs_f64().ceil())]
    ProviderUnreachable {
        provider: RemoteProvider,
        retry_in: Duration,
    },
}

impl ForbError {
    /// Whether the player can start the game anyway.
    pub fn can_be_ignored(&self) -> bool {
        matches!(self, Self::WrongJava { .. } | Self::LowMemory { .. })
    }

    /// Whether the same can work a moment later.
    pub fn is_worth_a_retry(&self) -> bool {
        matches!(
            self,
            Self::Network(_)
                | Self::ProviderDown { .. }
                | Self::ProviderUnreachable { .. }
                | Self::HashMismatch { .. }
                | Self::InvalidContent { .. }
                | Self::FileFailed { .. }
        )
    }
}

impl From<io::Error> for ForbError {
    /// Wraps the error, as it has to be cloned.
    fn from(err: io::Error) -> Self {
        Self::Io(Arc::new(err))
    }
}

impl From<serde_json::Error> for ForbError {
    /// Wraps the error, as it has to be cloned.
    fn from(err: serde_json::Error) -> Self {
        Self::Json(Arc::new(err))
    }
}

impl From<TryLockError> for ForbError {
    /// Tells a lock that's taken apart from other errors.
    fn from(err: TryLockError) -> Self {
        match err {
            TryLockError::Error(error) => Self::from(error),
            TryLockError::WouldBlock => Self::AlreadyRunning,
        }
    }
}
