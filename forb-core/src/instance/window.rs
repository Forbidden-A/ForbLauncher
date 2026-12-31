//! What an instance looks like: a window with a frame, a flower box and panels below it.

use std::{ffi::OsStr, path::Path, time::Duration};

use tracing::info;

use super::{Instance, InstanceId, config};
use crate::{
    Forb, ForbResult,
    settings::writer::{boolean, quoted},
};

/// The colour of the frame around an instance's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Frame {
    Pink,
    Green,
    Violet,
    Yellow,
    Blue,
    Mint,
    Lime,
    Peach,
}

impl Frame {
    pub const ALL: [Self; 8] = [
        Self::Pink,
        Self::Green,
        Self::Violet,
        Self::Yellow,
        Self::Blue,
        Self::Mint,
        Self::Lime,
        Self::Peach,
    ];

    /// Its name in `instance.kdl`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pink => "pink",
            Self::Green => "green",
            Self::Violet => "violet",
            Self::Yellow => "yellow",
            Self::Blue => "blue",
            Self::Mint => "mint",
            Self::Lime => "lime",
            Self::Peach => "peach",
        }
    }

    /// The one that `instance.kdl` calls `name`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }

    /// Any of the frames, for a new instance.
    pub fn random() -> Self {
        fastrand::choice(Self::ALL).unwrap_or(Self::Green)
    }

    /// The colour as 0xRRGGBB, which is darker at `night`.
    pub fn color(self, night: bool) -> u32 {
        let day = match self {
            Self::Pink => 0xf4b8cb,
            Self::Green => 0xb9dba0,
            Self::Violet => 0xc5bdf0,
            Self::Yellow => 0xf6d28a,
            Self::Blue => 0xb7d9ee,
            Self::Mint => 0xa5dccf,
            Self::Lime => 0xd5e59a,
            Self::Peach => 0xf5bd98,
        };
        if night {
            mixed(day, Self::NIGHT, Self::NIGHT_SHARE)
        } else {
            day
        }
    }

    /// What frames are mixed with at night, as 0xRRGGBB.
    const NIGHT: u32 = 0x101c24;
    /// How much of `NIGHT` is in the result, from 0 to 1.
    const NIGHT_SHARE: f32 = 0.66;

    /// The one that an instance has until the player chooses, always the same for one ID.
    fn default_for(id: &InstanceId) -> Self {
        Self::ALL[(seed(id) % Self::ALL.len() as u64) as usize]
    }
}

/// The two colours mixed, where `share` from 0 to 1 is how much of `other` is in the result.
fn mixed(color: u32, other: u32, share: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |mixed, shift| {
        let channel = |color: u32| (color >> shift & 0xff) as f32;
        let part = channel(color) * (1. - share) + channel(other) * share;
        mixed | (part.round() as u32) << shift
    })
}

/// What grows in front of an instance's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flower {
    Pink,
    Yellow,
    Violet,
    Orange,
    Blue,
    Rose,
    White,
}

impl Flower {
    pub const ALL: [Self; 7] = [
        Self::Pink,
        Self::Yellow,
        Self::Violet,
        Self::Orange,
        Self::Blue,
        Self::Rose,
        Self::White,
    ];

    /// Its name in `instance.kdl`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pink => "pink",
            Self::Yellow => "yellow",
            Self::Violet => "violet",
            Self::Orange => "orange",
            Self::Blue => "blue",
            Self::Rose => "rose",
            Self::White => "white",
        }
    }

    /// The one that `instance.kdl` calls `name`.
    pub(super) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }

    /// Any of the flowers, for a new instance.
    pub fn random() -> Self {
        fastrand::choice(Self::ALL).unwrap_or(Self::Pink)
    }

    /// The colours of the petals as 0xRRGGBB, first for most flowers and then for every third.
    pub fn petals(self) -> [u32; 2] {
        match self {
            Self::Pink => [0xe9669b, 0xffffff],
            Self::Yellow => [0xf6c445, 0xffffff],
            Self::Violet => [0x7a5fd0, 0xc9b8ff],
            Self::Orange => [0xe8743b, 0xffd36b],
            Self::Blue => [0x5b9fe0, 0xffffff],
            Self::Rose => [0xf39ac0, 0xfff0a8],
            Self::White => [0xffffff, 0xf6c445],
        }
    }

    /// The one that an instance has until the player chooses, always the same for one ID.
    fn default_for(id: &InstanceId) -> Self {
        // Another part of the number than for frames.
        let seed = seed(id) / Frame::ALL.len() as u64;
        Self::ALL[(seed % Self::ALL.len() as u64) as usize]
    }
}

