//! How Forb looks.

use std::{borrow::Cow, ops::RangeInclusive, path::PathBuf};

use kdl::{KdlDocument, KdlNode};

use super::{reader::SettingsProblem, writer::Section};
use crate::{
    LibrarySort, ScreenshotSort,
    settings::reader::{Found, boolean, known, number, section, text, wrong},
};

/// A language that Forb's windows speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Arabic,
    German,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::Arabic, Self::German];

    /// e.g., "ar".
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Arabic => "ar",
            Self::German => "de",
        }
    }

    /// The language with this code, e.g., "de".
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.code() == code)
    }
}

/// The colours of Forb's windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    /// Light or dark, whichever the system is.
    System,
    Ocean,
    Lavender,
    Cherry,
    Honey,
    Alucard,
    CatppuccinLatte,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    CatppuccinMocha,
    Dracula,
    EverforestDark,
    EverforestLight,
    GruvboxDark,
    GruvboxLight,
    Nord,
    RosePine,
    RosePineDawn,
    TokyoNight,
    /// The name of a file in the `themes` folder, without ".kdl".
    Own(String),
}

impl Theme {
    /// Every theme that comes with Forb.
    pub const ALL: [Self; 21] = [
        Self::Light,
        Self::Dark,
        Self::System,
        Self::Ocean,
        Self::Lavender,
        Self::Cherry,
        Self::Honey,
        Self::Alucard,
        Self::CatppuccinLatte,
        Self::CatppuccinFrappe,
        Self::CatppuccinMacchiato,
        Self::CatppuccinMocha,
        Self::Dracula,
        Self::EverforestDark,
        Self::EverforestLight,
        Self::GruvboxDark,
        Self::GruvboxLight,
        Self::Nord,
        Self::RosePine,
        Self::RosePineDawn,
        Self::TokyoNight,
    ];

    /// The names of themes that Forb doesn't have anymore, which count as `System`.
    const GONE: [&str; 5] = ["starlight", "dusk", "fern", "dove", "clover"];

    /// Whether Forb has a theme called `name`, or had one.
    pub(crate) fn is_built_in(name: &str) -> bool {
        let names = Self::ALL.iter().map(Self::name).chain(Self::GONE);
        names.into_iter().any(|it| it.eq_ignore_ascii_case(name))
    }

    /// The theme that comes with Forb and is called `name` in files, e.g., "dark".
    pub fn built_in(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }

    /// Whether own themes can be based on the theme called `name`, which can be gone.
    pub(crate) fn is_base(name: &str) -> bool {
        let is_there = Self::built_in(name).is_some_and(|it| it != Self::System);
        is_there || Self::GONE.contains(&name)
    }

    /// Whether the player's own theme `name` takes the place of this one, as it can be from before
    /// Forb had one with that name.
    pub fn gives_way_to(&self, name: &str) -> bool {
        let is_from_the_start = matches!(
            self,
            Self::Light
                | Self::Dark
                | Self::System
                | Self::Ocean
                | Self::Lavender
                | Self::Cherry
                | Self::Honey
        );
        !is_from_the_start && self.name() == name
    }

    /// Its name in the settings file.
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
            Self::Ocean => "ocean",
            Self::Lavender => "lavender",
            Self::Cherry => "cherry",
            Self::Honey => "honey",
            Self::Alucard => "alucard",
            Self::CatppuccinLatte => "catppuccin-latte",
            Self::CatppuccinFrappe => "catppuccin-frappe",
            Self::CatppuccinMacchiato => "catppuccin-macchiato",
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::Dracula => "dracula",
            Self::EverforestDark => "everforest-dark",
            Self::EverforestLight => "everforest-light",
            Self::GruvboxDark => "gruvbox-dark",
            Self::GruvboxLight => "gruvbox-light",
            Self::Nord => "nord",
            Self::RosePine => "rose-pine",
            Self::RosePineDawn => "rose-pine-dawn",
            Self::TokyoNight => "tokyo-night",
            Self::Own(name) => name,
        }
    }

    /// The theme that the settings file calls `name`, which is an own one if Forb doesn't know it.
    fn from_name(name: String) -> Self {
        if Self::GONE.contains(&name.as_str()) {
            return Self::System;
        }
        Self::built_in(&name).unwrap_or(Self::Own(name))
    }

    /// The theme called `name` if `System` can show it, which it can't do with itself.
    fn for_system(name: String) -> Option<Self> {
        Some(Self::from_name(name)).filter(|it| *it != Self::System)
    }
}

