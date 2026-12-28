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
}

impl SandboxSettings {
    pub fn is_on(&self) -> bool {
        self.on.unwrap_or(true)
    }

    pub fn allows(&self, path: &Path, write: bool) -> bool {
        let read = self.read.iter().filter(|_| !write);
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

    pub fn forget(&mut self, path: &Path) {
        for paths in [&mut self.read, &mut self.write] {
            paths.retain(|it| it != path);
        }
    }

    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            let paths = || Ok(texts(node)?.into_iter().map(PathBuf::from).collect());
            match node.name().value() {
                "on" => self.on = Some(boolean(node)?),
                "read" => self.read = paths()?,
                "write" => self.write = paths()?,
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "sandbox", is_unset) else {
            return;
        };
        section.boolean("on", self.on);
        section.paths("read", &self.read);
        section.paths("write", &self.write);
    }

    /// The folders of both count.
    pub(super) fn or(self, global: Self) -> Self {
        let mut both = global;
        both.on = self.on.or(both.on);
        both.read.extend(self.read);
        both.write.extend(self.write);
        both
    }
}
