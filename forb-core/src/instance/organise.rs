//! How the player keeps their instances in order.

use std::{
    fs, io, iter,
    path::{Path, PathBuf},
};

use directories::UserDirs;
use tracing::info;

use super::{name, parent};
use crate::{
    AccountId, Forb, ForbError, ForbResult, Instance, InstanceId,
    if_there::IfThere,
    settings::writer::{boolean, quoted},
    trash::take_out,
    write::write_safe,
};

/// How the names of shortcuts end.
const SHORTCUT: &str = if cfg!(target_os = "linux") {
    "desktop"
} else {
    "forbplay"
};
/// What an argument starts with that has the ID of an instance to play.
const PLAY: &str = "play:";

/// Which newest version an instance always moves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follows {
    Releases,
    /// Snapshots too, whichever is newer.
    Snapshots,
}

impl Follows {
    /// Its name in `instance.kdl`.
    fn name(self) -> &'static str {
        match self {
            Self::Releases => "releases",
            Self::Snapshots => "snapshots",
        }
    }

    /// The one that `instance.kdl` calls `name`.
    pub(super) fn from_name(name: &str) -> Option<Self> {
        let all = [Self::Releases, Self::Snapshots];
        all.into_iter().find(|it| it.name() == name)
    }
}

/// How finished the updates are that an instance gets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Channel {
    /// Whatever the installed version is.
    #[default]
    Same,
    Release,
    Beta,
    Alpha,
}

impl Channel {
    pub const ALL: [Self; 4] = [Self::Same, Self::Release, Self::Beta, Self::Alpha];

    /// Its name in `instance.kdl`.
    fn name(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Release => "release",
            Self::Beta => "beta",
            Self::Alpha => "alpha",
        }
    }

    /// The one that `instance.kdl` calls `name`.
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }
}

/// What a copy of an instance takes along besides the settings of mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyParts {
    pub worlds: bool,
    pub mods: bool,
    pub resource_packs: bool,
    pub shaders: bool,
    pub options: bool,
    pub servers: bool,
    pub screenshots: bool,
    pub playtime: bool,
}

impl Default for CopyParts {
    /// Everything, but nobody played the copy yet.
    fn default() -> Self {
        Self {
            worlds: true,
            mods: true,
            resource_packs: true,
            shaders: true,
            options: true,
            servers: true,
            screenshots: true,
            playtime: false,
        }
    }
}

impl Forb {
    /// Puts the instance into a group, or takes it out of its group.
    pub async fn set_group(&self, id: &InstanceId, group: Option<&str>) -> ForbResult<()> {
        let group = group.map(name::checked).transpose()?;
        self.change_line(id, "group", group.map(quoted)).await
    }

    /// Gives a group another name.
    pub async fn rename_group(&self, old: &str, new: &str) -> ForbResult<()> {
        let mut result = Ok(());
        let instances = self.instances().instances.into_iter();
        for instance in instances.filter(|it| it.group.as_deref() == Some(old)) {
            // One that fails doesn't keep the others from moving.
            let moved = self.set_group(&instance.id, Some(new)).await;
            result = result.and(moved);
        }
        result
    }

    /// Says whether playing the instance counts.
    pub async fn set_counts_playtime(&self, id: &InstanceId, counts: bool) -> ForbResult<()> {
        // It counts unless the file says no.
        let line = (!counts).then(|| boolean(false));
        self.change_line(id, "count-playtime", line).await
    }

    /// Lets the instance move to each new version, before it starts.
    pub async fn set_follows(&self, id: &InstanceId, follows: Option<Follows>) -> ForbResult<()> {
        let line = follows.map(|it| quoted(it.name()));
        self.change_line(id, "follow", line).await
    }

    /// Chooses who plays the instance, where `None` is the account that's selected.
    pub async fn set_account(
        &self,
        id: &InstanceId,
        account: Option<&AccountId>,
    ) -> ForbResult<()> {
        let line = account.map(|it| quoted(&it.to_string()));
        self.change_line(id, "account", line).await
    }

    /// Chooses how finished the instance's updates have to be.
    pub async fn set_channel(&self, id: &InstanceId, channel: Channel) -> ForbResult<()> {
        let line = (channel != Channel::default()).then(|| quoted(channel.name()));
        self.change_line(id, "updates", line).await
    }

    /// Gives the instance a copy of `picture`, or its flower back.
    pub async fn set_icon(&self, id: &InstanceId, picture: Option<&Path>) -> ForbResult<()> {
        let folder = self.find_instance(id).await?.game_folder();
        let picture = picture.map(Path::to_path_buf);
        blocking::unblock(move || folder.set_icon(picture.as_deref())).await?;
        info!("changed the picture of '{id}'");
        self.refresh_instances().await
    }

    /// What the player wrote about the instance.
    pub async fn notes(&self, id: &InstanceId) -> ForbResult<String> {
        let path = self.find_instance(id).await?.game_folder().notes();
        let notes = blocking::unblock(move || fs::read_to_string(path)).await;
        Ok(notes.if_there()?.unwrap_or_default())
    }

    /// Saves what the player wrote about the instance.
    pub async fn save_notes(&self, id: &InstanceId, notes: String) -> ForbResult<()> {
        let path = self.find_instance(id).await?.game_folder().notes();
        write_safe(&self.inner.dir, &path, notes.into_bytes()).await?;
        info!("saved the notes of '{id}'");
        Ok(())
    }

