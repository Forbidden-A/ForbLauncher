//! The colours, fonts and text sizes of every theme.

use std::{
    array,
    borrow::Cow,
    sync::atomic::{AtomicU32, Ordering},
};

use forb_core::{Appearance, BoxColors, Frame, OwnPatch, OwnTheme, Theme};
use gpui_kit::{
    component::{self, ActiveTheme, ThemeMode},
    *,
};
use tracing::warn;

use crate::palettes::{self, Palette};

pub(crate) const DEFAULT_THEME: Theme = Theme::System;

/// The font of a page's title, which only has Latin letters.
pub(crate) const PIXEL_FONT: &str = "Pixelify Sans";
/// The pixel font for Arabic, and how much bigger its letters have to be.
pub(crate) const ARABIC_PIXEL_FONT: (&str, f32) = ("Handjet", 1.25);
/// The font of names and headings.
pub(crate) const HEADING_FONT: &str = "Readex Pro";
const FONT_FILES: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/PixelifySans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Handjet-Bold.ttf"),
    include_bytes!("../assets/fonts/ReadexPro-SemiBold.ttf"),
];

/// The corners of buttons, fields and tabs.
pub(crate) const RADIUS: Pixels = px(7.);
/// The space for a message about a problem below other messages.
const TOAST_MARGIN: Pixels = px(72.);
/// The text size that the window library counts from.
const COMPONENT_SIZE: f32 = 16.;
/// How many colours stand for days, mods and players without a picture.
pub(crate) const PETALS: usize = 5;

/// How much of a theme's colour is in its frames, so that they can still be told apart.
const FRAME_TINT: f32 = 0.5;

/// How strong the patches of the gradient are in Forb's dark and light themes.
const DARK_PATCHES: f32 = 0.3;
const LIGHT_PATCHES: f32 = 0.55;
/// How far out of focus they are, compared to the window's width.
const PATCH_BLUR: f32 = 0.09;
/// Where the middle of each patch is, from the left and the top, and its width and height,
/// all compared to the window, in the order of `OwnPatch::NAMES`.
pub(crate) const PATCHES: [([f32; 2], [f32; 2]); OwnPatch::NAMES.len()] = [
    ([0.12, 0.1], [0.45, 0.5]),
    ([0.85, 0.], [0.5, 0.35]),
    ([0.85, 0.52], [0.4, 0.45]),
    ([0.1, 0.9], [0.4, 0.4]),
    ([0.5, 0.95], [0.4, 0.4]),
];

/// A soft patch of colour in the gradient, as strong as its colour is solid.
#[derive(Clone, Copy, PartialEq)]
struct Patch {
    color: Hsla,
    middle: [f32; 2],
    size: [f32; 2],
}

/// The patches of a theme in `colors`, in the order of `PATCHES`.
fn patches(colors: [u32; PATCHES.len()], strength: f32) -> [Patch; PATCHES.len()] {
    array::from_fn(|index| {
        let (middle, size) = PATCHES[index];
        let color = Hsla::from(rgb(colors[index])).opacity(strength);
        Patch {
            color,
            middle,
            size,
        }
    })
}