/// A number that's always the same for one instance, which is the FNV-1a hash of its ID.
pub(crate) fn seed(id: &InstanceId) -> u64 {
    let id = id.to_string();
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Something that an instance's page can show below its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Mods,
    ResourcePacks,
    Shaders,
    Worlds,
    Servers,
    Screenshots,
    Log,
    /// How the last game ran, or the one that's running.
    Session,
}

impl Panel {
    pub const ALL: [Self; 8] = [
        Self::Mods,
        Self::ResourcePacks,
        Self::Shaders,
        Self::Worlds,
        Self::Servers,
        Self::Screenshots,
        Self::Log,
        Self::Session,
    ];

    /// Its name in `instance.kdl`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mods => "mods",
            Self::ResourcePacks => "resource-packs",
            Self::Shaders => "shaders",
            Self::Worlds => "worlds",
            Self::Servers => "servers",
            Self::Screenshots => "screenshots",
            Self::Log => "log",
            Self::Session => "session",
        }
    }

    /// The one that `instance.kdl` calls `name`.
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }
}

/// The panels of an instance's page in their order, none of them twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panels([Panel; Self::COUNT]);

impl Default for Panels {
    /// Mods, worlds and how the last game went.
    fn default() -> Self {
        Self([Panel::Mods, Panel::Worlds, Panel::Session])
    }
}

impl Panels {
    pub const COUNT: usize = 3;

    /// The panels in their order.
    pub fn all(self) -> [Panel; Self::COUNT] {
        self.0
    }

    /// The panels with these names, or `None` if one is unknown or there twice, or if the count is
    /// wrong.
    pub(super) fn from_names(names: &[String]) -> Option<Self> {
        let known: Option<Vec<_>> = names.iter().map(|it| Panel::from_name(it)).collect();
        let panels: [Panel; Self::COUNT] = known?.try_into().ok()?;
        let [a, b, c] = panels;
        (a != b && b != c && a != c).then_some(Self(panels))
    }

    /// Whether another place than `place` shows `panel`.
    pub fn is_elsewhere(self, panel: Panel, place: usize) -> bool {
        self.0
            .iter()
            .position(|it| *it == panel)
            .is_some_and(|it| it != place)
    }

    /// The panels with `panel` at `place`, which swaps the two if it was elsewhere.
    pub fn with(mut self, place: usize, panel: Panel) -> Self {
        if let Some(old_place) = self.0.iter().position(|it| *it == panel) {
            self.0.swap(old_place, place);
        } else {
            self.0[place] = panel;
        }
        self
    }
}

/// The picture behind an instance's glass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum Scenery {
    #[default]
    NewestScreenshot,
    /// One of the instance's own screenshots, by the name of its file.
    Screenshot(String),
    /// The instance's own picture.
    Icon,
}

impl Scenery {
    /// The screenshot in the file `name`, or `None` if that's a path.
    pub(super) fn from_name(name: String) -> Option<Self> {
        let is_plain = Path::new(&name).file_name() == Some(OsStr::new(&name));
        is_plain.then_some(Self::Screenshot(name))
    }
}

/// What the player chose for an instance's window and page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct WindowChoices {
    pub(crate) frame: Option<Frame>,
    pub(crate) flower: Option<Flower>,
    pub(crate) scenery: Scenery,
    pub(crate) panels: Panels,
}

impl WindowChoices {
    /// The chosen frame, or the default one for `id`.
    pub(crate) fn frame(&self, id: &InstanceId) -> Frame {
        self.frame.unwrap_or_else(|| Frame::default_for(id))
    }

    /// The chosen flower, or the default one for `id`.
    pub(crate) fn flower(&self, id: &InstanceId) -> Flower {
        self.flower.unwrap_or_else(|| Flower::default_for(id))
    }
}

/// How the flowers in one kind of box grow.
struct FlowerGrowth {
    /// How many fit into the box.
    most: f32,
    /// How many there are after the first hour.
    after_an_hour: f32,
}

/// The flowers in the box of a card.
const CARD_FLOWERS: FlowerGrowth = FlowerGrowth {
    most: 16.,
    after_an_hour: 1.93,
};
/// The flowers in the box of the wide window on an instance's page.
const WIDE_FLOWERS: FlowerGrowth = FlowerGrowth {
    most: 60.,
    after_an_hour: 7.4,
};

impl Instance {
    /// How many flowers grow on its card, where none is a sprout.
    pub fn card_flowers(&self) -> usize {
        flowers(self.time_played, &CARD_FLOWERS)
    }

    /// Like `card_flowers`, for the wide window.
    pub fn wide_flowers(&self) -> usize {
        flowers(self.time_played, &WIDE_FLOWERS)
    }
}

