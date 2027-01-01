//! Themes as one file for other players: a zip with the theme and maybe its background.

use std::{
    fs::File,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
};

use image::{ImageFormat, ImageReader};
use tracing::info;
use zip::result::ZipError;

use super::{THEME_VERSION, read};
use crate::{
    Forb, ForbError, ForbResult, Theme,
    archive::{Archive, ZipFile, read_zip},
    instance::name,
    scene,
    settings::reader,
    write::write_safe,
};

/// The ending of a shared theme.
const ENDING: &str = "forbtheme";
const THEME: &str = "theme.kdl";
const BACKGROUND: &str = "background.jpg";
/// How many bytes the theme and its background can have.
const BIGGEST_THEME: u64 = 1024 * 1024;
const BIGGEST_BACKGROUND: u64 = 32 * 1024 * 1024;
/// A shared background is at most this big, in pixels.
const BACKGROUND_SIZE: (u32, u32) = (2560, 1600);

/// Whether Forb can import the file as a theme, judging by its name.
pub fn is_theme_file(path: &Path) -> bool {
    let ending = path.extension().and_then(|it| it.to_str());
    ending.is_some_and(|it| it.eq_ignore_ascii_case(ENDING) || it.eq_ignore_ascii_case("kdl"))
}

/// A theme that's one of the player's own now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedTheme {
    pub name: String,
    /// The picture that came with it.
    pub background: Option<PathBuf>,
}

/// What's in a shared theme.
struct Contents {
    text: String,
    background: Option<Vec<u8>>,
}

impl Contents {
    /// Reads a shared theme, or the plain file of one, blocking.
    fn read(path: &Path) -> ForbResult<Self> {
        let is_plain = path
            .extension()
            .is_some_and(|it| it.eq_ignore_ascii_case("kdl"));
        let (theme, background) = if is_plain {
            (read_at_most(File::open(path)?, BIGGEST_THEME)?, None)
        } else {
            let mut zip = read_zip(File::open(path)?).map_err(broken)?;
            let theme = entry(&mut zip, THEME, BIGGEST_THEME)?;
            let theme = theme.ok_or_else(|| ForbError::BrokenTheme(format!("no '{THEME}'")))?;
            (theme, entry(&mut zip, BACKGROUND, BIGGEST_BACKGROUND)?)
        };
        let text = String::from_utf8(theme);
        let text = text.map_err(|it| ForbError::BrokenTheme(it.to_string()))?;
        reader::parse(&text, path, THEME_VERSION, read)?;
        if let Some(background) = &background {
            let picture = ImageReader::with_format(Cursor::new(background), ImageFormat::Jpeg);
            let picture = picture.decode();
            picture.map_err(|it| ForbError::BrokenTheme(it.to_string()))?;
        }
        Ok(Self { text, background })
    }
}

/// The error for a theme file that can't be read.
fn broken(error: ZipError) -> ForbError {
    ForbError::BrokenTheme(error.to_string())
}

/// Reads everything, or fails if that's more than `most` bytes, blocking.
fn read_at_most(file: impl Read, most: u64) -> ForbResult<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge).into());
    }
    Ok(bytes)
}

