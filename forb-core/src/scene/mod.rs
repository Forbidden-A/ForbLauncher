//! The pictures of Forb's windows: screenshots behind glass, far out of focus, and flowers.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use image::{
    DynamicImage, ImageReader, RgbImage, RgbaImage,
    imageops::{self, FilterType},
};
use sha1::{Digest, Sha1};
use tracing::{debug, warn};

use crate::{
    Background, Dir, Drawing, Forb, ForbError, ForbResult, Frame, Instance, InstanceId, Scenery,
    content::screenshots_in, if_there::IfThere, instance::seed, write::replace,
};
use blur::blurred;
use colors::landscape;
use glass::glass;

pub use flowers::{Block, BoxColors, flower_box, one_flower, progress_box};

mod blur;
mod colors;
mod flowers;
mod glass;

/// Changes whenever the same screenshot should be drawn in another way.
const DRAWING_VERSION: u32 = 2;
/// How many pixels of a picture are next to each other in one of the window.
const SCALE: u32 = 2;
/// How wide the background is, which only keeps its colours.
const BACKGROUND_WIDTH: u32 = 160;
/// How far out of focus the background is, compared to its width.
const BACKGROUND_BLUR: f32 = 0.05;
/// How wide the background is behind a player, where shapes can still be seen.
const FOCUS_WIDTH: u32 = 640;
/// How far out of focus it is there, compared to its width.
const FOCUS_BLUR: f32 = 0.022;
/// How many screenshots Forb tries until one of them can be read.
const TRIES: usize = 3;
/// What everything without an instance is drawn with.
const NEW_SEED: u64 = 3;

/// When a window is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Daylight {
    Day,
    Night,
    /// At night, but with the lights on.
    Lit,
}

impl Daylight {
    /// The light that fits a theme, without any lights on.
    pub fn of_theme(is_dark: bool) -> Self {
        if is_dark { Self::Night } else { Self::Day }
    }

    /// Whether it's dark outside, also with the light on.
    pub fn is_night(self) -> bool {
        self != Self::Day
    }

    /// Its name in the keys of saved pictures.
    fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Night => "night",
            Self::Lit => "lit",
        }
    }
}

/// A picture that can change, and what tells it apart from the one before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowPicture {
    pub key: String,
    pub drawing: Drawing,
}

/// Which window is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowShape {
    /// A small square without glass, for lists and tabs.
    Tile,
    /// On an instance's card.
    Card,
    /// Above an instance's panels, with its width.
    Wide(u32),
    /// Behind a player.
    Player,
    /// Of an instance that doesn't exist yet.
    New,
}

impl WindowShape {
    /// How wide and high it is.
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Tile => (44, 44),
            Self::Card => (208, 204),
            Self::Wide(width) => (width, 362),
            Self::Player => (316, 440),
            Self::New => (472, 400),
        }
    }

    /// Its name in the keys of saved pictures.
    fn name(self) -> &'static str {
        match self {
            Self::Tile => "tile",
            Self::Card => "card",
            Self::Wide(_) => "wide",
            Self::Player => "player",
            Self::New => "new",
        }
    }
}

impl Forb {
    /// What an instance's window shows, or `None` if that's still the picture with the key
    /// `known`.
    pub async fn window(
        &self,
        id: &InstanceId,
        shape: WindowShape,
        light: Daylight,
        known: Option<&str>,
    ) -> ForbResult<Option<WindowPicture>> {
        let instance = self.instances().get(id).cloned();
        let instance = instance.ok_or_else(|| ForbError::UnknownInstance(id.clone()))?;
        let dir = self.inner.dir.clone();
        let known = known.map(str::to_owned);
        blocking::unblock(move || window(&dir, &instance, shape, light, known.as_deref())).await
    }

    /// A window without an instance.
    pub async fn new_window(&self, shape: WindowShape, frame: Frame, light: Daylight) -> Drawing {
        blocking::unblock(move || {
            let source = landscape(NEW_SEED, frame, light.is_night());
            drawing(glass(&source, shape, light, NEW_SEED))
        })
        .await
    }

