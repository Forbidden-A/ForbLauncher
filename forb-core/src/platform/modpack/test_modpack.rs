//! Tests for installing modpacks and changing their versions.

use std::{fs, path::Path};

use futures::executor::block_on;

use super::{
    ReadyPack,
    change::{change, join_in},
    fill,
};
use crate::platform::{
    AddedPack, ContentFile, InstalledProject, Platform,
    install::load,
    record::ContentRecord,
    test_install::{names, origin},
};
use crate::{
    Dir, Hash,
    content::ModCache,
    download::sha1_of,
    game::GameFolder,
    testing::{add, forb, zip},
};

/// A pack with a file for each project, and with `overrides`.
fn pack(dir: &Dir, root: &Path, files: &[(&str, &str)], overrides: &[(&str, &str)]) -> ReadyPack {
    let files = files
        .iter()
        .map(|(project, version)| {
            let text = format!("{project} {version}");
            let new = root.join("new");
            fs::write(&new, &text).unwrap();
            let sha1 = sha1_of(&new).unwrap();
            let stored = dir.store_file(&sha1).unwrap();
            fs::create_dir_all(stored.parent().unwrap()).unwrap();
            fs::rename(new, stored).unwrap();
            ContentFile {
                path: format!("mods/{project}-{version}.jar"),
                url: Some(String::new()),
                page: None,
                mirrors: Vec::new(),
                hash: Hash::sha1(&sha1),
                sha1,
                size: text.len() as u64,
                origin: Some(origin(project, version)),
                off: false,
            }
        })
        .collect();
    let path = root.join(format!("{}.zip", overrides.len()));
    let overrides: Vec<_> = overrides
        .iter()
        .map(|(path, text)| (format!("overrides/{path}"), *text))
        .collect();
    let overrides: Vec<_> = overrides.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    zip(&path, &overrides);
    ReadyPack {
        version_id: "26.1.2".into(),
        files,
        overrides: vec!["overrides".into()],
        zip: path,
    }
}

#[test]
fn keeps_what_the_player_changed() {
    let root = tempfile::tempdir().unwrap();
    let dir = Dir::at(root.path()).unwrap();
    fs::create_dir_all(dir.staging()).unwrap();
    let files = [("a", "1"), ("b", "1"), ("gone", "1")];
    let settings = [
        ("options.txt", "pack 1"),
        ("config/same.txt", "same"),
        ("config/new.txt", "1"),
        ("config/both.txt", "1"),
        ("config/players.txt", "1"),
        ("config/deleted.txt", "1"),
        ("config/gone.txt", "1"),
    ];
    let old = pack(&dir, root.path(), &files, &settings);
    fs::create_dir(root.path().join("instance")).unwrap();
    let folder = GameFolder::new(root.path().join("instance"));
    let minecraft = folder.minecraft();
    let from = origin("pack", "1");
    fill(&dir, &folder, old, Some(from), None).unwrap();

    // What the player did since then.
    let write = |path: &str, text: &str| fs::write(minecraft.join(path), text).unwrap();
    write("options.txt", "player");
    write("config/both.txt", "player");
    write("config/players.txt", "player");
    write("mods/own.jar", "own");
    fs::remove_file(minecraft.join("config/deleted.txt")).unwrap();
    let b = minecraft.join("mods/b-1.jar");
    fs::rename(&b, b.with_added_extension("disabled")).unwrap();

    let old = pack(&dir, root.path(), &files, &settings);
    let files = [("a", "2"), ("b", "2"), ("c", "1")];
    let settings = [
        ("options.txt", "pack 2"),
        ("config/same.txt", "same"),
        ("config/new.txt", "2"),
        ("config/both.txt", "2"),
        ("config/players.txt", "1"),
        ("config/deleted.txt", "1"),
        ("config/added.txt", "2"),
        ("config/more.txt", "2"),
    ];
    let new = pack(&dir, root.path(), &files, &settings);
    let mut record = load(&folder);
    let (to, cache) = (origin("pack", "2"), ModCache::default());
    change(&dir, &cache, &folder, &mut record, Some(old), new, to).unwrap();

    let mods = ["a-2.jar", "b-2.jar.disabled", "c-1.jar", "own.jar"];
    assert_eq!(names(&minecraft.join("mods")), mods);
    let config = [
        "added.txt",
        "both.txt",
        "both.txt.old",
        "more.txt",
        "new.txt",
        "players.txt",
        "same.txt",
    ];
    assert_eq!(names(&minecraft.join("config")), config);
    for (path, text) in [
        ("options.txt", "player"),
        ("config/new.txt", "2"),
        ("config/both.txt", "2"),
        ("config/both.txt.old", "player"),
        ("config/players.txt", "player"),
    ] {
        assert_eq!(
            fs::read_to_string(minecraft.join(path)).unwrap(),
            text,
            "{path}"
        );
    }
    assert_eq!(record.pack, Some(origin("pack", "2")));
    let known: Vec<_> = record.files.keys().map(String::as_str).collect();
    assert_eq!(known, ["mods/a-2.jar", "mods/b-2.jar", "mods/c-1.jar"]);
    let packs = ["a-2.jar", "b-2.jar", "c-1.jar"].map(String::from);
    assert_eq!(record.pack_mods, Some(packs.into()));
}

