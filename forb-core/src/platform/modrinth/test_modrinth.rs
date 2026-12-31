//! Tests for reading Modrinth's answers.

use super::{SearchAnswer, Version, query};
use crate::{
    Hash, LoaderKind, ProjectKind, ProjectSearch,
    platform::{Need, PAGE_SIZE, Platform},
};

#[test]
fn asks_for_what_works() {
    let mut search = ProjectSearch {
        platform: Platform::Modrinth,
        kind: ProjectKind::Mod,
        text: "a b".into(),
        version_id: Some("26.1.2".into()),
        loader: Some(LoaderKind::Fabric),
        categories: Vec::new(),
        sort: crate::ProjectSort::Best,
        skip: 40,
    };
    assert_eq!(
        query(&search),
        format!(
            "query=a%20b&facets=%5B%5B%22project_type%3Amod%22%5D%2C%5B%22versions%3A26.1.2%22%5D\
                 %2C%5B%22categories%3Afabric%22%5D%5D&index=relevance&offset=40&limit={PAGE_SIZE}"
        )
    );

    search.text.clear();
    search.kind = ProjectKind::Shader;
    search.version_id = None;
    let popular = query(&search);
    assert!(popular.contains("index=downloads"));
    assert!(!popular.contains("categories"));
}

#[test]
fn quilt_also_finds_the_mods_of_fabric() {
    let search = |kind| {
        query(&ProjectSearch {
            platform: Platform::Modrinth,
            kind,
            text: String::new(),
            version_id: None,
            loader: Some(LoaderKind::Quilt),
            categories: Vec::new(),
            sort: crate::ProjectSort::Best,
            skip: 0,
        })
    };
    let both = "%5B%22categories%3Aquilt%22%2C%22categories%3Afabric%22%5D";
    assert!(search(ProjectKind::Mod).contains(both));
    assert!(search(ProjectKind::Modpack).contains("%5B%22categories%3Aquilt%22%5D"));
}

#[test]
fn reads_a_search() {
    let text = include_str!("../../../tests/fixtures/platforms/modrinth_search.json");
    let answer: SearchAnswer = serde_json::from_str(text).unwrap();
    assert_eq!(answer.total_hits, 312);
    let project = answer
        .hits
        .into_iter()
        .next()
        .unwrap()
        .into_project(ProjectKind::Mod);
    assert_eq!(project.id, "AANobbMI");
    assert_eq!(project.page, "https://modrinth.com/mod/sodium");
    assert_eq!(project.author, "CaffeineMC");
}

#[test]
fn reads_versions() {
    let text = include_str!("../../../tests/fixtures/platforms/modrinth_versions.json");
    let versions: Vec<Version> = serde_json::from_str(text).unwrap();
    let mut releases = versions
        .into_iter()
        .map(|it| it.into_release(ProjectKind::Mod).unwrap());

    let release = releases.next().unwrap();
    assert_eq!(release.version.name, "0.155.5+26.1.2");
    assert_eq!(release.version.loaders, [LoaderKind::Fabric]);
    assert!(release.version.stable);
    assert_eq!(release.file.path, "mods/fabric-api-0.155.5+26.1.2.jar");
    assert_eq!(release.file.size, 2_521_361);
    assert!(matches!(release.file.hash, Hash::Sha512(_)));
    assert!(release.needs.is_empty());

    let release = releases.next().unwrap();
    assert!(!release.version.stable);
    let need = Need {
        platform: Platform::Modrinth,
        project: Some("P7dR8mSH".into()),
        version: None,
    };
    assert_eq!(release.needs, [need]);
    // The second file is the main one.
    assert_eq!(release.file.path, "mods/main.jar");
}
