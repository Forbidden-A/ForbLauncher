//! Tests for moving an instance to another version of Minecraft.

use std::fs;

use futures::executor::block_on;

use super::{
    Project, ProjectKind, Readiness,
    test_install::{forb, jar, modrinth_with, mods_folder, names, project},
};
use crate::{Collection, ForbError, LoaderKind};

#[test]
fn counts_what_is_ready() {
    // The fake Modrinth only knows versions for the same version of Minecraft.
    let server = modrinth_with(&[
        ("zoom", "2", "release", &[]),
        ("zoom", "1", "release", &[]),
        ("fast", "1-beta", "beta", &[]),
        ("off", "1", "release", &[]),
    ]);
    let (_root, forb, instance) = forb(&server);
    let mods = mods_folder(&forb, &instance);
    fs::create_dir_all(&mods).unwrap();
    for name in ["zoom-1.jar", "fast-1-beta.jar", "homemade.jar"] {
        fs::write(mods.join(name), jar(name)).unwrap();
    }
    fs::write(mods.join("off-1.jar.disabled"), jar("off-1.jar")).unwrap();

    let version_id = &instance.version_id;
    let found = block_on(forb.readiness(&instance.id, version_id, LoaderKind::Fabric));
    let expected = Readiness {
        ready: 1,
        only_test: vec!["fast-1-beta".into()],
        waiting: Vec::new(),
        unknown: 1,
    };
    assert_eq!(found.unwrap(), expected);
}

#[test]
fn suggests_what_fits_and_finds_who_takes_money() {
    let server = modrinth_with(&[
        ("zoom", "1", "release", &["?menu", "?old-menu", "?fast"]),
        ("fast", "2", "release", &["?menu", "?zoom"]),
        ("menu", "3", "release", &[]),
        ("old-menu", "4", "release", &[]),
    ]);
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    for name in ["zoom", "fast"] {
        block_on(forb.install_project(id, &project(name), None, None)).unwrap();
    }

    // What's optional isn't installed by itself.
    assert_eq!(
        names(&mods_folder(&forb, &instance)),
        ["fast-2.jar", "zoom-1.jar"]
    );
    let found = block_on(forb.suggested_projects(id)).unwrap();
    let found: Vec<_> = found
        .iter()
        .map(|it| (it.project.id.as_str(), it.by.join(" ")))
        .collect();
    assert_eq!(found, [("menu", "fast-2 zoom-1".to_owned())]);

    let found = block_on(forb.support_links()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].project.name, "ZOOM");
    assert_eq!(found[0].links, ["https://ko-fi.com/zoom"]);
}

#[test]
fn a_collection_brings_what_fits() {
    let server = modrinth_with(&[
        ("zoom", "1", "release", &["api"]),
        ("api", "1", "release", &["lib"]),
        ("lib", "1", "release", &[]),
        ("map", "1", "release", &["api"]),
    ]);
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    let found = block_on(forb.collection_from_link("modrinth.com/collection/mineMINE")).unwrap();
    let names_of = |it: &Collection| {
        it.projects
            .iter()
            .map(|it| it.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names_of(&found), ["API", "MAP", "ZOOM"]);
    let gone = block_on(forb.collection_from_link("modrinth.com/collection/gone"));
    assert!(matches!(gone, Err(ForbError::NotACollection(_))));

    block_on(forb.install_project(id, &project("map"), None, None)).unwrap();
    block_on(forb.install_collection(id, &found)).unwrap();
    let mods = ["api-1.jar", "lib-1.jar", "map-1.jar", "zoom-1.jar"];
    assert_eq!(names(&mods_folder(&forb, &instance)), mods);

    let mut more = found.clone();
    more.projects.push(project("gone"));
    more.projects.push(Project {
        kind: ProjectKind::Modpack,
        ..project("pack")
    });
    let result = block_on(forb.install_collection(id, &more));
    assert!(matches!(result, Err(ForbError::SomeDontFit(names)) if names == ["gone", "pack"]));

    let kit = block_on(forb.save_collection(&found, false)).unwrap();
    assert_eq!(kit.projects(), ["API", "MAP", "ZOOM"]);
}

#[test]
fn a_kit_brings_its_mods_along() {
    let server = modrinth_with(&[
        ("zoom", "1", "release", &["api"]),
        ("api", "1", "release", &[]),
    ]);
    let (_root, forb, instance) = forb(&server);
    let id = &instance.id;
    assert!(matches!(
        block_on(forb.save_kit(id, "Mine", false)),
        Err(ForbError::EmptyKit)
    ));
    block_on(forb.install_project(id, &project("zoom"), None, None)).unwrap();
    let kit = block_on(forb.save_kit(id, "Mine", true)).unwrap();
    assert_eq!(kit.projects(), ["API", "ZOOM"]);
    assert_eq!(project("zoom").kind, ProjectKind::Mod);

    let mods = mods_folder(&forb, &instance);
    for file in names(&mods) {
        fs::remove_file(mods.join(file)).unwrap();
    }
    block_on(forb.install_kit(id, &kit)).unwrap();
    assert_eq!(names(&mods), ["api-1.jar", "zoom-1.jar"]);
}
