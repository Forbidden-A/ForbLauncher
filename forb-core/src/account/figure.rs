//! Draws a player with a skin from any side.

use std::{f32::consts::PI, mem};

use image::{
    Pixel, Rgba, RgbaImage,
    imageops::{self, FilterType},
};

use super::Skin;
use crate::scene::drawing;

/// How far the camera is from the middle of the player, in pixels of a skin.
const DISTANCE: f32 = 64.;
/// How far a cape hangs away from the back, which can be seen behind it.
const CAPE_LEAN: f32 = 10.8 * PI / 180.;
/// Where a cape is fastened: how high, and how far behind the middle.
const SHOULDERS: (f32, f32) = (24., 2.3);
/// How far the wings of an elytra lean back and to their side while the player stands.
const WING_ANGLE: f32 = PI / 12.;
/// How big the picture of a head is.
const HEAD: u32 = 64;
/// How wide the picture of a cape is, about.
const CAPE: u32 = 100;
/// The colour of a player without a skin, and of an elytra without a cape.
const PLAIN: Rgba<u8> = Rgba([150, 150, 150, 255]);

/// How little of a pixel can be there until the game doesn't draw it anymore.
const CLEAR: u8 = 25;

/// A place in three dimensions, to the right, up and to the front.
type Point = [f32; 3];

/// A picture that Forb drew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    pub width: u32,
    pub height: u32,
    /// Four bytes for each pixel: blue, green, red and how solid it is.
    pub pixels: Vec<u8>,
}

/// From where a player is seen, and on what picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// How far the player is turned, where 0 is the front.
    pub yaw: f32,
    /// How far the camera looks down, or up if it's negative.
    pub pitch: f32,
    /// How big a pixel of the skin is in the middle of the player.
    pub unit: f32,
    /// How far the player is from the middle of the picture, to the right and down.
    pub shift: (f32, f32),
    /// How wide and high the picture is.
    pub size: (u32, u32),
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
    surface: Surface,
}

/// What the game does with pixels that aren't solid.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    /// Ignores that they aren't.
    Solid,
    /// Leaves out the clearest ones and draws the others as solid ones.
    Holes,
    /// Leaves out the clearest ones and mixes the others with what's behind them.
    Glass,
}

