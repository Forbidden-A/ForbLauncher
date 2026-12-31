//! How Forb itself behaves, and how it gets to the internet.

use std::{fmt, path::PathBuf};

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

    /// Its name in the settings file.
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
    fn is_on_by_default(self) -> bool {
        self != Self::MenuBar
    }
}

impl LauncherSettings {
    /// Whether something is on, by the player's choice or by default.
    pub fn is_on(&self, switch: LauncherSwitch) -> bool {
        let choice = match switch {
            LauncherSwitch::MenuBar => self.menu_bar,
            LauncherSwitch::Notifications => self.notifications,
            LauncherSwitch::ReadyNotification => self.ready_notification,
            LauncherSwitch::MalwareCheck => self.malware_check,
            LauncherSwitch::WorldBackups => self.back_up_worlds,
            LauncherSwitch::ForbUpdates => self.look_for_updates,
        };
        choice.unwrap_or(switch.is_on_by_default())
    }

    /// Switches something on or off, keeping only a choice that differs from the default.
    pub fn switch(&mut self, switch: LauncherSwitch, on: bool) {
        let choice = match switch {
            LauncherSwitch::MenuBar => &mut self.menu_bar,
            LauncherSwitch::Notifications => &mut self.notifications,
            LauncherSwitch::ReadyNotification => &mut self.ready_notification,
            LauncherSwitch::MalwareCheck => &mut self.malware_check,
            LauncherSwitch::WorldBackups => &mut self.back_up_worlds,
            LauncherSwitch::ForbUpdates => &mut self.look_for_updates,
        };
        *choice = (on != switch.is_on_by_default()).then_some(on);
    }

    /// Reads the section `launcher`.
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

    /// Writes the section `launcher`, leaving out what isn't set.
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

/// A key for a website's API that can't be printed by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// The key in `text`, or `None` if it can't be one.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        let is_key = !text.is_empty() && text.bytes().all(|it| it.is_ascii_graphic());
        is_key.then(|| Self(text.to_owned()))
    }

    /// The key itself, which must never be logged.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    /// Leaves out the key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(…)")
    }
}

/// How Forb gets to the internet, mostly after its next start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkSettings {
    /// e.g., "http://10.0.0.1:8080", where `None` uses the one in the environment.
    pub proxy: Option<String>,
    /// How many files one server sends at once.
    pub downloads: Option<u32>,
    /// The player's own key for CurseForge, which counts right away.
    pub curseforge_key: Option<ApiKey>,
    /// What Forb calls itself instead of `USER_AGENT`, which counts right away.
    pub user_agent: Option<String>,
    /// The app that players sign in to instead of `MICROSOFT_APP`.
    pub microsoft_app: Option<String>,
    /// The application that Discord shows instead of `DISCORD_APP`.
    pub discord_app: Option<String>,
}

/// The settings of the network as the player typed them.
#[derive(Clone, Copy, Default)]
pub struct TypedNetwork<'a> {
    pub proxy: &'a str,
    pub downloads: &'a str,
    pub curseforge_key: &'a str,
    pub user_agent: &'a str,
    pub microsoft_app: &'a str,
    pub discord_app: &'a str,
}

/// Which typed settings of the network can't be used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WrongNetwork {
    pub proxy: bool,
    pub downloads: bool,
    pub curseforge_key: bool,
    pub user_agent: bool,
    pub microsoft_app: bool,
    pub discord_app: bool,
}

/// Whether `text` is the address of a proxy.
fn is_proxy(text: &str) -> bool {
    ureq::Proxy::new(text).is_ok()
}

/// Whether `text` can be sent as a user agent.
fn is_user_agent(text: &str) -> bool {
    !text.trim().is_empty() && text.bytes().all(|it| it.is_ascii_graphic() || it == b' ')
}

/// Whether `text` looks like "78cbd84f-57e6-403f-ae44-a81fe799a46d".
fn is_microsoft_app(text: &str) -> bool {
    let is_hex = |it: &str| it.bytes().all(|it| it.is_ascii_hexdigit());
    text.split('-').all(is_hex) && text.split('-').map(str::len).eq([8, 4, 4, 4, 12])
}