/// The picture behind everything in Forb's window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Background {
    /// The newest screenshot of every instance.
    Newest,
    /// The theme's own colours, without a picture.
    #[default]
    Gradient,
    /// One that the player chose.
    Picture(PathBuf),
}

impl Background {
    const NEWEST: &str = "newest-screenshot";
    const GRADIENT: &str = "gradient";
    /// What was there before the gradient.
    const COLORS: &str = "colors";

    /// Its name in the settings file, or the path of a picture.
    fn name(&self) -> Cow<'_, str> {
        match self {
            Self::Newest => Self::NEWEST.into(),
            Self::Gradient => Self::GRADIENT.into(),
            Self::Picture(path) => path.to_string_lossy(),
        }
    }

    /// The background that the settings file calls `name`.
    fn from_name(name: String) -> Option<Self> {
        match name.as_str() {
            Self::NEWEST => Some(Self::Newest),
            Self::GRADIENT | Self::COLORS => Some(Self::Gradient),
            _ => {
                let path = PathBuf::from(name);
                path.is_absolute().then_some(Self::Picture(path))
            }
        }
    }
}

/// How Forb's windows look in every frontend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Appearance {
    /// `None` leaves it to Forb.
    pub theme: Option<Theme>,
    /// The one of `Theme::System` while the system is light, where `None` is `Theme::Light`.
    pub light_theme: Option<Theme>,
    /// The one of `Theme::System` while the system is dark, where `None` is `Theme::Dark`.
    pub dark_theme: Option<Theme>,
    /// `None` follows the system.
    pub language: Option<Language>,
    /// `None` is the gradient.
    pub background: Option<Background>,
    /// `None` lets flowers grow in front of instances' windows.
    pub flowers: Option<bool>,
    /// An installed font, where `None` leaves it to Forb.
    pub font: Option<String>,
    /// In percent of the default size.
    pub text_size: Option<u32>,
    /// `None` shows how long instances were played.
    pub playtime: Option<bool>,
    /// Whether decorations stand still, where `None` follows the system.
    pub less_motion: Option<bool>,
    /// `None` shows how busy the computer is.
    pub computer_load: Option<bool>,
    /// How the library is sorted.
    pub sort: Option<LibrarySort>,
    /// Whether the library is a list, where `None` shows windows.
    pub list: Option<bool>,
    /// Whether long lines of a log go on below, where `None` keeps them in one line.
    pub wrapped_log: Option<bool>,
    pub screenshot_sort: Option<ScreenshotSort>,
    /// Whether screenshots of the same instance are together, which they are with `None`.
    pub screenshot_groups: Option<bool>,
    /// About how wide a screenshot is.
    pub screenshot_size: Option<u32>,
}

impl Appearance {
    /// How wide screenshots can be.
    pub const SCREENSHOT_SIZES: RangeInclusive<u32> = 140..=500;

    /// Uses the player's `own` themes instead of those of Forb that give way to them.
    pub(super) fn prefer_own_themes(&mut self, own: &[String]) {
        let chosen = [&mut self.theme, &mut self.light_theme, &mut self.dark_theme];
        for theme in chosen.into_iter().flatten() {
            if let Some(name) = own.iter().find(|it| theme.gives_way_to(it)) {
                *theme = Theme::Own(name.clone());
            }
        }
    }

    /// The theme of `Theme::System` while the system is dark or light.
    pub fn system_theme(&self, is_dark: bool) -> &Theme {
        if is_dark {
            self.dark_theme.as_ref().unwrap_or(&Theme::Dark)
        } else {
            self.light_theme.as_ref().unwrap_or(&Theme::Light)
        }
    }

    /// Whether to show how long instances were played.
    pub fn shows_playtime(&self) -> bool {
        self.playtime.unwrap_or(true)
    }