/// How many flowers grew in the time played, fast at first and then slower.
fn flowers(played: Duration, growth: &FlowerGrowth) -> usize {
    let hours = played.as_secs_f32() / 3600.;
    let grown = growth.after_an_hour * hours.sqrt();
    grown.round().min(growth.most) as usize
}

impl Forb {
    /// Chooses the frame of an instance.
    pub async fn set_frame(&self, id: &InstanceId, frame: Frame) -> ForbResult<()> {
        self.change_line(id, "frame", Some(quoted(frame.name())))
            .await
    }

    /// Chooses the flower of an instance.
    pub async fn set_flower(&self, id: &InstanceId, flower: Flower) -> ForbResult<()> {
        self.change_line(id, "flower", Some(quoted(flower.name())))
            .await
    }

    /// Chooses the picture behind the instance's glass.
    pub async fn set_scenery(&self, id: &InstanceId, scenery: &Scenery) -> ForbResult<()> {
        let icon = (*scenery == Scenery::Icon).then(|| boolean(true));
        let screenshot = match scenery {
            Scenery::Screenshot(name) => Some(quoted(name)),
            Scenery::NewestScreenshot | Scenery::Icon => None,
        };
        let lines = [
            ("icon-in-window", icon),
            ("screenshot-in-window", screenshot),
        ];
        self.change_config(id, |text| config::changed(text, lines))
            .await?;
        info!("changed the picture behind the window of '{id}'");
        Ok(())
    }

    /// Chooses the panels of an instance's page.
    pub async fn set_panels(&self, id: &InstanceId, panels: Panels) -> ForbResult<()> {
        self.change_config(id, |text| config::with_panels(text, panels))
            .await?;
        info!("changed the panels of '{id}'");
        Ok(())
    }
}

#[cfg(test)]
mod test_window {
    use std::time::Duration;

    use futures::executor::block_on;

    use super::{Flower, Frame, Panel, Panels, Scenery, flowers};
    use crate::testing::{add, forb};

    #[test]
    fn panels_swap() {
        let panels = Panels::default();
        let swapped = panels.with(0, Panel::Session);
        assert_eq!(swapped.all(), [Panel::Session, Panel::Worlds, Panel::Mods]);
        let other = panels.with(1, Panel::Log);
        assert_eq!(other.all(), [Panel::Mods, Panel::Log, Panel::Session]);
        assert_eq!(panels.with(1, Panel::Worlds), panels);
        assert!(panels.is_elsewhere(Panel::Mods, 1));
        assert!(!panels.is_elsewhere(Panel::Mods, 0));
        assert!(!panels.is_elsewhere(Panel::Log, 0));
    }

    #[test]
    fn flowers_grow() {
        let after = |hours: u64| flowers(Duration::from_secs(hours * 3600), &super::CARD_FLOWERS);
        assert_eq!([after(0), after(1), after(34), after(900)], [0, 2, 11, 16]);
    }

    #[test]
    fn remembers_choices() {
        let (_root, forb) = forb();
        let new = add(&forb, "Mine", |_| Ok(()));
        assert_eq!(new.panels, Panels::default());

        let panels = Panels::default().with(2, Panel::Screenshots);
        block_on(forb.set_frame(&new.id, Frame::Mint)).unwrap();
        block_on(forb.set_flower(&new.id, Flower::White)).unwrap();
        block_on(forb.set_panels(&new.id, panels)).unwrap();
        block_on(forb.set_scenery(&new.id, &Scenery::Icon)).unwrap();
        let changed = forb.instances().get(&new.id).unwrap().clone();
        assert_eq!(
            (changed.frame, changed.flower),
            (Frame::Mint, Flower::White)
        );
        assert_eq!(changed.panels, panels);
        assert_eq!(changed.scenery, Scenery::Icon);

        for scenery in [
            Scenery::Screenshot("Home.png".into()),
            Scenery::NewestScreenshot,
        ] {
            block_on(forb.set_scenery(&new.id, &scenery)).unwrap();
            assert_eq!(forb.instances().get(&new.id).unwrap().scenery, scenery);
        }
    }

    #[test]
    fn a_path_is_no_screenshot() {
        assert!(Scenery::from_name("Home.png".into()).is_some());
        for path in ["../Home.png", "/Home.png", "..", ""] {
            assert!(Scenery::from_name(path.into()).is_none(), "{path}");
        }
    }

    #[test]
    fn wrong_panels_are_mistakes() {
        let from = |names: [&str; 3]| Panels::from_names(&names.map(str::to_owned));
        assert!(from(["mods", "worlds", "log"]).is_some());
        assert!(from(["mods", "worlds", "mods"]).is_none());
        assert!(from(["mods", "worlds", "x"]).is_none());
        assert!(Panels::from_names(&["mods".into()]).is_none());
    }
}