    /// What's behind everything with only its colours left, or `None` if that's still the picture
    /// with the key `known`.
    pub async fn background(&self, known: Option<&str>) -> ForbResult<Option<WindowPicture>> {
        let paths = self.background_pictures().await?;
        let known = known.map(str::to_owned);
        Ok(blocking::unblock(move || {
            let key = hashed(&format!(
                "{:?}",
                paths.first().map(|it| (it, changed_at(it)))
            ));
            if known.as_ref() == Some(&key) {
                return None;
            }
            let mut picture = blurred(&newest_picture(&paths, BACKGROUND_WIDTH), BACKGROUND_BLUR);
            colors::enliven(&mut picture);
            let drawing = drawing(DynamicImage::ImageRgb8(picture).into_rgba8());
            Some(WindowPicture { key, drawing })
        })
        .await)
    }

    /// The window that's behind a player, with the background a little out of focus.
    pub async fn player_window(&self, light: Daylight) -> ForbResult<Drawing> {
        let paths = self.background_pictures().await?;
        Ok(blocking::unblock(move || {
            let mut source = blurred(&newest_picture(&paths, FOCUS_WIDTH), FOCUS_BLUR);
            if light == Daylight::Night {
                colors::darken(&mut source);
            }
            drawing(glass(&source, WindowShape::Player, light, NEW_SEED))
        })
        .await)
    }

    /// The pictures that the background can come from, the best one first.
    async fn background_pictures(&self) -> ForbResult<Vec<PathBuf>> {
        // A mistake in the settings is shown elsewhere.
        let settings = self.settings().await.unwrap_or_default();
        match settings.appearance.background.unwrap_or_default() {
            Background::Picture(path) => Ok(vec![path]),
            // The window behind a player needs a view, which a gradient isn't.
            Background::Newest | Background::Gradient => {
                let paths = self.all_screenshots().await?.into_iter();
                Ok(paths.map(|(_, it)| it.path).take(TRIES).collect())
            }
        }
    }
}

/// The first of `paths` that can be read, or colours that look like a landscape, blocking.
fn newest_picture(paths: &[PathBuf], width: u32) -> RgbImage {
    let picture = paths.iter().find_map(|path| read(path));
    picture.map_or_else(
        || landscape(NEW_SEED, Frame::Green, false),
        |it| {
            let picture = it.thumbnail(width, u32::MAX);
            solid(picture, || landscape(NEW_SEED, Frame::Green, false)).into_rgb8()
        },
    )
}

/// Draws the window of `instance`, or reads it if that happened before, blocking.
fn window(
    dir: &Dir,
    instance: &Instance,
    shape: WindowShape,
    light: Daylight,
    known: Option<&str>,
) -> ForbResult<Option<WindowPicture>> {
    let source = source_of(instance)?;
    let cache = dir.windows();
    let key = key(source.as_deref(), instance, shape, light);
    if known == Some(key.as_str()) {
        return Ok(None);
    }
    let kind = format!("{}-{}-{}-", instance.id, shape.name(), light.name());
    let name = format!("{kind}{key}.png");
    let shown = |picture| {
        let drawing = drawing(picture);
        Ok(Some(WindowPicture { key, drawing }))
    };
    if let Some(picture) = read_cached(&cache.join(&name)) {
        return shown(picture);
    }

    let picture = source.as_deref().and_then(read);
    let seed = seed(&instance.id);
    let source = match picture {
        Some(picture) => {
            let picture = solid(picture, || landscape(seed, instance.frame, false));
            let mut source = fitting(&picture, shape);
            if light == Daylight::Night {
                colors::darken(&mut source);
            }
            source
        }
        None => landscape(seed, instance.frame, light == Daylight::Night),
    };
    let picture = if shape == WindowShape::Tile {
        DynamicImage::ImageRgb8(source).into_rgba8()
    } else {
        glass(&source, shape, light, seed)
    };
    // Without a copy, Forb draws it again next time.
    if let Err(error) = save(&picture, &cache, &name, &kind) {
        warn!("can't keep the window of '{}': {error}", instance.folder);
    }
    debug!("drew the {} window of '{}'", shape.name(), instance.folder);
    shown(picture)
}

