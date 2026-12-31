//! `instance.kdl`, with an instance's name, version and settings.

use std::{fmt, fs, iter, path::Path};

use kdl::{KdlDocument, KdlEntry, KdlNode};
use sha1::{Digest, Sha1};

use crate::{
    AccountId, ForbResult, Loader, LoaderKind,
    instance::{
        Channel, Follows,
        window::{Flower, Frame, Panels, Scenery, WindowChoices},
    },
    settings::{
        GameSettings, SettingsProblem,
        reader::{self, Found, boolean, known, once_each, text, texts, wrong},
        writer::{self, quoted},
    },
};

const INSTANCE_VERSION: i128 = 1;

/// Names one instance for good, even if its shown name or folder changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceId(String);

impl InstanceId {
    const LENGTH: usize = 16;

    /// A new ID.
    pub(crate) fn random() -> Self {
        let letter = || fastrand::choice(b"abcdefghijklmnopqrstuvwxyz0123456789");
        let letters = iter::repeat_with(letter).flatten().copied();
        Self(letters.take(Self::LENGTH).map(char::from).collect())
    }

    /// An ID from a file or an argument, or `None` if `text` isn't one.
    pub(super) fn from_text(text: String) -> Option<Self> {
        let valid = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        (text.len() == Self::LENGTH && text.bytes().all(valid)).then_some(Self(text))
    }

    /// What the system calls the sandbox of a game that `account` plays next to this
    /// instance's own one.
    pub(crate) fn beside(&self, account: &AccountId) -> Self {
        let hash = Sha1::digest(format!("{self}/{account}"));
        Self(hex::encode(hash)[..Self::LENGTH].to_owned())
    }

    /// The start of the ID, which is short enough for a folder name.
    pub(super) fn short(&self) -> &str {
        &self.0[..8]
    }
}

impl fmt::Display for InstanceId {
    /// Writes the ID as it's saved.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What's in an `instance.kdl`, where `Instance` explains most of the values.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InstanceConfig {
    pub(crate) id: InstanceId,
    pub(crate) name: String,
    pub(crate) version_id: String,
    pub(crate) loader: Option<Loader>,
    pub(crate) group: Option<String>,
    pub(crate) counts_playtime: bool,
    pub(crate) follows: Option<Follows>,
    pub(crate) account: Option<AccountId>,
    pub(crate) channel: Channel,
    pub(crate) preset: Option<String>,
    pub(crate) window: WindowChoices,
    /// The settings of its games that differ from the ones for every game.
    pub(crate) settings: GameSettings,
}

impl InstanceConfig {
    /// Reads the file at `path`, blocking.
    pub(crate) fn load(path: &Path) -> ForbResult<Self> {
        Self::parse(&fs::read_to_string(path)?, path)
    }

    /// Reads the text of an `instance.kdl`, where `path` is only for errors.
    pub(super) fn parse(text: &str, path: &Path) -> ForbResult<Self> {
        reader::parse(text, path, INSTANCE_VERSION, read)
    }
}

/// Reads every value, failing if one is unknown or wrong, or if one that's needed isn't there.
fn read(document: &KdlDocument) -> Found<InstanceConfig> {
    let mut id = None;
    let mut name = None;
    let mut version_id = None;
    let mut loader = None;
    let mut group = None;
    let mut counts_playtime = true;
    let mut follows = None;
    let mut account = None;
    let mut channel = Channel::default();
    let mut preset = None;
    let mut window = WindowChoices::default();
    let mut settings = GameSettings::default();

    for node in once_each(document)? {
        match node.name().value() {
            "version" => {}
            "id" => id = Some(known(node, InstanceId::from_text(text(node)?))?),
            "name" => name = Some(text(node)?),
            "minecraft" => version_id = Some(text(node)?),
            "group" => group = Some(text(node)?),
            "count-playtime" => counts_playtime = boolean(node)?,
            "follow" => follows = Some(known(node, Follows::from_name(&text(node)?))?),
            "account" => account = Some(known(node, AccountId::from_text(text(node)?))?),
            "updates" => channel = known(node, Channel::from_name(&text(node)?))?,
            "preset" => preset = Some(text(node)?),
            "frame" => window.frame = Some(known(node, Frame::from_name(&text(node)?))?),
            "flower" => window.flower = Some(known(node, Flower::from_name(&text(node)?))?),
            "icon-in-window" if boolean(node)? => window.scenery = Scenery::Icon,
            "icon-in-window" => {}
            "screenshot-in-window" => {
                window.scenery = known(node, Scenery::from_name(text(node)?))?;
            }
            "panels" => window.panels = known(node, Panels::from_names(&texts(node)?))?,
            _ if settings.read(node)? => {}
            kind if let Some(kind) = LoaderKind::from_id(kind) => {
                if loader.is_some() {
                    return wrong(node, SettingsProblem::SecondLoader);
                }
                let version = text(node)?;
                loader = Some(Loader { kind, version });
            }
            _ => return wrong(node, SettingsProblem::Unknown),
        }
    }

    let missing = |name: &str| (0, SettingsProblem::Missing(name.into()));
    Ok(InstanceConfig {
        id: id.ok_or_else(|| missing("id"))?,
        name: name.ok_or_else(|| missing("name"))?,
        version_id: version_id.ok_or_else(|| missing("minecraft"))?,
        loader,
        group,
        counts_playtime,
        follows,
        account,
        channel,
        preset,
        window,
        settings,
    })
}

