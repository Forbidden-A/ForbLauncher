//! Themes that the player made, each one a file in the `themes` folder.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use async_io::Timer;
use futures::{
    FutureExt, StreamExt,
    channel::mpsc::{self, UnboundedReceiver},
    future,
};
use kdl::{KdlDocument, KdlNode};
use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tracing::info;

use crate::{
    Forb, ForbError, ForbResult, Frame, Theme,
    dir::inside,
    if_there::IfThere,
    instance::name,
    settings::{
        SettingsProblem,
        reader::{
            self, Found, known, name, number, numbers, once_each, section, text, texts, wrong,
        },
    },
    write::write_safe,
};

pub use sharing::{ImportedTheme, is_theme_file};

mod sharing;

const THEME_VERSION: i128 = 1;
/// How many colours of petals a theme has.
const PETALS: usize = 5;
/// How big a patch of the gradient can be, in percent of the window.
const MOST_PATCH_SIZE: u32 = 200;

/// Every colour that a theme can change, with the ones from before that count for nothing.
const COLORS: [&str; 24] = [
    "window",
    "text",
    "quiet-text",
    "accent",
    "accent-hover",
    "accent-edge",
    "on-accent",
    "menu",
    "panel",
    "card",
    "hovered",
    "current",
    "selected",
    "hairline",
    "well",
    "green",
    "off",
    "warning",
    "coral",
    "leaf",
    "horizon",
    "head-border",
    "title",
    "running-frame",
];

/// What a theme changes about one of the soft patches in its gradient, in percent of the
/// window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnPatch {
    /// As 0xRRGGBBAA.
    pub color: Option<u32>,
    /// Where its middle is, from the left and the top.
    pub place: Option<[u32; 2]>,
    /// Its width and height.
    pub size: Option<[u32; 2]>,
    pub strength: Option<u32>,
}

impl OwnPatch {
    /// What the patches are called, by where they are unless a theme moves them.
    pub const NAMES: [&str; 5] = ["top-left", "top-right", "right", "bottom-left", "bottom"];
}

/// The colours of a theme that the player made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnTheme {
    /// The theme with every colour that this one doesn't change, e.g., "dark".
    pub based_on: Option<String>,
    /// By name, as 0xRRGGBBAA.
    pub colors: BTreeMap<String, u32>,
    /// The colours of the petals, or none.
    pub petals: Vec<u32>,
    /// How much of the background the theme hides, in percent.
    pub tint: Option<u32>,
    /// The frames that have another colour, as 0xRRGGBBAA.
    pub frames: Vec<(Frame, u32)>,
    /// The wood below a window and its upper edge.
    pub sill: Option<[u32; 2]>,
    pub grass: Option<[u32; 3]>,
    /// The patches of the gradient, in the order of `OwnPatch::NAMES`.
    pub gradient: [OwnPatch; OwnPatch::NAMES.len()],
}

/// Reads "#RRGGBB" or "#RRGGBBAA".
fn color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(number << 8 | 0xff),
        8 => Some(number),
        _ => None,
    }
}

/// Reads a colour like "#RRGGBB".
fn read_color(node: &KdlNode) -> Found<u32> {
    known(node, color(&text(node)?))
}

/// The values of `node`, which has to have `COUNT` colours.
fn read_colors<const COUNT: usize>(node: &KdlNode) -> Found<[u32; COUNT]> {
    let colors: Option<Vec<_>> = texts(node)?.iter().map(|it| color(it)).collect();
    known(node, colors.and_then(|it| it.try_into().ok()))
}

/// Reads the colour of one frame.
fn read_frame(node: &KdlNode) -> Found<(Frame, u32)> {
    let Some(frame) = Frame::from_name(node.name().value()) else {
        return wrong(node, SettingsProblem::Unknown);
    };
    Ok((frame, read_color(node)?))
}

