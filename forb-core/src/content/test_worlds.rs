//! Tests for worlds and their backups.

use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};

use fastnbt::Value;
use futures::executor::block_on;
use tempfile::TempDir;

use super::{nbt, worlds};
use crate::{
    Forb, ForbError, GameMode, GameSettings, InstanceId, World, archive::unzip, testing::zip,
};

fn compound(values: &[(&str, Value)]) -> Value {
    let values = values
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()));
    Value::Compound(values.collect::<HashMap<_, _>>())
}

/// An instance with the world "Home" in the folder "a".
fn forb() -> (TempDir, Forb, InstanceId, PathBuf) {
    let (root, forb) = crate::testing::forb();
    let settings = GameSettings::default();
    let instance = forb.add_filled_instance("Mine", "26.4.1", None, &settings, |folder| {
        let to = &folder.minecraft();
        let world = to.join("saves/a");
        fs::create_dir_all(world.join("data/minecraft"))?;
        fs::create_dir_all(world.join("region"))?;
        fs::write(world.join("region/r.0.0.mca"), "blocks")?;
        fs::write(world.join("session.lock"), "lock")?;
        let data = compound(&[
            ("LevelName", Value::String("Home".into())),
            ("GameType", Value::Int(1)),
            ("Other", Value::Long(7)),
        ]);
        nbt::write(&world.join("level.dat"), &compound(&[("Data", data)]), true)?;
        let seed = compound(&[("data", compound(&[("seed", Value::Long(-42))]))]);
        let path = world.join("data/minecraft/world_gen_settings.dat");
        nbt::write(&path, &seed, true)
    });
    let instance = block_on(instance).unwrap();
    let minecraft = instance.minecraft_folder();
    (root, forb, instance.id, minecraft)
}

fn worlds_of(forb: &Forb, id: &InstanceId) -> Vec<World> {
    let mut worlds = block_on(forb.instance_content(id)).unwrap().worlds;
    worlds.sort_by_key(|it| it.name.clone());
    worlds
}

#[test]
fn reads_renames_and_copies() {
    let (_root, forb, id, minecraft) = forb();
    let world = &worlds_of(&forb, &id)[0];
    assert_eq!((&*world.name, &*world.folder), ("Home", "a"));
    assert_eq!(world.mode, Some(GameMode::Creative));
    assert_eq!(world.seed, Some(-42));

    block_on(forb.rename_world(&id, "a", "New home")).unwrap();
    block_on(forb.copy_world(&id, "a", "Copy")).unwrap();
    let worlds = worlds_of(&forb, &id);
    let names: Vec<_> = worlds.iter().map(|it| (&*it.name, &*it.folder)).collect();
    assert_eq!(names, [("Copy", "Copy"), ("New home", "a")]);
    let level = nbt::read(&minecraft.join("saves/Copy/level.dat")).unwrap();
    // What Forb doesn't know stays.
    let other = nbt::find(&level, "Other").and_then(nbt::number);
    assert_eq!(other, Some(7));
}

#[test]
fn backs_up_and_adds() {
    let (_root, forb, id, minecraft) = forb();
    // The backup of this one ends with "_a.zip" too.
    block_on(forb.copy_world(&id, "a", "b_a")).unwrap();
    let backup = block_on(forb.back_up_world(&id, "a")).unwrap();
    block_on(forb.back_up_world(&id, "b_a")).unwrap();
    let worlds = worlds_of(&forb, &id);
    let world = worlds.iter().find(|it| it.folder == "a").unwrap();
    let paths: Vec<_> = world.backups.iter().map(|it| &it.path).collect();
    assert_eq!(paths, [&backup]);

    fs::write(minecraft.join("saves/a/region/r.0.0.mca"), "broken").unwrap();
    fs::write(minecraft.join("saves/a/region/r.0.1.mca"), "new").unwrap();
    let saved = world.backups[0].clone();
    block_on(forb.restore_world(&id, "a", &saved)).unwrap();
    let blocks = minecraft.join("saves/a/region/r.0.0.mca");
    assert_eq!(fs::read_to_string(blocks).unwrap(), "blocks");
    assert!(!minecraft.join("saves/a/region/r.0.1.mca").exists());
    assert!(!minecraft.join("saves/a/session.lock").exists());

    // What isn't a world replaces nothing.
    let mut wrong = saved.clone();
    wrong.path = minecraft.join("other.zip");
    zip(&wrong.path, &[("a/readme.txt", "")]);
    let error = block_on(forb.restore_world(&id, "a", &wrong));
    assert!(matches!(error, Err(ForbError::UnknownFile(_))));
    assert!(minecraft.join("saves/a/level.dat").is_file());

    // The name of a zip becomes the world's.
    let zip = minecraft.join("From a zip.zip");
    fs::copy(&backup, &zip).unwrap();
    worlds::add(&minecraft, &zip).unwrap();
    worlds::add(&minecraft, &minecraft.join("saves/a")).unwrap();
    let mut folders: Vec<_> = worlds_of(&forb, &id)
        .into_iter()
        .map(|it| it.folder)
        .collect();
    folders.sort();
    assert_eq!(folders, ["From a zip", "a", "a-2", "b_a"]);

    block_on(forb.delete_world(&id, "a-2")).unwrap();
    assert!(!minecraft.join("saves/a-2").exists());
    let error = block_on(forb.delete_world(&id, "../mods"));
    assert!(matches!(error, Err(ForbError::UnsafePath(_))));
}

#[test]
fn backs_up_what_was_played() {
    let (_root, forb, id, minecraft) = forb();
    let backups = || worlds_of(&forb, &id)[0].backups.len();
    worlds::back_up_all(&minecraft).unwrap();
    worlds::back_up_all(&minecraft).unwrap();
    assert_eq!(backups(), 1);

    // Their names are only as exact as a second.
    let hour_later = SystemTime::now() + Duration::from_secs(3600);
    let level = fs::File::options()
        .write(true)
        .open(minecraft.join("saves/a/level.dat"))
        .unwrap();
    level.set_modified(hour_later).unwrap();
    let old = worlds_of(&forb, &id)[0].backups[0].path.clone();
    fs::rename(&old, minecraft.join("backups/2020-01-01_00-00-00_a.zip")).unwrap();
    worlds::back_up_all(&minecraft).unwrap();
    assert_eq!(backups(), 2);
}

/// A zip from the internet can say that its files go anywhere.
#[test]
fn a_zip_stays_in_its_folder() {
    let root = tempfile::tempdir().unwrap();
    let (path, to) = (root.path().join("a.zip"), root.path().join("to"));
    zip(&path, &[("../outside.txt", "")]);
    assert!(matches!(unzip(&path, &to), Err(ForbError::UnsafePath(_))));
    assert!(!root.path().join("outside.txt").exists());
}