/// What a player has on the back, as the bytes of a cape's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back<'a> {
    Cape(&'a [u8]),
    /// A cape's picture has an elytra too, which is grey without one.
    Elytra(Option<&'a [u8]>),
}

/// Where a part is fastened, and how it's turned around that.
#[derive(Clone, Copy)]
struct Hinge {
    at: Point,
    lean: f32,
    /// How far it's turned to the side.
    spread: f32,
}

impl Hinge {
    const STRAIGHT: Self = Self {
        at: [0.; 3],
        lean: 0.,
        spread: 0.,
    };
}

/// A pixel of something that can be seen through.
struct Glass {
    pixel: usize,
    depth: f32,
    color: [u8; 4],
}

/// The picture while it's being drawn.
struct Canvas {
    /// See `Drawing`.
    pixels: Vec<u8>,
    /// How near each pixel is, which is 0 for an empty one.
    depth: Vec<f32>,
    glass: Vec<Glass>,
    width: usize,
    height: usize,
    camera: Camera,
    hinge: Hinge,
}

/// The first pixel of a line where `start` plus `step` for each one isn't negative, and the one
/// after the last.
fn inside(start: f32, step: f32, width: usize) -> (usize, usize) {
    if step.abs() < 1e-9 {
        return (0, if start >= 0. { width } else { 0 });
    }
    let edge = -start / step;
    if step > 0. {
        (edge.ceil() as usize, width)
    } else {
        (0, ((edge.floor() + 1.) as usize).min(width))
    }
}

/// The cross product, a vector that stands upright on `a` and `b`.
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl Canvas {
    /// Where a point is on the picture, times how far away it is, and how far that is, where the
    /// middle of the player is at 1.
    fn place(&self, [x, y, z]: Point) -> Point {
        let Hinge { at, lean, spread } = self.hinge;
        let (x, y, z) = (x - at[0], y - at[1], z - at[2]);
        let (sin, cos) = lean.sin_cos();
        let (y, z) = (y * cos + z * sin, z * cos - y * sin);
        let (sin, cos) = spread.sin_cos();
        let (x, y) = (x * cos - y * sin, x * sin + y * cos);
        let (x, y, z) = (x + at[0], y + at[1], z + at[2]);
        let Camera {
            yaw,
            pitch,
            unit,
            shift,
            ..
        } = self.camera;
        let (sin, cos) = yaw.sin_cos();
        let (x, z) = (x * cos + z * sin, z * cos - x * sin);
        let (sin, cos) = pitch.sin_cos();
        // Around the middle of the player.
        let (y, z) = ((y - 16.) * cos - z * sin, (y - 16.) * sin + z * cos);
        let away = 1. - z / DISTANCE;
        [
            x * unit + (self.width as f32 / 2. + shift.0) * away,
            (self.height as f32 / 2. + shift.1) * away - y * unit,
            away,
        ]
    }

    /// Draws a face whose texture starts at `origin`, with the edges `right` and `down`, and
    /// with the light on its outer and its inner side.
    fn face(
        &mut self,
        (skin, part): (&RgbaImage, &Part),
        origin: Point,
        right: Point,
        down: Point,
        (u, v, width, height): (u32, u32, u32, u32),
        (outer, inner): (f32, f32),
    ) {
        let add = |a: Point, b: Point| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        let start = self.place(origin);
        let step_to = |to: Point| {
            let end = self.place(add(origin, to));
            [end[0] - start[0], end[1] - start[1], end[2] - start[2]]
        };
        let (a, b) = (step_to(right), step_to(down));
        let nearness = cross(a, b);
        let area = nearness[0] * start[0] + nearness[1] * start[1] + nearness[2] * start[2];
        // The texture of an underside is the other way round than on the other sides.
        let outward = cross(right, down);
        let is_flipped = (0..3)
            .map(|it| outward[it] * (origin[it] - part.from[it] - part.size[it] / 2.))
            .sum::<f32>()
            > 0.;
        // Holes show the inner sides of a box too, like in the game.
        let is_inner = (area < 0.) != is_flipped;
        if area.abs() <= 0.01 || (is_inner && part.surface == Surface::Solid) {
            return;
        }
        let light = if is_inner { inner } else { outer };

        let texels: Vec<[u8; 4]> = (v..v + height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let x = u + if part.mirrored { width - 1 - x } else { x };
                let texel = skin.get_pixel_checked(x, y).copied();
                let Rgba([red, green, blue, alpha]) = texel.unwrap_or(Rgba([0; 4]));
                let lit = |color: u8| (f32::from(color) * light) as u8;
                let alpha = match part.surface {
                    Surface::Solid => 255,
                    _ if alpha <= CLEAR => 0,
                    Surface::Holes => 255,
                    Surface::Glass => alpha,
                };
                [lit(blue), lit(green), lit(red), alpha]
            })
            .collect();
        let (columns, rows) = (width as usize, height as usize);
        // Divided by how far away they are, all three change evenly on the picture.
        let [across, along, nearness] =
            [cross(b, start), cross(start, a), nearness].map(|it| it.map(|it| it / area));

        let corners = [start, add(start, a), add(start, b), add(add(start, a), b)];
        let edges = corners.map(|it| it[1] / it[2]);
        let top = edges.into_iter().fold(f32::MAX, f32::min).floor() as usize;
        let bottom = edges.into_iter().fold(0., f32::max).ceil() as usize;
        for y in top..bottom.min(self.height) {
            let at_start = |it: Point| it[0] * 0.5 + it[1] * (y as f32 + 0.5) + it[2];
            let (across_start, along_start) = (at_start(across), at_start(along));
            let near_start = at_start(nearness);
            let sides = [
                (across_start, across[0]),
                (near_start - across_start, nearness[0] - across[0]),
                (along_start, along[0]),
                (near_start - along_start, nearness[0] - along[0]),
            ];
            let sides = sides.map(|(start, step)| inside(start, step, self.width));
            let first = sides.iter().fold(0, |first, it| first.max(it.0));
            let end = sides.iter().fold(self.width, |end, it| end.min(it.1));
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
                let depth = near_start + nearness[0] * x;
                if depth > depths[index] {
                    let column = ((across_start + across[0] * x) / depth * columns as f32) as usize;
                    let row = ((along_start + along[0] * x) / depth * rows as f32) as usize;
                    // Rounding can end up right behind the last one.
                    let column = if column < columns {
                        column
                    } else {
                        columns - 1
                    };
                    let row = if row < rows { row } else { rows - 1 };
                    let texel = texels[row * columns + column];
                    if texel[3] == 255 {
                        depths[index] = depth;
                        let pixel = index * 4;
                        pixels[pixel] = texel[0];
                        pixels[pixel + 1] = texel[1];
                        pixels[pixel + 2] = texel[2];
                        pixels[pixel + 3] = 255;
                    } else if texel[3] > 0 {
                        self.glass.push(Glass {
                            pixel: line + first + index,
                            depth,
                            color: texel,
                        });
                    }
                }
                index += 1;
            }
        }
    }

    /// Draws every side of a box.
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
            (skin, part),
            [x0, y1, z1],
            [w, 0., 0.],
            [0., -h, 0.],
            (u + td, v + td, tw, th),
            (1., 0.72),
        );
        let back = (u + td * 2 + tw, v + td, tw, th);
        self.face(
            (skin, part),
            [x1, y1, z0],
            [-w, 0., 0.],
            [0., -h, 0.],
            back,
            (0.72, 1.),
        );
        let right = (first, v + td, td, th);
        self.face(
            (skin, part),
            [x0, y1, z0],
            [0., 0., d],
            [0., -h, 0.],
            right,
            (0.84, 0.84),
        );
        let left = (second, v + td, td, th);
        self.face(
            (skin, part),
            [x1, y1, z1],
            [0., 0., -d],
            [0., -h, 0.],
            left,
            (0.84, 0.84),
        );
        self.face(
            (skin, part),
            [x0, y1, z0],
            [w, 0., 0.],
            [0., 0., d],
            (u + td, v, tw, td),
            (1., 0.6),
        );
        let below = (u + td + tw, v, tw, td);
        self.face(
            (skin, part),
            [x0, y0, z0],
            [w, 0., 0.],
            [0., 0., d],
            below,
            (0.6, 1.),
        );
    }

    /// Mixes everything that can be seen through with what's behind it.
    fn draw_glass(&mut self) {
        let mut glass = mem::take(&mut self.glass);
        glass.retain(|it| it.depth > self.depth[it.pixel]);
        glass.sort_unstable_by(|one, two| one.depth.total_cmp(&two.depth));
        for Glass { pixel, color, .. } in glass {
            let below = &mut self.pixels[pixel * 4..pixel * 4 + 4];
            Rgba::from_slice_mut(below).blend(&Rgba(color));
        }
    }

    /// Gives the empty pixels around the player the colour next to them, which would darken the
    /// edges in another size otherwise.
    fn color_around(&mut self) {
        let (width, height) = (self.width, self.height);
        for pixel in 0..width * height {
            if self.pixels[pixel * 4 + 3] == 0 {
                continue;
            }
            let (x, y) = (pixel % width, pixel / width);
            for y in y.saturating_sub(1)..(y + 2).min(height) {
                for x in x.saturating_sub(1)..(x + 2).min(width) {
                    let beside = y * width + x;
                    if self.pixels[beside * 4 + 3] == 0 {
                        self.pixels
                            .copy_within(pixel * 4..pixel * 4 + 3, beside * 4);
                    }
                }
            }
        }
    }
}