/// Whether `text` looks like the ID of an application, which is a number.
fn is_discord_app(text: &str) -> bool {
    text.bytes().all(|it| it.is_ascii_digit()) && text.parse::<u64>().is_ok()
}

/// Uses `typed` if `is_right`, or nothing if it's empty, and says whether it's wrong.
fn is_wrong(setting: &mut Option<String>, typed: &str, is_right: fn(&str) -> bool) -> bool {
    let typed = typed.trim();
    let wrong = !typed.is_empty() && !is_right(typed);
    if !wrong {
        *setting = (!typed.is_empty()).then(|| typed.to_owned());
    }
    wrong
}

/// The text of `node` if `is_right`.
fn checked(node: &KdlNode, is_right: fn(&str) -> bool) -> Found<Option<String>> {
    let text = Some(text(node)?).filter(|it| is_right(it));
    known(node, text).map(Some)
}

impl NetworkSettings {
    pub const MOST_DOWNLOADS: u32 = 32;
    /// What Forb calls itself in every request.
    pub const USER_AGENT: &str = concat!("forbidden-a/forb-launcher/", env!("CARGO_PKG_VERSION"));
    /// Forb's app at Microsoft, which isn't a secret.
    pub const MICROSOFT_APP: &str = "78cbd84f-57e6-403f-ae44-a81fe799a46d";
    /// The public ID of Forb's application on <https://discord.com/developers/applications>,
    /// whose name Discord shows as the game, or `None` to show nothing.
    pub const DISCORD_APP: Option<&str> = Some("1587112517635932283");

    /// Uses what the player typed, and keeps the value from before for what's wrong.
    pub fn read_typed(&mut self, typed: TypedNetwork<'_>) -> WrongNetwork {
        let mut wrong = WrongNetwork {
            proxy: is_wrong(&mut self.proxy, typed.proxy, is_proxy),
            user_agent: is_wrong(&mut self.user_agent, typed.user_agent, is_user_agent),
            microsoft_app: is_wrong(
                &mut self.microsoft_app,
                typed.microsoft_app,
                is_microsoft_app,
            ),
            discord_app: is_wrong(&mut self.discord_app, typed.discord_app, is_discord_app),
            ..WrongNetwork::default()
        };
        let downloads = typed.downloads.trim();
        match downloads.parse() {
            Ok(count) if (1..=Self::MOST_DOWNLOADS).contains(&count) => {
                self.downloads = Some(count);
            }
            _ if downloads.is_empty() => self.downloads = None,
            _ => wrong.downloads = true,
        }
        match ApiKey::new(typed.curseforge_key) {
            None if !typed.curseforge_key.trim().is_empty() => wrong.curseforge_key = true,
            key => self.curseforge_key = key,
        }
        wrong
    }

    /// Reads the section `network`.
    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            match node.name().value() {
                "proxy" => self.proxy = checked(node, is_proxy)?,
                "downloads" => self.downloads = Some(number(node, 1..=Self::MOST_DOWNLOADS)?),
                "curseforge-key" => {
                    let key = ApiKey::new(&text(node)?);
                    self.curseforge_key = Some(known(node, key)?);
                }
                "user-agent" => self.user_agent = checked(node, is_user_agent)?,
                "microsoft-app" => self.microsoft_app = checked(node, is_microsoft_app)?,
                "discord-app" => self.discord_app = checked(node, is_discord_app)?,
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    /// Writes the section `network`, leaving out what isn't set.
    pub(super) fn write(&self, document: &mut KdlDocument) {
        let is_unset = *self == Self::default();
        let Some(mut section) = Section::open(document, "network", is_unset) else {
            return;
        };
        section.text("proxy", self.proxy.as_deref());
        section.number("downloads", self.downloads);
        let key = self.curseforge_key.as_ref();
        section.text("curseforge-key", key.map(ApiKey::expose));
        section.text("user-agent", self.user_agent.as_deref());
        section.text("microsoft-app", self.microsoft_app.as_deref());
        section.text("discord-app", self.discord_app.as_deref());
    }
}
