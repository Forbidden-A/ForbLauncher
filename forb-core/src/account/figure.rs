//! Draws a player with a skin from any side.

use std::f32::consts::PI;

use image::{
    Rgba, RgbaImage,
    imageops::{self, FilterType},
};

use super::Skin;
use crate::scene::drawing;

/// How many units the picture is wide and high.
const UNITS: (f32, f32) = (22., 37.);
/// Looks down a little at the top of the head.
const PITCH: f32 = 0.22;
/// How far a cape hangs away from the back, which can be seen behind it.
const CAPE_LEAN: f32 = 0.21;
/// Where a cape is fastened: how high, and how far behind the middle.
const SHOULDERS: (f32, f32) = (24., 2.3);
/// Farther away than any part of a player.
const FAR: f32 = 64.;
/// How big the picture of a head is.
const HEAD: u32 = 64;
/// How wide the picture of a cape is, about.
const CAPE: u32 = 100;
/// The colour of a player without a skin.
const PLAIN: Rgba<u8> = Rgba([150, 150, 150, 255]);

type Point = [f32; 3];

/// A picture that Forb drew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    pub width: u32,
    pub height: u32,
    /// Four bytes for each pixel: blue, green, red and how solid it is.
    pub pixels: Vec<u8>,
}

/// A box of a player, and where its texture is.
struct Part {
    /// The corner with the lowest numbers.
    from: Point,
    size: Point,
    texture: (u32, u32),
    /// How much bigger the box is than its texture says, on each side.
    grown: f32,
    mirrored: bool,
}

struct Canvas {
    /// See `Drawing`.
    pixels: Vec<u8>,
    /// How near each pixel is. 0 is empty.
    depth: Vec<f32>,
    width: usize,
    height: usize,
    scale: f32,
    yaw: f32,
    /// How far everything is turned around the shoulders.
    lean: f32,
}

/// The first pixel of a line where `start` plus `step` for each one is between 0 and 1,
/// and the one after the last.
fn inside(start: f32, step: f32, width: usize) -> (usize, usize) {
    if step.abs() < 1e-6 {
        let all = (0. ..1.).contains(&start);
        return (0, if all { width } else { 0 });
    }
    let (one, other) = (-start / step, (1. - start) / step);
    let (first, end) = (one.min(other).ceil(), one.max(other).ceil());
    (first as usize, (end as usize).min(width))
}

impl Canvas {
    /// Where a point is on the picture, and how near it is.
    fn place(&self, [x, y, z]: Point) -> Point {
        let (sin, cos) = self.lean.sin_cos();
        let (up, out) = (y - SHOULDERS.0, z - SHOULDERS.1);
        let (y, z) = (
            SHOULDERS.0 + up * cos + out * sin,
            SHOULDERS.1 + out * cos - up * sin,
        );
        let (sin, cos) = self.yaw.sin_cos();
        let (x, z) = (x * cos + z * sin, z * cos - x * sin);
        let (sin, cos) = PITCH.sin_cos();
        // Around the middle of the player.
        let (y, z) = ((y - 16.) * cos - z * sin, (y - 16.) * sin + z * cos);
        let (width, height) = UNITS;
        [
            (x + width / 2.) * self.scale,
            (height / 2. - y) * self.scale,
            z + FAR,
        ]
    }

