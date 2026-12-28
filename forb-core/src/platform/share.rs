//! Resource packs and shaders of one instance for others.

use std::{fs, path::Path};

use tracing::info;

use super::{InstalledProject, install::load, record::ContentRecord};
use crate::{
    Forb, ForbError, ForbResult, InstanceId,
    content::{free_path, off_path, zips},
    counted::counted,
    dir::inside,
    download::sha1_of,
    platform::copy_safe,
    walk::copy_missing,
};

/// The folders whose files work in any instance.
const FOLDERS: [&str; 2] = ["resourcepacks/", "shaderpacks/"];

/// Whether an instance with the folder `minecraft` has the pack that `file` is, which comes
/// from `origin` and is at `path` in its own instance, blocking.
fn has(
    minecraft: &Path,
    record: &ContentRecord,
    path: &str,
    file: &Path,
    origin: Option<&InstalledProject>,
) -> ForbResult<bool> {
    if origin.is_some_and(|it| record.has(&it.project)) {
        return Ok(true);
    }
    if file.is_dir() {
        return Ok([path, &off_path(path)]
            .iter()
            .any(|it| minecraft.join(it).is_dir()));
    }
    // It can have another name there if that was taken.
    let folder = path.split('/').next().unwrap_or_default();
    let length = fs::metadata(file)?.len();
    let mut hash = None;
    for own in zips(&minecraft.join(folder))? {
        if fs::metadata(&own.path)?.len() != length {
            continue;
        }
        let hash = match &hash {
            Some(hash) => hash,
            None => hash.insert(sha1_of(file)?),
        };
        if *hash == sha1_of(&own.path)? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Forb {
    /// Those of `others` that have every pack at `paths` in the `minecraft` folder of the
    /// instance `id`.
    pub async fn instances_with(
        &self,
        id: &InstanceId,
        paths: &[String],
        others: &[InstanceId],
    ) -> ForbResult<Vec<InstanceId>> {
        let own = self.find_instance(id).await?.game_folder();
        let mut found = Vec::new();
        for other in others {
            let folder = self.find_instance(other).await?.game_folder();
            let (own, paths) = (own.clone(), paths.to_vec());
            let has_all = blocking::unblock(move || {
                let (known, record) = (load(&own), load(&folder));
                for path in &paths {
                    let file = file_of(&own.minecraft(), path)?;
                    let origin = known.files.get(path);
                    if !has(&folder.minecraft(), &record, path, &file, origin)? {
                        return Ok(false);
                    }
                }
                ForbResult::Ok(true)
            });
            if has_all.await? {
                found.push(other.clone());
            }
        }
        Ok(found)
    }

    /// Gives `others` the packs at `paths` in the `minecraft` folder of the instance `id`,
    /// unless they have them. On most disks of Macs, that takes no space.
    ///
    /// They aren't links, since a game could change what others use through one.
    pub async fn give_packs(
        &self,
        id: &InstanceId,
        paths: &[String],
        others: &[InstanceId],
    ) -> ForbResult<()> {
        let own = self.find_instance(id).await?.game_folder();
        for other in others {
            let folder = self.find_instance(other).await?.game_folder();
            self.ensure_no_search(&folder).await?;
            let (own, paths) = (own.clone(), paths.to_vec());
            self.change_record(&folder, move |_, folder, record| {
                let (known, minecraft) = (load(&own), folder.minecraft());
                for path in &paths {
                    let file = file_of(&own.minecraft(), path)?;
                    let origin = known.files.get(path);
                    if has(&minecraft, record, path, &file, origin)? {
                        continue;
                    }
                    let mut dest = inside(&minecraft, path)?;
                    if dest.exists() || inside(&minecraft, &off_path(path))?.exists() {
                        dest = free_path(&dest)?;
                    }
                    if file.is_dir() {
                        copy_missing(&file, &dest)?;
                    } else {
                        copy_safe(&file, &dest)?;
                    }
                    let name = dest.file_name().unwrap_or_default().to_string_lossy();
                    let folder = path.split('/').next().unwrap_or_default();
                    let new = format!("{folder}/{name}");
                    // What the player set in a shader.
                    let settings = inside(&own.minecraft(), &format!("{path}.txt"))?;
                    let is_file = fs::symlink_metadata(&settings).is_ok_and(|it| it.is_file());
                    if is_file {
                        copy_safe(&settings, &inside(&minecraft, &format!("{new}.txt"))?)?;
                    }
                    if let Some(origin) = origin {
                        record.files.insert(new, origin.clone());
                    }
                }
                Ok(())
            })
            .await?;
        }
        info!(
            "gave {} of '{id}' to {}",
            counted(paths.len(), "pack"),
            counted(others.len(), "instance")
        );
        Ok(())
    }
}

/// The pack at `path`, whether or not it's switched on, blocking.
fn file_of(minecraft: &Path, path: &str) -> ForbResult<std::path::PathBuf> {
    let unsafe_path = || ForbError::UnsafePath(path.into());
    if !FOLDERS.iter().any(|it| path.starts_with(it)) {
        return Err(unsafe_path());
    }
    let mut file = inside(minecraft, path)?;
    if !file.exists() {
        file = inside(minecraft, &off_path(path))?;
    }
    // A game can have made a link to something that it can't read itself.
    if fs::symlink_metadata(&file)?.is_symlink() {
        return Err(unsafe_path());
    }
    Ok(file)
}

#[cfg(test)]
mod test_share {
    use std::{collections::BTreeMap, fs, slice};

    use futures::executor::block_on;

    use crate::{
        ForbError, InstalledProject, Platform,
        platform::record::ContentRecord,
        testing::{add, forb},
    };

    #[test]
    fn gives_packs_to_others_once() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            for folder in ["resourcepacks/Open/assets", "shaderpacks"] {
                fs::create_dir_all(to.join(folder))?;
            }
            fs::write(to.join("resourcepacks/a.zip.disabled"), "a")?;
            fs::write(to.join("resourcepacks/Open/assets/x"), "x")?;
            fs::write(to.join("shaderpacks/s.zip"), "s")?;
            Ok(fs::write(to.join("shaderpacks/s.zip.txt"), "shadows=no")?)
        });
        let origin = InstalledProject {
            platform: Platform::Modrinth,
            project: "shader".into(),
            version: "1".into(),
        };
        let record = ContentRecord {
            files: BTreeMap::from([("shaderpacks/s.zip".to_owned(), origin.clone())]),
            ..ContentRecord::default()
        };
        fs::write(mine.game_folder().content(), record.into_json().unwrap()).unwrap();
        // It has another pack with the same name.
        let other = add(&forb, "Other", |to| {
            fs::create_dir(to.join("resourcepacks"))?;
            Ok(fs::write(to.join("resourcepacks/a.zip"), "other")?)
        });

        let paths = [
            "resourcepacks/a.zip",
            "resourcepacks/Open",
            "shaderpacks/s.zip",
        ];
        let paths = paths.map(str::to_owned);
        let others = slice::from_ref(&other.id);
        let with = || block_on(forb.instances_with(&mine.id, &paths, others)).unwrap();
        assert!(with().is_empty());
        for _ in 0..2 {
            block_on(forb.give_packs(&mine.id, &paths, others)).unwrap();
            assert_eq!(with(), others);
        }

        let read = |path: &str| fs::read_to_string(other.minecraft_folder().join(path)).unwrap();
        assert_eq!(read("resourcepacks/a.zip"), "other");
        assert_eq!(read("resourcepacks/a-2.zip"), "a");
        assert_eq!(read("resourcepacks/Open/assets/x"), "x");
        assert_eq!(read("shaderpacks/s.zip.txt"), "shadows=no");
        let packs = fs::read_dir(other.minecraft_folder().join("resourcepacks"));
        assert_eq!(packs.unwrap().count(), 3);
        // So that updates find it there too.
        let files = block_on(forb.installed_files(&other.id)).unwrap();
        assert_eq!(files.get("shaderpacks/s.zip"), Some(&origin));

        // Changing one leaves the other alone.
        fs::write(other.minecraft_folder().join("shaderpacks/s.zip"), "new").unwrap();
        let own = mine.minecraft_folder().join("shaderpacks/s.zip");
        assert_eq!(fs::read_to_string(own).unwrap(), "s");
        for path in ["mods/a.jar", "resourcepacks/../options.txt"] {
            let given = block_on(forb.give_packs(&mine.id, &[path.into()], others));
            assert!(matches!(given, Err(ForbError::UnsafePath(_))), "{path}");
        }
    }
}
