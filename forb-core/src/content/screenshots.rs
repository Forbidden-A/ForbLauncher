//! Screenshots: listing, sorting, renaming, sharing and deleting them.

use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
};
use tracing::info;

use super::{Screenshot, entries};
use crate::{
    Forb, ForbError, ForbResult, InstanceId, Scenery, http::ApiBody, trash::move_to_trash,
};

/// The address of a site that keeps pictures for everyone who has their link.
const UPLOAD: &str = "https://catbox.moe/user/api.php";

/// How the screenshots are sorted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScreenshotSort {
    #[default]
    Newest,
    Oldest,
    Name,
}

impl ScreenshotSort {
    pub const ALL: [Self; 3] = [Self::Newest, Self::Oldest, Self::Name];

    /// Its name in the settings file.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Oldest => "oldest",
            Self::Name => "name",
        }
    }

    /// The one that the settings file calls `name`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|it| it.name() == name)
    }
}

/// The places in `all` of the screenshots that `shows` allows, in groups of the same instance or
/// in a single one.
pub fn arrange_screenshots(
    all: &[(InstanceId, Screenshot)],
    sort: ScreenshotSort,
    is_grouped: bool,
    shows: impl Fn(&InstanceId, &Screenshot) -> bool,
) -> Vec<Vec<usize>> {
    let mut shown: Vec<_> = (0..all.len())
        .filter(|it| shows(&all[*it].0, &all[*it].1))
        .collect();
    let taken_at = |it: &usize| all[*it].1.taken_at;
    match sort {
        ScreenshotSort::Newest => shown.sort_by_key(|it| Reverse(taken_at(it))),
        ScreenshotSort::Oldest => shown.sort_by_key(taken_at),
        ScreenshotSort::Name => shown.sort_by_cached_key(|index| {
            let name = all[*index].1.path.file_name().unwrap_or_default();
            name.to_string_lossy().to_lowercase()
        }),
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for index in shown {
        let fitting = groups
            .iter_mut()
            .find(|it| !is_grouped || all[it[0]].0 == all[index].0);
        match fitting {
            Some(group) => group.push(index),
            None => groups.push(vec![index]),
        }
    }
    groups
}

/// The screenshots in a `minecraft` folder, newest first, blocking.
pub(crate) fn list(minecraft: &Path) -> ForbResult<Vec<Screenshot>> {
    let mut screenshots = Vec::new();
    for (path, name) in entries(&minecraft.join("screenshots"))? {
        if name.ends_with(".png") {
            // Links can point to nothing.
            if let Ok(metadata) = fs::metadata(&path) {
                let taken_at = metadata.modified()?;
                screenshots.push(Screenshot { path, taken_at });
            }
        }
    }

    screenshots.sort_by_key(|it| Reverse(it.taken_at));
    Ok(screenshots)
}

impl Forb {
    /// The screenshots of every instance, newest first.
    pub async fn all_screenshots(&self) -> ForbResult<Vec<(InstanceId, Screenshot)>> {
        let mut folders = Vec::new();
        for instance in self.instances().instances {
            let folder = instance.minecraft_folder();
            folders.push((instance.id, folder));
        }
        blocking::unblock(move || {
            let mut all = Vec::new();
            for (id, minecraft) in folders {
                let screenshots = list(&minecraft)?.into_iter();
                all.extend(screenshots.map(|it| (id.clone(), it)));
            }
            all.sort_by_key(|(_, it)| Reverse(it.taken_at));
            Ok(all)
        })
        .await
    }

    /// Gives a screenshot another name, which comes without its ending, returning where it is now.
    pub async fn rename_screenshot(&self, path: &Path, name: &str) -> ForbResult<PathBuf> {
        let name = name.trim();
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
            return Err(ForbError::UnsafePath(name.into()));
        }
        let new_name = format!("{name}.png");
        let to = path.with_file_name(&new_name);
        let from = path.to_path_buf();
        let renamed = blocking::unblock(move || {
            // "A.png" is the same file as "a.png" on most Macs.
            let is_same = fs::canonicalize(&to).ok() == fs::canonicalize(&from).ok();
            if to.exists() && !is_same {
                return Err(ForbError::NameTaken(to.display().to_string()));
            }
            fs::rename(&from, &to)?;
            info!("renamed '{}' to '{}'", from.display(), to.display());
            Ok(to)
        })
        .await?;

        // An instance's window can show it by its name.
        let old_name = path.file_name().unwrap_or_default().to_string_lossy();
        let old_scenery = Scenery::Screenshot(old_name.into_owned());
        for instance in self.instances().instances {
            if instance.scenery == old_scenery && path.starts_with(instance.minecraft_folder()) {
                let scenery = Scenery::Screenshot(new_name.clone());
                self.set_scenery(&instance.id, &scenery).await?;
            }
        }
        Ok(renamed)
    }

    /// Moves screenshots to the OS's Trash.
    pub async fn delete_screenshots(&self, paths: Vec<PathBuf>) -> ForbResult<()> {
        blocking::unblock(move || {
            for path in paths {
                move_to_trash(&path)?;
                info!("moved '{}' to the Trash", path.display());
            }
            Ok(())
        })
        .await
    }

    /// Uploads a screenshot to catbox.moe, returning an address that everyone can open.
    pub async fn upload_screenshot(&self, path: &Path) -> ForbResult<String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let picture = async_fs::read(path).await?;
        let body = ApiBody::FormWithPng {
            fields: vec![("reqtype", "fileupload".into())],
            png: ("fileToUpload", name.into_owned(), picture),
        };
        let answer = self.inner.network.ask(UPLOAD, body).await?;
        let address = answer.trim();
        if address.starts_with("https://") {
            info!("uploaded '{}'", path.display());
            Ok(address.to_owned())
        } else {
            Err(ForbError::UploadRefused(address.to_owned()))
        }
    }
}

