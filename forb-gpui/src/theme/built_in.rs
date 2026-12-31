//! The colours of every theme that comes with Forb.

use std::array;

use forb_core::{BoxColors, Theme};
use gpui_kit::*;

use super::{Look, PATCHES, PETALS, Patch};
use crate::palettes::{self, Palette};

/// How strong the patches of the gradient are in Forb's dark and light themes.
const DARK_PATCHES: f32 = 0.3;
const LIGHT_PATCHES: f32 = 0.55;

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

impl Look {
    /// Forb's light theme.
    pub(super) fn light() -> Self {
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
    pub(super) fn dark() -> Self {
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

    /// The theme Ocean.
    pub(super) fn ocean() -> Self {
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
}
