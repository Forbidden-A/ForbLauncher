//! What a game starts with: its Java, window, commands, place and libraries.

use std::path::PathBuf;

use kdl::{KdlDocument, KdlNode};

use crate::settings::{
    SettingsProblem,
    reader::{Found, boolean, known, numbers, section, text, wrong},
    writer::{self, Section},
};

/// Who makes a Java that Forb can download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaVendor {
    Mojang,
    Azul,
    Adoptium,
}

impl JavaVendor {
    pub const ALL: [Self; 3] = [Self::Mojang, Self::Azul, Self::Adoptium];

    /// The name in settings and folders.
    pub fn id(self) -> &'static str {
        match self {
            Self::Mojang => "mojang",
            Self::Azul => "azul",
            Self::Adoptium => "adoptium",
        }
    }
}

/// Which Java runs the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JavaChoice {
    /// Exactly the version that Mojang chose, downloaded by Forb.
    From(JavaVendor),
    /// The player's own `java` program.
    Own(PathBuf),
}

impl JavaChoice {
    /// Reads a vendor's name or the path of a Java.
    pub(super) fn read(node: &KdlNode) -> Found<Self> {
        let choice = text(node)?;
        let vendor = JavaVendor::ALL.into_iter().find(|it| it.id() == choice);
        let path = PathBuf::from(choice);
        let own = path.is_absolute().then_some(Self::Own(path));
        known(node, vendor.map(Self::From).or(own))
    }

    /// Its text in the settings file.
    pub(super) fn text(&self) -> String {
        match self {
            Self::From(vendor) => vendor.id().into(),
            Self::Own(path) => path.to_string_lossy().into_owned(),
        }
    }
}

/// How the game's window opens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowSettings {
    /// Its width and height, where `None` leaves it to Minecraft.
    pub size: Option<(u32, u32)>,
    pub fullscreen: Option<bool>,
}

impl WindowSettings {
    const LONGEST_SIDE: u32 = 100_000;

    /// Uses what the player typed if both sides make sense.
    pub fn read_size(&mut self, width: &str, height: &str) {
        let side = |text: &str| -> Option<u32> {
            let side = text.trim().parse().ok()?;
            (1..=Self::LONGEST_SIDE).contains(&side).then_some(side)
        };
        self.size = side(width).zip(side(height));
    }

    /// Reads the section `window`.
    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            match node.name().value() {
                "size" => match numbers(node, 1..=Self::LONGEST_SIDE)?.as_slice() {
                    [width, height] => self.size = Some((*width, *height)),
                    _ => return wrong(node, SettingsProblem::WrongValue),
                },
                "fullscreen" => self.fullscreen = Some(boolean(node)?),
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    /// Writes the section `window`, leaving out what isn't set.
    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "window", is_unset) else {
            return;
        };
        let size = self.size.map(|(width, height)| [width, height]);
        section.set("size", size.map(|it| it.map(writer::number).to_vec()));
        section.boolean("fullscreen", self.fullscreen);
    }

    /// These settings, with `global` for what isn't set.
    pub(super) fn or(self, global: Self) -> Self {
        Self {
            size: self.size.or(global.size),
            fullscreen: self.fullscreen.or(global.fullscreen),
        }
    }
}

/// The player's own commands around a game, for a shell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commands {
    /// The game only starts if this works.
    pub before: Option<String>,
    /// Starts the game, whose own command is added at the end.
    pub wrapper: Option<String>,
    pub after: Option<String>,
}

impl Commands {
    /// Reads the section `commands`.
    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            // Empty switches off what's set for every game.
            let command = Some(text(node)?);
            match node.name().value() {
                "before" => self.before = command,
                "wrapper" => self.wrapper = command,
                "after" => self.after = command,
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    /// Writes the section `commands`, leaving out what isn't set.
    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "commands", is_unset) else {
            return;
        };
        section.text("before", self.before.as_deref());
        section.text("wrapper", self.wrapper.as_deref());
        section.text("after", self.after.as_deref());
    }

    /// These commands, with `global` for what isn't set.
    pub(super) fn or(self, global: Self) -> Self {
        Self {
            before: self.before.or(global.before),
            wrapper: self.wrapper.or(global.wrapper),
            after: self.after.or(global.after),
        }
    }
}

/// Where a game starts, instead of in its main menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartIn {
    /// The name of a world's folder.
    World(String),
    /// The address of a server.
    Server(String),
}

impl StartIn {
    /// Reads the section `start-in`, which has one place at most.
    pub(super) fn read(node: &KdlNode) -> Found<Option<Self>> {
        let nodes = section(node)?;
        let Some(first) = nodes.first() else {
            return Ok(None);
        };
        if let Some(second) = nodes.get(1) {
            return wrong(second, SettingsProblem::WrongValue);
        }

        let place = text(first)?;
        match first.name().value() {
            _ if place.trim().is_empty() => wrong(first, SettingsProblem::WrongValue),
            "world" => Ok(Some(Self::World(place))),
            "server" => Ok(Some(Self::Server(place))),
            _ => wrong(first, SettingsProblem::Unknown),
        }
    }

    /// Writes the section `start-in`, or removes it.
    pub(super) fn write(start_in: Option<&Self>, document: &mut KdlDocument) {
        let Some(mut section) = Section::open(document, "start-in", start_in.is_none()) else {
            return;
        };
        let (world, server) = match start_in {
            Some(Self::World(world)) => (Some(world.as_str()), None),
            Some(Self::Server(server)) => (None, Some(server.as_str())),
            None => (None, None),
        };
        section.text("world", world);
        section.text("server", server);
    }
}

/// The player's own copies of libraries that Minecraft uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnLibraries {
    pub glfw: Option<PathBuf>,
    pub openal: Option<PathBuf>,
    /// Minecraft uses it instead of GLFW since 26.2.
    pub sdl: Option<PathBuf>,
}

impl OwnLibraries {
    /// Reads the section `libraries`.
    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            let path = PathBuf::from(text(node)?);
            if !path.is_absolute() {
                return wrong(node, SettingsProblem::WrongValue);
            }
            match node.name().value() {
                "glfw" => self.glfw = Some(path),
                "openal" => self.openal = Some(path),
                "sdl" => self.sdl = Some(path),
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    /// Writes the section `libraries`, leaving out what isn't set.
    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "libraries", is_unset) else {
            return;
        };
        for (name, path) in self.all() {
            section.path(name, path);
        }
    }

    /// These libraries, with `global` for what isn't set.
    pub(super) fn or(self, global: Self) -> Self {
        Self {
            glfw: self.glfw.or(global.glfw),
            openal: self.openal.or(global.openal),
            sdl: self.sdl.or(global.sdl),
        }
    }

    /// The libraries, by the names that LWJGL has for them.
    pub(crate) fn all(&self) -> [(&'static str, Option<&PathBuf>); 3] {
        [
            ("glfw", self.glfw.as_ref()),
            ("openal", self.openal.as_ref()),
            ("sdl", self.sdl.as_ref()),
        ]
    }
}
