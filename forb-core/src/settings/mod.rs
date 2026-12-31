//! `settings.kdl`: reading, changing and saving what the player set.

use std::{fs, path::Path};

use kdl::KdlDocument;
use tracing::info;

use crate::{
    Dir, Forb, ForbResult,
    if_there::IfThere,
    settings::reader::{Found, once_each, wrong},
    write::write_safe,
};

pub use appearance::{Appearance, Background, Language, Theme};
pub use game::{GameSettings, GameSwitch};
pub use launcher::{
    ApiKey, LauncherSettings, LauncherSwitch, NetworkSettings, TypedNetwork, WhilePlaying,
    WrongNetwork,
};
pub use reader::SettingsProblem;
pub use sandbox::SandboxSettings;
pub use start::{Commands, JavaChoice, JavaVendor, OwnLibraries, StartIn, WindowSettings};

mod appearance;
mod game;
mod launcher;
pub(crate) mod reader;
mod sandbox;
mod start;
#[cfg(test)]
mod test_settings;
pub(crate) mod writer;

const SETTINGS_VERSION: i128 = 1;

/// Everything in `settings.kdl`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// For every instance that doesn't set its own.
    pub game: GameSettings,
    pub appearance: Appearance,
    pub launcher: LauncherSettings,
    pub network: NetworkSettings,
}

impl Forb {
    /// Reads `settings.kdl`, where missing means nothing is set.
    pub async fn settings(&self) -> ForbResult<Settings> {
        let path = self.inner.dir.settings();
        let mut settings = parse(&self.settings_text().await?, &path)?;
        let own = self.own_themes().await.unwrap_or_default();
        settings.appearance.prefer_own_themes(&own);
        Ok(settings)
    }

    /// Changes `settings.kdl` to `settings` without its comments, failing if the file has a
    /// mistake.
    pub async fn save_settings(&self, settings: &Settings) -> ForbResult<()> {
        let path = self.inner.dir.settings();
        let text = self.settings_text().await?;
        parse(&text, &path)?;

        let text = changed(&text, settings)?;
        write_safe(&self.inner.dir, &path, text.into_bytes()).await?;
        let old = self.inner.network.settings().curseforge_key;
        self.inner.network.use_settings(&settings.network);
        if settings.network.curseforge_key != old {
            self.inner.platforms.forget_unknown_mods();
        }
        info!("saved the settings");
        Ok(())
    }

    /// The text of `settings.kdl`, or of an empty one if it isn't there.
    async fn settings_text(&self) -> ForbResult<String> {
        let text = async_fs::read_to_string(self.inner.dir.settings()).await;
        Ok(text.if_there()?.unwrap_or_else(|| "version 1\n".into()))
    }
}

/// Reads `settings.kdl` before there's a `Forb`, blocking.
pub(crate) fn load(dir: &Dir) -> ForbResult<Settings> {
    let path = dir.settings();
    parse(&fs::read_to_string(&path)?, &path)
}

/// Changes `text` to `settings`, leaving everything else as the player wrote it.
fn changed(text: &str, settings: &Settings) -> ForbResult<String> {
    let mut document = writer::open(text, SETTINGS_VERSION)?;
    settings.game.write(&mut document);
    settings.appearance.write(&mut document);
    settings.launcher.write(&mut document);
    settings.network.write(&mut document);
    Ok(document.to_string())
}

/// Reads the text of a `settings.kdl`, where `path` is only for errors.
fn parse(text: &str, path: &Path) -> ForbResult<Settings> {
    reader::parse(text, path, SETTINGS_VERSION, read)
}

/// Reads every section of the settings.
fn read(document: &KdlDocument) -> Found<Settings> {
    let mut settings = Settings::default();
    for node in once_each(document)? {
        match node.name().value() {
            "version" => {}
            "appearance" => settings.appearance.read(node)?,
            "launcher" => settings.launcher.read(node)?,
            "network" => settings.network.read(node)?,
            _ if settings.game.read(node)? => {}
            _ => return wrong(node, SettingsProblem::Unknown),
        }
    }

    Ok(settings)
}
