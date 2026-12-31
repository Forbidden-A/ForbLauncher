//! Tests for CurseForge, with a server that stands in for the real one.

use std::{collections::BTreeSet, fs, sync::Arc, thread, time::Duration};

use futures::executor::block_on;
use serde_json::{Value, json};
use tempfile::TempDir;
use zip::ZipArchive;

use super::{MAX_RESULTS, answers::File, fingerprint, kind_in_link, query};
use crate::{
    ApiKey, Export, ExportKind, Forb, ForbError, Instance, LoaderKind, NetworkSettings, PageText,
    Platform, Project, ProjectKind, ProjectSearch, ProjectSort, Settings, Update,
    http::FakeServer,
    platform::{
        CurseForgeApi, InstalledProject,
        pack::PackContents,
        test_install::{self, VERSION, jar, mods_folder, names, sha1},
    },
    testing::zip,
};

/// A file's number, its project, how stable it is, and what it needs.
type Known = (u64, u64, u32, &'static [u64]);

/// "zoom" with the number 10 needs "api" with 20, and 30 is a resource pack that nobody may
/// download without a browser.
const FILES: [Known; 5] = [
    (103, 10, 2, &[20]),
    (102, 10, 1, &[20]),
    (101, 10, 1, &[]),
    (201, 20, 1, &[]),
    (301, 30, 1, &[]),
];

fn name(project: u64) -> &'static str {
    match project {
        10 => "zoom",
        20 => "api",
        _ => "paint",
    }
}

fn file_name(id: u64, project: u64) -> String {
    let ending = if project == 30 { "zip" } else { "jar" };
    format!("{}-{id}.{ending}", name(project))
}

fn file(url: &str, (id, project, release_type, needs): &Known) -> Value {
    let name = file_name(*id, *project);
    let text = jar(&name);
    let mut versions = vec![VERSION, "Client"];
    if *project != 30 {
        versions.push("Fabric");
    }
    json!({
        "id": id, "gameId": 432, "modId": project, "isAvailable": true,
        "displayName": name, "fileName": name, "releaseType": release_type,
        "fileDate": format!("2026-12-01T00:00:00.{id}Z"), "fileLength": text.len(),
        "hashes": [{"value": "0", "algo": 2}, {"value": sha1(&text).to_uppercase(), "algo": 1}],
        "downloadUrl": (*project != 30).then(|| format!("{url}/cdn/{name}")),
        "gameVersions": versions, "isServerPack": null,
        "dependencies": needs.iter().map(|it| json!({"modId": it, "relationType": 3}))
            .collect::<Vec<_>>(),
    })
}

fn project(id: u64) -> Value {
    let (class, loader) = if id == 30 { (12, None) } else { (6, Some(4)) };
    let files = FILES.iter().filter(|it| it.1 == id);
    json!({
        "id": id, "name": name(id), "slug": name(id), "summary": "Does things",
        "links": {"websiteUrl": format!("https://www.curseforge.com/minecraft/mc-mods/{}", name(id)),
                  "wikiUrl": "", "issuesUrl": null, "sourceUrl": "https://example.com"},
        "downloadCount": 12.0, "classId": class, "authors": [{"id": 1, "name": "Someone"}],
        "logo": {"title": "", "thumbnailUrl": "", "url": "https://example.com/a.png"},
        "screenshots": [], "dateModified": "2026-12-01T00:00:00Z",
        "latestFilesIndexes": files.map(|(file, _, kind, _)| json!({
            "gameVersion": VERSION, "fileId": file, "filename": "", "releaseType": kind,
            "gameVersionTypeId": null, "modLoader": loader,
        })).collect::<Vec<_>>(),
    })
}

