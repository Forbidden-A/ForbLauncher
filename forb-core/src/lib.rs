//! Forb without its window: instances, accounts, downloads, games and everything else.

// One test for Windows has to run before the others, see `appcontainer.rs`.
#![cfg_attr(all(windows, test), deny(unsafe_code))]
#![cfg_attr(not(all(windows, test)), forbid(unsafe_code))]
#![warn(unreachable_pub)]

mod account;
mod archive;
mod content;
mod counted;
mod day;
mod defaults;
mod dir;
mod discord;
mod download;
mod error;
mod export;
mod forb;
mod game;
mod hidden;
mod http;
mod if_there;
mod import;
mod instance;
mod java;
mod kits;
mod last_window;
mod lines;
mod loader;
mod lock;
mod malware;
mod metadata;
mod mojang;
mod news;
mod opinions;
mod options;
mod own_log;
mod platform;
mod sandbox;
mod scene;
mod self_update;
mod server;
mod settings;
mod sharing;
mod signature;
mod storage;
mod system;
mod task;
#[cfg(test)]
mod testing;
mod themes;
mod trash;
mod versions;
mod walk;
mod write;

pub use account::{
    Account, AccountId, AccountsSnapshot, Back, Camera, Cape, Drawing, Looks, SavedSkin,
    SignInError, SignInStep, Skin, draw_cape, draw_player,
};
pub use content::{
    AddedFiles, BadMod, FileKind, GameMode, InstanceContent, LastPlace, LogFile, LogKind, Mod,
    ModLine, ModProblem, ModSort, ModView, NamedMod, Pack, ProblemSearch, Screenshot,
    ScreenshotSort, Server, ServerStatus, ShownMods, WhereTo, World, WorldBackup,
    arrange_screenshots,
};
pub use day::Day;
pub use dir::{Dir, app, runs_as_copy};
pub use discord::can_show_on_discord;
pub use download::{
    ActiveCheck, ActiveDownload, DownloadsSnapshot, Hash, Hex, RemoteProvider, StrugglingDownload,
};
pub use error::{ForbError, ForbResult};
pub use export::{Export, ExportKind, ExportPart};
pub use forb::Forb;
pub use game::{
    CrashReason, Game, GameEnd, GameLink, GameLogEntry, GameLogLevel, GameLogSource, GamesSnapshot,
    LeftGame, PlayOptions, PlayState, Sample, Session, Spike, SpikeCause,
};
pub use http::{NetworkError, TimeoutKind};
pub use import::{ImportProblem, ImportableInstance, OtherLauncher};
pub use instance::{
    BrokenInstance, Channel, CopyParts, Flower, Follows, Frame, Instance, InstanceId,
    InstancesSnapshot, LibrarySort, Panel, Panels, Scenery,
};
pub use java::{ArgumentProblem, FoundJava, Java};
pub use kits::Kit;
pub use last_window::{LastTab, LastWindow, WindowPlace};
pub use loader::{Loader, LoaderKind, LoaderVersion};
pub use metadata::MetadataKind;
pub use news::{News, ReleaseNotes};
pub use opinions::{JavaReason, KosmicKrisp, Opinions};
pub use platform::{
    AddedPack, BlockedDownload, Category, Collection, FoundProjects, FoundUpdates,
    InstalledProject, LinkKind, NewDownload, NewDownloads, PackAbout, PageText, Picture, Platform,
    PreviousPack, Project, ProjectKind, ProjectPage, ProjectSearch, ProjectSort, ProjectVersion,
    Readiness, Suggested, SupportLinks, Unchecked, Update, collection_id, curseforge_search,
    downloads_folder,
};
#[cfg(windows)]
pub use sandbox::run_as_helper;
pub use sandbox::{Blocked, can_sandbox};
pub use scene::{
    Block, BoxColors, Daylight, WindowPicture, WindowShape, flower_box, one_flower, progress_box,
};
pub use self_update::ForbUpdate;
pub use server::{RunningServer, ServerSetup, ServerStart, can_host, own_address};
pub use settings::{
    ApiKey, Appearance, Background, Commands, GameSettings, GameSwitch, JavaChoice, JavaVendor,
    Language, LauncherSettings, LauncherSwitch, NetworkSettings, OwnLibraries, SandboxSettings,
    Settings, SettingsProblem, StartIn, Theme, TypedNetwork, WhilePlaying, WindowSettings,
    WrongNetwork,
};
pub use sharing::{ConflictingInstance, Preset, ShareConflict, SharedPart};
pub use storage::{Storage, StoragePart};
pub use system::{ComputerLoad, total_memory_mb};
pub use task::{Task, TaskKind, TaskPart, TaskPartKind, TaskPhase, TasksSnapshot};
pub use themes::{ImportedTheme, OwnPatch, OwnTheme, ThemeWatch, is_theme_file};
pub use versions::{GameVersion, GameVersions, IncludedVersions, VersionKind};