/// The picture that's behind the instance's glass, blocking.
fn source_of(instance: &Instance) -> ForbResult<Option<PathBuf>> {
    match &instance.scenery {
        Scenery::Icon if instance.icon.is_some() => return Ok(instance.icon.clone()),
        Scenery::Screenshot(name) => {
            let path = instance.minecraft_folder().join("screenshots").join(name);
            if path.exists() {
                return Ok(Some(path));
            }
        }
        Scenery::Icon | Scenery::NewestScreenshot => {}
    }
    let newest = screenshots_in(&instance.minecraft_folder())?;
    Ok(newest.into_iter().next().map(|it| it.path))
}

/// The key of a window, which differs between two that don't look the same, blocking.
fn key(source: Option<&Path>, instance: &Instance, shape: WindowShape, light: Daylight) -> String {
    hashed(&format!(
        "{DRAWING_VERSION} {:?} {light:?} {source:?} {:?} {}",
        shape.size(),
        source.map(changed_at),
        instance.frame.name(),
    ))
}

/// A short hash of `what`, for file names.
fn hashed(what: &str) -> String {
    hex::encode(&Sha1::digest(what)[..8])
}

/// When the file at `path` changed last, or `None` if that's unknown, blocking.
fn changed_at(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

/// Reads any kind of picture, or returns `None` with a warning if that fails, blocking.
pub(crate) fn read(path: &Path) -> Option<DynamicImage> {
    let picture = ImageReader::open(path)
        .and_then(|it| it.with_guessed_format())
        .map_err(image::ImageError::from)
        .and_then(ImageReader::decode);
    match picture {
        Ok(picture) => Some(picture),
        Err(error) => {
            warn!("can't read the picture '{}': {error}", path.display());
            None
        }
    }
}

/// Reads a window that was drawn before, or returns `None` if there's none, blocking.
fn read_cached(path: &Path) -> Option<RgbaImage> {
    let picture = ImageReader::open(path).ok()?.decode().ok()?;
    Some(picture.into_rgba8())
}

/// Keeps `picture`, and forgets the ones of the same `kind` from before, blocking.
fn save(picture: &RgbaImage, cache: &Path, name: &str, kind: &str) -> io::Result<()> {
    fs::create_dir_all(cache)?;
    let mut bytes = io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(io::Error::other)?;
    replace(&cache.join(name), bytes.get_ref())?;
    for entry in fs::read_dir(cache)?.flatten() {
        let other = entry.file_name();
        let other = other.to_string_lossy();
        if other.starts_with(kind) && other != name {
            fs::remove_file(entry.path()).if_there()?;
        }
    }
    Ok(())
}

/// `picture` with `behind` where it's see-through.
fn solid(picture: DynamicImage, behind: impl FnOnce() -> RgbImage) -> DynamicImage {
    if !picture.color().has_alpha() {
        return picture;
    }
    let picture = picture.into_rgba8();
    if picture.pixels().all(|it| it.0[3] == u8::MAX) {
        return picture.into();
    }
    let (width, height) = picture.dimensions();
    let behind = DynamicImage::ImageRgb8(behind());
    let mut whole = behind
        .resize_to_fill(width, height, FilterType::Triangle)
        .into_rgba8();
    imageops::overlay(&mut whole, &picture, 0, 0);
    whole.into()
}

/// The middle of `picture` with the window's shape, never bigger than it was.
fn fitting(picture: &DynamicImage, shape: WindowShape) -> RgbImage {
    let (width, height) = shape.size();
    let wanted = (width * SCALE).min(picture.width()).max(1);
    let high = (f64::from(wanted) * f64::from(height) / f64::from(width)).round();
    picture
        .resize_to_fill(wanted, (high as u32).max(1), FilterType::Triangle)
        .into_rgb8()
}

/// Turns `picture` into a `Drawing`, which has blue first.
pub(crate) fn drawing(picture: RgbaImage) -> Drawing {
    let (width, height) = picture.dimensions();
    let mut pixels = picture.into_raw();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Drawing {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod test_scene {
    use std::fs;

    use futures::executor::block_on;
    use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage};

    use super::{Daylight, WindowShape, solid};
    use crate::{
        Frame,
        testing::{add, forb},
    };

    #[test]
    fn draws_and_remembers_windows() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            fs::create_dir(to.join("screenshots"))?;
            let picture = RgbImage::from_pixel(640, 360, Rgb([200, 40, 40]));
            picture.save(to.join("screenshots/a.png")).unwrap();
            Ok(())
        });
        let draw = |light| {
            let drawn = block_on(forb.window(&mine.id, WindowShape::Card, light, None));
            drawn.unwrap().unwrap()
        };
        let first = draw(Daylight::Day);
        let again = forb.window(&mine.id, WindowShape::Card, Daylight::Day, Some(&first.key));
        assert_eq!(block_on(again).unwrap(), None);
        let day = &first.drawing;
        assert_eq!((day.width, day.height), (416, 408));
        // The corners are cut out.
        assert_eq!(day.pixels[3], 0);
        let middle = &day.pixels[(300 * 416 + 100) * 4..][..4];
        assert!(middle[2] > middle[0] && middle[3] == 255, "{middle:?}");

        let cache = forb.inner.dir.windows();
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
        assert_eq!(draw(Daylight::Day), first);
        assert_ne!(draw(Daylight::Night).drawing, first.drawing);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 2);

        // A newer screenshot takes the place of the old one.
        let newer = mine.minecraft_folder().join("screenshots/b.png");
        let picture = RgbImage::from_pixel(640, 360, Rgb([40, 40, 200]));
        picture.save(&newer).unwrap();
        assert_ne!(draw(Daylight::Day).drawing, first.drawing);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 2);
    }

    #[test]
    fn clear_parts_show_what_is_behind() {
        let behind = || RgbImage::from_pixel(20, 10, Rgb([0, 200, 0]));
        let mut picture = RgbaImage::from_pixel(8, 8, Rgba([200, 0, 0, 255]));
        picture.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        picture.put_pixel(1, 0, Rgba([200, 0, 0, 128]));
        let shown = solid(picture.into(), behind).into_rgb8();
        assert_eq!(shown.dimensions(), (8, 8));
        assert_eq!(shown.get_pixel(0, 0).0, [0, 200, 0]);
        let mixed = shown.get_pixel(1, 0).0;
        assert!(mixed[0].abs_diff(100) < 3 && mixed[1].abs_diff(100) < 3);
        assert_eq!(shown.get_pixel(4, 4).0, [200, 0, 0]);

        let whole = DynamicImage::ImageRgb8(behind());
        let same = solid(whole.clone(), || unreachable!("nothing is see-through"));
        assert_eq!(same, whole);
    }

    #[test]
    fn needs_no_screenshot() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            fs::create_dir(to.join("screenshots"))?;
            Ok(fs::write(to.join("screenshots/broken.png"), "no picture")?)
        });
        let draw = || {
            let shape = WindowShape::Wide(700);
            block_on(forb.window(&mine.id, shape, Daylight::Day, None))
                .unwrap()
                .unwrap()
        };
        block_on(forb.set_frame(&mine.id, Frame::Mint)).unwrap();
        let mint = draw();
        assert_eq!((mint.drawing.width, mint.drawing.height), (1400, 724));
        block_on(forb.set_frame(&mine.id, Frame::Pink)).unwrap();
        assert_ne!(draw().drawing, mint.drawing);

        let background = block_on(forb.background(None)).unwrap().unwrap();
        let again = block_on(forb.background(Some(&background.key))).unwrap();
        assert_eq!(again, None);
    }
}