/// The file `name` in `zip`, if it's there, blocking.
fn entry(zip: &mut ZipFile, name: &str, most: u64) -> ForbResult<Option<Vec<u8>>> {
    match zip.by_name(name) {
        Ok(file) => read_at_most(file, most).map(Some),
        Err(ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(broken(error)),
    }
}

impl Forb {
    /// What a shared theme's file is called.
    pub fn theme_file_name(theme: &str) -> String {
        format!("{}.{ENDING}", name::file_name(theme))
    }

    /// Writes one of the player's own themes to `to`, with a copy of the picture `background`
    /// that isn't bigger than `BACKGROUND_SIZE` and doesn't say where it's from.
    pub async fn export_theme(
        &self,
        theme: &str,
        background: Option<PathBuf>,
        to: &Path,
    ) -> ForbResult<()> {
        let (path, to) = (self.theme_path(theme)?, to.to_path_buf());
        blocking::unblock(move || {
            let text = Contents::read(&path)?.text;
            let mut archive = Archive::new(&to)?;
            archive.text(THEME, &text)?;
            // Without one that's gone, just like in the window.
            if let Some(picture) = background.and_then(|it| scene::read(&it)) {
                let (width, height) = BACKGROUND_SIZE;
                let picture = if picture.width() > width || picture.height() > height {
                    picture.thumbnail(width, height)
                } else {
                    picture
                };
                let mut bytes = Cursor::new(Vec::new());
                let written = picture.into_rgb8().write_to(&mut bytes, ImageFormat::Jpeg);
                written.map_err(io::Error::other)?;
                archive.bytes(BACKGROUND, bytes.get_ref())?;
            }
            archive.finish()
        })
        .await?;
        info!("exported the theme '{theme}'");
        Ok(())
    }

    /// Makes a shared theme one of the player's own, with another name if that's taken.
    pub async fn import_theme(&self, file: &Path) -> ForbResult<ImportedTheme> {
        let source = file.to_path_buf();
        let contents = blocking::unblock(move || Contents::read(&source)).await?;
        let base = file.file_stem().unwrap_or_default().to_string_lossy();
        let name = self.free_theme_name(&name::file_name(name::checked(&base)?))?;
        let path = self.theme_path(&name)?;
        let mut background = None;
        if let Some(picture) = contents.background {
            let to = path.with_file_name(format!("{name}.jpg"));
            write_safe(&self.inner.dir, &to, picture).await?;
            background = Some(to);
        }
        write_safe(&self.inner.dir, &path, contents.text.into_bytes()).await?;
        info!("imported the theme '{name}'");
        Ok(ImportedTheme { name, background })
    }

    /// `base`, with a number if a theme or a picture has that name.
    fn free_theme_name(&self, base: &str) -> ForbResult<String> {
        let mut name = base.to_owned();
        let mut number = 2;
        loop {
            let path = self.theme_path(&name)?;
            let is_taken = path.exists() || path.with_file_name(format!("{name}.jpg")).exists();
            if !is_taken && !Theme::is_built_in(&name) {
                return Ok(name);
            }
            name = format!("{base} {number}");
            number += 1;
        }
    }
}

#[cfg(test)]
mod test_sharing {
    use std::fs;

    use futures::executor::block_on;
    use image::RgbImage;

    use crate::{Forb, ForbError, archive::Archive, testing::forb};

    #[test]
    fn a_shared_theme_arrives_whole() {
        let (root, forb) = forb();
        let text = "version 1\n// My comment.\ntint 30\n";
        block_on(forb.make_theme("Autumn", text.into())).unwrap();
        let picture = root.path().join("holiday.png");
        RgbImage::from_pixel(3000, 1000, image::Rgb([200, 100, 50]))
            .save(&picture)
            .unwrap();
        let file = root.path().join(Forb::theme_file_name("Autumn"));
        block_on(forb.export_theme("Autumn", Some(picture), &file)).unwrap();

        // The first name is taken here.
        let imported = block_on(forb.import_theme(&file)).unwrap();
        assert_eq!(imported.name, "Autumn 2");
        assert_eq!(
            fs::read_to_string(forb.theme_path("Autumn 2").unwrap()).unwrap(),
            text
        );
        let size = image::image_dimensions(imported.background.unwrap()).unwrap();
        assert_eq!(size, (2560, 853));
        assert_eq!(block_on(forb.own_themes()).unwrap(), ["Autumn", "Autumn 2"]);

        block_on(forb.export_theme("Autumn", None, &file)).unwrap();
        let imported = block_on(forb.import_theme(&file)).unwrap();
        assert_eq!(
            (imported.name.as_str(), imported.background),
            ("Autumn 3", None)
        );
    }

    #[test]
    fn imports_plain_files_and_refuses_broken_ones() {
        let (root, forb) = forb();
        let import = |name: &str| block_on(forb.import_theme(&root.path().join(name)));
        fs::write(root.path().join("Nord.kdl"), "version 1\n").unwrap();
        assert_eq!(import("Nord.kdl").unwrap().name, "Nord 2");

        fs::write(root.path().join("Wrong.kdl"), "version 1\n\ntint 200\n").unwrap();
        let wrong = import("Wrong.kdl");
        assert!(matches!(
            wrong,
            Err(ForbError::InvalidSettings { line: 3, .. })
        ));

        fs::write(root.path().join("a.forbtheme"), "no zip").unwrap();
        Archive::new(&root.path().join("b.forbtheme"))
            .unwrap()
            .finish()
            .unwrap();
        let mut archive = Archive::new(&root.path().join("c.forbtheme")).unwrap();
        archive.text("theme.kdl", "version 1\n").unwrap();
        archive.text("background.jpg", "no picture").unwrap();
        archive.finish().unwrap();
        for name in ["a.forbtheme", "b.forbtheme", "c.forbtheme"] {
            assert!(
                matches!(import(name), Err(ForbError::BrokenTheme(_))),
                "{name}"
            );
        }
        assert_eq!(block_on(forb.own_themes()).unwrap(), ["Nord 2"]);
    }
}