    /// Draws a face whose texture starts at `origin`, with the edges `right` and `down`.
    fn face(
        &mut self,
        skin: &RgbaImage,
        origin: Point,
        right: Point,
        down: Point,
        (u, v, width, height): (u32, u32, u32, u32),
        light: f32,
    ) {
        let add = |a: Point, b: Point| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        let start = self.place(origin);
        let (to_right, to_down) = (
            self.place(add(origin, right)),
            self.place(add(origin, down)),
        );
        let a = [
            to_right[0] - start[0],
            to_right[1] - start[1],
            to_right[2] - start[2],
        ];
        let b = [
            to_down[0] - start[0],
            to_down[1] - start[1],
            to_down[2] - start[2],
        ];
        let area = a[0] * b[1] - a[1] * b[0];
        // Seen from behind or exactly from the side.
        if area <= 0.01 {
            return;
        }

        let texels: Vec<[u8; 4]> = (v..v + height)
            .flat_map(|y| (u..u + width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let texel = skin.get_pixel_checked(x, y).copied();
                let Rgba([red, green, blue, alpha]) = texel.unwrap_or(Rgba([0; 4]));
                let lit = |color: u8| (f32::from(color) * light) as u8;
                [lit(blue), lit(green), lit(red), alpha]
            })
            .collect();
        let (columns, rows) = (width as usize, height as usize);
        // How far one pixel to the right goes on the face.
        let (across_step, along_step) = (b[1] / area, -a[1] / area);
        let depth_step = a[2] * across_step + b[2] * along_step;

        let edges = [0., a[1], b[1], a[1] + b[1]].map(|it| it + start[1]);
        let top = edges.into_iter().fold(f32::MAX, f32::min).floor() as usize;
        let bottom = edges.into_iter().fold(0., f32::max).ceil() as usize;
        for y in top..bottom.min(self.height) {
            let (dx, dy) = (0.5 - start[0], y as f32 + 0.5 - start[1]);
            let across = (dx * b[1] - dy * b[0]) / area;
            let along = (dy * a[0] - dx * a[1]) / area;
            let depth = start[2] + a[2] * across + b[2] * along;
            let one = inside(across, across_step, self.width);
            let other = inside(along, along_step, self.width);
            let (first, end) = (one.0.max(other.0), one.1.min(other.1));
            if first >= end {
                continue;
            }

            let line = y * self.width;
            let depths = &mut self.depth[line + first..line + end];
            let pixels = &mut self.pixels[(line + first) * 4..(line + end) * 4];
            // Iterators are slow without optimizations, and this runs for every pixel.
            let mut index = 0;
            while index < depths.len() {
                let x = (first + index) as f32;
                let depth = depth + depth_step * x;
                if depth > depths[index] {
                    let column = ((across + across_step * x) * columns as f32) as usize;
                    let row = ((along + along_step * x) * rows as f32) as usize;
                    // Rounding can end up right behind the last one.
                    let column = if column < columns {
                        column
                    } else {
                        columns - 1
                    };
                    let row = if row < rows { row } else { rows - 1 };
                    let texel = texels[row * columns + column];
                    if texel[3] >= 16 {
                        depths[index] = depth;
                        let pixel = index * 4;
                        pixels[pixel] = texel[0];
                        pixels[pixel + 1] = texel[1];
                        pixels[pixel + 2] = texel[2];
                        pixels[pixel + 3] = 255;
                    }
                }
                index += 1;
            }
        }
    }

    fn part(&mut self, skin: &RgbaImage, part: &Part) {
        let grown = part.grown;
        let [x0, y0, z0] = part.from.map(|it| it - grown);
        let [w, h, d] = part.size.map(|it| it + grown * 2.);
        let (x1, y1, z1) = (x0 + w, y0 + h, z0 + d);
        let [tw, th, td] = part.size.map(|it| it as u32);
        let (u, v) = part.texture;
        // The sides change their places in a mirror.
        let (first, second) = if part.mirrored {
            (u + td + tw, u)
        } else {
            (u, u + td + tw)
        };

        self.face(
            skin,
            [x0, y1, z1],
            [w, 0., 0.],
            [0., -h, 0.],
            (u + td, v + td, tw, th),
            1.,
        );
        let back = (u + td * 2 + tw, v + td, tw, th);
        self.face(skin, [x1, y1, z0], [-w, 0., 0.], [0., -h, 0.], back, 0.72);
        let right = (first, v + td, td, th);
        self.face(skin, [x0, y1, z0], [0., 0., d], [0., -h, 0.], right, 0.84);
        let left = (second, v + td, td, th);
        self.face(skin, [x1, y1, z1], [0., 0., -d], [0., -h, 0.], left, 0.84);
        self.face(
            skin,
            [x0, y1, z0],
            [w, 0., 0.],
            [0., 0., d],
            (u + td, v, tw, td),
            1.,
        );
        let below = (u + td + tw, v, tw, td);
        self.face(skin, [x0, y0, z1], [w, 0., 0.], [0., 0., -d], below, 0.6);
    }
}

