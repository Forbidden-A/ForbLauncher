//! Systems where Forb has no sandbox.

use std::{ffi::OsString, io, path::Path, process::Command};

use super::{OwnFolders, profile::Profile};
use crate::{ForbError, ForbResult, InstanceId, game::GameFolder};

/// Nothing makes one.
pub(super) enum Confinement {}

impl Confinement {
    pub(super) fn new(_: &Profile, _: &str, _: &InstanceId) -> ForbResult<Self> {
        Err(ForbError::UnsupportedOs)
    }

    pub(super) fn command(&self, _: &Path) -> io::Result<Command> {
        match *self {}
    }

    pub(super) fn variables(&self) -> &[(&'static str, OsString)] {
        match *self {}
    }
}

pub(super) fn own_folders(_: &InstanceId, _: &GameFolder) -> ForbResult<OwnFolders> {
    Err(ForbError::UnsupportedOs)
}