/// Reads one patch of the gradient.
fn read_patch(node: &KdlNode) -> Found<OwnPatch> {
    let mut patch = OwnPatch::default();
    for node in section(node)? {
        let pair = |most| known(node, numbers(node, 0..=most)?.try_into().ok());
        match node.name().value() {
            "color" => patch.color = Some(read_color(node)?),
            "place" => patch.place = Some(pair(100)?),
            "size" => patch.size = Some(pair(MOST_PATCH_SIZE)?),
            "strength" => patch.strength = Some(number(node, 0..=100)?),
            _ => return wrong(node, SettingsProblem::Unknown),
        }
    }
    Ok(patch)
}

/// Reads a theme's file.
fn read(document: &KdlDocument) -> Found<OwnTheme> {
    let mut theme = OwnTheme::default();
    for node in once_each(document)? {
        match name(node).as_str() {
            "version" => {}
            "based-on" => {
                let base = Some(text(node)?).filter(|it| Theme::is_base(it));
                theme.based_on = Some(known(node, base)?);
            }
            "petals" => theme.petals = read_colors::<PETALS>(node)?.into(),
            "tint" => theme.tint = Some(number(node, 0..=100)?),
            "frames" => {
                let frames = section(node)?.iter().map(read_frame);
                theme.frames = frames.collect::<Found<_>>()?;
            }
            "sill" => theme.sill = Some(read_colors(node)?),
            "grass" => theme.grass = Some(read_colors(node)?),
            "gradient" => {
                for node in section(node)? {
                    let name = node.name().value();
                    let Some(index) = OwnPatch::NAMES.iter().position(|it| *it == name) else {
                        return wrong(node, SettingsProblem::Unknown);
                    };
                    theme.gradient[index] = read_patch(node)?;
                }
            }
            known if COLORS.contains(&known) => {
                theme.colors.insert(known.into(), read_color(node)?);
            }
            _ => return wrong(node, SettingsProblem::Unknown),
        }
    }
    Ok(theme)
}

/// How long to wait for more changes, as many editors write a file in several steps.
const WATCH_DELAY: Duration = Duration::from_millis(100);

/// Notices changes in the folder with the player's own themes until it's dropped.
pub struct ThemeWatch {
    name_receiver: UnboundedReceiver<String>,
    _watcher: RecommendedWatcher,
}

impl ThemeWatch {
    /// Starts watching `folder`, which has to exist.
    fn start(folder: &Path) -> notify::Result<Self> {
        let (name_sender, name_receiver) = mpsc::unbounded();
        let tell = move |event: notify::Result<Event>| {
            for path in event.into_iter().flat_map(|it| it.paths) {
                let name = path
                    .file_name()
                    .and_then(|it| it.to_str()?.strip_suffix(".kdl"));
                // Hidden ones are from editors and other systems.
                if let Some(name) = name.filter(|it| !it.starts_with('.')) {
                    let _ = name_sender.unbounded_send(name.to_owned());
                }
            }
        };
        // Reading a file would count as a change with the others.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(tell, config)?;
        watcher.watch(folder, RecursiveMode::NonRecursive)?;
        Ok(Self {
            name_receiver,
            _watcher: watcher,
        })
    }

    /// Waits for the next change, and returns the names of the themes that were added,
    /// changed or removed.
    pub async fn changed(&mut self) -> BTreeSet<String> {
        let Some(first) = self.name_receiver.next().await else {
            return future::pending().await;
        };
        Timer::after(WATCH_DELAY).await;
        let mut names = BTreeSet::from([first]);
        while let Some(Some(name)) = self.name_receiver.next().now_or_never() {
            names.insert(name);
        }
        names
    }
}

impl Forb {
    /// Watches the folder with the player's own themes, and makes it if it's missing.
    pub async fn watch_themes(&self) -> ForbResult<ThemeWatch> {
        let folder = self.inner.dir.themes();
        blocking::unblock(move || {
            fs::create_dir_all(&folder)?;
            Ok(ThemeWatch::start(&folder).map_err(io::Error::other)?)
        })
        .await
    }