/// Everything that a player with this skin has.
fn parts(is_old: bool, slim: bool) -> Vec<Part> {
    let arm = if slim { 3. } else { 4. };
    let part = |from: Point, size: Point, texture: (u32, u32), grown: f32| Part {
        from,
        size,
        texture,
        grown,
        mirrored: false,
    };
    let (head, limb) = ([8., 8., 8.], [4., 12., 4.]);
    let arm_size = [arm, 12., 4.];
    let mut parts = vec![
        part([-4., 24., -4.], head, (0, 0), 0.),
        part([-4., 24., -4.], head, (32, 0), 0.5),
        part([-4., 12., -2.], [8., 12., 4.], (16, 16), 0.),
        part([-4. - arm, 12., -2.], arm_size, (40, 16), 0.),
        part([-4., 0., -2.], limb, (0, 16), 0.),
    ];
    let (left_arm, left_leg) = ([4., 12., -2.], [0., 0., -2.]);
    if is_old {
        // Before 1.8, both sides looked the same.
        for (from, size, texture) in [(left_arm, arm_size, (40, 16)), (left_leg, limb, (0, 16))] {
            parts.push(Part {
                mirrored: true,
                ..part(from, size, texture, 0.)
            });
        }
        return parts;
    }
    parts.extend([
        part(left_arm, arm_size, (32, 48), 0.),
        part(left_leg, limb, (16, 48), 0.),
        part([-4., 12., -2.], [8., 12., 4.], (16, 32), 0.25),
        part([-4. - arm, 12., -2.], arm_size, (40, 32), 0.25),
        part(left_arm, arm_size, (48, 48), 0.25),
        part([-4., 0., -2.], limb, (0, 32), 0.25),
        part(left_leg, limb, (0, 48), 0.25),
    ]);
    parts
}

/// Reads a skin, new or old.
fn read(png: &[u8]) -> Option<RgbaImage> {
    let mut skin = image::load_from_memory(png).ok()?.into_rgba8();
    let is_old = skin.height() < skin.width();
    let is_solid = |x, y| skin.get_pixel(x, y).0[3] >= 128;
    let (middle, width, height) = (skin.width() / 2, skin.width(), skin.height());
    // Old ones without any holes there have no hat, and the game leaves it out too.
    if is_old && (middle..width).all(|x| (0..height).all(|y| is_solid(x, y))) {
        for (x, y) in (middle..width).flat_map(|x| (0..height / 2).map(move |y| (x, y))) {
            skin.get_pixel_mut(x, y).0[3] = 0;
        }
    }
    Some(skin)
}

impl Skin {
    /// The face of a player with this skin, and what's on their head, or `None` if it isn't
    /// a skin.
    pub fn head(&self) -> Option<Drawing> {
        head_of(&self.png)
    }
}

/// Like `Skin::head`, for the bytes of a PNG.
pub(super) fn head_of(png: &[u8]) -> Option<Drawing> {
    let skin = read(png)?;
    if skin.width() < 64 || skin.height() < 32 {
        return None;
    }
    let mut face = imageops::crop_imm(&skin, 8, 8, 8, 8).to_image();
    for pixel in face.pixels_mut() {
        pixel.0[3] = 255;
    }
    imageops::overlay(&mut face, &*imageops::crop_imm(&skin, 40, 8, 8, 8), 0, 0);
    let mut head = imageops::resize(&face, HEAD, HEAD, FilterType::Nearest);
    for pixel in head.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Drawing {
        width: HEAD,
        height: HEAD,
        pixels: head.into_raw(),
    })
}

