//! Tests for packs, and files that the player adds.

use std::{fs, path::Path};

use futures::executor::block_on;

use super::packs::{AddedFiles, FileKind, Pack, WhereTo, plain_text};
use crate::{
    Forb, ForbError, Instance,
    testing::{add, forb, zip},
};

const FABRIC_MOD: &str = "fabric.mod.json";

fn packs(forb: &Forb, instance: &Instance) -> Vec<Pack> {
    let content = block_on(forb.instance_content(&instance.id)).unwrap();
    content.resource_packs
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|it| it.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn knows_what_a_file_is() {
    let root = tempfile::tempdir().unwrap();
    let cases = [
        ("a.mrpack", &["x"][..], Some(FileKind::Modpack)),
        ("b.jar", &["x"], Some(FileKind::Mod)),
        ("c.jar.disabled", &["x"], Some(FileKind::Mod)),
        ("d.zip", &["Mine/instance.cfg"], Some(FileKind::Modpack)),
        ("e.zip", &["manifest.json"], Some(FileKind::Modpack)),
        ("f.zip", &["level.dat"], Some(FileKind::World)),
        ("g.zip", &["Home/level.dat"], Some(FileKind::World)),
        ("h.zip", &["a/b/level.dat"], None),
        ("i.zip", &["shaders/a.fsh"], Some(FileKind::Shader)),
        (
            "j.zip",
            &["pack.mcmeta", "assets/a"],
            Some(FileKind::ResourcePack),
        ),
        (
            "k.zip",
            &["pack.mcmeta", "data/a"],
            Some(FileKind::DataPack),
        ),
        ("l.zip", &["readme.txt"], None),
    ];
    for (name, files, kind) in cases {
        let path = root.path().join(name);
        let files: Vec<_> = files.iter().map(|it| (*it, "")).collect();
        zip(&path, &files);
        assert_eq!(FileKind::of(&path), kind, "{name}");
    }

    let folder = |name: &str, inside: &[&str]| {
        let folder = root.path().join(name);
        for file in inside {
            fs::create_dir_all(folder.join(file)).unwrap();
        }
        FileKind::of(&folder)
    };
    assert_eq!(folder("m", &["level.dat"]), Some(FileKind::World));
    assert_eq!(folder("n", &["shaders"]), Some(FileKind::Shader));
    let pack = folder("o", &["pack.mcmeta", "assets"]);
    assert_eq!(pack, Some(FileKind::ResourcePack));
    assert_eq!(folder("p", &["pack.mcmeta"]), Some(FileKind::DataPack));
    assert_eq!(folder("q", &["photos"]), None);
}

#[test]
fn switches_and_removes_packs() {
    let (_root, forb) = forb();
    let about = r#"{"pack":{"description":["§aGreen ",{"text":"hills"}]}}"#;
    let mine = add(&forb, "Mine", move |to| {
        let folder = to.join("resourcepacks");
        fs::create_dir_all(folder.join("open"))?;
        zip(&folder.join("a.zip"), &[("pack.mcmeta", about)]);
        fs::write(folder.join("notes.txt"), "")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink("/gone.zip", folder.join("gone.zip"))?;
        Ok(())
    });
    let found = packs(&forb, &mine);
    let shown: Vec<_> = found.iter().map(|it| (&*it.name, it.on)).collect();
    assert_eq!(shown, [("a", true), ("open", true)]);
    assert_eq!(found[0].description.as_deref(), Some("Green hills"));

    let path = "resourcepacks/a.zip";
    block_on(forb.switch_file(&mine.id, path, false)).unwrap();
    // Once more changes nothing.
    block_on(forb.switch_file(&mine.id, path, false)).unwrap();
    let found = packs(&forb, &mine);
    assert_eq!((&*found[0].path, found[0].on), (path, false));
    block_on(forb.remove_file(&mine.id, path)).unwrap();
    assert_eq!(packs(&forb, &mine).len(), 1);

    let missing = block_on(forb.switch_file(&mine.id, path, true));
    assert!(matches!(missing, Err(ForbError::Io(_))));
    for path in ["options.txt", "../a", "mods/../../a", "/etc/hosts"] {
        let error = block_on(forb.remove_file(&mine.id, path));
        assert!(matches!(error, Err(ForbError::UnsafePath(_))), "{path}");
    }
}

#[test]
fn an_added_mod_replaces_its_old_version() {
    let (root, forb) = forb();
    let about = |id: &str| format!(r#"{{"id":"{id}","version":"1"}}"#);
    let (sodium, lithium) = (about("sodium"), about("lithium"));
    let new = root.path().join("sodium-2.jar");
    zip(&new, &[(FABRIC_MOD, &sodium), ("new", "")]);
    let mine = add(&forb, "Mine", move |to| {
        let mods = to.join("mods");
        fs::create_dir(&mods)?;
        zip(
            &mods.join("sodium-1.jar.disabled"),
            &[(FABRIC_MOD, &sodium)],
        );
        zip(&mods.join("lithium-1.jar"), &[(FABRIC_MOD, &lithium)]);
        Ok(())
    });
    let kind = block_on(forb.add_file(&mine.id, &new, &WhereTo::default())).unwrap();
    assert_eq!(kind, FileKind::Mod);
    let mods = mine.minecraft_folder().join("mods");
    assert_eq!(names(&mods), ["lithium-1.jar", "sodium-2.jar"]);

    // Dropped from where it already is.
    let same = mods.join("sodium-2.jar");
    block_on(forb.add_file(&mine.id, &same, &WhereTo::default())).unwrap();
    assert_eq!(names(&mods), ["lithium-1.jar", "sodium-2.jar"]);
}

/// Unlike the same mod, another pack with the same name is something else.
#[test]
fn packs_with_the_same_name_stay_apart() {
    let (root, forb) = forb();
    let mine = add(&forb, "Mine", |_| Ok(()));
    let pack = root.path().join("Stone.zip");
    let add = |text: &str| {
        zip(&pack, &[("pack.mcmeta", text), ("assets/a", "")]);
        let AddedFiles {
            modpacks,
            added,
            result,
        } = block_on(forb.add_files(&mine.id, vec![pack.clone()]));
        result.unwrap();
        assert!(modpacks.is_empty());
        assert_eq!(added, [FileKind::ResourcePack]);
    };
    add("{}");
    add("{}");
    let packs = mine.minecraft_folder().join("resourcepacks");
    assert_eq!(names(&packs), ["Stone.zip"]);
    add("{ }");
    assert_eq!(names(&packs), ["Stone-2.zip", "Stone.zip"]);

    // Every file that failed has a name.
    let [a, b] = ["a.txt", "b.txt"].map(|it| root.path().join(it));
    fs::write(&a, "").unwrap();
    fs::write(&b, "").unwrap();
    let one = block_on(forb.add_files(&mine.id, vec![a.clone(), pack.clone()])).result;
    assert!(matches!(one, Err(ForbError::UnknownFile(_))));
    let both = block_on(forb.add_files(&mine.id, vec![a, pack.clone(), b])).result;
    assert!(matches!(both, Err(ForbError::SomeNotAdded(it)) if it == ["a.txt", "b.txt"]));
}

#[test]
fn a_data_pack_needs_a_world() {
    let (root, forb) = forb();
    let pack = root.path().join("trees.zip");
    zip(&pack, &[("pack.mcmeta", "{}"), ("data/a", "")]);
    let mine = add(&forb, "Mine", |_| Ok(()));
    let into = |world: Option<&str>| WhereTo {
        kind: None,
        world: world.map(Into::into),
    };
    let add = |to: &WhereTo| block_on(forb.add_file(&mine.id, &pack, to));
    assert!(matches!(add(&into(None)), Err(ForbError::UnknownFile(_))));
    let outside = add(&into(Some("../../outside")));
    assert!(matches!(outside, Err(ForbError::UnsafePath(_))));

    add(&into(Some("Home"))).unwrap();
    let saves = mine.minecraft_folder().join("saves");
    assert!(saves.join("Home/datapacks/trees.zip").is_file());
}

#[test]
fn reads_formatted_texts() {
    let cases = [
        (r#""§lBold§r text""#, "Bold text"),
        (r#"[{"text":"a"},"b"]"#, "ab"),
        (r#"{"text":"a","extra":[{"text":"b"}]}"#, "ab"),
        (r#"{"translate":"x","fallback":"c"}"#, "c"),
        ("5", ""),
    ];
    for (json, text) in cases {
        let value = serde_json::from_str(json).unwrap();
        assert_eq!(plain_text(&value), text, "{json}");
    }
}