/// The colours that make a theme.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub(crate) dark: bool,
    /// What lies over the picture behind everything.
    pub(crate) window: Hsla,
    /// How much of that picture `window` hides, from 0 to 1.
    pub(crate) tint: f32,
    pub(crate) text: Hsla,
    pub(crate) quiet_text: Hsla,
    /// Text right on the background.
    pub(crate) title: Hsla,
    /// Only for Play, the main button of a page, and what's running.
    pub(crate) accent: Hsla,
    pub(crate) accent_hover: Hsla,
    /// The lower edge of a button in the accent colour.
    pub(crate) accent_edge: Hsla,
    pub(crate) on_accent: Hsla,
    menu: Hsla,
    /// Cards, tabs and everything else on the background.
    pub(crate) panel: Hsla,
    /// Something to press on a panel.
    pub(crate) card: Hsla,
    /// Something under the pointer.
    pub(crate) hovered: Hsla,
    /// The tab or chip that's shown.
    pub(crate) current: Hsla,
    /// The current one of several rows.
    pub(crate) selected: Hsla,
    /// Between rows.
    pub(crate) hairline: Hsla,
    /// Behind the log.
    pub(crate) well: Hsla,
    /// Switched on, running and fine.
    pub(crate) green: Hsla,
    /// Switched off.
    off: Hsla,
    /// Warnings.
    pub(crate) warning: Hsla,
    /// Errors and crashes.
    pub(crate) coral: Hsla,
    pub(crate) petals: [Hsla; PETALS],
    /// Around the head of a player, where `None` is `green`.
    head_border: Option<Hsla>,
    /// Whether frames and the picture behind everything lean towards this theme's colours,
    /// which are others than Forb's own.
    pub(crate) is_tinted: bool,
    /// The colours of frames that this theme changes, in the order of `Frame::ALL`.
    frames: [Option<Hsla>; Frame::ALL.len()],
    /// The frame of a running instance, where `None` is Forb's own.
    pub(crate) running_frame: Option<Hsla>,
    /// The wood and grass below windows.
    pub(crate) flower_box: BoxColors,
    /// The gradient that can be behind everything.
    patches: [Patch; PATCHES.len()],
}

impl Global for Look {}

impl Look {
    /// Forb's light theme.
    fn light() -> Self {
        let ink: Hsla = rgb(0x1f3526).into();
        Self {
            dark: false,
            window: rgb(0xf3f7e8).into(),
            tint: 0.46,
            text: ink,
            quiet_text: rgb(0x46604e).into(),
            title: ink,
            accent: rgb(0xb84a24).into(),
            accent_hover: rgb(0xc75730).into(),
            accent_edge: rgb(0x8a3114).into(),
            on_accent: white(),
            menu: rgb(0xfffdf4).into(),
            panel: rgb(0xfffdf4).into(),
            card: rgb(0xe5ecd6).into(),
            hovered: rgb(0xd9e3c6).into(),
            current: rgb(0xcbe3bd).into(),
            selected: rgba(0x2e7d3a29).into(),
            hairline: ink.opacity(0.12),
            well: ink.opacity(0.05),
            green: rgb(0x2e7d3a).into(),
            off: ink.opacity(0.24),
            warning: rgb(0x8a6208).into(),
            coral: rgb(0xc9443a).into(),
            petals: Self::PETALS.map(|it| rgb(it).into()),
            head_border: None,
            is_tinted: false,
            frames: [None; _],
            running_frame: None,
            patches: patches(
                [0x9edba7, 0x9bb7de, 0xe1ab98, 0x9edba7, 0xe1cb98],
                LIGHT_PATCHES,
            ),
            flower_box: BoxColors::default(),
        }
    }

    /// Forb's dark theme.
    fn dark() -> Self {
        Self {
            dark: true,
            window: rgb(0x0d1a20).into(),
            tint: 0.66,
            text: rgb(0xf1f5e8).into(),
            quiet_text: rgb(0xb2c4b8).into(),
            title: white(),
            accent: rgb(0xf08a4e).into(),
            accent_hover: rgb(0xf59a63).into(),
            accent_edge: rgb(0xa9501f).into(),
            on_accent: rgb(0x2b1004).into(),
            menu: rgb(0x1c2c33).into(),
            panel: rgb(0x17252b).into(),
            card: rgb(0x2a3c42).into(),
            hovered: rgb(0x34494f).into(),
            current: rgb(0x365a48).into(),
            selected: rgba(0x5fa86247).into(),
            hairline: white().opacity(0.1),
            well: black().opacity(0.2),
            green: rgb(0x5fa862).into(),
            off: white().opacity(0.22),
            warning: rgb(0xf6c445).into(),
            coral: rgb(0xff9f8e).into(),
            petals: Self::PETALS.map(|it| rgb(it).into()),
            head_border: None,
            is_tinted: false,
            frames: [None; _],
            running_frame: None,
            patches: patches(
                [0x5aa55d, 0x3f75c0, 0xc66d39, 0x5aa55d, 0xc69e39],
                DARK_PATCHES,
            ),
            flower_box: BoxColors::default(),
        }
    }