/// A picture of the player that's `height` pixels high, seen from the front with a `yaw` of
/// 0, and grey without a skin.
pub fn draw_player(
    skin: Option<&Skin>,
    cape: Option<&[u8]>,
    yaw: f32,
    height: u32,
) -> Option<Drawing> {
    let slim = skin.is_some_and(|it| it.slim);
    let skin = match skin {
        Some(skin) => read(&skin.png)?,
        None => RgbaImage::from_pixel(64, 64, PLAIN),
    };
    let scale = height as f32 / UNITS.1;
    let width = (UNITS.0 * scale) as u32;
    let count = width as usize * height as usize;
    let mut canvas = Canvas {
        pixels: vec![0; count * 4],
        depth: vec![0.; count],
        width: width as usize,
        height: height as usize,
        scale,
        yaw,
        lean: 0.,
    };
    let is_old = skin.height() < skin.width();
    for part in parts(is_old, slim) {
        canvas.part(&skin, &part);
    }
    let cape = cape.and_then(|it| image::load_from_memory(it).ok());
    if let Some(cape) = cape {
        // Its outer side is where others have their front.
        let part = Part {
            from: [-5., SHOULDERS.0 - 16., SHOULDERS.1],
            size: [10., 16., 1.],
            texture: (0, 0),
            grown: 0.,
            mirrored: false,
        };
        canvas.yaw = yaw + PI;
        canvas.lean = CAPE_LEAN;
        canvas.part(&cape.into_rgba8(), &part);
    }

    Some(Drawing {
        width,
        height,
        pixels: canvas.pixels,
    })
}

/// The side of a cape that others see, or `None` for a file that isn't one.
pub fn draw_cape(cape: &[u8]) -> Option<Drawing> {
    let cape = image::load_from_memory(cape).ok()?;
    // A cape is as wide as 64 of its parts, and that side is behind the edge.
    let part = cape.width() / 64;
    if part == 0 || cape.height() < 17 * part {
        return None;
    }
    let side = cape.crop_imm(part, part, 10 * part, 16 * part);
    // Its pixels stay sharp on a screen.
    let bigger = (CAPE / side.width()).max(1);
    let (width, height) = (side.width() * bigger, side.height() * bigger);
    let side = side.resize_exact(width, height, FilterType::Nearest);
    Some(drawing(side.into_rgba8()))
}

impl Skin {
    /// Whether players look the same with both.
    pub fn looks_like(&self, other: &Self) -> bool {
        if self == other {
            return true;
        }
        let (Some(one), Some(two)) = (read(&self.png), read(&other.png)) else {
            return false;
        };
        let is_same = |(one, two): (&Rgba<u8>, &Rgba<u8>)| {
            // What nobody sees can have any colour.
            one == two || (one.0[3] == 0 && two.0[3] == 0)
        };
        self.slim == other.slim
            && one.dimensions() == two.dimensions()
            && one.pixels().zip(two.pixels()).all(is_same)
    }
}

#[cfg(test)]
mod test_figure {
    use std::{f32::consts::PI, io::Cursor};

    use image::{ImageFormat, Rgba, RgbaImage};

    use super::{Drawing, Skin, draw_cape, draw_player};

    fn png_of(picture: &RgbaImage) -> Vec<u8> {
        let mut png = Cursor::new(Vec::new());
        picture.write_to(&mut png, ImageFormat::Png).unwrap();
        png.into_inner()
    }

    /// The pixel in the middle.
    fn middle(picture: &Drawing) -> &[u8] {
        let Drawing {
            width,
            height,
            pixels,
        } = picture;
        let start = (height / 2 * width + width / 2) as usize * 4;
        &pixels[start..start + 4]
    }

    #[test]
    fn knows_the_same_skin_again() {
        let skin = |seen, hidden| {
            let mut picture = RgbaImage::from_pixel(64, 64, Rgba(seen));
            picture.put_pixel(0, 0, Rgba(hidden));
            let png = png_of(&picture);
            Skin { png, slim: false }
        };
        let one = skin([1, 2, 3, 255], [0, 0, 0, 0]);
        assert!(one.looks_like(&skin([1, 2, 3, 255], [9, 9, 9, 0])));
        assert!(!one.looks_like(&skin([1, 2, 4, 255], [0, 0, 0, 0])));
        let slim = Skin {
            slim: true,
            ..one.clone()
        };
        assert!(!one.looks_like(&slim));
    }

