//! Forb's icon in the menu bar or tray, with the same functions for every system, and what it
//! shows, which fills up while Forb installs something.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(any(target_os = "macos", test))]
use std::io;

pub(crate) use forb_blackmagic::menu::Line;
use image::RgbaImage;

#[cfg(target_os = "linux")]
pub(crate) use linux::{hide, is_there, set_icon, set_lines, show};
#[cfg(target_os = "macos")]
pub(crate) use macos::{hide, is_there, set_icon, set_lines, show};
#[cfg(windows)]
pub(crate) use windows::{hide, is_there, set_icon, set_lines, show};

/// The window from Forb's icon.
const IDLE: &[u8] = include_bytes!("../../assets/menu-bar/usual.png");
/// The same window with a dot next to it.
const PLAYING: &[u8] = include_bytes!("../../assets/menu-bar/playing.png");
/// The colour of the icon in trays, which stands out on light and dark ones.
#[cfg(not(target_os = "macos"))]
const TRAY_COLOR: [u8; 3] = [0x7d, 0xb4, 0x5f];
/// The line of the menu that shows Forb's window.
#[cfg(not(target_os = "macos"))]
const SHOW_FORB: usize = 0;
/// How many pixels a point has in the pictures.
const SCALE: u32 = 2;
/// How wide the window is in both pictures, in points.
const WINDOW_WIDTH: u32 = 16;
/// How high both pictures are, in points.
const ROWS: u32 = 15;
/// How visible the rows are that aren't full yet.
const EMPTY: f32 = 0.35;

/// What the icon in the menu bar shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MenuBarIcon {
    is_playing: bool,
    /// How many rows are full from the bottom, or `None` for all of them.
    full_rows: Option<u32>,
}

/// A drawn icon with its size in points.
#[cfg(any(target_os = "macos", test))]
pub(crate) struct DrawnIcon {
    pub(crate) png: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl MenuBarIcon {
    /// What the icon shows with the `progress` from 0 to 1, if Forb knows it.
    pub(crate) fn new(is_playing: bool, progress: Option<f64>) -> Self {
        let full_rows = progress.map(|it| (it.clamp(0., 1.) * f64::from(ROWS)) as u32);
        Self {
            is_playing,
            full_rows,
        }
    }

    /// The picture with its rows as full as the progress.
    pub(crate) fn picture(self) -> Option<RgbaImage> {
        let file = if self.is_playing { PLAYING } else { IDLE };
        let mut picture = image::load_from_memory(file).ok()?.into_rgba8();
        if let Some(rows) = self.full_rows {
            dim(&mut picture, ROWS.saturating_sub(rows));
        }
        Some(picture)
    }

    /// The picture as a PNG.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn draw(self) -> Option<DrawnIcon> {
        let picture = self.picture()?;
        let (width, height) = picture.dimensions();
        let mut png = Vec::new();
        let written = picture.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png);
        written.ok()?;
        Some(DrawnIcon {
            png,
            width: width / SCALE,
            height: height / SCALE,
        })
    }
}

/// The picture in the middle of a square, with the side of that and `bytes_of` how solid each
/// pixel is, for trays.
#[cfg(not(target_os = "macos"))]
fn in_square(picture: &RgbaImage, bytes_of: impl Fn(u8) -> [u8; 4]) -> (u32, Vec<u8>) {
    let (width, height) = picture.dimensions();
    let side = width.max(height);
    let (left, top) = ((side - width) / 2, (side - height) / 2);
    let mut bytes = vec![0; (side * side * 4) as usize];
    for (x, y, pixel) in picture.enumerate_pixels() {
        let start = (((y + top) * side + x + left) * 4) as usize;
        bytes[start..start + 4].copy_from_slice(&bytes_of(pixel.0[3]));
    }
    (side, bytes)
}

/// Makes the first rows of the window weaker.
fn dim(picture: &mut RgbaImage, rows: u32) {
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        if y < rows * SCALE && x < WINDOW_WIDTH * SCALE {
            pixel.0[3] = (f32::from(pixel.0[3]) * EMPTY) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MenuBarIcon, ROWS, SCALE, WINDOW_WIDTH};

    fn strengths(icon: MenuBarIcon) -> Vec<u8> {
        let drawn = icon.draw().unwrap();
        let width = if icon.is_playing { 22 } else { WINDOW_WIDTH };
        assert_eq!((drawn.width, drawn.height), (width, ROWS));
        let picture = image::load_from_memory(&drawn.png).unwrap().into_rgba8();
        // This column is a part of the frame in every row.
        let rows = (0..ROWS).map(|row| picture.get_pixel(SCALE, row * SCALE).0[3]);
        rows.collect()
    }

    #[test]
    fn fills_from_the_bottom() {
        let half = strengths(MenuBarIcon::new(false, Some(0.5)));
        let empty = half.iter().filter(|it| **it < 255).count();
        assert_eq!(empty, 8);
        assert!(half[8..].iter().all(|it| *it == 255));
        for full in [Some(1.), None] {
            let rows = strengths(MenuBarIcon::new(true, full));
            assert!(rows.iter().all(|it| *it == 255));
        }
    }
}
