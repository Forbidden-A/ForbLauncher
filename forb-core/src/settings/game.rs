//! Settings of a game: the ones for every instance, and an instance's own.

use std::collections::BTreeMap;

use kdl::{KdlDocument, KdlNode};

use super::{
    reader::SettingsProblem,
    sandbox::SandboxSettings,
    start::{Commands, JavaChoice, OwnLibraries, StartIn, WindowSettings},
    writer::{self, Section},
};
use crate::settings::reader::{Found, boolean, name, number, section, text, texts, wrong};

/// What the player can set for every game, or for one instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameSettings {
    /// How much memory Java may use, in MB, where `None` leaves it to Mojang or Java.
    pub memory_mb: Option<u32>,
    /// `None` uses Mojang's suggestions.
    pub java_arguments: Option<Vec<String>>,
    /// `None` uses Mojang's.
    pub java: Option<JavaChoice>,
    /// Whether a Java that doesn't fit needs the player's word, where `None` means yes.
    pub warnings: Option<bool>,
    /// The same for a computer that's low on memory.
    pub memory_warning: Option<bool>,
    pub environment: BTreeMap<String, String>,
    pub sandbox: SandboxSettings,
    pub window: WindowSettings,
    pub commands: Commands,
    pub start_in: Option<StartIn>,
    pub libraries: OwnLibraries,
    /// Whether the game draws with the newest installed KosmicKrisp, where `None` means no.
    pub kosmickrisp: Option<bool>,
    /// Whether a game on a battery gets lighter graphics, where `None` means no.
    pub battery: Option<bool>,
    /// Whether friends see the game in Discord, where `None` means yes.
    pub discord: Option<bool>,
    /// The port where a debugger can connect during one start.
    pub(crate) debug_port: Option<u16>,
}

/// Something about a game that's on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSwitch {
    Sandbox,
    /// Whether Forb says that the Java doesn't fit.
    Warnings,
    /// Whether Forb says that there's not much memory left.
    MemoryWarning,
    Fullscreen,
    Battery,
    KosmicKrisp,
    Discord,
}

impl GameSwitch {
    /// What counts without a choice.
    fn is_on_by_default(self) -> bool {
        matches!(
            self,
            Self::Sandbox | Self::Warnings | Self::MemoryWarning | Self::Discord
        )
    }
}

// What a form for these settings needs.
impl GameSettings {
    /// Whether something is on, by these settings, then by `global`, then by default.
    pub fn is_on(&self, switch: GameSwitch, global: Option<&Self>) -> bool {
        let choice = self.choice(switch);
        let inherited = global.and_then(|it| it.choice(switch));
        choice.or(inherited).unwrap_or(switch.is_on_by_default())
    }

    /// Switches something on or off, keeping only a choice that differs from the default.
    pub fn switch(&mut self, switch: GameSwitch, on: bool, global: Option<&Self>) {
        let is_on_without_choice = Self::default().is_on(switch, global);
        let choice = match switch {
            GameSwitch::Sandbox => &mut self.sandbox.on,
            GameSwitch::Warnings => &mut self.warnings,
            GameSwitch::MemoryWarning => &mut self.memory_warning,
            GameSwitch::Fullscreen => &mut self.window.fullscreen,
            GameSwitch::Battery => &mut self.battery,
            GameSwitch::KosmicKrisp => &mut self.kosmickrisp,
            GameSwitch::Discord => &mut self.discord,
        };
        *choice = (on != is_on_without_choice).then_some(on);
    }

    /// What the player chose, or `None` if they didn't.
    fn choice(&self, switch: GameSwitch) -> Option<bool> {
        match switch {
            GameSwitch::Sandbox => self.sandbox.on,
            GameSwitch::Warnings => self.warnings,
            GameSwitch::MemoryWarning => self.memory_warning,
            GameSwitch::Fullscreen => self.window.fullscreen,
            GameSwitch::Battery => self.battery,
            GameSwitch::KosmicKrisp => self.kosmickrisp,
            GameSwitch::Discord => self.discord,
        }
    }

    /// Uses every `NAME=value` line in `text` as a variable, returning the first line that
    /// isn't one.
    pub fn read_variables(&mut self, text: &str) -> Option<String> {
        self.environment.clear();
        let mut bad = None;
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match line.split_once('=') {
                Some((name, value)) if is_variable(name.trim()) && !value.contains('\0') => {
                    let name = name.trim().to_owned();
                    self.environment.insert(name, value.to_owned());
                }
                _ => bad = bad.or(Some(line.to_owned())),
            }
        }
        bad
    }
}

