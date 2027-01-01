//! Turning pictures into what GPUI can draw.

use std::{io::Cursor, path::Path, sync::Arc};

use base64::{Engine, prelude::BASE64_STANDARD};
use forb_core::Drawing;
use gpui_kit::RenderImage;
use image::{DynamicImage, Frame, ImageReader, RgbaImage};

/// A copy of the picture at `path` that's at most `size` big, blocking.
pub(crate) fn small_file(path: &Path, size: (u32, u32)) -> Option<Arc<RenderImage>> {
    Some(small(&ImageReader::open(path).ok()?.decode().ok()?, size))
}

/// A copy of the picture in `bytes` that's at most `size` big, blocking.
pub(crate) fn small_bytes(bytes: Vec<u8>, size: (u32, u32)) -> Option<Arc<RenderImage>> {
    let reader = ImageReader::new(Cursor::new(bytes));
    let picture = reader.with_guessed_format().ok()?.decode().ok()?;
    Some(small(&picture, size))
}

/// Like `small_bytes`, for a picture in Base64, blocking.
pub(crate) fn small_base64(text: &str, size: (u32, u32)) -> Option<Arc<RenderImage>> {
    let text: String = text.split_whitespace().collect();
    small_bytes(BASE64_STANDARD.decode(text).ok()?, size)
}

/// A picture that core drew with blue first.
pub(crate) fn drawn(picture: Drawing) -> Option<Arc<RenderImage>> {
    let picture = RgbaImage::from_raw(picture.width, picture.height, picture.pixels)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(picture)])))
}

/// A copy of `picture` that's at most this big.
fn small(picture: &DynamicImage, (width, height): (u32, u32)) -> Arc<RenderImage> {
    let mut small = picture.thumbnail(width, height).into_rgba8();
    // GPUI wants blue first.
    for pixel in small.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(small)]))
}
