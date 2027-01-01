//! Files with a modpack or a shared instance, in the formats of both platforms.

use std::{fs::File, io, path::Path};

use zip::result::ZipError;

use super::ContentFile;
use crate::{
    Forb, ForbError, ForbResult, Loader,
    archive::{ZipFile, read_zip, unzip_some},
    import,
};

mod manifest;
mod mrpack;

/// What the player should know about a file before it becomes an instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackAbout {
    /// `None` if it doesn't say.
    pub name: Option<String>,
    pub version_id: Option<String>,
    pub loader: Option<Loader>,
    /// How many files it lists instead of having them, and how many bytes they have.
    pub files: usize,
    pub download: u64,
    /// How many bytes come out of the file itself.
    pub unpacked: u64,
}

impl PackAbout {
    /// Reads a modpack or an instance that somebody shared, with the numbers of its files on
    /// CurseForge, blocking.
    fn read(path: &Path) -> ForbResult<(Self, Vec<u64>)> {
        if path.is_dir() {
            return Err(ForbError::UnknownFile(path.display().to_string()));
        }
        let mut archive = read_zip(File::open(path)?).map_err(broken)?;
        let mut unpacked = 0_u64;
        for index in 0..archive.len() {
            let file = archive.by_index_raw(index).map_err(broken)?;
            unpacked = unpacked.saturating_add(file.size());
        }
        if let Some(name) = import::shared_name(&mut archive)? {
            let about = Self {
                name,
                unpacked,
                ..Self::default()
            };
            return Ok((about, Vec::new()));
        }
        let contents = PackContents::read(path)?;
        let numbers: Vec<_> = contents.listed_files.iter().map(|it| it.id).collect();
        let about = Self {
            name: contents.name,
            version_id: Some(contents.version_id),
            loader: contents.loader,
            files: contents.files.len() + numbers.len(),
            download: contents.files.iter().map(|it| it.size).sum(),
            unpacked,
        };
        Ok((about, numbers))
    }
}

impl Forb {
    /// Looks at a file that `import_file` could make an instance from.
    pub async fn look_at_pack(&self, path: &Path) -> ForbResult<PackAbout> {
        let path = path.to_path_buf();
        let (mut about, numbers) = blocking::unblock(move || PackAbout::read(&path)).await?;
        if !numbers.is_empty() && !self.has_curseforge_key() {
            return Err(ForbError::NoCurseForgeKey);
        }
        about.download += self.curseforge_size(&numbers).await?;
        Ok(about)
    }
}

/// A file on CurseForge, and whether the pack switches it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ListedFile {
    pub(super) id: u64,
    pub(super) on: bool,
}

/// What a modpack's file says about it.
#[derive(Debug)]
pub(super) struct PackContents {
    pub(super) name: Option<String>,
    pub(super) version_id: String,
    pub(super) loader: Option<Loader>,
    /// How much its makers recommend.
    pub(super) memory_mb: Option<u32>,
    pub(super) files: Vec<ContentFile>,
    /// Files on CurseForge, which packs only list by their numbers.
    pub(super) listed_files: Vec<ListedFile>,
    /// Folders in the pack that go over the `minecraft` folder, in this order.
    pub(super) overrides: Vec<String>,
}

impl PackContents {
    /// Reads a `.mrpack` from Modrinth or a `.zip` from CurseForge, blocking.
    pub(super) fn read(path: &Path) -> ForbResult<Self> {
        let mut archive = read_zip(File::open(path)?).map_err(broken)?;
        let mut contents = if let Some(index) = text(&mut archive, "modrinth.index.json")? {
            mrpack::read(&index)?
        } else if let Some(manifest) = text(&mut archive, "manifest.json")? {
            manifest::read(&manifest)?
        } else {
            return Err(broken("it has no list of files"));
        };
        // Then the name of the file says more.
        contents.name = contents.name.filter(|it| !it.trim().is_empty());
        Ok(contents)
    }
}

/// The error for a pack that Forb can't read.
fn broken(reason: impl ToString) -> ForbError {
    ForbError::BrokenPack(reason.to_string())
}