#[test]
fn an_added_pack_goes_with_its_files() {
    let (_root, forb) = forb();
    let mine = add(&forb, "Mine", |to| {
        for path in [
            "mods/own.jar",
            "mods/a-1.jar",
            "mods/b.jar.disabled",
            "config/a.txt",
        ] {
            fs::create_dir_all(to.join(path).parent().unwrap())?;
            fs::write(to.join(path), path)?;
        }
        let mut record = ContentRecord {
            added_packs: vec![AddedPack {
                name: "Pack".into(),
                origin: Some(origin("pack", "1")),
                files: ["mods/a-1.jar", "mods/b.jar", "config/a.txt"]
                    .map(Into::into)
                    .into(),
                on: true,
            }],
            ..ContentRecord::default()
        };
        // The player updated one of its mods.
        fs::rename(to.join("mods/a-1.jar"), to.join("mods/a-2.jar"))?;
        record.files.insert("mods/a-2.jar".into(), origin("a", "2"));
        record.follow("mods/a-1.jar", "mods/a-2.jar");
        Ok(fs::write(
            to.with_file_name("content.json"),
            record.into_json()?,
        )?)
    });
    let minecraft = mine.minecraft_folder();
    let mods = || names(&minecraft.join("mods"));

    block_on(forb.switch_added_pack(&mine.id, "Pack", false)).unwrap();
    assert_eq!(mods(), ["a-2.jar.disabled", "b.jar.disabled", "own.jar"]);
    assert!(minecraft.join("config/a.txt").exists());
    block_on(forb.switch_added_pack(&mine.id, "Pack", true)).unwrap();
    assert_eq!(mods(), ["a-2.jar", "b.jar", "own.jar"]);
    block_on(forb.switch_added_pack(&mine.id, "Other", false)).unwrap();

    block_on(forb.remove_added_pack(&mine.id, "Pack")).unwrap();
    assert_eq!(mods(), ["own.jar"]);
    assert!(!minecraft.join("config/a.txt").exists());
    let content = block_on(forb.instance_content(&mine.id)).unwrap();
    assert!(content.added_packs.is_empty());
}