    /// The colour around the head of a player.
    pub(crate) fn head_border(&self) -> Hsla {
        self.head_border.unwrap_or(self.green)
    }

    /// The soft patches of colour that can be behind everything, in a window as wide as
    /// `width`.
    pub(crate) fn gradient(&self, width: Pixels) -> [Div; PATCHES.len()] {
        self.patches.map(|patch| {
            let ([x, y], [wide, high]) = (patch.middle, patch.size);
            div()
                .absolute()
                .left(relative(x - wide / 2.))
                .top(relative(y - high / 2.))
                .w(relative(wide))
                .h(relative(high))
                .rounded(width)
                .shadow(vec![BoxShadow {
                    color: patch.color,
                    offset: Point::default(),
                    blur_radius: width * PATCH_BLUR,
                    spread_radius: px(0.),
                    inset: false,
                }])
        })
    }

    /// The colour that this theme gives a frame, if it changes it.
    pub(crate) fn own_frame(&self, frame: Frame) -> Option<Hsla> {
        let index = Frame::ALL.iter().position(|it| *it == frame)?;
        self.frames[index]
    }

    /// The colour of an instance's frame in this theme.
    pub(crate) fn frame(&self, frame: Frame) -> Hsla {
        if let Some(own) = self.own_frame(frame) {
            return own;
        }
        let color = Hsla::from(rgb(frame.color(self.dark)));
        if self.is_tinted {
            color.blend(self.current.opacity(FRAME_TINT))
        } else {
            color
        }
    }

    /// The theme Ocean.
    fn ocean() -> Self {
        let text: Hsla = rgb(0xeaf4fb).into();
        Self {
            window: rgb(0x003b66).into(),
            text,
            title: text,
            quiet_text: rgb(0xa9c3d6).into(),
            accent: rgb(0x4fc3e0).into(),
            accent_hover: rgb(0x6fd2ea).into(),
            accent_edge: rgb(0x2587a3).into(),
            on_accent: rgb(0x04202b).into(),
            menu: rgb(0x16324a).into(),
            panel: rgb(0x12293f).into(),
            card: rgb(0x20405c).into(),
            hovered: rgb(0x2a4f6e).into(),
            current: rgb(0x1a5066).into(),
            selected: rgba(0x4fc3e040).into(),
            green: rgb(0x4fc3a0).into(),
            warning: rgb(0xf6cf5a).into(),
            coral: rgb(0xff9f94).into(),
            tint: 0.7,
            patches: patches(
                [0x41be98, 0x3f75c0, 0x39aac6, 0x41be98, 0xc6a339],
                DARK_PATCHES,
            ),
            is_tinted: true,
            ..Self::dark()
        }
    }

    /// The theme Lavender.
    fn lavender() -> Self {
        let text: Hsla = rgb(0xf4effb).into();
        Self {
            window: rgb(0x3a1a78).into(),
            text,
            title: text,
            quiet_text: rgb(0xc3b5d9).into(),
            accent: rgb(0xc79bf2).into(),
            accent_hover: rgb(0xd5b1f7).into(),
            accent_edge: rgb(0x8656b8).into(),
            on_accent: rgb(0x230b3a).into(),
            menu: rgb(0x2e2349).into(),
            panel: rgb(0x261c3e).into(),
            card: rgb(0x3b2e5a).into(),
            hovered: rgb(0x493a6d).into(),
            current: rgb(0x4f397c).into(),
            selected: rgba(0xa77fe04d).into(),
            green: rgb(0xa78bea).into(),
            warning: rgb(0xf6c96a).into(),
            coral: rgb(0xff9fae).into(),
            tint: 0.7,
            patches: patches(
                [0x6339c6, 0x3f75c0, 0x8039c6, 0x6339c6, 0xc69939],
                DARK_PATCHES,
            ),
            is_tinted: true,
            ..Self::dark()
        }
    }

