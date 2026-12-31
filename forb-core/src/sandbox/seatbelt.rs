//! macOS's own sandbox for games.

use std::{ffi::OsString, io, path::Path, process::Command};

use forb_blackmagic::seatbelt::{self, UserFolder};

use super::{OwnFolders, profile::Profile};
use crate::{ForbError, ForbResult, InstanceId, game::GameFolder};

/// A compiled profile.
pub(super) struct Confinement {
    profile: seatbelt::Profile,
    /// Tells the system's libraries which folders are the game's own.
    variables: [(&'static str, OsString); 1],
}

impl Confinement {
    /// The system puts `tag` on every report about the game, blocking.
    pub(super) fn new(profile: &Profile, tag: &str, id: &InstanceId) -> ForbResult<Self> {
        let compiled = seatbelt::Profile::compile(&profile.text(tag), &profile.parameters()?);
        Ok(Self {
            profile: compiled.map_err(|error| ForbError::Sandbox(error.to_string()))?,
            variables: [("DIRHELPER_USER_DIR_SUFFIX", suffix(id).into())],
        })
    }

    /// Starts `program`, which enters the sandbox right before.
    pub(super) fn command(&self, program: &Path) -> io::Result<Command> {
        let mut command = Command::new(program);
        self.profile.confine(&mut command);
        Ok(command)
    }

    /// More variables for the game.
    pub(super) fn variables(&self) -> &[(&'static str, OsString)] {
        &self.variables
    }
}

/// The end of the names of the system's own folders for this game.
fn suffix(id: &InstanceId) -> String {
    format!("forb-{id}")
}

/// Where the system's libraries keep files for the game of an instance.
pub(super) fn own_folders(id: &InstanceId, _folder: &GameFolder) -> ForbResult<OwnFolders> {
    let suffix = suffix(id);
    Ok(OwnFolders {
        temp: UserFolder::Temp.path()?.join(&suffix),
        others: vec![
            UserFolder::Own.path()?.join(&suffix),
            UserFolder::Cache.path()?.join(&suffix),
        ],
    })
}
