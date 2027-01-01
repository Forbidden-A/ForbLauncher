//! The pages of the window, each one a tab or a button at the top.

mod accounts;
mod all_updates;
pub(crate) mod files;
mod home;
mod import;
pub(crate) mod instance;
mod new_instance;
mod news;
mod playtime;
mod screenshots;
mod server;
mod settings;
mod skins;
mod support;
pub(crate) mod worlds;

pub(crate) use accounts::AccountsPage;
pub(crate) use all_updates::all_updates;
pub(crate) use files::FilesPage;
pub(crate) use home::HomePage;
pub(crate) use instance::InstancePage;
pub(crate) use new_instance::NewInstancePage;
pub(crate) use news::NewsPage;
pub(crate) use playtime::playtime;
pub(crate) use screenshots::ScreenshotsPage;
pub(crate) use server::ServerPage;
pub(crate) use settings::SettingsPage;
pub(crate) use skins::SkinsPage;
pub(crate) use support::SupportPage;
pub(crate) use worlds::PlacesPage;