    /// The theme Cherry.
    fn cherry() -> Self {
        let text: Hsla = rgb(0x43202e).into();
        Self {
            window: rgb(0xfcd3df).into(),
            text,
            // The text's own colour looks brown on pink.
            title: rgb(0x8a1442).into(),
            quiet_text: rgb(0x704253).into(),
            accent: rgb(0xb8335f).into(),
            accent_hover: rgb(0xc84672).into(),
            accent_edge: rgb(0x861f42).into(),
            on_accent: rgb(0xffffff).into(),
            menu: rgb(0xfff8f9).into(),
            panel: rgb(0xfff8f9).into(),
            card: rgb(0xf8dfe6).into(),
            hovered: rgb(0xf2d0da).into(),
            current: rgb(0xf3bfce).into(),
            selected: rgba(0xc2406a29).into(),
            green: rgb(0xb13a63).into(),
            warning: rgb(0x8a5a08).into(),
            coral: rgb(0xb5322a).into(),
            tint: 0.78,
            patches: patches(
                [0xde9bb2, 0x9bb7de, 0xe198b0, 0xde9bb2, 0xe1c698],
                LIGHT_PATCHES,
            ),
            is_tinted: true,
            hairline: text.opacity(0.12),
            well: text.opacity(0.05),
            off: text.opacity(0.24),
            ..Self::light()
        }
    }

    /// The theme Honey.
    fn honey() -> Self {
        let text: Hsla = rgb(0x3b2a10).into();
        Self {
            window: rgb(0xfbe2a6).into(),
            text,
            // Warmer than the text, like the main button.
            title: rgb(0x7a3a00).into(),
            quiet_text: rgb(0x6b5430).into(),
            accent: rgb(0x9c5a00).into(),
            accent_hover: rgb(0xa56200).into(),
            accent_edge: rgb(0x6e3e00).into(),
            on_accent: rgb(0xffffff).into(),
            menu: rgb(0xfffaec).into(),
            panel: rgb(0xfffaec).into(),
            card: rgb(0xf3e4bf).into(),
            hovered: rgb(0xecd9a9).into(),
            current: rgb(0xf0cf80).into(),
            selected: rgba(0xb8780029).into(),
            green: rgb(0x7a6a10).into(),
            warning: rgb(0x8a5400).into(),
            coral: rgb(0xb83a26).into(),
            tint: 0.78,
            patches: patches(
                [0xe1d698, 0x9bb7de, 0xe1c298, 0xe1d698, 0xe1c598],
                LIGHT_PATCHES,
            ),
            is_tinted: true,
            hairline: text.opacity(0.12),
            well: text.opacity(0.05),
            off: text.opacity(0.24),
            ..Self::light()
        }
    }

    /// A theme with the colours of a known palette.
    fn from_palette(palette: &Palette) -> Self {
        let color = |it: u32| Hsla::from(rgb(it));
        let clear = |it: u32, alpha: u32| Hsla::from(rgba(it << 8 | alpha));
        let text = color(palette.text);
        let (selected, strength) = if palette.is_dark {
            (0x40, DARK_PATCHES)
        } else {
            (0x29, LIGHT_PATCHES)
        };
        Self {
            dark: palette.is_dark,
            window: color(palette.window),
            tint: 0.8,
            text,
            quiet_text: color(palette.quiet_text),
            title: text,
            accent: color(palette.accent),
            accent_hover: color(palette.accent_hover),
            accent_edge: color(palette.accent_edge),
            on_accent: color(palette.on_accent),
            menu: color(palette.menu),
            panel: color(palette.panel),
            card: color(palette.card),
            hovered: color(palette.hovered),
            current: color(palette.current),
            selected: clear(palette.head_border, selected),
            hairline: clear(palette.text, 0x1f),
            well: rgba(palette.well).into(),
            green: color(palette.green),
            off: rgba(palette.off).into(),
            warning: color(palette.warning),
            coral: color(palette.coral),
            petals: palette.petals.map(color),
            head_border: Some(color(palette.head_border)),
            is_tinted: true,
            patches: patches(palette.patches, strength),
            ..Self::dark()
        }
    }

