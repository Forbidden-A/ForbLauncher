//! Tests for finding, installing and undoing updates.

use std::{fs, sync::Arc};

use futures::executor::block_on;

use super::{
    Api, Project, ProjectKind, Update,
    test_install::{forb, jar, modrinth_with, mods_folder, names, origin, project},
};
use crate::{Forb, InstanceId, http::FakeServer};

fn modrinth() -> FakeServer {
    modrinth_with(&[
        ("zoom", "3-beta", "beta", &[]),
        ("zoom", "2", "release", &["api", "extra"]),
        ("zoom", "1", "release", &[]),
        ("api", "2", "release", &[]),
        ("api", "1", "release", &[]),
        ("extra", "1", "release", &[]),
        ("other", "3-beta", "beta", &["zoom"]),
        ("other", "2-beta", "beta", &[]),
        ("other", "1", "release", &[]),
        ("fast", "2-beta", "beta", &[]),
        ("fast", "1-beta", "beta", &[]),
    ])
}

/// Each update as "zoom-1.jar to 2".
fn listed(updates: &[Update]) -> Vec<String> {
    let mut listed: Vec<_> = updates
        .iter()
        .map(|it| {
            format!(
                "{} to {}",
                it.path.trim_start_matches("mods/"),
                it.version().name
            )
        })
        .collect();
    listed.sort();
    listed
}

fn last_update(forb: &Forb, id: &InstanceId) -> Option<usize> {
    block_on(forb.instance_content(id)).unwrap().last_update
}

#[test]
fn an_updated_resource_pack_stays_one() {
    let server = modrinth_with(&[
        ("pack", "2", "release", &["basepack"]),
        ("pack", "1", "release", &[]),
        ("basepack", "1", "release", &[]),
    ]);
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    let mods = mods_folder(&forb, &instance);
    let packs = mods.with_file_name("resourcepacks");
    let options = mods.with_file_name("options.txt");
    fs::create_dir_all(&packs).unwrap();
    fs::write(packs.join("mine.zip"), jar("pack-1.zip")).unwrap();
    let used = |name: &str| format!("fov:0.5\nresourcePacks:[\"fabric\",\"file/{name}\"]\n");
    fs::write(&options, used("mine.zip")).unwrap();

    let found = block_on(forb.find_updates(id)).unwrap();
    block_on(forb.install_updates(id, found.updates)).unwrap();
    assert_eq!(names(&packs), ["basepack-1.zip", "pack-2.zip"]);
    assert_eq!(fs::read_to_string(&options).unwrap(), used("pack-2.zip"));
    block_on(forb.undo_update(id)).unwrap();
    assert_eq!(names(&packs), ["mine.zip"]);
    assert_eq!(fs::read_to_string(&options).unwrap(), used("mine.zip"));

    // One that's off stays off.
    let off = packs.join("mine.zip.disabled");
    fs::rename(packs.join("mine.zip"), &off).unwrap();
    let found = block_on(forb.find_updates(id)).unwrap();
    block_on(forb.install_updates(id, found.updates)).unwrap();
    assert_eq!(names(&packs), ["basepack-1.zip", "pack-2.zip.disabled"]);
    assert!(!mods.exists());
}

/// Each world has its own copy, also in an instance without a mod loader.
#[test]
fn updates_data_packs() {
    let server = modrinth_with(&[("pack", "2", "release", &[]), ("pack", "1", "release", &[])]);
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    let pack = Project {
        kind: ProjectKind::DataPack,
        ..project("pack")
    };
    let saves = mods_folder(&forb, &instance).with_file_name("saves");
    let packs = |world: &str| names(&saves.join(world).join("datapacks"));
    for world in ["a", "b"] {
        block_on(forb.install_project(id, &pack, Some("1"), Some(world))).unwrap();
        assert_eq!(packs(world), ["pack-1.zip"]);
    }
    fs::write(saves.join("file"), "").unwrap();
    fs::write(saves.join("a/datapacks/own.zip"), "mine").unwrap();

    let found = block_on(forb.find_updates(id)).unwrap();
    assert_eq!((found.updates.len(), found.unknown.len()), (2, 0));
    let only_a = found
        .updates
        .into_iter()
        .filter(|it| it.path.contains("/a/"));
    block_on(forb.install_updates(id, only_a.collect())).unwrap();
    assert_eq!(packs("a"), ["own.zip", "pack-2.zip"]);
    assert_eq!(packs("b"), ["pack-1.zip"]);
    block_on(forb.undo_update(id)).unwrap();
    assert_eq!(packs("a"), ["own.zip", "pack-1.zip"]);
}