    /// Makes a file on the desktop that starts the instance when it's opened.
    pub async fn make_shortcut(&self, id: &InstanceId) -> ForbResult<PathBuf> {
        let instance = self.find_instance(id).await?;
        let dirs = UserDirs::new().ok_or(ForbError::NoHomeDir)?;
        let desktop = dirs.desktop_dir().unwrap_or(dirs.home_dir()).to_path_buf();
        let name = name::file_name(&instance.name);
        let path = blocking::unblock(move || {
            // Another instance can have the same name.
            let is_free = |path: &PathBuf| {
                let there = fs::read_to_string(path);
                !path.exists() || there.is_ok_and(|it| it.contains(&instance.id.to_string()))
            };
            let names = iter::once(name.clone()).chain((2..).map(|it| format!("{name}-{it}")));
            let mut paths = names.map(|it| desktop.join(format!("{it}.{SHORTCUT}")));
            let path = paths.find(is_free).unwrap_or_default();
            write_shortcut(&path, &instance)?;
            ForbResult::Ok(path)
        })
        .await?;
        info!("made the shortcut '{}'", path.display());
        Ok(path)
    }

    /// The instance that a shortcut or an argument like "play:abc" starts.
    pub fn read_shortcut(&self, path: &Path) -> ForbResult<Option<InstanceId>> {
        if let Some(id) = path.to_str().and_then(|it| it.strip_prefix(PLAY)) {
            return Ok(InstanceId::from_text(id.to_owned()));
        }
        if path.extension().is_none_or(|it| it != SHORTCUT) {
            return Ok(None);
        }
        Ok(InstanceId::from_text(
            fs::read_to_string(path)?.trim().to_owned(),
        ))
    }

    /// Brings back the instance that was deleted last, failing if it isn't in the Trash
    /// anymore.
    pub async fn undo_delete(&self) -> ForbResult<()> {
        let _folders = self.inner.instances.folders.lock().await;
        let Some((trashed, path)) = self.inner.instances.last_deleted() else {
            return Ok(());
        };

        blocking::unblock(move || {
            let instances = parent(&path);
            let folder = path.file_name().unwrap_or_default().to_string_lossy();
            let name = name::free_name(&instances, &folder)?;
            take_out(&trashed, &instances.join(name)).map_err(|error| match error.kind() {
                io::ErrorKind::PermissionDenied => ForbError::StaysInTrash(folder.into_owned()),
                _ => error.into(),
            })
        })
        .await?;
        self.inner.instances.forget_deleted();
        info!("took an instance back from the Trash");
        self.read_instances().await.map(drop)
    }
}

/// Writes a file that plays the instance when it's opened with Forb.
#[cfg(not(target_os = "linux"))]
fn write_shortcut(path: &Path, instance: &Instance) -> io::Result<()> {
    fs::write(path, instance.id.to_string())
}

/// Writes what Linux calls a desktop entry.
#[cfg(target_os = "linux")]
fn write_shortcut(path: &Path, instance: &Instance) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let app = match crate::app() {
        Some(app) => app,
        None => std::env::current_exe()?,
    };
    fs::write(path, desktop_entry(&app, instance))?;
    // Desktops only start entries that are programs.
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// The text of a shortcut for Linux desktops.
#[cfg(target_os = "linux")]
fn desktop_entry(app: &Path, instance: &Instance) -> String {
    let icon = instance.game_folder().icon();
    let icon = icon.unwrap_or_else(|| "io.github.forbidden-a.forb".into());
    let mut program = String::new();
    for c in app.to_string_lossy().chars() {
        match c {
            // An entry has its own special characters below the ones of a program.
            '"' | '`' | '$' => program.extend(['\\', '\\', c]),
            '\\' => program.push_str(r"\\\\"),
            '%' => program.push_str("%%"),
            _ => program.push(c),
        }
    }
    let id = &instance.id;
    let text = |text: &str| text.replace('\\', r"\\");
    let (name, icon) = (text(&instance.name), text(&icon.to_string_lossy()));
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nIcon={icon}\n\
         Exec=\"{program}\" {PLAY}{id}\nCategories=Game;\n"
    )
}

#[cfg(all(test, target_os = "linux"))]
mod test_organise {
    use std::path::Path;

    use super::desktop_entry;
    use crate::testing::{add, forb};

    #[test]
    fn a_desktop_entry_plays_the_instance() {
        let (_root, forb) = forb();
        let instance = add(&forb, "Mine", |_| Ok(()));
        let id = instance.id.clone();
        let entry = desktop_entry(Path::new(r"/my $apps/100%/a\b"), &instance);
        let expected = format!(r#"Exec="/my \\$apps/100%%/a\\\\b" play:{id}"#);
        assert!(entry.contains(&expected), "{entry}");
        assert!(
            entry.contains("\nName=Mine\nIcon=io.github.forbidden-a.forb\n"),
            "{entry}"
        );

        let read = |text: &str| forb.read_shortcut(Path::new(text)).unwrap();
        assert_eq!(read(&format!("play:{id}")), Some(id));
        assert_eq!(read("/a/pack.mrpack"), None);
    }
}