    const PETALS: [u32; PETALS] = [0x3b7540, 0x7a5fd0, 0xc9443a, 0x3b6db3, 0x9a5f1c];

    /// The colours of a theme that comes with Forb and doesn't follow the system.
    pub(crate) fn fixed(theme: &Theme) -> Option<Self> {
        match theme {
            Theme::Light => Some(Self::light()),
            Theme::Dark => Some(Self::dark()),
            Theme::Ocean => Some(Self::ocean()),
            Theme::Lavender => Some(Self::lavender()),
            Theme::Cherry => Some(Self::cherry()),
            Theme::Honey => Some(Self::honey()),
            Theme::Alucard => Some(Self::from_palette(&palettes::ALUCARD)),
            Theme::CatppuccinLatte => Some(Self::from_palette(&palettes::CATPPUCCIN_LATTE)),
            Theme::CatppuccinFrappe => Some(Self::from_palette(&palettes::CATPPUCCIN_FRAPPE)),
            Theme::CatppuccinMacchiato => Some(Self::from_palette(&palettes::CATPPUCCIN_MACCHIATO)),
            Theme::CatppuccinMocha => Some(Self::from_palette(&palettes::CATPPUCCIN_MOCHA)),
            Theme::Dracula => Some(Self::from_palette(&palettes::DRACULA)),
            Theme::EverforestDark => Some(Self::from_palette(&palettes::EVERFOREST_DARK)),
            Theme::EverforestLight => Some(Self::from_palette(&palettes::EVERFOREST_LIGHT)),
            Theme::GruvboxDark => Some(Self::from_palette(&palettes::GRUVBOX_DARK)),
            Theme::GruvboxLight => Some(Self::from_palette(&palettes::GRUVBOX_LIGHT)),
            Theme::Nord => Some(Self::from_palette(&palettes::NORD)),
            Theme::RosePine => Some(Self::from_palette(&palettes::ROSE_PINE)),
            Theme::RosePineDawn => Some(Self::from_palette(&palettes::ROSE_PINE_DAWN)),
            Theme::TokyoNight => Some(Self::from_palette(&palettes::TOKYO_NIGHT)),
            Theme::System | Theme::Own(_) => None,
        }
    }

    /// The colours of a theme of the player.
    pub(crate) fn of(own: &OwnTheme) -> Self {
        let base = match own.based_on.as_deref() {
            Some("dove" | "clover") => Some(Self::light()),
            Some(name) => Theme::built_in(name).and_then(|it| Self::fixed(&it)),
            None => None,
        };
        base.unwrap_or_else(Self::dark).with(own)
    }

    /// Changes the gradient to what the player's own theme sets, or to its other colours where
    /// they aren't those of `base`.
    fn change_patches(&mut self, base: &Self, own: &OwnTheme) {
        let colors = |it: &Self| {
            let [_, _, _, blue, _] = it.petals;
            [it.head_border(), blue, it.accent, it.green, it.warning]
        };
        let (before, after) = (colors(base), colors(self));
        for (index, patch) in self.patches.iter_mut().enumerate() {
            let own = own.gradient[index];
            let strength = own.strength.map_or(patch.color.a, |it| it as f32 / 100.);
            let changed = (before[index] != after[index]).then_some(after[index]);
            let color = own.color.map(|it| rgba(it).into()).or(changed);
            let color = color.unwrap_or(Hsla {
                a: 1.,
                ..patch.color
            });
            patch.color = color.opacity(strength);
            let share = |it: [u32; 2]| it.map(|it| it as f32 / 100.);
            patch.middle = own.place.map_or(patch.middle, share);
            patch.size = own.size.map_or(patch.size, share);
        }
    }