    /// The file of one of the player's own themes.
    pub fn theme_path(&self, name: &str) -> ForbResult<PathBuf> {
        let dir = &self.inner.dir;
        inside(&dir.themes(), &format!("{name}.kdl"))
    }

    /// The names of the player's own themes.
    pub async fn own_themes(&self) -> ForbResult<Vec<String>> {
        let folder = self.inner.dir.themes();
        blocking::unblock(move || {
            let Some(entries) = fs::read_dir(folder).if_there()? else {
                return Ok(Vec::new());
            };
            let mut names: Vec<_> = entries
                .flatten()
                .filter_map(|it| {
                    let name = it.file_name().into_string().ok()?;
                    Some(name.strip_suffix(".kdl")?.to_owned())
                })
                .collect();
            names.sort();
            Ok(names)
        })
        .await
    }

    /// Reads one of the player's own themes, a small file, blocking.
    pub fn own_theme(&self, name: &str) -> ForbResult<OwnTheme> {
        let path = self.theme_path(name)?;
        reader::parse(&fs::read_to_string(&path)?, &path, THEME_VERSION, read)
    }

    /// Makes a theme that the player can change, and returns its file.
    pub async fn make_theme(&self, name: &str, text: String) -> ForbResult<PathBuf> {
        let name = name::checked(name)?;
        if Theme::is_built_in(name) {
            return Err(ForbError::NameTaken(name.into()));
        }
        let path = self.theme_path(name)?;
        if !path.exists() {
            write_safe(&self.inner.dir, &path, text.into_bytes()).await?;
            info!("made the theme '{name}'");
        }
        Ok(path)
    }
}

#[cfg(test)]
mod test_themes {
    use std::{fs, time::Duration};

    use async_io::Timer;
    use futures::{
        executor::block_on,
        future::{Either, select},
        pin_mut,
    };

    use super::{COLORS, PETALS, color};
    use crate::{ForbError, Frame, Theme, testing::forb};

    #[test]
    fn makes_and_reads_themes() {
        let (_root, forb) = forb();
        assert!(block_on(forb.own_themes()).unwrap().is_empty());
        let text = "version 1\nbased-on dark\naccent \"#ff0000\"\n\
                    petals \"#000001\" \"#000002\" \"#000003\" \"#000004\" \"#000005\"\n";
        block_on(forb.make_theme("Red", text.into())).unwrap();
        // One that's there stays.
        block_on(forb.make_theme("Red", "version 1\n".into())).unwrap();
        assert_eq!(block_on(forb.own_themes()).unwrap(), ["Red"]);
        let theme = forb.own_theme("Red").unwrap();
        assert_eq!(theme.based_on.as_deref(), Some("dark"));
        assert_eq!(theme.colors["accent"], 0xff0000ff);
        assert_eq!(theme.petals.len(), 5);

        for (name, line) in [
            ("a", "accnt \"#ff0000\""),
            ("b", "accent red"),
            ("c", "petals \"#ff0000\""),
            ("d", "tint 101"),
            ("e", "frames { purple \"#ff0000\"; }"),
            ("f", "sill \"#ff0000\""),
            ("g", "based-on tokio-night"),
            ("h", "based-on system"),
            ("i", "gradient { middle { strength 5; }; }"),
            ("j", "gradient { right { place 5; }; }"),
            ("k", "gradient { right { place 5 101; }; }"),
        ] {
            block_on(forb.make_theme(name, format!("version 1\n{line}\n"))).unwrap();
            assert!(forb.own_theme(name).is_err(), "{line}");
        }
        for name in ["dark", "Ocean", "clover"] {
            let made = block_on(forb.make_theme(name, String::new()));
            assert!(matches!(made, Err(ForbError::NameTaken(_))), "{name}");
        }
        let outside = forb.theme_path("../../settings");
        assert!(matches!(outside, Err(ForbError::UnsafePath(_))));
    }