/// CurseForge with `FILES`, and a Modrinth that knows nothing.
fn curseforge() -> FakeServer {
    let server = FakeServer::start(Box::new(|_, _| (500, String::new())));
    let url = server.url.clone();
    server.answer_with(move |path, body| {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if let Some(name) = path.strip_prefix("/cdn/") {
            return (200, jar(name));
        }
        let asked = |name: &str| -> BTreeSet<u64> {
            let body: Value = serde_json::from_str(body).unwrap();
            serde_json::from_value(body[name].clone()).unwrap()
        };
        let listed = |data: Vec<Value>| {
            let pagination = json!({"index": 0, "pageSize": 50, "resultCount": data.len(),
                                    "totalCount": data.len()});
            json!({"data": data, "pagination": pagination})
        };
        let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
        let answer = match parts[..] {
            ["version_files", ..] => json!({}),
            ["fingerprints", "432"] => {
                let asked = asked("fingerprints");
                let known = FILES.iter().filter(|it| {
                    let text = jar(&file_name(it.0, it.1));
                    asked.contains(&fingerprint(text.into()).into())
                });
                let known = known.map(|it| json!({"id": it.1, "file": file(&url, it)}));
                json!({"data": {"isCacheBuilt": true, "exactMatches": known.collect::<Vec<_>>()}})
            }
            ["mods"] => {
                json!({"data": asked("modIds").into_iter().map(project).collect::<Vec<_>>()})
            }
            ["mods", "files"] => {
                let ids = asked("fileIds");
                let files = FILES.iter().filter(|it| ids.contains(&it.0));
                json!({"data": files.map(|it| file(&url, it)).collect::<Vec<_>>()})
            }
            ["mods", "search"] => {
                let is_zoom = query.contains("slug=zoom") || query.contains("searchFilter=zoom");
                listed(is_zoom.then(|| project(10)).into_iter().collect())
            }
            ["mods", id] => json!({"data": project(id.parse().unwrap())}),
            ["mods", _, "description"] => json!({"data": "<p>Zooms</p>"}),
            ["mods", _, "files", _, "changelog"] => json!({"data": "<p>Faster</p>"}),
            ["mods", id, "files"] => {
                // Its author didn't say which mod loader this one is for.
                let is_hidden = id == "20" && query.contains("modLoaderType");
                let files = FILES
                    .iter()
                    .filter(|it| !is_hidden && it.1.to_string() == id);
                listed(files.map(|it| file(&url, it)).collect())
            }
            _ => panic!("{path}"),
        };
        (200, answer.to_string())
    });
    server
}

/// An instance with Fabric in a Forb that has a key.
fn forb(server: &FakeServer) -> (TempDir, Forb, Instance) {
    let (root, mut forb, instance) = test_install::forb(server);
    let inner = Arc::get_mut(&mut forb.inner).unwrap();
    inner.platforms.curseforge = CurseForgeApi(server.url.clone());
    inner.network.use_settings(&NetworkSettings {
        curseforge_key: ApiKey::new("key"),
        ..NetworkSettings::default()
    });
    (root, forb, instance)
}

fn found(forb: &Forb, id: u64) -> Project {
    let ids = [id.to_string()];
    let found = block_on(forb.projects(Platform::CurseForge, &ids));
    found.unwrap().remove(0)
}

fn search() -> ProjectSearch {
    ProjectSearch {
        platform: Platform::CurseForge,
        kind: ProjectKind::Mod,
        text: "zoom".into(),
        version_id: Some(VERSION.into()),
        loader: Some(LoaderKind::Quilt),
        categories: vec!["1".into(), "2".into()],
        sort: ProjectSort::Downloads,
        skip: 20,
    }
}