    /// Changes everything that the player's own theme sets.
    fn with(mut self, own: &OwnTheme) -> Self {
        let base = self;
        for (name, color) in &own.colors {
            let color: Hsla = rgba(*color).into();
            let changed = match name.as_str() {
                "window" => &mut self.window,
                "text" => &mut self.text,
                "quiet-text" => &mut self.quiet_text,
                "accent" => &mut self.accent,
                "accent-hover" => &mut self.accent_hover,
                "accent-edge" => &mut self.accent_edge,
                "on-accent" => &mut self.on_accent,
                "menu" => &mut self.menu,
                "panel" => &mut self.panel,
                "card" => &mut self.card,
                "hovered" => &mut self.hovered,
                "current" => &mut self.current,
                "selected" => &mut self.selected,
                "hairline" => &mut self.hairline,
                "well" => &mut self.well,
                "green" => &mut self.green,
                "off" => &mut self.off,
                "warning" => &mut self.warning,
                "coral" => &mut self.coral,
                "head-border" => self.head_border.insert(color),
                "title" => &mut self.title,
                "running-frame" => self.running_frame.insert(color),
                // Old themes can have colours that nothing uses anymore.
                _ => continue,
            };
            *changed = color;
        }
        self.is_tinted |= own.colors.contains_key("current");
        if own.colors.contains_key("text") && !own.colors.contains_key("title") {
            self.title = self.text;
        }
        for (petal, color) in self.petals.iter_mut().zip(&own.petals) {
            *petal = rgba(*color).into();
        }
        self.change_patches(&base, own);
        for (frame, color) in Frame::ALL.iter().zip(&mut self.frames) {
            let own = own.frames.iter().find(|it| it.0 == *frame);
            *color = own.map(|it| rgba(it.1).into()).or(*color);
        }
        if let Some(tint) = own.tint {
            self.tint = tint as f32 / 100.;
        }
        // These are drawn without the last two digits.
        if let Some(sill) = own.sill {
            self.flower_box.sill = sill.map(|it| it >> 8);
        }
        if let Some(grass) = own.grass {
            self.flower_box.grass = grass.map(|it| it >> 8);
            self.flower_box.sprout = self.flower_box.grass[1];
        }
        self
    }
}

/// Loads Forb's fonts and shows the default theme.
pub(crate) fn init(cx: &mut App) {
    let fonts = FONT_FILES.map(Cow::Borrowed).to_vec();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        warn!("can't load the fonts of titles: {error}");
    }
    show(&DEFAULT_THEME, None, true, None, cx);
}

/// The current theme's colours.
pub(crate) fn look(cx: &App) -> Look {
    *cx.global::<Look>()
}

/// The theme that the system's part of the windows is made for.
struct SystemTheme(Option<bool>);

impl Global for SystemTheme {}

/// How big texts are, in percent.
static TEXT_SIZE: AtomicU32 = AtomicU32::new(100);

/// A size for text, bigger or smaller if the player wants that.
pub(crate) fn text_size(size: f32) -> Pixels {
    px(size * TEXT_SIZE.load(Ordering::Relaxed) as f32 / 100.)
}

/// The side of something around text, which only grows with it.
pub(crate) fn at_least(size: Pixels) -> Pixels {
    size.max(text_size(size.as_f32()))
}

/// Changes how big texts are, in percent.
pub(crate) fn set_text_size(percent: u32) {
    TEXT_SIZE.store(percent, Ordering::Relaxed);
}

/// The file of a new theme of the player.
pub(crate) const TEMPLATE: &str = include_str!("../assets/theme.kdl");

/// Whether the system is dark right now.
fn is_system_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// The theme whose colours show, which is never `Theme::System`.
pub(crate) fn shown<'a>(appearance: &'a Appearance, cx: &App) -> &'a Theme {
    match appearance.theme.as_ref().unwrap_or(&DEFAULT_THEME) {
        Theme::System => appearance.system_theme(is_system_dark(cx)),
        theme => theme,
    }
}

