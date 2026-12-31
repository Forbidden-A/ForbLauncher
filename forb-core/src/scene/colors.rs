//! Colours that look like a landscape far out of focus, for instances without a screenshot.

use image::{Rgb, RgbImage};

use super::blur::blurred;
use crate::Frame;

/// How big a landscape is, which is enough for something without edges.
const SIZE: (u32, u32) = (208, 160);
/// How far out of focus a landscape is, compared to its width.
const BLUR: f32 = 0.075;
/// How much of each colour is left at night.
const NIGHT: [f32; 3] = [0.5, 0.52, 0.7];
/// How bright the background is on average, from 0 to 255, if its picture is darker.
const LEAST_BRIGHTNESS: f32 = 95.;
/// How many times brighter a dark picture can get, before it only shows its noise.
const MOST_LIGHT: f32 = 4.;
/// How much stronger the background's colours are than its picture's, which the blur makes
/// dull.
const STRENGTH: f32 = 1.5;

/// Red, green and blue, from 0 to 255.
type Color = [f32; 3];

/// The parts of a colour like 0xRRGGBB.
fn color(color: u32) -> Color {
    [16, 8, 0].map(|shift| (color >> shift & 0xff) as f32)
}

/// `one` with a `share` of `other`.
fn mixed(one: Color, other: Color, share: f32) -> Color {
    [0, 1, 2].map(|it| one[it] * (1. - share) + other[it] * share)
}

/// Makes it night in `picture`.
pub(super) fn darken(picture: &mut RgbImage) {
    for pixel in picture.pixels_mut() {
        for (part, share) in pixel.0.iter_mut().zip(NIGHT) {
            *part = (f32::from(*part) * share) as u8;
        }
    }
}

/// How bright a colour looks, as people see green best.
fn brightness([red, green, blue]: Color) -> f32 {
    0.299 * red + 0.587 * green + 0.114 * blue
}

/// Makes a dark picture brighter and every colour stronger, for a picture that's only there
/// for its colours.
pub(super) fn enliven(picture: &mut RgbImage) {
    let count = picture.pixels().len().max(1) as f32;
    let all: f32 = picture
        .pixels()
        .map(|it| brightness(it.0.map(f32::from)))
        .sum();
    let light = (LEAST_BRIGHTNESS / (all / count).max(1.)).clamp(1., MOST_LIGHT);
    for pixel in picture.pixels_mut() {
        let color = pixel.0.map(|it| f32::from(it) * light);
        let grey = brightness(color);
        // The cast keeps it between 0 and 255.
        pixel.0 = color.map(|it| (grey + (it - grey) * STRENGTH) as u8);
    }
}

/// An oval of one colour, with its middle and radii compared to the picture's size.
struct Blob {
    at: (f32, f32),
    radii: (f32, f32),
    color: Color,
}

/// A sky, a ground and some blobs that lean towards the frame's colour, always the same ones
/// for a `seed`.
pub(super) fn landscape(seed: u64, frame: Frame, is_night: bool) -> RgbImage {
    let mut random = fastrand::Rng::with_seed(seed);
    let frame = color(frame.color(false));
    let leaning = |it: u32, share: f32| mixed(color(it), frame, share);
    let (sky, haze) = (leaning(0xa9d7ee, 0.34), leaning(0xfdeccf, 0.3));
    let ground = leaning(0x6fae5a, 0.26);
    let mut between = |from: f32, to: f32| from + random.f32() * (to - from);

    let horizon = between(0.46, 0.6);
    let mut blobs = Vec::new();
    for index in 0..3 {
        let trees = [0x3f7a45, 0x5c9a54, 0x2f6a4a][(index + seed as usize) % 3];
        blobs.push(Blob {
            at: (between(0., 1.), horizon - between(-0.02, 0.1)),
            radii: (between(0.16, 0.34), between(0.1, 0.24)),
            color: leaning(trees, 0.18),
        });
    }
    let side = if between(0., 1.) < 0.5 { 0.22 } else { 0.78 };
    let house = [0xb5573a, 0x8a5a3a, 0xc98a4a][(seed / 3 % 3) as usize];
    blobs.push(Blob {
        at: (side, horizon - 0.05),
        radii: (0.17, 0.2),
        color: leaning(house, 0.15),
    });
    blobs.push(Blob {
        at: (side, horizon - 0.18),
        radii: (0.2, 0.09),
        color: leaning(0x7a3a2a, 0.12),
    });
    for index in 0..2 {
        let bushes = [0xe59ac0, 0xe8b45a, 0x7fb86a][(index + seed as usize / 7) % 3];
        blobs.push(Blob {
            at: (
                1. - side + between(-0.2, 0.2),
                horizon - between(0.08, 0.26),
            ),
            radii: (between(0.14, 0.24), between(0.12, 0.2)),
            color: leaning(bushes, 0.22),
        });
    }
    blobs.push(Blob {
        at: (between(0.3, 0.7), horizon + 0.27),
        radii: (0.3, 0.07),
        color: leaning(0x6fb7d8, 0.18),
    });
    for index in 0..7 {
        let flowers = [0xf4c2d8, 0xf6d776, 0xffffff, 0x8fcf6a][index % 4];
        blobs.push(Blob {
            at: (between(0., 1.), between(horizon + 0.12, 1.)),
            radii: (between(0.04, 0.1), between(0.02, 0.05)),
            color: leaning(flowers, 0.15),
        });
    }

    let (width, height) = SIZE;
    let picture = RgbImage::from_fn(width, height, |x, y| {
        let (x, y) = (x as f32 / width as f32, y as f32 / height as f32);
        let empty = if y < horizon {
            mixed(sky, haze, y / horizon)
        } else {
            let depth = (y - horizon) / (1. - horizon);
            ground.map(|it| it * (1. - 0.28 * depth))
        };
        // The last one is in front.
        let blob = blobs.iter().rev().find(|it| {
            let (x, y) = ((x - it.at.0) / it.radii.0, (y - it.at.1) / it.radii.1);
            x * x + y * y < 1.
        });
        Rgb(blob.map_or(empty, |it| it.color).map(|it| it as u8))
    });
    let mut picture = blurred(&picture, BLUR);
    if is_night {
        darken(&mut picture);
    }
    picture
}

#[cfg(test)]
mod test_colors {
    use super::*;

    #[test]
    fn dark_pictures_get_brighter_and_keep_their_hue() {
        let mut night = RgbImage::from_pixel(4, 4, Rgb([15, 20, 40]));
        enliven(&mut night);
        let [red, green, blue] = night.get_pixel(0, 0).0;
        assert!(
            blue > 150 && blue > green && green > red,
            "{red} {green} {blue}"
        );

        let mut grey = RgbImage::from_pixel(4, 4, Rgb([150; 3]));
        enliven(&mut grey);
        assert!(grey.get_pixel(0, 0).0.iter().all(|it| it.abs_diff(150) < 2));

        let mut black = RgbImage::new(4, 4);
        enliven(&mut black);
        assert_eq!(black.get_pixel(0, 0).0, [0; 3]);
    }
}
