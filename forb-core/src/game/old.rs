//! What versions before 1.13 need in addition.

use std::{
    fs::{self},
    path::{Path, PathBuf},
};

use crate::{
    Dir, ForbResult,
    archive::unzip_some,
    dir::ensure_is_relative,
    game::GameFolder,
    mojang::models::{Argument, Arguments, AssetObjects, VersionJson},
    write::create_link,
};

/// Assets that the game looks for by their names.
#[derive(Debug, Clone)]
pub(crate) struct NamedAssets {
    /// Their names, and where they are.
    files: Vec<(String, PathBuf)>,
    /// Whether the game looks for them in its own folder.
    in_game: bool,
}

impl NamedAssets {
    /// The assets that need their names, or `None` for versions that use the index.
    pub(crate) fn new(assets: &AssetObjects, dir: &Dir) -> Option<Self> {
        if !assets.by_name && !assets.map_to_resources {
            return None;
        }

        let files = assets
            .objects
            .iter()
            .map(|(name, object)| (name.clone(), dir.asset_object(&object.hash)));
        Some(Self {
            files: files.collect(),
            in_game: assets.map_to_resources,
        })
    }

    /// Links every asset into the instance, blocking.
    pub(super) fn put_into(&self, folder: &GameFolder) -> ForbResult<()> {
        let root = if self.in_game {
            folder.minecraft().join("resources")
        } else {
            folder.named_assets()
        };
        for (name, object) in &self.files {
            ensure_is_relative(name)?;
            let path = root.join(name);
            if fs::symlink_metadata(&path).is_ok() {
                continue;
            }
            fs::create_dir_all(path.parent().unwrap_or(&root))?;
            create_link(object, &path)?;
        }
        Ok(())
    }
}

/// A jar with libraries for the system, which old versions need unpacked.
#[derive(Debug, Clone)]
pub(crate) struct NativesJar {
    pub(crate) path: PathBuf,
    /// How the names of files start that stay in the jar.
    pub(crate) skipped: Vec<String>,
}

/// Unpacks jars with natives to `to`, blocking.
pub(super) fn unpack_natives(jars: &[NativesJar], to: &Path) -> ForbResult<()> {
    for jar in jars {
        let is_wanted = |name: &&str| !jar.skipped.iter().any(|it| name.starts_with(it));
        unzip_some(&jar.path, to, |name| Some(name).filter(is_wanted))?;
    }
    Ok(())
}

/// The arguments of a version that lists them as one text.
pub(super) fn arguments(version: &VersionJson) -> Option<Arguments> {
    let game = version.minecraft_arguments.as_ref()?;
    let plain = |text: &str| Argument::Plain(text.to_owned());
    let jvm = [
        "-Djava.library.path=${natives_directory}",
        "-Dminecraft.launcher.brand=${launcher_name}",
        "-Dminecraft.launcher.version=${launcher_version}",
        "-cp",
        "${classpath}",
    ];
    Some(Arguments {
        game: game.split_whitespace().map(plain).collect(),
        jvm: jvm.map(plain).into(),
        default_user_jvm: Vec::new(),
    })
}

#[cfg(all(test, unix))]
mod test_old {
    use std::{fs, path::Path};

    use super::{NamedAssets, NativesJar, unpack_natives};
    use crate::{ForbError, game::GameFolder, testing::zip};

    #[test]
    fn unpacks_only_the_natives() {
        let root = tempfile::tempdir().unwrap();
        let (jar, to) = (root.path().join("a.jar"), root.path().join("to"));
        zip(&jar, &[("META-INF/a.SF", ""), ("liblwjgl.dylib", "native")]);
        let jars = [NativesJar {
            path: jar.clone(),
            skipped: vec!["META-INF/".to_owned()],
        }];
        unpack_natives(&jars, &to).unwrap();
        assert_eq!(fs::read_dir(&to).unwrap().count(), 1);
        assert!(to.join("liblwjgl.dylib").is_file());

        zip(&jar, &[("../outside.dylib", "")]);
        let error = unpack_natives(&jars, &to);
        assert!(matches!(error, Err(ForbError::UnsafePath(_))));
        assert!(!root.path().join("outside.dylib").exists());
    }

    #[test]
    fn links_assets_by_their_names() {
        let root = tempfile::tempdir().unwrap();
        let folder = GameFolder::new(root.path().join("instance"));
        let object = root.path().join("object");
        fs::write(&object, "sound").unwrap();
        for in_game in [false, true] {
            let assets = NamedAssets {
                files: vec![("sound/step.ogg".into(), object.clone())],
                in_game,
            };
            assets.put_into(&folder).unwrap();
            // Once more, for the next start.
            assets.put_into(&folder).unwrap();
        }
        let read = |folder: &Path| fs::read_to_string(folder.join("sound/step.ogg")).unwrap();
        assert_eq!(read(&folder.named_assets()), "sound");
        assert_eq!(read(&folder.minecraft().join("resources")), "sound");
    }
}
