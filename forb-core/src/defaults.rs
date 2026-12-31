//! Files that every new instance gets, like the player's options and keys.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tracing::info;

use crate::{
    Dir, Forb, ForbError, ForbResult, InstanceId, game::copy_with_links, if_there::IfThere,
    opinions::is_at_least, options::OPTIONS, sharing::merged, trash::move_to_trash, write::replace,
};

/// The options of OptiFine, which has its own file.
const OPTIFINE: &str = "optionsof.txt";

/// Copies what every new instance gets into a `minecraft` folder, where a modpack's files
/// stay except for its options, blocking.
pub(crate) fn apply(dir: &Dir, minecraft: &Path, version_id: &str) -> ForbResult<()> {
    let Some(entries) = fs::read_dir(dir.defaults()).if_there()? else {
        return Ok(());
    };
    fs::create_dir_all(minecraft)?;
    for entry in entries {
        let entry = entry?;
        let (from, to) = (entry.path(), minecraft.join(entry.file_name()));
        if entry.file_name() == OPTIONS {
            // Older versions have other names for every key.
            if is_at_least(version_id, 1, 13) {
                let new = fs::read_to_string(from)?;
                let text = match fs::read_to_string(&to).if_there()? {
                    Some(old) => merged(&old, &new),
                    None => new,
                };
                replace(&to, text.as_bytes())?;
            }
            continue;
        }

        // Finder leaves hidden files everywhere.
        let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
        if to.exists() || is_hidden {
            continue;
        }
        if from.is_dir() {
            copy_with_links(&from, &to)?;
        } else {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}

impl Forb {
    /// The folder with what every new instance gets, which may not exist.
    pub fn defaults_folder(&self) -> PathBuf {
        self.inner.dir.defaults()
    }

    /// Gives new instances the options and keys that this one has now.
    pub async fn use_options_for_new(&self, id: &InstanceId) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let minecraft = instance.minecraft_folder();
        let defaults = self.inner.dir.defaults();
        blocking::unblock(move || {
            let options = fs::read_to_string(minecraft.join(OPTIONS))
                .if_there()?
                .ok_or(ForbError::NoOptions)?;
            // The version tells Minecraft how to read the rest.
            let version = options
                .lines()
                .find(|it| it.starts_with("version:"))
                .map(|it| format!("{it}\n"))
                .unwrap_or_default();
            fs::create_dir_all(&defaults)?;
            let text = version + &merged("", &options);
            replace(&defaults.join(OPTIONS), text.as_bytes())?;
            if minecraft.join(OPTIFINE).is_file() {
                fs::copy(minecraft.join(OPTIFINE), defaults.join(OPTIFINE))?;
            }
            ForbResult::Ok(())
        })
        .await?;
        info!("new instances get the options of '{}'", instance.name);
        Ok(())
    }

    /// Whether new instances get something.
    pub async fn has_defaults(&self) -> bool {
        let defaults = self.inner.dir.defaults();
        blocking::unblock(move || {
            fs::read_dir(defaults)
                .into_iter()
                .flatten()
                .flatten()
                .any(|it| !it.file_name().to_string_lossy().starts_with('.'))
        })
        .await
    }

    /// Lets new instances start with nothing again.
    pub async fn remove_defaults(&self) -> ForbResult<()> {
        let defaults = self.inner.dir.defaults();
        blocking::unblock(move || move_to_trash(&defaults).map(drop)).await?;
        info!("new instances get the options of the game again");
        Ok(())
    }
}

#[cfg(test)]
mod test_defaults {
    use crate::testing::forb;
    use std::fs;

    use futures::executor::block_on;

    use super::apply;
    use crate::{ForbError, GameSettings};

    #[test]
    fn new_instances_get_the_options_of_another() {
        let (root, forb) = forb();
        let settings = GameSettings::default();
        let instance = forb.add_filled_instance("Mine", "26.1.2", None, &settings, |folder| {
            let to = &folder.minecraft();
            Ok(fs::create_dir(to)?)
        });
        let id = block_on(instance).unwrap().id;
        let error = block_on(forb.use_options_for_new(&id));
        assert!(matches!(error, Err(ForbError::NoOptions)));
        assert!(!block_on(forb.has_defaults()));

        let own = block_on(forb.find_instance(&id)).unwrap();
        let minecraft = own.minecraft_folder();
        let options =
            "version:4900\nfov:0.5\nresourcePacks:[\"mine\"]\nkey_key.jump:key.keyboard.j\n";
        fs::write(minecraft.join("options.txt"), options).unwrap();
        block_on(forb.use_options_for_new(&id)).unwrap();
        assert!(block_on(forb.has_defaults()));
        fs::create_dir(forb.defaults_folder().join("config")).unwrap();
        fs::write(forb.defaults_folder().join("config/a.json"), "mine").unwrap();

        let new = root.path().join("new");
        apply(&forb.inner.dir, &new, "26.4").unwrap();
        let read = |path: &str| fs::read_to_string(new.join(path)).unwrap();
        let expected = "version:4900\nfov:0.5\nkey_key.jump:key.keyboard.j\n";
        assert_eq!(read("options.txt"), expected);
        assert_eq!(read("config/a.json"), "mine");

        // A modpack's own files win, except for its options.
        fs::write(new.join("options.txt"), "version:1\nfov:0.1\nlang:de_de\n").unwrap();
        fs::write(new.join("config/a.json"), "pack").unwrap();
        apply(&forb.inner.dir, &new, "26.4").unwrap();
        let expected = "version:1\nfov:0.5\nlang:de_de\nkey_key.jump:key.keyboard.j\n";
        assert_eq!(read("options.txt"), expected);
        assert_eq!(read("config/a.json"), "pack");

        let old = root.path().join("old");
        apply(&forb.inner.dir, &old, "1.12.2").unwrap();
        assert!(!old.join("options.txt").exists());
    }
}
