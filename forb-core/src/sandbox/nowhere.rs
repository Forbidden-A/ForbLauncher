//! Systems where Forb has no sandbox.

use std::{ffi::OsString, io, path::Path, process::Command};

use super::{OwnFolders, profile::Profile};
use crate::{ForbError, ForbResult, InstanceId, game::GameFolder};

/// Nothing makes one.
pub(super) enum Confinement {}

impl Confinement {
    /// Fails, as there's no sandbox here.
    pub(super) fn new(_: &Profile, _: &str, _: &InstanceId) -> ForbResult<Self> {
        Err(ForbError::UnsupportedOs)
    }

    /// Never runs, as nothing makes a `Confinement`.
    pub(super) fn command(&self, _: &Path) -> io::Result<Command> {
        match *self {}
    }

    /// Never runs either.
    pub(super) fn variables(&self) -> &[(&'static str, OsString)] {
        match *self {}
    }
}

/// Fails, as there's no sandbox here.
pub(super) fn own_folders(_: &InstanceId, _: &GameFolder) -> ForbResult<OwnFolders> {
    Err(ForbError::UnsupportedOs)
}