#[cfg(test)]
mod test_screenshots {
    use std::{
        fs,
        path::Path,
        time::{Duration, SystemTime},
    };

    use futures::executor::block_on;

    use super::{Screenshot, ScreenshotSort, arrange_screenshots};
    use crate::{
        ForbError, InstanceId,
        testing::{add, forb},
    };

    #[test]
    fn renames_and_deletes() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            fs::create_dir(to.join("screenshots"))?;
            fs::write(to.join("screenshots/a.png"), "a")?;
            Ok(fs::write(to.join("screenshots/b.png"), "b")?)
        });
        let folder = mine.minecraft_folder().join("screenshots");
        let (a, b) = (folder.join("a.png"), folder.join("b.png"));
        for name in ["", "x/y", "../x", ".hidden", "a:b"] {
            let error = block_on(forb.rename_screenshot(&a, name));
            assert!(matches!(error, Err(ForbError::UnsafePath(_))), "{name}");
        }
        let error = block_on(forb.rename_screenshot(&a, "b"));
        assert!(matches!(error, Err(ForbError::NameTaken(_))));
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");

        let sunset = block_on(forb.rename_screenshot(&a, " Sunset ")).unwrap();
        assert_eq!(sunset, folder.join("Sunset.png"));
        block_on(forb.delete_screenshots(vec![b])).unwrap();
        let left = block_on(forb.all_screenshots()).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!((&left[0].0, &left[0].1.path), (&mine.id, &sunset));
    }

    #[test]
    fn arranges_what_is_shown() {
        let (a, b) = (InstanceId::random(), InstanceId::random());
        let shot = |id: &InstanceId, name: &str, taken: u64| {
            let screenshot = Screenshot {
                path: Path::new("/shots").join(name),
                taken_at: SystemTime::UNIX_EPOCH + Duration::from_secs(taken),
            };
            (id.clone(), screenshot)
        };
        let all = [
            shot(&a, "c.png", 4),
            shot(&b, "A.png", 3),
            shot(&a, "b.png", 2),
            shot(&b, "d.png", 1),
        ];
        let arrange = |sort, is_grouped| arrange_screenshots(&all, sort, is_grouped, |_, _| true);
        assert_eq!(arrange(ScreenshotSort::Newest, false), [[0, 1, 2, 3]]);
        assert_eq!(arrange(ScreenshotSort::Name, false), [[1, 2, 0, 3]]);
        assert_eq!(arrange(ScreenshotSort::Oldest, true), [[3, 1], [2, 0]]);
        let only_b = |id: &InstanceId, _: &Screenshot| *id == b;
        let found = arrange_screenshots(&all, ScreenshotSort::Newest, true, only_b);
        assert_eq!(found, [[1, 3]]);
        let nothing = arrange_screenshots(&all, ScreenshotSort::Newest, false, |_, _| false);
        assert!(nothing.is_empty());
    }
}