/// The text of a file in the pack, or `None` if it isn't there.
fn text(archive: &mut ZipFile, name: &str) -> ForbResult<Option<String>> {
    match archive.by_name(name) {
        Ok(mut file) => Ok(Some(io::read_to_string(&mut file)?)),
        Err(ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(broken(error)),
    }
}

/// Copies what's in the `overrides` folders of a pack over `minecraft`, blocking.
pub(super) fn unpack(pack: &Path, overrides: &[String], minecraft: &Path) -> ForbResult<()> {
    for folder in overrides {
        unzip_some(pack, minecraft, |name| inside_of(name, folder))?;
    }
    Ok(())
}

/// The path of `name` in `folder`, if it's in there.
fn inside_of<'a>(name: &'a str, folder: &str) -> Option<&'a str> {
    let path = name.strip_prefix(folder)?.strip_prefix('/')?;
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod test_pack {
    use crate::testing::zip;
    use std::fs;

    use super::{PackAbout, PackContents, unpack};
    use crate::ForbError;

    #[test]
    fn unpacks_in_order() {
        let root = tempfile::tempdir().unwrap();
        let (pack, minecraft) = (root.path().join("pack"), root.path().join("minecraft"));
        zip(
            &pack,
            &[
                ("client-overrides/options.txt", "client"),
                ("overrides/options.txt", "both"),
                ("overrides/config/a.toml", "a"),
                ("overrides-not/b.toml", "b"),
                ("server-overrides/c.toml", "c"),
            ],
        );
        let overrides = ["overrides".into(), "client-overrides".into()];
        unpack(&pack, &overrides, &minecraft).unwrap();
        let read = |name: &str| fs::read_to_string(minecraft.join(name)).unwrap();
        assert_eq!(read("options.txt"), "client");
        assert_eq!(read("config/a.toml"), "a");
        assert_eq!(fs::read_dir(&minecraft).unwrap().count(), 2);
    }

    #[test]
    fn stays_in_its_folder() {
        let root = tempfile::tempdir().unwrap();
        let (pack, minecraft) = (root.path().join("pack"), root.path().join("minecraft"));
        zip(&pack, &[("overrides/../../evil.txt", "evil")]);
        let result = unpack(&pack, &["overrides".into()], &minecraft);
        assert!(matches!(result, Err(ForbError::UnsafePath(_))));
        assert!(!root.path().join("evil.txt").exists());
    }

    #[test]
    fn says_what_a_file_has() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("pack.zip");
        let index = r#"{"formatVersion":1,"game":"minecraft","versionId":"1","name":"Big",
            "dependencies":{"minecraft":"26.1.2"},"files":[{"path":"mods/a.jar",
            "hashes":{"sha1":"a","sha512":"b"},"fileSize":30,
            "downloads":["https://cdn.modrinth.com/a.jar"]}]}"#;
        zip(
            &path,
            &[("modrinth.index.json", index), ("overrides/a", "12345")],
        );
        let (about, _) = PackAbout::read(&path).unwrap();
        assert_eq!(about.name.as_deref(), Some("Big"));
        assert_eq!(about.version_id.as_deref(), Some("26.1.2"));
        assert_eq!((about.files, about.download), (1, 30));
        assert_eq!(about.unpacked, index.len() as u64 + 5);

        zip(
            &path,
            &[("Mine/instance.cfg", "name=Shared\n"), ("Mine/a", "1")],
        );
        let (about, _) = PackAbout::read(&path).unwrap();
        assert_eq!(about.name.as_deref(), Some("Shared"));
        assert_eq!(about.version_id, None);
        let nameless = index.replace("\"Big\"", "\" \"");
        zip(&path, &[("modrinth.index.json", &nameless)]);
        assert_eq!(PackAbout::read(&path).unwrap().0.name, None);

        let folder = PackAbout::read(root.path());
        assert!(matches!(folder, Err(ForbError::UnknownFile(_))));
    }

    #[test]
    fn refuses_other_zips() {
        let root = tempfile::tempdir().unwrap();
        let pack = root.path().join("pack");
        zip(&pack, &[("readme.txt", "hello")]);
        let result = PackContents::read(&pack);
        assert!(matches!(result, Err(ForbError::BrokenPack(_))));
        fs::write(&pack, "not a zip").unwrap();
        assert!(PackContents::read(&pack).is_err());
    }
}