impl Canvas {
    /// Draws a cape on the player's back.
    fn cape(&mut self, cape: &RgbaImage) {
        // Its outer side is where others have their front.
        let part = Part {
            from: [-5., SHOULDERS.0 - 16., SHOULDERS.1],
            size: [10., 16., 1.],
            texture: (0, 0),
            grown: 0.,
            mirrored: false,
            surface: Surface::Solid,
        };
        self.camera.yaw += PI;
        self.hinge = Hinge {
            at: [0., SHOULDERS.0, SHOULDERS.1],
            lean: CAPE_LEAN,
            spread: 0.,
        };
        self.part(cape, &part);
    }

    /// Draws both wings, whose texture is next to the cape's.
    fn elytra(&mut self, cape: &RgbaImage) {
        for (side, mirrored) in [(1., false), (-1., true)] {
            self.hinge = Hinge {
                at: [5. * side, 24., -2.],
                lean: -WING_ANGLE,
                spread: WING_ANGLE * side,
            };
            let part = Part {
                from: [-5., 4., -4.],
                size: [10., 20., 2.],
                texture: (22, 0),
                grown: 1.,
                mirrored,
                surface: Surface::Holes,
            };
            self.part(cape, &part);
        }
    }
}

/// The boxes of a player, where `is_old` skins have the same arms and legs on both sides.
fn parts(is_old: bool, slim: bool) -> Vec<Part> {
    let arm = if slim { 3. } else { 4. };
    let part = |from: Point, size: Point, texture: (u32, u32), grown: f32| Part {
        from,
        size,
        texture,
        grown,
        mirrored: false,
        surface: if grown == 0. {
            Surface::Solid
        } else {
            Surface::Glass
        },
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
    Some(drawing(imageops::resize(
        &face,
        HEAD,
        HEAD,
        FilterType::Nearest,
    )))
}

/// A picture of the player from the `camera`, and grey without a skin.
pub fn draw_player(skin: Option<&Skin>, back: Option<Back>, camera: Camera) -> Option<Drawing> {
    let slim = skin.is_some_and(|it| it.slim);
    let skin = match skin {
        Some(skin) => read(&skin.png)?,
        None => RgbaImage::from_pixel(64, 64, PLAIN),
    };
    let (width, height) = camera.size;
    let count = width as usize * height as usize;
    let mut canvas = Canvas {
        pixels: vec![0; count * 4],
        depth: vec![0.; count],
        glass: Vec::new(),
        width: width as usize,
        height: height as usize,
        camera,
        hinge: Hinge::STRAIGHT,
    };
    let is_old = skin.height() < skin.width();
    for part in parts(is_old, slim) {
        canvas.part(&skin, &part);
    }
    let picture = |it: &[u8]| Some(image::load_from_memory(it).ok()?.into_rgba8());
    match back {
        Some(Back::Cape(cape)) => {
            if let Some(cape) = picture(cape) {
                canvas.cape(&cape);
            }
        }
        Some(Back::Elytra(cape)) => {
            let plain = || RgbaImage::from_pixel(64, 32, PLAIN);
            canvas.elytra(&cape.and_then(picture).unwrap_or_else(plain));
        }
        None => {}
    }
    canvas.draw_glass();
    canvas.color_around();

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

#[cfg(test)]
mod test_figure {
    use std::{f32::consts::PI, io::Cursor};

    use image::{ImageFormat, Rgba, RgbaImage};

    use super::{Back, Camera, Drawing, Skin, draw_cape, draw_player};

    fn png_of(picture: &RgbaImage) -> Vec<u8> {
        let mut png = Cursor::new(Vec::new());
        picture.write_to(&mut png, ImageFormat::Png).unwrap();
        png.into_inner()
    }

    fn from_side(yaw: f32) -> Camera {
        Camera {
            yaw,
            pitch: 0.22,
            unit: 10.,
            shift: (0., 0.),
            size: (330, 400),
        }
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
            let picture = draw_player(Some(&Skin { png, slim }), None, from_side(0.)).unwrap();
            // Blue comes first.
            assert_eq!(middle(&picture), [0, 0, 200, 255]);
            assert_eq!(picture.pixels[3], 0);
        }
        let (png, slim) = (b"no picture".to_vec(), false);
        assert!(draw_player(Some(&Skin { png, slim }), None, from_side(0.)).is_none());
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
        let picture =
            draw_player(None, Some(Back::Cape(&png_of(&cape))), from_side(PI / 2.)).unwrap();
        let width = picture.width as usize;
        // A line through the legs, where the cape ends.
        let line = &picture.pixels[270 * width * 4..271 * width * 4];
        let solid: Vec<_> = line.chunks(4).map(|it| it[3] == 255).collect();
        let changes = solid.windows(2).filter(|it| it[0] != it[1]).count();
        // The cape and the legs, with nothing between them.
        assert_eq!(changes, 4);
    }

    #[test]
    fn shows_the_cape_from_behind_only() {
        let picture = RgbaImage::from_pixel(64, 32, Rgba([0, 200, 0, 255]));
        let cape = png_of(&picture);
        for (yaw, is_visible) in [(0., false), (PI, true)] {
            let picture = draw_player(None, Some(Back::Cape(&cape)), from_side(yaw)).unwrap();
            let [blue, green, ..] = *middle(&picture) else {
                panic!("the picture is too small");
            };
            assert_eq!(green > blue, is_visible, "{yaw}");
        }
    }

    #[test]
    fn an_elytra_has_its_own_part_of_the_picture() {
        let picture = RgbaImage::from_fn(64, 32, |x, _| {
            if x < 22 {
                Rgba([200, 0, 0, 255])
            } else {
                Rgba([0, 200, 0, 255])
            }
        });
        let cape = png_of(&picture);
        let colors = |back, yaw| {
            let picture = draw_player(None, Some(back), from_side(yaw)).unwrap();
            let solid = picture.pixels.chunks(4).filter(|it| it[3] == 255);
            let (mut red, mut green) = (0, 0);
            for it in solid {
                red += usize::from(it[2] > it[1]);
                green += usize::from(it[1] > it[2]);
            }
            (red, green)
        };
        assert_eq!(colors(Back::Elytra(Some(&cape)), PI).0, 0);
        assert!(colors(Back::Elytra(Some(&cape)), PI).1 > 0);
        // Its wings are wider than the player.
        assert!(colors(Back::Elytra(Some(&cape)), 0.).1 > 0);
        assert_eq!(colors(Back::Elytra(None), PI), (0, 0));
        assert_eq!(colors(Back::Cape(&cape), PI).1, 0);
    }

    #[test]
    fn the_whole_elytra_is_on_the_picture() {
        for turn in 0..24 {
            let yaw = turn as f32 / 24. * 2. * PI;
            let picture = draw_player(None, Some(Back::Elytra(None)), from_side(yaw)).unwrap();
            let width = picture.width as usize * 4;
            for line in picture.pixels.chunks(width) {
                assert_eq!((line[3], line[width - 1]), (0, 0), "{yaw}");
            }
        }
    }

    #[test]
    fn holes_show_the_inner_side_of_a_wing() {
        // Only the side that faces the player's back isn't empty.
        let cape = RgbaImage::from_fn(64, 32, |x, y| {
            let is_filled = (24..34).contains(&x) && y >= 2;
            Rgba([0, 200, 0, if is_filled { 255 } else { 0 }])
        });
        let picture = draw_player(
            None,
            Some(Back::Elytra(Some(&png_of(&cape)))),
            from_side(PI),
        );
        let [0, green, 0, 255] = *middle(&picture.unwrap()) else {
            panic!("the wing can't be seen from behind");
        };
        assert!(green > 0);
    }

    #[test]
    fn the_underside_of_a_wing_is_at_its_edge() {
        // Only one row of the underside isn't empty.
        let start = |row| {
            let picture = RgbaImage::from_fn(64, 32, |x, y| {
                let is_filled = (34..44).contains(&x) && y == row;
                Rgba([0, 200, 0, if is_filled { 255 } else { 0 }])
            });
            let cape = png_of(&picture);
            let picture =
                draw_player(None, Some(Back::Elytra(Some(&cape))), from_side(PI / 2.)).unwrap();
            let is_green = |x: &usize| {
                let mut lines = picture.pixels.chunks(picture.width as usize * 4);
                lines.any(|it| it[x * 4 + 3] == 255 && it[x * 4 + 1] > it[x * 4])
            };
            (0..picture.width as usize).find(is_green).unwrap()
        };
        // The back is on the left from there, and the first row belongs to the outer side.
        assert!(start(0) < start(1));
    }

    #[test]
    fn capes_have_no_holes_and_elytras_no_glass() {
        let cape = |alpha| png_of(&RgbaImage::from_pixel(64, 32, Rgba([0, 200, 0, alpha])));
        let is_green = |back: Back| {
            let picture = draw_player(None, Some(back), from_side(PI)).unwrap();
            let [blue, green, _, alpha] = *middle(&picture) else {
                panic!("the picture is too small");
            };
            assert_eq!(alpha, 255);
            blue == 0 && green > 0
        };
        assert!(is_green(Back::Cape(&cape(0))));
        assert!(is_green(Back::Elytra(Some(&cape(128)))));
        assert!(!is_green(Back::Elytra(Some(&cape(20)))));
    }

    #[test]
    fn what_is_nearer_looks_bigger() {
        // How wide the head is from straight above or below, in front of everything else.
        let width = |pitch: f32| {
            let camera = Camera {
                pitch,
                ..from_side(0.)
            };
            let picture = draw_player(None, None, camera).unwrap();
            let row = if pitch > 0. { 235 } else { 165 };
            let line = picture.pixels.chunks(picture.width as usize * 4).nth(row);
            line.unwrap().chunks(4).filter(|it| it[3] == 255).count()
        };
        let (above, below) = (width(PI / 2.), width(-PI / 2.));
        // With the hat, it would be 90 without any depth.
        assert!(above > 100 && below < 85, "{above} {below}");
    }

    #[test]
    fn solid_parts_have_every_side() {
        // Only the outer layers are empty.
        let picture = RgbaImage::from_fn(64, 64, |x, y| {
            let is_base = (y < 16 && x < 32) || (16..32).contains(&y) || (y >= 48 && x < 48);
            let is_base = is_base && !(y >= 48 && x < 16);
            Rgba([0, 200, 0, if is_base { 255 } else { 0 }])
        });
        let skin = Skin {
            png: png_of(&picture),
            slim: false,
        };
        let sides = [
            (0., 0., 200),
            (PI, 0., 144),
            (PI / 2., 0., 168),
            (-PI / 2., 0., 168),
            (0., PI / 2., 200),
            (0., -PI / 2., 120),
        ];
        for (yaw, pitch, light) in sides {
            let camera = Camera {
                pitch,
                ..from_side(yaw)
            };
            let picture = draw_player(Some(&skin), None, camera).unwrap();
            let [0, green, 0, 255] = *middle(&picture) else {
                panic!("there's a hole from {yaw} {pitch}");
            };
            assert!(green.abs_diff(light) <= 1, "{yaw} {pitch} {green}");
        }
    }

    #[test]
    fn the_camera_can_be_anywhere() {
        for turn in 0..60 {
            let part = turn as f32 / 60.;
            let camera = Camera {
                pitch: (part - 0.5) * PI,
                unit: 10. + turn as f32,
                shift: (turn as f32 * 9., turn as f32 * -7.),
                ..from_side(part * 9.)
            };
            assert!(draw_player(None, Some(Back::Elytra(None)), camera).is_some());
        }
    }

    #[test]
    fn mixes_glass_with_what_is_behind_it() {
        // Red skin below blue glass.
        let skin = RgbaImage::from_fn(64, 64, |x, y| {
            let is_base = (y < 16 && x < 32) || (16..32).contains(&y) || (y >= 48 && x < 48);
            if is_base && !(y >= 48 && x < 16) {
                Rgba([200, 0, 0, 0])
            } else {
                Rgba([0, 0, 200, 51])
            }
        });
        let (png, slim) = (png_of(&skin), false);
        let picture = draw_player(Some(&Skin { png, slim }), None, from_side(0.)).unwrap();
        // The base has no holes in the game, and blue comes first.
        let [blue, 0, red, 255] = *middle(&picture) else {
            panic!("the base has holes");
        };
        assert!(blue.abs_diff(40) <= 1 && red.abs_diff(160) <= 1);
    }

    #[test]
    fn empty_pixels_beside_the_player_have_the_same_colour() {
        let picture = draw_player(None, None, from_side(0.)).unwrap();
        let line = picture.pixels.chunks(picture.width as usize * 4).nth(185);
        let line: Vec<_> = line.unwrap().chunks(4).collect();
        let first = line.iter().position(|it| it[3] == 255).unwrap();
        assert_eq!(line[first - 1][..3], line[first][..3]);
        assert_eq!(line[first - 1][3], 0);
        assert_eq!(line[first - 2], [0; 4]);
    }
}