    #[test]
    fn draws_the_outer_side_of_a_cape() {
        let mut cape = RgbaImage::from_pixel(128, 64, Rgba([0, 0, 200, 255]));
        cape.put_pixel(2, 2, Rgba([200, 0, 0, 255]));
        let side = draw_cape(&png_of(&cape)).unwrap();
        assert_eq!((side.width, side.height), (100, 160));
        let pixel = |x: usize| &side.pixels[x * 4..x * 4 + 4];
        assert_eq!(pixel(4), [0, 0, 200, 255]);
        assert_eq!(pixel(5), [200, 0, 0, 255]);
        assert!(draw_cape(b"no picture").is_none());
    }

    #[test]
    fn draws_new_and_old_skins() {
        for height in [64, 32] {
            let skin = RgbaImage::from_pixel(64, height, Rgba([200, 0, 0, 255]));
            let (png, slim) = (png_of(&skin), false);
            let picture = draw_player(Some(&Skin { png, slim }), None, 0., 370).unwrap();
            // Blue comes first.
            assert_eq!(middle(&picture), [0, 0, 200, 255]);
            assert_eq!(picture.pixels[3], 0);
        }
        let (png, slim) = (b"no picture".to_vec(), false);
        assert!(draw_player(Some(&Skin { png, slim }), None, 0., 100).is_none());
    }

    #[test]
    fn puts_the_hat_on_the_head() {
        let (skin_color, hat) = (Rgba([200, 150, 100, 255]), Rgba([0, 0, 90, 255]));
        let color_at = |skin: &RgbaImage, x: usize, y: usize| {
            let (png, slim) = (png_of(skin), false);
            let picture = Skin { png, slim }.head().unwrap();
            let side = picture.width as usize;
            let pixel = (y * side / 8 * side + x * side / 8) * 4;
            <[u8; 4]>::try_from(&picture.pixels[pixel..pixel + 4]).unwrap()
        };
        let mut skin = RgbaImage::new(64, 64);
        for (x, y) in (8..16).flat_map(|x| (8..16).map(move |y| (x, y))) {
            skin.put_pixel(x, y, skin_color);
        }
        skin.put_pixel(40, 8, hat);
        // Blue comes first.
        assert_eq!(color_at(&skin, 0, 0), [90, 0, 0, 255]);
        assert_eq!(color_at(&skin, 1, 0), [100, 150, 200, 255]);

        // The black hat of this old one isn't meant to be there.
        let old = RgbaImage::from_fn(64, 32, |x, _| {
            if x < 32 {
                skin_color
            } else {
                Rgba([0, 0, 0, 255])
            }
        });
        assert_eq!(color_at(&old, 3, 3), [100, 150, 200, 255]);
        let (png, slim) = (b"no picture".to_vec(), false);
        assert!(Skin { png, slim }.head().is_none());
    }

    #[test]
    fn a_cape_hangs_away_from_the_legs() {
        let cape = RgbaImage::from_pixel(64, 32, Rgba([0, 200, 0, 255]));
        let picture = draw_player(None, Some(&png_of(&cape)), PI / 2., 370).unwrap();
        let width = picture.width as usize;
        // A line through the legs, where the cape ends.
        let line = &picture.pixels[260 * width * 4..261 * width * 4];
        let solid: Vec<_> = line.chunks(4).map(|it| it[3] == 255).collect();
        let changes = solid.windows(2).filter(|it| it[0] != it[1]).count();
        // The cape and the legs, with nothing between them.
        assert_eq!(changes, 4);
    }

    #[test]
    fn shows_the_cape_from_behind_only() {
        let cape = RgbaImage::from_pixel(64, 32, Rgba([0, 200, 0, 255]));
        let cape = png_of(&cape);
        for (yaw, is_visible) in [(0., false), (PI, true)] {
            let picture = draw_player(None, Some(&cape), yaw, 370).unwrap();
            let [blue, green, ..] = *middle(&picture) else {
                panic!("the picture is too small");
            };
            assert_eq!(green > blue, is_visible, "{yaw}");
        }
    }
}