/// Changes the colours of every window.
pub(crate) fn show(
    theme: &Theme,
    own: Option<&OwnTheme>,
    follows_system: bool,
    font: Option<&str>,
    cx: &mut App,
) {
    let system = if is_system_dark(cx) {
        Look::dark()
    } else {
        Look::light()
    };
    // The file of an own theme can be gone or have a mistake.
    let look = Look::fixed(theme).or(own.map(Look::of)).unwrap_or(system);
    let forced = (!follows_system).then_some(look.dark);
    if cx.try_global::<SystemTheme>().map(|it| it.0) != Some(forced) {
        cx.set_global(SystemTheme(forced));
        // The system draws menus and the window's buttons.
        cx.set_window_appearance(forced.map(|dark| {
            if dark {
                WindowAppearance::Dark
            } else {
                WindowAppearance::Light
            }
        }));
    }

    // The sizes of the library's fields and buttons depend on this one.
    let component_size = text_size(COMPONENT_SIZE);
    if cx.theme().font_size != component_size {
        component::Theme::update(cx, |theme| theme.font_size = component_size);
    }

    let old = cx.try_global::<Look>().copied();
    if old.map(|it| it.dark) != Some(look.dark) {
        let mode = if look.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        component::Theme::change(mode, None, cx);
    }
    cx.set_global(look);

    let font: SharedString = font.unwrap_or(".SystemUIFont").to_owned().into();
    if old == Some(look) && cx.theme().font_family == font {
        cx.refresh_windows();
        return;
    }
    component::Theme::update(cx, |theme| {
        theme.font_family = font;
        theme.radius = RADIUS;
        theme.shadow = false;
        // The top is full of buttons, and problems are at the bottom.
        theme.notification.placement = Anchor::BottomCenter;
        theme.notification.margins.bottom = TOAST_MARGIN;
        let colors = &mut theme.colors;
        // Light fields take this colour, and dark ones a part of `input`.
        colors.background = if look.dark { look.window } else { look.card };
        colors.input = look.off;
        colors.foreground = look.text;
        colors.muted_foreground = look.quiet_text;
        colors.muted = look.card;
        colors.border = look.hairline;
        colors.ring = look.green;
        colors.caret = look.accent;
        colors.selection = look.green.opacity(0.35);
        colors.accent = look.selected;
        colors.accent_foreground = look.text;
        colors.popover = look.menu;
        colors.popover_foreground = look.text;
        colors.list_hover = look.selected;
        colors.list_active = look.selected;
        colors.link = look.green;
        colors.link_hover = look.green;
        colors.link_active = look.green;

        // Switches and boxes, while the main button of a dialog has its own colours below.
        colors.primary = look.green;
        colors.primary_hover = look.green;
        colors.primary_active = look.green;
        colors.primary_foreground = look.panel;
        colors.button_primary = look.accent;
        colors.button_primary_hover = look.accent_hover;
        colors.button_primary_active = look.accent_edge;
        colors.button_primary_foreground = look.on_accent;
        colors.button = look.card;
        colors.button_hover = look.hovered;
        colors.button_active = look.current;
        colors.button_foreground = look.text;
        colors.secondary = look.card;
        colors.secondary_hover = look.hovered;
        colors.secondary_active = look.current;
        colors.secondary_foreground = look.text;

        colors.slider_bar = look.green;
        colors.slider_thumb = white();
        colors.progress_bar = look.green;
        colors.switch = look.off;
        colors.switch_thumb = white();
        // The picture behind everything shows through.
        colors.title_bar = transparent_black();
        colors.title_bar_border = transparent_black();
    });
    cx.refresh_windows();
}

/// Whether the player asked the system for less motion.
#[cfg(target_os = "macos")]
pub(crate) fn system_wants_less_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Forb can't ask other systems.
#[cfg(not(target_os = "macos"))]
pub(crate) fn system_wants_less_motion() -> bool {
    false
}

#[cfg(test)]
mod test_theme {
    use forb_core::{Frame, OwnPatch, OwnTheme, Theme};
    use gpui_kit::{Hsla, rgb};

    use super::Look;