#[test]
fn locks_and_groups_mods() {
    let (_root, forb) = forb();
    let mine = add(&forb, "Mine", |to| {
        fs::create_dir(to.join("mods"))?;
        zip(
            &to.join("mods/zoom-1.jar"),
            &[("fabric.mod.json", r#"{"id":"zoom","version":"1"}"#)],
        );
        Ok(())
    });
    let the_mod = || {
        block_on(forb.instance_content(&mine.id))
            .unwrap()
            .mods
            .remove(0)
    };
    let path = "mods/zoom-1.jar";
    block_on(forb.lock_file(&mine.id, path, true)).unwrap();
    block_on(forb.group_mods(&mine.id, vec![path.into()], Some(" Mine "))).unwrap();
    let it = the_mod();
    assert_eq!((it.locked, it.group.as_deref()), (true, Some("Mine")));

    // A group belongs to the mod and not to the file.
    let mods = mine.minecraft_folder().join("mods");
    fs::rename(mods.join("zoom-1.jar"), mods.join("zoom-2.jar")).unwrap();
    assert_eq!(the_mod().group.as_deref(), Some("Mine"));
    block_on(forb.group_mods(&mine.id, vec!["mods/zoom-2.jar".into()], None)).unwrap();
    block_on(forb.lock_file(&mine.id, path, false)).unwrap();
    let it = the_mod();
    assert_eq!((it.locked, it.group), (false, None));
}

/// Packs have mods that aren't on Modrinth as files.
#[test]
fn mods_that_are_off_stay_off() {
    let root = tempfile::tempdir().unwrap();
    let dir = Dir::at(root.path()).unwrap();
    fs::create_dir_all(dir.staging()).unwrap();
    let folder = GameFolder::new(root.path().join("instance"));
    fs::create_dir(root.path().join("instance")).unwrap();
    let minecraft = folder.minecraft();
    let mods = ["mods/changed.jar", "mods/same.jar", "mods/gone.jar"];
    let files = mods.map(|it| (it, "1"));
    let old = || pack(&dir, root.path(), &[], &files);
    fill(&dir, &folder, old(), Some(origin("pack", "1")), None).unwrap();
    for path in mods {
        let on = minecraft.join(path);
        fs::rename(&on, on.with_added_extension("disabled")).unwrap();
    }

    let files = [("mods/changed.jar", "2"), ("mods/same.jar", "1")];
    let new = pack(&dir, root.path(), &[], &files);
    let (mut record, to) = (load(&folder), origin("pack", "2"));
    let cache = ModCache::default();
    change(&dir, &cache, &folder, &mut record, Some(old()), new, to).unwrap();
    let mods = minecraft.join("mods");
    assert_eq!(names(&mods), ["changed.jar.disabled", "same.jar.disabled"]);
    let changed = fs::read_to_string(mods.join("changed.jar.disabled")).unwrap();
    assert_eq!(changed, "2");
}

#[test]
fn an_added_pack_replaces_nothing() {
    let root = tempfile::tempdir().unwrap();
    let dir = Dir::at(root.path()).unwrap();
    fs::create_dir_all(dir.staging()).unwrap();
    let minecraft = root.path().join("minecraft");
    fs::create_dir_all(minecraft.join("config")).unwrap();
    fs::create_dir(minecraft.join("mods")).unwrap();
    fs::write(minecraft.join("config/a.txt"), "player").unwrap();
    let mut record = ContentRecord::default();
    let own = origin("a", "1");
    record.files.insert("mods/a-1.jar".into(), own);

    let overrides = [
        ("config/a.txt", "pack"),
        ("config/b.txt", "pack"),
        ("options.txt", "pack"),
    ];
    let new = pack(&dir, root.path(), &[("a", "2"), ("b", "1")], &overrides);
    let mut added = join_in(&dir, &ModCache::default(), &minecraft, &mut record, new).unwrap();
    added.sort();
    assert_eq!(added, ["config/b.txt", "mods/b-1.jar"]);
    let text = fs::read_to_string(minecraft.join("config/a.txt")).unwrap();
    assert_eq!(text, "player");
    assert!(!minecraft.join("options.txt").exists());
}

#[test]
fn a_pack_never_brings_a_mod_twice() {
    let root = tempfile::tempdir().unwrap();
    let dir = Dir::at(root.path()).unwrap();
    fs::create_dir_all(dir.staging()).unwrap();
    let folder = GameFolder::new(root.path().join("instance"));
    let minecraft = folder.minecraft();
    fs::create_dir_all(minecraft.join("mods")).unwrap();
    let there = minecraft.join("mods/a-curseforge.jar.disabled");
    zip(
        &there,
        &[("fabric.mod.json", r#"{"id":"a","version":"1"}"#)],
    );
    let with_id = || {
        let mut new = pack(&dir, root.path(), &[("a", "2")], &[]);
        let jar = root.path().join("a.jar");
        zip(&jar, &[("fabric.mod.json", r#"{"id":"a","version":"2"}"#)]);
        let file = &mut new.files[0];
        file.sha1 = sha1_of(&jar).unwrap();
        let stored = dir.store_file(&file.sha1).unwrap();
        fs::create_dir_all(stored.parent().unwrap()).unwrap();
        fs::copy(jar, stored).unwrap();
        new
    };
    let from = InstalledProject {
        platform: Platform::CurseForge,
        ..origin("10", "101")
    };
    let (mut record, cache) = (ContentRecord::default(), ModCache::default());
    let path = "mods/a-curseforge.jar";
    record.files.insert(path.into(), from);

    let added = join_in(&dir, &cache, &minecraft, &mut record, with_id()).unwrap();
    assert!(added.is_empty());

    let to = origin("pack", "2");
    change(&dir, &cache, &folder, &mut record, None, with_id(), to).unwrap();
    assert_eq!(names(&minecraft.join("mods")), ["a-2.jar.disabled"]);
    assert_eq!(Vec::from_iter(record.files.keys()), ["mods/a-2.jar"]);
}