#[test]
fn updates_mods_and_undoes_it() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    let mods = mods_folder(&forb, &instance);
    block_on(forb.install_project(id, &project("zoom"), Some("1"), None)).unwrap();
    // These two come from elsewhere, and one of them is switched off.
    fs::write(mods.join("renamed.jar.disabled"), jar("api-1.jar")).unwrap();
    fs::write(mods.join("homemade.jar"), "mine").unwrap();
    let before = ["homemade.jar", "renamed.jar.disabled", "zoom-1.jar"];

    let found = block_on(forb.find_updates(id)).unwrap();
    let both = ["renamed.jar to 2", "zoom-1.jar to 2"];
    assert_eq!(listed(&found.updates), both);
    assert_eq!(found.unknown.len(), 1);
    for (file, expected) in [("zoom-1.jar", &both[..]), ("renamed.jar", &both[..1])] {
        let update = found
            .updates
            .iter()
            .find(|it| it.path == format!("mods/{file}"))
            .unwrap();
        assert_eq!(listed(&found.with_needs(update)), expected);
    }

    block_on(forb.install_updates(id, found.updates)).unwrap();
    let after = [
        "api-2.jar.disabled",
        "extra-1.jar",
        "homemade.jar",
        "zoom-2.jar",
    ];
    assert_eq!(names(&mods), after);
    assert_eq!(last_update(&forb, id), Some(2));
    let installed = block_on(forb.installed_projects(id)).unwrap();
    let expected = [
        origin("api", "2"),
        origin("extra", "1"),
        origin("zoom", "2"),
    ];
    assert_eq!(installed, expected);
    let found = block_on(forb.find_updates(id)).unwrap();
    assert!(found.updates.is_empty());
    assert_eq!(found.unknown.len(), 1);

    block_on(forb.undo_update(id)).unwrap();
    assert_eq!(names(&mods), before);
    let text = fs::read_to_string(mods.join("renamed.jar.disabled")).unwrap();
    assert_eq!(text, jar("api-1.jar"));
    assert_eq!(last_update(&forb, id), None);
    let installed = block_on(forb.installed_projects(id)).unwrap();
    assert_eq!(installed, [origin("api", "1"), origin("zoom", "1")]);
    let found = block_on(forb.find_updates(id)).unwrap();
    assert_eq!(listed(&found.updates), both);

    // Without anything to undo, nothing happens.
    block_on(forb.undo_update(id)).unwrap();
    assert_eq!(names(&mods), before);
}

#[test]
fn undoes_one_update_after_the_other() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    let mods = mods_folder(&forb, &instance);
    for name in ["zoom", "api"] {
        block_on(forb.install_project(id, &project(name), Some("1"), None)).unwrap();
    }

    let found = block_on(forb.find_updates(id)).unwrap();
    for file in ["api-1.jar", "zoom-1.jar"] {
        let updates = found
            .updates
            .iter()
            .filter(|it| it.path == format!("mods/{file}"))
            .cloned()
            .collect();
        block_on(forb.install_updates(id, updates)).unwrap();
    }
    assert_eq!(names(&mods), ["api-2.jar", "extra-1.jar", "zoom-2.jar"]);

    // What the player switched off in the meantime stays off.
    block_on(forb.switch_file(id, "mods/zoom-2.jar", false)).unwrap();
    block_on(forb.undo_update(id)).unwrap();
    assert_eq!(names(&mods), ["api-2.jar", "zoom-1.jar.disabled"]);
    block_on(forb.undo_update(id)).unwrap();
    assert_eq!(names(&mods), ["api-1.jar", "zoom-1.jar.disabled"]);

    let found = block_on(forb.find_updates(id)).unwrap();
    block_on(forb.install_updates(id, found.updates)).unwrap();
    assert_eq!(last_update(&forb, id), Some(2));
    // This one could need the new versions.
    block_on(forb.install_project(id, &project("fast"), None, None)).unwrap();
    assert_eq!(last_update(&forb, id), None);
}

#[test]
fn keeps_betas_apart() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    let mods = mods_folder(&forb, &instance);
    for (name, version) in [("fast", "1-beta"), ("zoom", "1"), ("other", "1")] {
        block_on(forb.install_project(id, &project(name), Some(version), None)).unwrap();
    }

    let found = block_on(forb.find_updates(id)).unwrap();
    let updates = ["fast-1-beta.jar to 2-beta", "zoom-1.jar to 2"];
    assert_eq!(listed(&found.updates), updates);
    let betas = ["other-1.jar to 3-beta", "zoom-1.jar to 3-beta"];
    assert_eq!(listed(&found.betas), betas);
    assert_eq!(found.unknown.len(), 0);

    // What a beta needs doesn't become a beta too.
    let other = found.betas.iter().find(|it| it.path == "mods/other-1.jar");
    let updates = found.with_needs(other.unwrap());
    assert_eq!(
        listed(&updates),
        ["other-1.jar to 3-beta", "zoom-1.jar to 2"]
    );
    block_on(forb.install_updates(id, updates)).unwrap();
    let after = [
        "api-2.jar",
        "extra-1.jar",
        "fast-1-beta.jar",
        "other-3-beta.jar",
        "zoom-2.jar",
    ];
    assert_eq!(names(&mods), after);
    let found = block_on(forb.find_updates(id)).unwrap();
    assert_eq!(listed(&found.betas), ["zoom-2.jar to 3-beta"]);
}

#[test]
#[ignore = "needs the internet"]
fn finds_real_updates() {
    let server = modrinth();
    let (_root, mut forb, instance) = forb(&server);
    Arc::get_mut(&mut forb.inner).unwrap().platforms.api = Api::default();
    let id = &instance.id;
    let sodium = project("AANobbMI");
    let (version_id, loader) = (&instance.version_id, instance.loader.as_ref().unwrap());

    let versions = forb.project_versions(&sodium, Some(version_id), Some(loader.kind));
    let versions = block_on(versions).unwrap();
    let mut stable = versions.iter().filter(|it| it.stable);
    let newest = stable.next().unwrap();
    // Without a second one, there's nothing to update.
    let oldest = stable.next_back().unwrap();
    block_on(forb.install_project(id, &sodium, Some(&oldest.id), None)).unwrap();
    let found = block_on(forb.find_updates(id)).unwrap();
    assert_eq!(found.updates[0].version(), newest);

    block_on(forb.install_updates(id, found.updates)).unwrap();
    assert!(block_on(forb.find_updates(id)).unwrap().updates.is_empty());
    block_on(forb.undo_update(id)).unwrap();
    let installed = block_on(forb.installed_projects(id)).unwrap();
    assert!(installed.iter().any(|it| it.version == oldest.id));
}
