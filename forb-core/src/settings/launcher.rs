use std::path::PathBuf;

use kdl::{KdlDocument, KdlNode};

use crate::settings::{
    SettingsProblem,
    reader::{Found, boolean, known, number, section, text, texts, wrong},
    writer::Section,
};

/// What Forb's window does while a game runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WhilePlaying {
    #[default]
    Stay,
    /// It comes back when the game ends.
    Hide,
    /// Like `Hide`, with only an icon in the menu bar instead of the Dock.
    MenuBar,
    /// Forb quits, and the game goes on.
    Quit,
}

impl WhilePlaying {
    pub const ALL: [Self; 4] = [Self::Stay, Self::Hide, Self::MenuBar, Self::Quit];

    fn name(self) -> &'static str {
        match self {
            Self::Stay => "stay",
            Self::Hide => "hide",
            Self::MenuBar => "menu-bar",
            Self::Quit => "quit",
        }
    }
}

/// How Forb itself behaves, where `None` leaves it to Forb.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LauncherSettings {
    pub while_playing: Option<WhilePlaying>,
    /// Whether there's an icon in the menu bar.
    pub menu_bar: Option<bool>,
    pub notifications: Option<bool>,
    /// Whether a message says that a game reached its main menu.
    pub ready_notification: Option<bool>,
    /// After how many minutes of games on one day a message suggests a break, where `None`
    /// means never.
    pub play_reminder: Option<u32>,
    /// Whether mods are compared with known malware before a game starts.
    pub malware_check: Option<bool>,
    /// Whether worlds are backed up before mods change.
    pub back_up_worlds: Option<bool>,
    /// Whether Forb looks for newer versions of itself.
    pub look_for_updates: Option<bool>,
    /// The name for playing without the internet.
    pub offline_name: Option<String>,
    /// More folders with instances.
    pub instance_folders: Vec<PathBuf>,
}

/// Something about Forb itself that's on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherSwitch {
    MenuBar,
    Notifications,
    ReadyNotification,
    MalwareCheck,
    WorldBackups,
    ForbUpdates,
}

impl LauncherSwitch {
    /// What counts without a choice.
    fn is_usually_on(self) -> bool {
        self != Self::MenuBar
    }
}

impl LauncherSettings {
    pub fn is_on(&self, switch: LauncherSwitch) -> bool {
        let choice = match switch {
            LauncherSwitch::MenuBar => self.menu_bar,
            LauncherSwitch::Notifications => self.notifications,
            LauncherSwitch::ReadyNotification => self.ready_notification,
            LauncherSwitch::MalwareCheck => self.malware_check,
            LauncherSwitch::WorldBackups => self.back_up_worlds,
            LauncherSwitch::ForbUpdates => self.look_for_updates,
        };
        choice.unwrap_or(switch.is_usually_on())
    }

    /// Only a choice that changes something is kept.
    pub fn switch(&mut self, switch: LauncherSwitch, on: bool) {
        let choice = match switch {
            LauncherSwitch::MenuBar => &mut self.menu_bar,
            LauncherSwitch::Notifications => &mut self.notifications,
            LauncherSwitch::ReadyNotification => &mut self.ready_notification,
            LauncherSwitch::MalwareCheck => &mut self.malware_check,
            LauncherSwitch::WorldBackups => &mut self.back_up_worlds,
            LauncherSwitch::ForbUpdates => &mut self.look_for_updates,
        };
        *choice = (on != switch.is_usually_on()).then_some(on);
    }

    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            match node.name().value() {
                "while-playing" => {
                    let name = text(node)?;
                    let choice = WhilePlaying::ALL.into_iter().find(|it| it.name() == name);
                    self.while_playing = Some(known(node, choice)?);
                }
                "menu-bar" => self.menu_bar = Some(boolean(node)?),
                "notifications" => self.notifications = Some(boolean(node)?),
                "ready-notification" => self.ready_notification = Some(boolean(node)?),
                "play-reminder" => self.play_reminder = Some(number(node, 1..=24 * 60)?),
                "malware-check" => self.malware_check = Some(boolean(node)?),
                "back-up-worlds" => self.back_up_worlds = Some(boolean(node)?),
                "look-for-updates" => self.look_for_updates = Some(boolean(node)?),
                "offline-name" => self.offline_name = Some(text(node)?),
                "instance-folders" => {
                    let folders = texts(node)?.into_iter().map(PathBuf::from);
                    self.instance_folders = folders.collect();
                    if !self.instance_folders.iter().all(|it| it.is_absolute()) {
                        return wrong(node, SettingsProblem::WrongValue);
                    }
                }
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "launcher", is_unset) else {
            return;
        };
        section.text("while-playing", self.while_playing.map(WhilePlaying::name));
        section.boolean("menu-bar", self.menu_bar);
        section.boolean("notifications", self.notifications);
        section.boolean("ready-notification", self.ready_notification);
        section.boolean("malware-check", self.malware_check);
        section.boolean("back-up-worlds", self.back_up_worlds);
        section.boolean("look-for-updates", self.look_for_updates);
        section.number("play-reminder", self.play_reminder);
        section.text("offline-name", self.offline_name.as_deref());
        section.paths("instance-folders", &self.instance_folders);
    }
}

/// How Forb gets to the internet after its next start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkSettings {
    /// e.g., "http://10.0.0.1:8080", where `None` uses the one in the environment.
    pub proxy: Option<String>,
    /// How many files one server sends at once.
    pub downloads: Option<u32>,
}

/// Which typed settings of the network can't be used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WrongNetwork {
    pub proxy: bool,
    pub downloads: bool,
}

fn is_proxy(text: &str) -> bool {
    ureq::Proxy::new(text).is_ok()
}

impl NetworkSettings {
    pub const MOST_DOWNLOADS: u32 = 32;

    /// Uses what the player typed, and keeps the value from before for what's wrong.
    pub fn read_typed(&mut self, proxy: &str, downloads: &str) -> WrongNetwork {
        let (proxy, downloads) = (proxy.trim(), downloads.trim());
        let mut wrong = WrongNetwork::default();
        if proxy.is_empty() {
            self.proxy = None;
        } else if is_proxy(proxy) {
            self.proxy = Some(proxy.to_owned());
        } else {
            wrong.proxy = true;
        }
        match downloads.parse() {
            Ok(count) if (1..=Self::MOST_DOWNLOADS).contains(&count) => {
                self.downloads = Some(count);
            }
            _ if downloads.is_empty() => self.downloads = None,
            _ => wrong.downloads = true,
        }
        wrong
    }

    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            match node.name().value() {
                "proxy" => {
                    let proxy = text(node)?;
                    if !is_proxy(&proxy) {
                        return wrong(node, SettingsProblem::WrongValue);
                    }
                    self.proxy = Some(proxy);
                }
                "downloads" => self.downloads = Some(number(node, 1..=Self::MOST_DOWNLOADS)?),
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "network", is_unset) else {
            return;
        };
        section.text("proxy", self.proxy.as_deref());
        section.number("downloads", self.downloads);
    }
}