    #[test]
    fn every_theme_has_colors_that_fit_its_group() {
        for theme in Theme::ALL {
            let Some(look) = Look::fixed(&theme) else {
                assert_eq!(theme, Theme::System);
                continue;
            };
            assert_eq!(look.panel.l < 0.5, look.dark, "{theme:?}");
            assert_eq!(look.text.l > 0.5, look.dark, "{theme:?}");
        }
    }

    /// The contrast of two solid colours, as WCAG counts it.
    fn contrast(one: Hsla, other: Hsla) -> f32 {
        let light = |color: Hsla| {
            let color = color.to_rgb();
            let [red, green, blue] = [color.r, color.g, color.b].map(|it| {
                if it <= 0.04045 {
                    it / 12.92
                } else {
                    ((it + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
        };
        let (one, other) = (light(one), light(other));
        one.max(other) / one.min(other)
    }

    #[test]
    fn text_can_be_read_on_every_gradient() {
        for theme in Theme::ALL {
            let Some(look) = Look::fixed(&theme) else {
                continue;
            };
            for patch in look.patches {
                let behind = look.window.blend(patch.color);
                for text in [look.title, look.text, look.quiet_text] {
                    let contrast = contrast(text, behind);
                    assert!(contrast >= 3.2, "{theme:?}: {contrast}");
                }
            }
        }
    }

    #[test]
    fn own_themes_start_from_any_other() {
        let based_on = |name: &str| {
            Look::of(&OwnTheme {
                based_on: Some(name.into()),
                ..OwnTheme::default()
            })
        };
        for (name, theme) in [
            ("honey", Theme::Honey),
            ("rose-pine-dawn", Theme::RosePineDawn),
            ("dove", Theme::Light),
            ("dusk", Theme::Dark),
            ("system", Theme::Dark),
        ] {
            assert!(Some(based_on(name)) == Look::fixed(&theme), "{name}");
        }
    }

    #[test]
    fn own_gradients_change_only_what_they_set() {
        let mut own = OwnTheme {
            based_on: Some("dracula".into()),
            colors: [("accent".into(), 0x112233ff), ("green".into(), 0x50fa7bff)].into(),
            ..OwnTheme::default()
        };
        own.gradient[0] = OwnPatch {
            color: Some(0xff0000ff),
            place: Some([50, 20]),
            strength: Some(80),
            ..OwnPatch::default()
        };
        let look = Look::of(&own);
        let base = Look::fixed(&Theme::Dracula).unwrap().patches;
        let color = |it: u32, strength| Hsla::from(rgb(it)).opacity(strength);
        assert_eq!(look.patches[0].color, color(0xff0000, 0.8));
        assert_eq!(look.patches[0].middle, [0.5, 0.2]);
        assert_eq!(look.patches[0].size, base[0].size);
        // The right one follows the accent, while the green is still Dracula's.
        assert_eq!(look.patches[2].color, color(0x112233, base[2].color.a));
        for index in [1, 3, 4] {
            assert!(look.patches[index] == base[index], "{index}");
        }
    }

    #[test]
    fn own_themes_change_only_what_they_set() {
        let own = OwnTheme {
            based_on: Some("ocean".into()),
            colors: [("text".into(), 0x112233ff), ("title".into(), 0x445566ff)].into(),
            tint: Some(30),
            frames: vec![(Frame::Mint, 0x778899ff)],
            sill: Some([0x010203ff, 0x040506ff]),
            ..OwnTheme::default()
        };
        let (look, ocean) = (Look::of(&own), Look::ocean());
        let color = |it: u32| Hsla::from(rgb(it));
        assert_eq!((look.text, look.title), (color(0x112233), color(0x445566)));
        assert_eq!(look.tint, 0.3);
        assert_eq!(look.frame(Frame::Mint), color(0x778899));
        assert_eq!(look.frame(Frame::Pink), ocean.frame(Frame::Pink));
        assert_eq!(look.flower_box.sill, [0x010203, 0x040506]);
        assert_eq!(look.flower_box.grass, ocean.flower_box.grass);
        assert_eq!(look.panel, ocean.panel);
    }
}