#[test]
fn asks_for_what_works() {
    let text = query(&search());
    for part in [
        "gameId=432&classId=6&sortField=6&sortOrder=desc&index=20&",
        "&categoryIds=%5B1%2C2%5D",
        "&searchFilter=zoom",
        "&gameVersion=26.1.2",
        // Quilt runs the mods of Fabric.
        "&modLoaderTypes=%5B5%2C4%5D",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    let mut search = search();
    search.kind = ProjectKind::Shader;
    assert!(!query(&search).contains("modLoaderTypes"));
}

#[test]
fn needs_a_key_that_works() {
    let server = curseforge();
    let (_root, forb, _) = forb(&server);
    let found = block_on(forb.search_projects(&search())).unwrap();
    assert_eq!((found.projects.len(), found.next), (1, None));
    let zoom = &found.projects[0];
    assert_eq!((&*zoom.id, &*zoom.author), ("10", "Someone"));
    assert_eq!(zoom.icon.as_deref(), Some("https://example.com/a.png"));

    for status in [401, 403] {
        server.answer_with(move |_, _| (status, String::new()));
        let result = block_on(forb.search_projects(&search()));
        assert!(matches!(result, Err(ForbError::WrongCurseForgeKey)));
    }
    let asked = server.asked.lock().unwrap().len();
    forb.inner.network.use_settings(&NetworkSettings::default());
    let result = block_on(forb.search_projects(&search()));
    assert!(matches!(result, Err(ForbError::NoCurseForgeKey)));
    assert_eq!(server.asked.lock().unwrap().len(), asked);
}

#[test]
fn never_looks_further_than_the_api_does() {
    let server = curseforge();
    let (_root, forb, _) = forb(&server);
    server.answer_with(|_, _| {
        let pagination = json!({"totalCount": 90_000});
        (
            200,
            json!({"data": [], "pagination": pagination}).to_string(),
        )
    });
    let mut search = search();
    search.skip = 0;
    assert!(
        block_on(forb.search_projects(&search))
            .unwrap()
            .next
            .is_some()
    );
    search.skip = MAX_RESULTS - 1;
    assert_eq!(block_on(forb.search_projects(&search)).unwrap().next, None);
}

#[test]
fn installs_what_a_mod_needs() {
    let server = curseforge();
    let (_root, forb, instance) = forb(&server);
    let zoom = found(&forb, 10);
    block_on(forb.install_project(&instance.id, &zoom, None, None)).unwrap();
    // The newest one is a beta.
    let mods = mods_folder(&forb, &instance);
    assert_eq!(names(&mods), ["api-201.jar", "zoom-102.jar"]);

    let installed = block_on(forb.installed_files(&instance.id)).unwrap();
    let origin = &installed["mods/zoom-102.jar"];
    assert_eq!(origin.page(), "https://www.curseforge.com/projects/10");
    assert!(origin.is_of(&zoom));
    let same_number = Project {
        platform: Platform::Modrinth,
        ..zoom
    };
    assert!(!origin.is_of(&same_number));

    let page = block_on(forb.project_page(&found(&forb, 10))).unwrap();
    assert!(matches!(page.text, PageText::Html(text) if text.contains("Zooms")));
    let changelog = block_on(forb.changelog(origin)).unwrap();
    assert!(matches!(changelog, PageText::Html(text) if text.contains("Faster")));
}

#[test]
fn finds_newer_files() {
    let server = curseforge();
    let (_root, forb, instance) = forb(&server);
    let zoom = found(&forb, 10);
    block_on(forb.install_project(&instance.id, &zoom, Some("101"), None)).unwrap();

    let found = block_on(forb.find_updates(&instance.id)).unwrap();
    let versions = |updates: &[Update]| -> Vec<String> {
        updates.iter().map(|it| it.version().id.clone()).collect()
    };
    assert_eq!(versions(&found.updates), ["102"]);
    assert_eq!(versions(&found.betas), ["103"]);
    block_on(forb.install_updates(&instance.id, found.updates)).unwrap();
    let mods = mods_folder(&forb, &instance);
    assert_eq!(names(&mods), ["api-201.jar", "zoom-102.jar"]);

    // Modrinth's part still works without the key.
    forb.inner.network.use_settings(&NetworkSettings::default());
    let found = block_on(forb.find_updates(&instance.id)).unwrap();
    assert_eq!((found.betas.len(), found.unknown.len()), (0, 2));
}

/// The numbers are from the program that Prism Launcher uses for this.
#[test]
fn fingerprints_ignore_whitespace() {
    for (text, expected) in [
        (&b"Forb"[..], 4_053_466_881),
        (b"a flower\r\n\tin the grass", 3_864_117_757),
        (b"\xff\x80 abcde", 2_272_105_585),
    ] {
        assert_eq!(fingerprint(text.to_vec()), expected);
    }
}

#[test]
fn finds_out_where_mods_are_from() {
    let server = curseforge();
    let (_root, forb, instance) = forb(&server);
    let key = forb.inner.network.settings();
    let mods = mods_folder(&forb, &instance);
    fs::create_dir_all(&mods).unwrap();
    for name in ["zoom-101.jar", "homemade.jar"] {
        fs::write(mods.join(name), jar(name)).unwrap();
    }

    // Nothing is known without a key, until there is one.
    forb.inner.network.use_settings(&NetworkSettings::default());
    let found = block_on(forb.find_updates(&instance.id)).unwrap();
    assert_eq!((found.updates.len(), found.unknown.len()), (0, 2));
    let settings = Settings {
        network: key,
        ..Settings::default()
    };
    block_on(forb.save_settings(&settings)).unwrap();
    let found = block_on(forb.find_updates(&instance.id)).unwrap();
    assert_eq!((found.updates.len(), found.unknown.len()), (1, 1));
    assert_eq!(found.unknown[0].path, "mods/homemade.jar");
    assert_eq!(found.unknown[0].origin, None);
    assert_eq!(found.updates[0].version().id, "102");

    // What nobody knows is only asked about once.
    let asked = || {
        let asked = server.asked.lock().unwrap();
        asked
            .iter()
            .filter(|it| it.contains("fingerprints"))
            .count()
    };
    assert_eq!(asked(), 1);
    block_on(forb.find_updates(&instance.id)).unwrap();
    assert_eq!(asked(), 1);
}

#[test]
fn installs_packs_of_numbers() {
    let server = curseforge();
    let (root, forb, _) = forb(&server);
    let pack = root.path().join("pack.zip");
    let with = |files: Value| {
        let manifest = json!({
            "minecraft": {"version": VERSION, "modLoaders": [{"id": "fabric-0.18.0"}]},
            "name": "Pack", "files": files, "overrides": "overrides",
        });
        zip(
            &pack,
            &[
                ("manifest.json", &manifest.to_string()),
                ("overrides/options.txt", "fov:1"),
            ],
        );
    };
    with(json!([{"projectID": 10, "fileID": 102, "required": true},
                {"projectID": 20, "fileID": 201, "required": false}]));
    let about = block_on(forb.look_at_pack(&pack)).unwrap();
    let size = jar("zoom-102.jar").len() + jar("api-201.jar").len();
    assert_eq!((about.files, about.download), (2, size as u64));
    let read = || block_on(forb.with_curseforge_files(PackContents::read(&pack).unwrap()));
    let mut files: Vec<_> = read().unwrap().files;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let files: Vec<_> = files.iter().map(|it| (&*it.path, it.off)).collect();
    assert_eq!(
        files,
        [("mods/api-201.jar", true), ("mods/zoom-102.jar", false)]
    );

    with(json!([{"projectID": 10, "fileID": 999}]));
    assert!(matches!(read(), Err(ForbError::BrokenPack(_))));

    forb.inner.network.use_settings(&NetworkSettings::default());
    let result = block_on(forb.look_at_pack(&pack));
    assert!(matches!(result, Err(ForbError::NoCurseForgeKey)));
}

#[test]
fn exports_numbers_and_the_rest() {
    let server = curseforge();
    let (root, forb, instance) = forb(&server);
    let zoom = found(&forb, 10);
    block_on(forb.install_project(&instance.id, &zoom, None, None)).unwrap();
    let mods = mods_folder(&forb, &instance);
    fs::write(mods.join("own.jar"), "own").unwrap();
    let api = mods.join("api-201.jar");
    fs::rename(&api, api.with_added_extension("disabled")).unwrap();

    // It works without a key, since nothing has to be looked up.
    forb.inner.network.use_settings(&NetworkSettings::default());
    let export = Export {
        notes: true,
        kind: ExportKind::CurseForge,
        name: "Pack".into(),
        version: "1.0".into(),
        author: "Someone".into(),
        summary: String::new(),
        parts: vec!["mods".into()],
    };
    let to = root.path().join("pack.zip");
    block_on(forb.export(&instance.id, &export, &to)).unwrap();

    let mut archive = ZipArchive::new(fs::File::open(&to).unwrap()).unwrap();
    let packed: Vec<_> = archive
        .file_names()
        .map(|it| it.unwrap().into_owned())
        .collect();
    assert_eq!(packed, ["manifest.json", "overrides/mods/own.jar"]);
    let manifest = archive.by_name("manifest.json").unwrap();
    let manifest: Value = serde_json::from_reader(manifest).unwrap();
    assert_eq!(
        manifest["minecraft"]["modLoaders"][0]["id"],
        "fabric-0.18.0"
    );
    let files = json!([{"projectID": 20, "fileID": 201, "required": false},
                       {"projectID": 10, "fileID": 102, "required": true}]);
    assert_eq!(manifest["files"], files);
}

#[test]
fn reads_links_to_projects() {
    let server = curseforge();
    let (_root, forb, _) = forb(&server);
    for (link, version) in [
        ("https://www.curseforge.com/minecraft/mc-mods/zoom", None),
        (
            "https://www.curseforge.com/minecraft/mc-mods/zoom/files/102",
            Some("102"),
        ),
        (
            "https://www.curseforge.com/minecraft/mc-mods/zoom/files/all",
            None,
        ),
    ] {
        let (project, found) = block_on(forb.project_from_link(link)).unwrap();
        assert_eq!((&*project.id, found.as_deref()), ("10", version), "{link}");
    }
    for link in [
        "https://www.curseforge.com/minecraft/mc-mods/gone",
        "https://www.curseforge.com/minecraft/worlds/zoom",
        "https://www.curseforge.com/wow/addons/zoom",
    ] {
        let result = block_on(forb.project_from_link(link));
        assert!(matches!(result, Err(ForbError::NotAProject(_))), "{link}");
    }
    assert_eq!(
        kind_in_link("texture-packs"),
        Some(ProjectKind::ResourcePack)
    );
}

/// What the author keeps from other apps arrives through the player's browser.
#[test]
fn takes_blocked_files_from_a_folder() {
    let server = curseforge();
    let (root, forb, _) = forb(&server);
    let release = block_on(forb.curseforge_release("301")).unwrap().unwrap();
    assert_eq!(release.file.url, None);
    let page = "https://www.curseforge.com/minecraft/mc-mods/paint/download/301";
    assert_eq!(release.file.page.as_deref(), Some(page));

    let downloads = root.path().join("Downloads");
    fs::create_dir(&downloads).unwrap();
    let text = jar("paint-301.zip");
    // It has the right size, but isn't the file.
    fs::write(downloads.join("other.zip"), "x".repeat(text.len())).unwrap();
    let waiting = thread::spawn({
        let (forb, folder, file) = (forb.clone(), downloads.clone(), release.file.clone());
        move || block_on(forb.wait_for_blocked_in(folder, vec![file]))
    });
    let is_shown = || !forb.blocked_downloads().is_empty();
    wait_until(is_shown);
    assert_eq!(forb.blocked_downloads()[0].page.as_deref(), Some(page));
    // Browsers add a number if there's one already.
    fs::write(downloads.join("paint-301 (1).zip"), &text).unwrap();
    waiting.join().unwrap().unwrap();
    assert!(!is_shown());
    let stored = forb.inner.dir.store_file(&release.file.sha1).unwrap();
    assert_eq!(fs::read_to_string(stored).unwrap(), text);
    assert!(downloads.join("paint-301 (1).zip").exists());

    // It's in the store by now.
    fs::remove_dir_all(&downloads).unwrap();
    block_on(forb.wait_for_blocked_in(downloads, vec![release.file])).unwrap();
}

#[test]
fn stops_waiting_for_blocked_files() {
    let server = curseforge();
    let (root, forb, _) = forb(&server);
    let release = block_on(forb.curseforge_release("301")).unwrap().unwrap();
    let waiting = thread::spawn({
        let (forb, folder) = (forb.clone(), root.path().to_path_buf());
        move || block_on(forb.wait_for_blocked_in(folder, vec![release.file]))
    });
    wait_until(|| !forb.blocked_downloads().is_empty());
    forb.stop_waiting_for_downloads();
    let result = waiting.join().unwrap();
    assert!(matches!(result, Err(ForbError::SomeNotAdded(names)) if names == ["paint-301.zip"]));
}

fn wait_until(is_done: impl Fn() -> bool) {
    for _ in 0..500 {
        if is_done() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("nothing happened");
}

#[test]
fn refuses_files_without_a_hash() {
    let mut file = file("", &FILES[0]);
    file["hashes"] = json!([]);
    let file: File = serde_json::from_value(file).unwrap();
    assert!(file.into_release(ProjectKind::Mod, None).is_err());
}

#[test]
fn ids_of_two_platforms_never_mix() {
    let server = curseforge();
    let (_root, forb, instance) = forb(&server);
    let mods = mods_folder(&forb, &instance);
    fs::create_dir(&mods).unwrap();
    fs::write(mods.join("other.jar"), "other").unwrap();
    let origin = InstalledProject {
        platform: Platform::Modrinth,
        project: "20".into(),
        version: "1".into(),
    };
    let folder = instance.game_folder();
    let changed = forb.change_record(&folder, move |_, _, record| {
        record.files.insert("mods/other.jar".into(), origin);
        Ok(())
    });
    block_on(changed).unwrap();
    block_on(forb.install_project(&instance.id, &found(&forb, 10), None, None)).unwrap();
    assert_eq!(names(&mods), ["api-201.jar", "other.jar", "zoom-102.jar"]);
}

#[test]
fn knows_the_same_file_on_both_platforms() {
    let server = curseforge();
    let (_root, forb, instance) = forb(&server);
    let mods = mods_folder(&forb, &instance);
    fs::create_dir_all(&mods).unwrap();
    let from_modrinth = [("zoom-101.jar", "zoom"), ("homemade.jar", "other")];
    for (name, _) in from_modrinth {
        fs::write(mods.join(name), jar(name)).unwrap();
    }
    let folder = instance.game_folder();
    let change = forb.change_record(&folder, move |_, _, record| {
        for (name, project) in from_modrinth {
            let origin = test_install::origin(project, "1");
            record.files.insert(format!("mods/{name}"), origin);
        }
        Ok(())
    });
    block_on(change).unwrap();

    let zoom = found(&forb, 10);
    let is_there = |installed: &[InstalledProject]| installed.iter().any(|it| it.is_of(&zoom));
    let installed = block_on(forb.installed_projects(&instance.id)).unwrap();
    assert!(!is_there(&installed));
    let installed = block_on(forb.find_twins(&instance.id)).unwrap();
    assert!(is_there(&installed));
    assert_eq!(installed.len(), 3);
    // It's saved, and nothing is asked again.
    let asked = server.asked.lock().unwrap().len();
    let installed = block_on(forb.find_twins(&instance.id)).unwrap();
    assert!(is_there(&installed));
    assert_eq!(server.asked.lock().unwrap().len(), asked);

    // The file on CurseForge takes its place.
    block_on(forb.install_project(&instance.id, &zoom, Some("102"), None)).unwrap();
    let now = names(&mods);
    assert_eq!(now, ["api-201.jar", "homemade.jar", "zoom-102.jar"]);
    let installed = block_on(forb.installed_projects(&instance.id)).unwrap();
    assert!(!installed.contains(&test_install::origin("zoom", "1")));
}
