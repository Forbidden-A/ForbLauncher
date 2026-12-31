//! Tests for reading what's in an instance.

use std::{
    fs,
    io::Write,
    time::{Duration, SystemTime},
};

use futures::executor::block_on;
use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{Forb, GameSettings, Instance, testing::forb};

fn setup() -> (TempDir, Forb, Instance) {
    let (root, forb) = forb();
    let settings = GameSettings::default();
    let new = forb.add_filled_instance("a", "1.21.1", None, &settings, |folder| {
        let to = &folder.minecraft();
        fs::create_dir_all(to.join("mods/.index"))?;
        fs::create_dir_all(to.join("saves/Old/data"))?;
        fs::create_dir_all(to.join("saves/New"))?;
        fs::create_dir_all(to.join("saves/no world"))?;
        fs::create_dir_all(to.join("screenshots"))?;
        for file in [
            "mods/zoom.jar",
            "mods/Sodium.jar.disabled",
            "mods/readme.txt",
            "saves/Old/level.dat",
            "saves/New/level.dat",
            "screenshots/1.png",
            "screenshots/debug.txt",
        ] {
            fs::write(to.join(file), "x")?;
        }
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(to.join("saves/Old/level.dat"))?
            .set_modified(hour_ago)?;
        Ok(())
    });
    let instance = block_on(new).unwrap();
    (root, forb, instance)
}

#[test]
fn finds_everything() {
    let (_root, forb, instance) = setup();
    let content = block_on(forb.instance_content(&instance.id)).unwrap();
    let mods: Vec<_> = content
        .mods
        .iter()
        .map(|it| (it.name.as_str(), it.on))
        .collect();
    assert_eq!(mods, [("Sodium", false), ("zoom", true)]);
    let worlds: Vec<_> = content.worlds.iter().map(|it| it.folder.as_str()).collect();
    assert_eq!(worlds, ["New", "Old"]);
    assert_eq!(content.screenshots.len(), 1);
}

#[test]
fn reads_icons() {
    let (_root, forb, instance) = setup();
    let mods = instance.minecraft_folder().join("mods");
    let mut jar = ZipWriter::new(fs::File::create(mods.join("a.jar.disabled")).unwrap());
    for (name, text) in [
        ("fabric.mod.json", r#"{"id":"a","icon":"./assets/a.png"}"#),
        ("assets/a.png", "picture"),
    ] {
        let options = SimpleFileOptions::default();
        jar.start_file(name, options).unwrap();
        jar.write_all(text.as_bytes()).unwrap();
    }
    jar.finish().unwrap();

    let files = ["a.jar", "zoom.jar", "gone.jar"].map(Into::into).to_vec();
    let icons = block_on(forb.mod_icons(&instance.id, files)).unwrap();
    assert_eq!(icons, [("a.jar".into(), b"picture".to_vec())].into());
}

#[test]
fn groups_mods() {
    let (_root, forb, instance) = setup();
    let groups = || {
        let content = block_on(forb.instance_content(&instance.id)).unwrap();
        let groups = content.mods.into_iter().map(|it| it.group);
        groups.collect::<Vec<_>>()
    };
    let both = ["mods/zoom.jar", "mods/Sodium.jar"].map(String::from);
    let group = |paths: &[String], group| {
        block_on(forb.group_mods(&instance.id, paths.to_vec(), group)).unwrap();
    };
    group(&both, Some("Faster"));
    assert_eq!(groups(), vec![Some("Faster".to_owned()); 2]);
    group(&both[..1], None);
    assert_eq!(groups(), [Some("Faster".into()), None]);
    assert!(block_on(forb.group_mods(&instance.id, both.to_vec(), Some(" "))).is_err());
}

#[test]
fn switches_mods() {
    let (_root, forb, instance) = setup();
    let on = |file: &str| {
        let content = block_on(forb.instance_content(&instance.id)).unwrap();
        content.mods.iter().find(|it| it.file == file).unwrap().on
    };
    block_on(forb.switch_file(&instance.id, "mods/Sodium.jar", true)).unwrap();
    block_on(forb.switch_file(&instance.id, "mods/zoom.jar", false)).unwrap();
    // Doing it twice changes nothing.
    block_on(forb.switch_file(&instance.id, "mods/zoom.jar", false)).unwrap();
    assert!(on("Sodium.jar"));
    assert!(!on("zoom.jar"));

    for file in ["../saves", ".index", "missing.jar"] {
        assert!(block_on(forb.switch_file(&instance.id, file, false)).is_err());
    }
}
