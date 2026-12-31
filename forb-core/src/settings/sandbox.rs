//! What a game may reach outside of its folder.

use std::path::{Path, PathBuf};

use kdl::{KdlDocument, KdlNode};

use super::{reader::SettingsProblem, writer::Section};
use crate::settings::reader::{Found, boolean, section, texts, wrong};

/// What keeps mods away from the player's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxSettings {
    /// `None` means on.
    pub on: Option<bool>,
    /// Folders and files outside of the instance that the game can read.
    pub read: Vec<PathBuf>,
    /// The ones that it can also change.
    pub write: Vec<PathBuf>,
    /// The ones that it can read although they can hold logins, like hidden folders.
    pub read_anyway: Vec<PathBuf>,
}

impl SandboxSettings {
    /// Whether games run in the sandbox.
    pub fn is_on(&self) -> bool {
        self.on.unwrap_or(true)
    }

    /// Whether the player opened `path` to games, for changing it too if `write` is set.
    pub fn allows(&self, path: &Path, write: bool) -> bool {
        let read = self.read.iter().chain(&self.read_anyway);
        let read = read.filter(|_| !write);
        read.chain(&self.write).any(|it| path.starts_with(it))
    }

    /// Lets the game use `path` and everything in it.
    pub fn allow(&mut self, path: &Path, write: bool) {
        if !self.allows(path, write) {
            self.forget(path);
            let paths = if write {
                &mut self.write
            } else {
                &mut self.read
            };
            paths.push(path.to_path_buf());
        }
    }

    /// Lets the game read `path` and everything in it, after the player heard about the risk.
    pub fn allow_anyway(&mut self, path: &Path) {
        self.forget(path);
        self.read_anyway.push(path.to_path_buf());
    }

    /// Closes `path` again.
    pub fn forget(&mut self, path: &Path) {
        for paths in [&mut self.read, &mut self.write, &mut self.read_anyway] {
            paths.retain(|it| it != path);
        }
    }

    /// Reads the section `sandbox`.
    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            let paths = || Ok(texts(node)?.into_iter().map(PathBuf::from).collect());
            match node.name().value() {
                "on" => self.on = Some(boolean(node)?),
                "read" => self.read = paths()?,
                "write" => self.write = paths()?,
                "read-anyway" => self.read_anyway = paths()?,
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    /// Writes the section `sandbox`, leaving out what isn't set.
    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "sandbox", is_unset) else {
            return;
        };
        section.boolean("on", self.on);
        section.paths("read", &self.read);
        section.paths("write", &self.write);
        section.paths("read-anyway", &self.read_anyway);
    }

    /// The folders of both count.
    pub(super) fn or(self, global: Self) -> Self {
        let mut both = global;
        both.on = self.on.or(both.on);
        both.read.extend(self.read);
        both.write.extend(self.write);
        both.read_anyway.extend(self.read_anyway);
        both
    }
}
