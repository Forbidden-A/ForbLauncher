//! The folder of a game that another account plays next to the instance's own one.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tracing::warn;

use super::GameFolder;
use crate::{
    ForbResult,
    if_there::IfThere,
    options::OPTIONS,
    walk::copy_missing,
    write::{create_link, remove_link},
};

/// Folders that both games use, which they always have.
const SHARED: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];
/// Others that some modpacks bring, and that have to fit the mods.
const SHARED_IF_THERE: [&str; 5] = [
    "defaultconfigs",
    "kubejs",
    "resources",
    "scripts",
    "texturepacks",
];
/// What the new game starts with, and changes for itself after that.
const OWN: [&str; 4] = [
    OPTIONS,
    "optionsof.txt",
    "optionsshaders.txt",
    "servers.dat",
];
/// The settings of mods, where each file is only copied if it isn't there yet.
const CONFIG: &str = "config";

/// Gives `own` the mods and packs of `main`, and a copy of its options at the first start,
/// returning the shared folders, blocking.
///
/// A game can have replaced something in `main` with a link to files that aren't its
/// business, so links only count if they lead to `main` itself or into `presets`.
pub(super) fn fill(
    main: &GameFolder,
    own: &GameFolder,
    presets: &Path,
) -> ForbResult<Vec<PathBuf>> {
    let (main, own) = (main.minecraft(), own.minecraft());
    fs::create_dir_all(&main)?;
    for name in SHARED {
        fs::create_dir_all(main.join(name))?;
    }
    let trusted: Vec<_> = [&main, presets]
        .into_iter()
        .filter_map(|it| fs::canonicalize(it).ok())
        .collect();
    let is_trusted = |path: &Path| trusted.iter().any(|it| path.starts_with(it));

    let mut shared = Vec::new();
    for name in SHARED.into_iter().chain(SHARED_IF_THERE) {
        let Some(folder) = fs::canonicalize(main.join(name)).if_there()? else {
            continue;
        };
        if link(&folder, &own.join(name))? && is_trusted(&folder) {
            shared.push(folder);
        }
    }

    for name in OWN {
        let (from, to) = (main.join(name), own.join(name));
        let is_file = fs::symlink_metadata(&from).is_ok_and(|it| it.is_file());
        if is_file && fs::symlink_metadata(&to).if_there()?.is_none() {
            fs::copy(from, to)?;
        }
    }
    let config = fs::canonicalize(main.join(CONFIG)).if_there()?;
    if let Some(config) = config.filter(|it| it.is_dir() && is_trusted(it)) {
        copy_missing(&config, &own.join(CONFIG))?;
    }
    Ok(shared)
}

/// Makes `path` a link to `folder`, and returns whether it is one, blocking.
fn link(folder: &Path, path: &Path) -> ForbResult<bool> {
    match fs::symlink_metadata(path).if_there()? {
        Some(metadata) if metadata.is_symlink() => remove_link(path)?,
        // A mod can have made it before the instance had one.
        Some(_) if fs::remove_dir(path).is_err() => {
            warn!("'{}' has files of its own", path.display());
            return Ok(false);
        }
        _ => {}
    }
    create_link(folder, path)?;
    Ok(true)
}

#[cfg(all(test, unix))]
mod test_beside {
    use std::{
        collections::BTreeMap,
        fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
    };

    use futures::executor::block_on;

    use super::fill;
    use crate::{
        AccountId, ForbError, GameSettings, sandbox,
        testing::{add, forb},
    };