    /// Whether the top bar shows how busy the computer is.
    pub fn shows_computer_load(&self) -> bool {
        self.computer_load.unwrap_or(true)
    }

    /// Whether Home shows a list instead of cards.
    pub fn shows_list(&self) -> bool {
        self.list.unwrap_or(false)
    }

    /// Whether long lines of a log wrap.
    pub fn wraps_log(&self) -> bool {
        self.wrapped_log.unwrap_or(false)
    }

    /// Whether screenshots are grouped by instance.
    pub fn groups_screenshots(&self) -> bool {
        self.screenshot_groups.unwrap_or(true)
    }

    /// About how wide a screenshot is.
    pub fn screenshot_size(&self) -> u32 {
        self.screenshot_size.unwrap_or(230)
    }

    /// Whether instances have flowers.
    pub fn shows_flowers(&self) -> bool {
        self.flowers.unwrap_or(true)
    }

    /// How big texts are, in percent of their default size.
    pub fn text_size(&self) -> u32 {
        self.text_size.unwrap_or(100)
    }

    /// Reads the section `appearance`.
    pub(super) fn read(&mut self, node: &KdlNode) -> Found<()> {
        for node in section(node)? {
            match node.name().value() {
                "theme" => self.theme = Some(Theme::from_name(text(node)?)),
                "light-theme" => self.light_theme = Theme::for_system(text(node)?),
                "dark-theme" => self.dark_theme = Theme::for_system(text(node)?),
                "language" => {
                    self.language = Some(known(node, Language::from_code(&text(node)?))?);
                }
                // It was about the desktop behind the window, which doesn't show anymore.
                "tint" => {}
                "background" => {
                    self.background = Some(known(node, Background::from_name(text(node)?))?);
                }
                // Only themes have one now.
                "background-tint" => {}
                "flowers" => self.flowers = Some(boolean(node)?),
                "font" => self.font = Some(text(node)?),
                "text-size" => self.text_size = Some(number(node, 80..=150)?),
                "playtime" => self.playtime = Some(boolean(node)?),
                "less-motion" => self.less_motion = Some(boolean(node)?),
                "computer-load" => self.computer_load = Some(boolean(node)?),
                "list" => self.list = Some(boolean(node)?),
                "wrapped-log" => self.wrapped_log = Some(boolean(node)?),
                "screenshot-sort" => {
                    let sort = ScreenshotSort::from_name(&text(node)?);
                    self.screenshot_sort = Some(known(node, sort)?);
                }
                "screenshot-groups" => self.screenshot_groups = Some(boolean(node)?),
                "screenshot-size" => {
                    self.screenshot_size = Some(number(node, Self::SCREENSHOT_SIZES)?);
                }
                "sort" => self.sort = Some(known(node, LibrarySort::from_name(&text(node)?))?),
                _ => return wrong(node, SettingsProblem::Unknown),
            }
        }

        Ok(())
    }

    /// Writes the section `appearance`, leaving out what isn't set.
    pub(super) fn write(&self, document: &mut KdlDocument) {
        let Some(mut section) = Section::of(document, "appearance", self) else {
            return;
        };
        section.text("theme", self.theme.as_ref().map(Theme::name));
        section.text("light-theme", self.light_theme.as_ref().map(Theme::name));
        section.text("dark-theme", self.dark_theme.as_ref().map(Theme::name));
        section.text("language", self.language.map(Language::code));
        section.text(
            "background",
            self.background.as_ref().map(Background::name).as_deref(),
        );
        section.boolean("flowers", self.flowers);
        section.text("font", self.font.as_deref());
        section.number("text-size", self.text_size);
        section.boolean("playtime", self.playtime);
        section.boolean("less-motion", self.less_motion);
        section.boolean("computer-load", self.computer_load);
        section.text("sort", self.sort.map(LibrarySort::name));
        section.boolean("list", self.list);
        section.boolean("wrapped-log", self.wrapped_log);
        let sort = self.screenshot_sort.map(ScreenshotSort::name);
        section.text("screenshot-sort", sort);
        section.boolean("screenshot-groups", self.screenshot_groups);
        section.number("screenshot-size", self.screenshot_size);
    }
}