/// The text of a new `instance.kdl`, with only what every instance needs.
pub(super) fn new_config(
    id: &InstanceId,
    name: &str,
    version_id: &str,
    loader: Option<&Loader>,
) -> String {
    let mut version = KdlNode::new("version");
    version.push(INSTANCE_VERSION);
    let mut document = KdlDocument::new();
    document.nodes_mut().push(version);

    let loader_line = loader.map(|it| (it.kind.id(), it.version.as_str()));
    let needed_lines = [
        ("id", id.0.as_str()),
        ("name", name),
        ("minecraft", version_id),
    ];
    for (name, value) in needed_lines.into_iter().chain(loader_line) {
        let mut node = KdlNode::new(name);
        node.push(quoted(value));
        document.nodes_mut().push(node);
    }

    document.to_string()
}

/// The `text` of a valid `instance.kdl` after `change`, leaving everything else as the player
/// wrote it.
fn edited(text: &str, change: impl FnOnce(&mut KdlDocument)) -> ForbResult<String> {
    let mut document = writer::open(text, INSTANCE_VERSION)?;
    change(&mut document);
    Ok(document.to_string())
}

/// The `text` of an `instance.kdl` with other values, where `None` removes one.
pub(super) fn changed(
    text: &str,
    changes: impl IntoIterator<Item = (&'static str, Option<KdlEntry>)>,
) -> ForbResult<String> {
    edited(text, |document| {
        for (name, value) in changes {
            writer::set(document, name, value.map(|it| vec![it]), 0);
        }
    })
}

/// Like `changed`, for the version of Minecraft and the mod loader, replacing any other loader.
pub(crate) fn with_version(
    text: &str,
    version_id: &str,
    loader: Option<&Loader>,
) -> ForbResult<String> {
    let loader_lines = LoaderKind::ALL.map(|kind| {
        let chosen = loader.filter(|it| it.kind == kind);
        (kind.id(), chosen.map(|it| quoted(&it.version)))
    });
    let version_line = ("minecraft", Some(quoted(version_id)));
    changed(text, iter::once(version_line).chain(loader_lines))
}

/// Like `changed`, for the panels of the instance's page.
pub(super) fn with_panels(text: &str, panels: Panels) -> ForbResult<String> {
    let names = panels.all().map(|it| quoted(it.name()));
    edited(text, |document| {
        writer::set(document, "panels", Some(names.into()), 0);
    })
}

/// Like `changed`, for the settings of the instance's games.
pub(super) fn with_settings(text: &str, settings: &GameSettings) -> ForbResult<String> {
    edited(text, |document| settings.write(document))
}

#[cfg(test)]
mod test_config {
    use std::path::Path;

    use super::{InstanceConfig, InstanceId, changed, new_config};
    use crate::{ForbError, SettingsProblem, settings::writer::quoted};

    fn parse(text: &str) -> InstanceConfig {
        InstanceConfig::parse(text, Path::new("")).unwrap()
    }

    #[test]
    fn reads_what_it_wrote() {
        let names = [
            "All the Mods 10",
            "26.2",
            "true",
            "عالم مو",
            "Say \"hi\" \\ 'there'",
            "marks \u{200f}\u{202e}\u{2066}\u{feff} and 🕊\u{fe0f}",
            "e\u{301}",
        ];
        for name in names {
            let id = InstanceId::random();
            let config = parse(&new_config(&id, name, "26.1.2", None));
            assert_eq!(config.id, id);
            assert_eq!(config.name, name);
            assert_eq!(config.version_id, "26.1.2");
        }
    }

    #[test]
    fn looks_nice() {
        let id = InstanceId("abcdefgh12345678".into());
        assert_eq!(
            new_config(&id, "World", "26.2", None),
            "version 1\nid \"abcdefgh12345678\"\nname \"World\"\nminecraft \"26.2\"\n"
        );
    }

    #[test]
    fn changes_nothing_else() {
        let text = "// Mine.\nname   Old // The name.\nid abcdefgh12345678; minecraft \"26.2\"\n\njava { arguments -Xmx6G; }\n";
        let changes = [("name", "New one"), ("id", "bbbbbbbbbbbbbbbb")];
        let changes = changes.map(|(name, value)| (name, Some(quoted(value))));
        assert_eq!(
            changed(text, changes).unwrap(),
            "// Mine.\nname   \"New one\" // The name.\nid \"bbbbbbbbbbbbbbbb\"; minecraft \"26.2\"\n\njava { arguments -Xmx6G; }\n"
        );
    }

    #[test]
    fn mistakes_name_their_line() {
        let id = "id abcdefgh12345678\n";
        let cases = [
            (
                "name a\nminecraft \"1\"\n".into(),
                1,
                SettingsProblem::Missing("id".into()),
            ),
            (
                format!("{id}name a\n"),
                1,
                SettingsProblem::Missing("minecraft".into()),
            ),
            (
                "name a\nid \"../../evil\"\n".into(),
                2,
                SettingsProblem::WrongValue("id".into()),
            ),
            (
                format!("{id}minecraft 26.2\n"),
                2,
                SettingsProblem::NeedsQuotes("minecraft".into()),
            ),
            (
                format!("{id}loader a\n"),
                2,
                SettingsProblem::Unknown("loader".into()),
            ),
            (
                format!("{id}version 2\nloader a\n"),
                2,
                SettingsProblem::TooNew(2),
            ),
        ];
        for (text, expected_line, expected) in cases {
            match InstanceConfig::parse(&text, Path::new("")).unwrap_err() {
                ForbError::InvalidSettings { line, problem, .. } => {
                    assert_eq!((line, problem), (expected_line, expected), "{text}");
                }
                error => panic!("{error}"),
            }
        }
    }
}
