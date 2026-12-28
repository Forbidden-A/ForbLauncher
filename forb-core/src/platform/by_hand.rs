//! Files that the player downloads in a browser, from any website.

use std::{
    collections::HashSet,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Arc,
};

use directories::UserDirs;
use zip::ZipArchive;

use super::encoded;
use crate::{Forb, ForbError, ForbResult, ProjectKind, content::FileKind};

const CURSEFORGE: &str = "https://www.curseforge.com/minecraft/search";

/// Notices what arrives in the Downloads folder.
#[derive(Debug, Clone)]
pub struct NewDownloads {
    folder: PathBuf,
    /// What was there before.
    before: Arc<HashSet<PathBuf>>,
}

/// A new file that a game can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDownload {
    pub path: PathBuf,
    pub kind: FileKind,
}

/// The address of a search on CurseForge's website.
pub fn curseforge_search(kind: ProjectKind, text: &str, version_id: Option<&str>) -> String {
    let class = match kind {
        ProjectKind::Mod => "mc-mods",
        ProjectKind::Modpack => "modpacks",
        ProjectKind::ResourcePack => "texture-packs",
        ProjectKind::Shader => "shaders",
        ProjectKind::DataPack => "data-packs",
    };
    let mut address = format!("{CURSEFORGE}?class={class}");
    if !text.is_empty() {
        address.push_str(&format!("&search={}", encoded(text)));
    }
    if let Some(version) = version_id {
        address.push_str(&format!("&version={}", encoded(version)));
    }
    address
}

/// Everything in `folder`, blocking.
fn list(folder: &Path) -> ForbResult<Vec<PathBuf>> {
    let entries = fs::read_dir(folder)?;
    let paths = entries.map(|entry| entry.map(|it| it.path()));
    Ok(paths.collect::<Result<_, _>>()?)
}

/// What the file is, once the browser is done with it, blocking.
fn finished(path: &Path) -> Option<FileKind> {
    let name = path.extension()?.to_string_lossy().to_lowercase();
    if !["jar", "zip", "mrpack"].contains(&name.as_str()) || !path.is_file() {
        return None;
    }
    // The list of files is at the end of a zip.
    ZipArchive::new(File::open(path).ok()?).ok()?;
    FileKind::of(path)
}

/// Where browsers put files.
pub fn downloads_folder() -> ForbResult<PathBuf> {
    let dirs = UserDirs::new().ok_or(ForbError::NoHomeDir)?;
    // Some Linux systems don't say where it is.
    let usual = || dirs.home_dir().join("Downloads");
    Ok(dirs.download_dir().map_or_else(usual, Path::to_path_buf))
}

impl Forb {
    /// Starts to look at the Downloads folder for files that aren't there yet.
    pub async fn new_downloads(&self) -> ForbResult<NewDownloads> {
        NewDownloads::in_folder(downloads_folder()?).await
    }
}

impl NewDownloads {
    async fn in_folder(folder: PathBuf) -> ForbResult<Self> {
        blocking::unblock(move || {
            let before = Arc::new(list(&folder)?.into_iter().collect());
            Ok(Self { folder, before })
        })
        .await
    }

    /// Every file that arrived since the start, sorted by name.
    pub async fn look(&self) -> ForbResult<Vec<NewDownload>> {
        let Self { folder, before } = self.clone();
        blocking::unblock(move || {
            let mut paths = list(&folder)?;
            paths.retain(|it| !before.contains(it));
            paths.sort();
            let found = paths.into_iter().filter_map(|path| {
                let kind = finished(&path)?;
                Some(NewDownload { path, kind })
            });
            Ok(found.collect())
        })
        .await
    }
}

#[cfg(test)]
mod test_by_hand {
    use std::fs;

    use futures::executor::block_on;

    use super::{FileKind, NewDownloads, ProjectKind, curseforge_search};
    use crate::testing::zip;

    #[test]
    fn notices_what_is_new_and_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        zip(&path("old.jar"), &[("fabric.mod.json", "{}")]);
        let downloads = NewDownloads::in_folder(folder.path().to_path_buf());
        let downloads = block_on(downloads).unwrap();
        assert!(block_on(downloads.look()).unwrap().is_empty());

        // Firefox makes an empty file first, and others write to one with another name.
        fs::write(path("new.jar"), "").unwrap();
        fs::write(path("half.zip"), "PK").unwrap();
        zip(&path("b.jar.crdownload"), &[("fabric.mod.json", "{}")]);
        zip(&path("notes.zip"), &[("readme.txt", "hello")]);
        assert!(block_on(downloads.look()).unwrap().is_empty());

        zip(&path("new.jar"), &[("fabric.mod.json", "{}")]);
        zip(&path("look.zip"), &[("shaders/a.fsh", "")]);
        let found: Vec<_> = block_on(downloads.look())
            .unwrap()
            .iter()
            .map(|it| (it.path.clone(), it.kind))
            .collect();
        let expected = [
            (path("look.zip"), FileKind::Shader),
            (path("new.jar"), FileKind::Mod),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn searches_for_what_the_player_typed() {
        let address = curseforge_search(ProjectKind::Mod, "a&b c", Some("26.1.2"));
        assert_eq!(
            address,
            "https://www.curseforge.com/minecraft/search?class=mc-mods&search=a%26b%20c&version=26.1.2"
        );
        let address = curseforge_search(ProjectKind::Modpack, "", None);
        assert_eq!(
            address,
            "https://www.curseforge.com/minecraft/search?class=modpacks"
        );
    }
}