    fn account() -> AccountId {
        AccountId::from_text("0123456789abcdef0123456789abcdef".into()).unwrap()
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn has_the_same_mods_and_its_own_options() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            for folder in ["mods", "saves/world", "config/deep", "kubejs"] {
                fs::create_dir_all(to.join(folder))?;
            }
            for (file, text) in [
                ("mods/a.jar", "mod"),
                ("options.txt", "fov:1\n"),
                ("config/deep/a.toml", "a"),
                ("kubejs/script.js", "script"),
            ] {
                fs::write(to.join(file), text)?;
            }
            Ok(())
        });
        let (main, own) = (
            mine.game_folder(),
            mine.game_folder().of_account(&account()),
        );
        fs::create_dir_all(own.minecraft()).unwrap();
        let presets = forb.inner.dir.presets();
        let shared = fill(&main, &own, &presets).unwrap();
        assert_eq!(shared.len(), 4);

        let (main, own) = (main.minecraft(), own.minecraft());
        assert_eq!(read(own.join("mods/a.jar")), "mod");
        assert_eq!(read(own.join("kubejs/script.js")), "script");
        assert_eq!(read(own.join("config/deep/a.toml")), "a");
        assert!(!own.join("saves").exists());

        // What the player changes in one game stays there, but mods are for both.
        fs::write(own.join("options.txt"), "fov:2\n").unwrap();
        fs::write(own.join("config/deep/a.toml"), "own").unwrap();
        fs::write(main.join("config/new.toml"), "new").unwrap();
        fs::write(main.join("mods/b.jar"), "other").unwrap();
        fill(
            &mine.game_folder(),
            &mine.game_folder().of_account(&account()),
            &presets,
        )
        .unwrap();
        assert_eq!(read(own.join("options.txt")), "fov:2\n");
        assert_eq!(read(main.join("options.txt")), "fov:1\n");
        assert_eq!(read(own.join("config/deep/a.toml")), "own");
        assert_eq!(read(own.join("config/new.toml")), "new");
        assert_eq!(read(own.join("mods/b.jar")), "other");
    }

    /// A mod could do that where the sandbox lets it.
    #[test]
    fn planted_links_open_nothing() {
        let (root, forb) = forb();
        let secret = root.path().join("secret");
        fs::create_dir(&secret).unwrap();
        fs::write(secret.join("key"), "key").unwrap();
        let mine = add(&forb, "Mine", {
            let secret = secret.clone();
            move |to| {
                symlink(&secret, to.join("mods"))?;
                symlink(&secret, to.join("config"))?;
                Ok(symlink(secret.join("key"), to.join("options.txt"))?)
            }
        });
        let own = mine.game_folder().of_account(&account());
        fs::create_dir_all(own.minecraft()).unwrap();
        let shared = fill(&mine.game_folder(), &own, &forb.inner.dir.presets()).unwrap();
        let secret = fs::canonicalize(secret).unwrap();
        assert!(!shared.is_empty() && !shared.contains(&secret));
        assert!(!own.minecraft().join("config").exists());
        assert!(!own.minecraft().join("options.txt").exists());
    }

    #[test]
    fn a_game_next_to_it_keeps_the_instance() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        let own = mine.game_folder().of_account(&account());
        fs::create_dir_all(own.root()).unwrap();
        let lock = own.lock().unwrap();
        // The instance's own game can still start.
        mine.game_folder().lock().unwrap().unlock().unwrap();
        let deleted = block_on(forb.delete_instance(&mine.id));
        assert!(matches!(&deleted, Err(ForbError::InstanceInUse(name)) if *name == mine.folder));
        lock.unlock().unwrap();
        mine.game_folder().while_unused(|| Ok(())).unwrap();
        // Nothing keeps a lock that nobody needs anymore.
        own.lock().unwrap();
    }

    #[test]
    fn its_sandbox_reaches_the_mods_but_not_the_worlds() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |to| {
            fs::create_dir_all(to.join("mods"))?;
            fs::create_dir_all(to.join("saves"))?;
            fs::write(to.join("saves/world"), "world")?;
            Ok(fs::write(to.join("mods/a.jar"), "mod")?)
        });
        let own = mine.game_folder().of_account(&account());
        for folder in [own.minecraft(), own.home(), own.natives(), own.skins()] {
            fs::create_dir_all(folder).unwrap();
        }
        let shared = fill(&mine.game_folder(), &own, &forb.inner.dir.presets()).unwrap();
        let id = mine.id.beside(&account());
        assert_ne!(id, mine.id);
        let java = Path::new("/not/there/bin/java");
        let settings = GameSettings::default();
        let made = block_on(forb.sandbox(&id, &own, &settings, java, shared)).unwrap();
        let can = |script: &str| {
            let shell = Path::new("/bin/sh");
            let mut command = sandbox::command(made.as_ref(), shell, &BTreeMap::new()).unwrap();
            command.args(["-c", script]).current_dir(own.minecraft());
            block_on(command.output()).unwrap().status.success()
        };
        assert!(can("cat mods/a.jar && echo x > own"));
        let world = mine.minecraft_folder().join("saves/world");
        assert!(!can(&format!("cat '{}'", world.display())));
        sandbox::forget(&id, &own).unwrap();
    }
}