    #[test]
    fn notices_new_changed_and_removed_themes() {
        let (_root, forb) = forb();
        let mut watch = block_on(forb.watch_themes()).unwrap();
        let mut wait_for = |name: &str| {
            let changed = async { while !watch.changed().await.contains(name) {} };
            let too_late = Timer::after(Duration::from_secs(20));
            pin_mut!(changed);
            let first = block_on(select(changed, too_late));
            assert!(matches!(first, Either::Left(_)), "{name}");
        };
        let path = block_on(forb.make_theme("New", "version 1\n".into())).unwrap();
        wait_for("New");
        fs::write(&path, "version 1\ntint 5\n").unwrap();
        wait_for("New");
        fs::write(path.with_file_name("Other.kdl"), "version 1\n").unwrap();
        wait_for("Other");
        fs::remove_file(path).unwrap();
        wait_for("New");
    }

    #[test]
    fn themes_can_be_based_on_old_ones() {
        let (_root, forb) = forb();
        for name in ["clover", "dusk", "tokyo-night"] {
            let text = format!("version 1\nbased-on {name}\n");
            block_on(forb.make_theme(&format!("My {name}"), text)).unwrap();
            let theme = forb.own_theme(&format!("My {name}")).unwrap();
            assert_eq!(theme.based_on.as_deref(), Some(name));
        }
    }

    #[test]
    fn older_themes_of_the_player_keep_their_place() {
        let (_root, forb) = forb();
        let settings = "appearance { theme nord; light-theme dracula; dark-theme ocean; }";
        fs::write(forb.inner.dir.settings(), settings).unwrap();
        let chosen = || block_on(forb.settings()).unwrap().appearance;
        assert_eq!(chosen().theme, Some(Theme::Nord));

        fs::create_dir_all(forb.inner.dir.themes()).unwrap();
        for name in ["nord", "Dracula", "ocean"] {
            fs::write(forb.theme_path(name).unwrap(), "version 1\n").unwrap();
        }
        let chosen = chosen();
        assert_eq!(chosen.theme, Some(Theme::Own("nord".into())));
        // This one has another name, and Forb's Ocean was always there.
        assert_eq!(chosen.light_theme, Some(Theme::Dracula));
        assert_eq!(chosen.dark_theme, Some(Theme::Ocean));
    }

    #[test]
    fn everything_in_a_new_theme_can_be_switched_on() {
        let template = include_str!("../../forb-gpui/assets/theme.kdl");
        // Everything else in a comment is a sentence.
        let is_off = |line: &str| {
            let mut words = line.split_whitespace().skip(1);
            let name = words.next().unwrap_or_default();
            let value = words.next().unwrap_or_default();
            let is_value = value.starts_with("\"#") || value == "{" || value.parse::<u32>().is_ok();
            line.starts_with("//") && (is_value || name == "}")
        };
        let lines = template
            .lines()
            .map(|it| if is_off(it) { &it[3..] } else { it });
        let text = lines.collect::<Vec<_>>().join("\n");
        let (_root, forb) = forb();
        block_on(forb.make_theme("All", text)).unwrap();
        let theme = forb.own_theme("All").unwrap();
        // The two that count for nothing aren't in there.
        assert_eq!(theme.colors.len(), COLORS.len() - 2);
        assert_eq!(theme.frames.len(), Frame::ALL.len());
        assert_eq!(theme.petals.len(), PETALS);
        assert!(theme.tint.is_some() && theme.sill.is_some() && theme.grass.is_some());
        for patch in theme.gradient {
            assert!(patch.color.is_some() && patch.place.is_some());
            assert!(patch.size.is_some() && patch.strength.is_some());
        }
    }

    #[test]
    fn reads_colors() {
        assert_eq!(color("#0A0E1E"), Some(0x0A0E1EFF));
        assert_eq!(color("#0A0E1E80"), Some(0x0A0E1E80));
        assert_eq!(color("0A0E1E"), None);
        assert_eq!(color("#abc"), None);
    }
}