impl GameSettings {
    /// Reads `node` if it's one of the settings, and returns whether it was.
    pub(crate) fn read(&mut self, node: &KdlNode) -> Found<bool> {
        match node.name().value() {
            "java" => {
                for node in section(node)? {
                    match node.name().value() {
                        "memory-mb" => self.memory_mb = Some(number(node, 128..=1024 * 1024)?),
                        "arguments" => self.java_arguments = Some(texts(node)?),
                        "use" => self.java = Some(JavaChoice::read(node)?),
                        "warnings" => self.warnings = Some(boolean(node)?),
                        "memory-warning" => self.memory_warning = Some(boolean(node)?),
                        _ => return wrong(node, SettingsProblem::Unknown),
                    }
                }
            }
            "environment" => {
                for node in section(node)? {
                    let value = text(node)?;
                    if !is_variable(&name(node)) {
                        return wrong(node, SettingsProblem::WrongValue);
                    }
                    self.environment.insert(name(node), value);
                }
            }
            "sandbox" => self.sandbox.read(node)?,
            "window" => self.window.read(node)?,
            "commands" => self.commands.read(node)?,
            "start-in" => self.start_in = StartIn::read(node)?,
            "libraries" => self.libraries.read(node)?,
            "kosmickrisp" => self.kosmickrisp = Some(boolean(node)?),
            "save-battery" => self.battery = Some(boolean(node)?),
            "discord" => self.discord = Some(boolean(node)?),
            _ => return Ok(false),
        }

        Ok(true)
    }

    /// Changes `document` to these settings.
    pub(crate) fn write(&self, document: &mut KdlDocument) {
        let has_java = self.memory_mb.is_some()
            || self.java_arguments.is_some()
            || self.java.is_some()
            || self.warnings.is_some()
            || self.memory_warning.is_some();
        if let Some(mut java) = Section::open(document, "java", !has_java) {
            java.number("memory-mb", self.memory_mb);
            let arguments = self.java_arguments.as_ref();
            let arguments = arguments.map(|it| it.iter().map(|it| writer::quoted(it)).collect());
            java.set("arguments", arguments);
            java.text("use", self.java.as_ref().map(JavaChoice::text).as_deref());
            java.boolean("warnings", self.warnings);
            java.boolean("memory-warning", self.memory_warning);
        }

        let is_unset = self.environment.is_empty();
        if let Some(mut variables) = Section::open(document, "environment", is_unset) {
            let known = |node: &KdlNode| self.environment.contains_key(node.name().value());
            variables.nodes.nodes_mut().retain(known);
            for (name, value) in &self.environment {
                variables.text(name, Some(value));
            }
        }

        self.sandbox.write(document);
        self.window.write(document);
        self.commands.write(document);
        StartIn::write(self.start_in.as_ref(), document);
        self.libraries.write(document);
        for (name, value) in [
            ("kosmickrisp", self.kosmickrisp),
            ("save-battery", self.battery),
            ("discord", self.discord),
        ] {
            let value = value.map(|it| vec![writer::boolean(it)]);
            writer::set(document, name, value, 0);
        }
    }

    /// These settings, with `global` for everything they don't set.
    pub(crate) fn or(self, global: Self) -> Self {
        let mut environment = global.environment;
        environment.extend(self.environment);

        Self {
            memory_mb: self.memory_mb.or(global.memory_mb),
            java_arguments: self.java_arguments.or(global.java_arguments),
            java: self.java.or(global.java),
            warnings: self.warnings.or(global.warnings),
            memory_warning: self.memory_warning.or(global.memory_warning),
            environment,
            sandbox: self.sandbox.or(global.sandbox),
            window: self.window.or(global.window),
            commands: self.commands.or(global.commands),
            start_in: self.start_in.or(global.start_in),
            libraries: self.libraries.or(global.libraries),
            kosmickrisp: self.kosmickrisp.or(global.kosmickrisp),
            battery: self.battery.or(global.battery),
            discord: self.discord.or(global.discord),
            debug_port: self.debug_port,
        }
    }
}

/// Whether an environment variable can have this name.
fn is_variable(name: &str) -> bool {
    !name.is_empty() && !name.contains(['=', '\0'])
}
