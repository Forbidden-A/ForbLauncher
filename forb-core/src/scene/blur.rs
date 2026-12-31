//! Pictures out of focus.

use image::{RgbImage, imageops};

/// `picture` out of focus, where `blur` says how far, compared to its width.
pub(super) fn blurred(picture: &RgbImage, blur: f32) -> RgbImage {
    // Otherwise the edges would keep more of their shape than the middle.
    let border = (picture.width() as f32 * blur * 2.).ceil() as u32;
    let (width, height) = picture.dimensions();
    let mirrored = |at: u32, end: u32| {
        let at = (at as i64 - i64::from(border)).rem_euclid(2 * i64::from(end)) as u32;
        if at < end { at } else { 2 * end - 1 - at }
    };
    let bigger = RgbImage::from_fn(width + 2 * border, height + 2 * border, |x, y| {
        *picture.get_pixel(mirrored(x, width), mirrored(y, height))
    });
    let blurred = imageops::fast_blur(&bigger, (width as f32 * blur).max(0.1));
    imageops::crop_imm(&blurred, border, border, width, height).to_image()
}
