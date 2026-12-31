//! Tests for installing projects.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use futures::executor::block_on;
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tempfile::TempDir;
use zip::ZipArchive;

use super::{
    Api, ContentFile, InstalledProject, Platform, Project, ProjectKind, ProjectSearch,
    modpack::{ReadyPack, fill},
    pack,
    record::ContentRecord,
};
use crate::{
    Dir, Export, ExportKind, Forb, ForbError, GameSettings, Hash, Instance, Loader, LoaderKind,
    download::sha1_of,
    game::GameFolder,
    http::{FakeServer, Network},
    testing::zip,
};

pub(super) const VERSION: &str = "26.1.2";

/// A mod's file, which the fake server makes out of its name.
pub(super) fn jar(name: &str) -> String {
    format!("this is {name}")
}

pub(super) fn sha1(text: &str) -> String {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), text).unwrap();
    sha1_of(file.path()).unwrap()
}

/// A project's name, a version of it, how stable that is, and what it needs, or only works
/// better with after a question mark.
pub(super) type Known = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

/// The file of a version, for a resource pack if the project ends with "pack".
pub(super) fn file_name(project: &str, id: &str) -> String {
    let ending = if project.ends_with("pack") {
        "zip"
    } else {
        "jar"
    };
    format!("{project}-{id}.{ending}")
}

/// How Modrinth lists a version, where a higher number is newer.
fn version(url: &str, (project, id, kind, needs): &Known) -> Value {
    let name = file_name(project, id);
    let text = jar(&name);
    let day = &id[..1];
    let needs = needs.iter();
    json!({
        "id": id, "project_id": project, "version_number": id, "version_type": kind,
        "date_published": format!("2026-12-0{day}T00:00:00Z"),
        "game_versions": [VERSION], "loaders": ["fabric"],
        "files": [{
            "hashes": {"sha1": sha1(&text), "sha512": hex::encode(Sha512::digest(&text))},
            "url": format!("{url}/files/{name}"),
            "filename": name, "primary": true, "size": text.len(),
        }],
        "dependencies": needs.map(|it| json!({
            "project_id": it.trim_start_matches('?'), "version_id": null,
            "dependency_type": if it.starts_with('?') { "optional" } else { "required" },
        })).collect::<Vec<_>>(),
    })
}

/// How Modrinth lists a project, where the ones that start with "old" have no new version,
/// and only "zoom" takes money.
fn full_project(name: &str) -> Value {
    let version = if name.starts_with("old") {
        "1.0"
    } else {
        VERSION
    };
    let links = ["https://ko-fi.com/zoom", "javascript:alert(1)"]
        .iter()
        .filter(|_| name == "zoom");
    json!({
        "id": name, "slug": name, "project_type": "mod", "title": name.to_uppercase(),
        "description": "", "downloads": 1, "updated": "2026-12-01T00:00:00Z",
        "loaders": ["fabric"], "game_versions": [version],
        "donation_urls": links.map(|it| json!({
            "id": "ko-fi", "platform": "Ko-fi", "url": it,
        })).collect::<Vec<_>>(),
    })
}

/// A Modrinth that only has `known`, newest first.
pub(super) fn modrinth_with(known: &'static [Known]) -> FakeServer {
    let server = FakeServer::start(Box::new(|_, _| (500, String::new())));
    let url = server.url.clone();
    server.answer_with(move |path, body| {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let asked = |id: &str| query.contains(&format!("%22{id}%22"));
        if path == "/versions" {
            let versions: Vec<_> = known
                .iter()
                .filter(|(_, id, ..)| asked(id))
                .map(|it| version(&url, it))
                .collect();
            return (200, json!(versions).to_string());
        }
        if path == "/projects" {
            let mut names: Vec<_> = known.iter().map(|it| it.0).collect();
            names.dedup();
            let projects = names.into_iter().filter(|it| asked(it)).map(full_project);
            return (200, json!(projects.collect::<Vec<_>>()).to_string());
        }
        if let Some(id) = path.strip_prefix("/v3/collection/") {
            // Everything but "lib".
            let mut projects: Vec<_> = known.iter().map(|it| it.0).collect();
            projects.retain(|it| *it != "lib");
            let found = json!({"id": id, "name": "Mine", "description": "", "projects": projects});
            let status = if id == "gone" { 404 } else { 200 };
            return (status, found.to_string());
        }
        if let Some(name) = path.strip_prefix("/files/") {
            return (200, jar(name));
        }
        let project = path.strip_prefix("/project/");
        if let Some(project) = project.and_then(|it| it.strip_suffix("/version")) {
            // Resource packs belong to no mod loader.
            let is_asked =
                !project.ends_with("pack") || !query.contains("loaders=") || asked("datapack");
            let versions: Vec<_> = known
                .iter()
                .filter(|it| is_asked && it.0 == project)
                .map(|it| version(&url, it))
                .collect();
            return (200, json!(versions).to_string());
        }

        let body: Value = serde_json::from_str(body).unwrap();
        let mut found = serde_json::Map::new();
        for hash in body["hashes"].as_array().unwrap() {
            let has_hash =
                |(project, id, ..): &&Known| *hash == *sha1(&jar(&file_name(project, id)));
            let Some(installed) = known.iter().find(has_hash) else {
                continue;
            };
            let answer = match path {
                "/version_files" => Some(installed),
                "/version_files/update" => {
                    let loaders = body["loaders"].as_array().unwrap();
                    let is_data_pack = *loaders == [json!("datapack")];
                    assert!(is_data_pack || loaders.contains(&json!("fabric")));
                    assert_eq!(body["game_versions"], json!([VERSION]));
                    let types = body["version_types"].as_array().unwrap();
                    let fits = |(project, _, kind, _): &&Known| {
                        *project == installed.0 && types.contains(&json!(kind))
                    };
                    known.iter().find(fits)
                }
                path => panic!("{path}"),
            };
            if let Some(answer) = answer {
                found.insert(hash.as_str().unwrap().into(), version(&url, answer));
            }
        }
        (200, Value::from(found).to_string())
    });
    server
}

/// Modrinth with three mods: "zoom" needs "api", which needs "lib", which needs "api".
fn modrinth() -> FakeServer {
    modrinth_with(&[
        ("zoom", "3-beta", "beta", &["api"]),
        ("zoom", "2", "release", &["api"]),
        ("zoom", "1", "release", &[]),
        ("api", "1", "release", &["lib"]),
        ("lib", "1", "release", &["api"]),
    ])
}

pub(super) fn forb(server: &FakeServer) -> (TempDir, Forb, Instance) {
    let root = tempfile::tempdir().unwrap();
    let mut forb = Forb::new(Dir::at(root.path()).unwrap()).unwrap();
    let inner = Arc::get_mut(&mut forb.inner).unwrap();
    inner.network = Network::for_tests();
    inner.platforms.api = Api(server.url.clone());
    let loader = Loader {
        kind: LoaderKind::Fabric,
        version: "0.18.0".into(),
    };
    let settings = GameSettings::default();
    let instance = forb.add_filled_instance("Mine", VERSION, Some(&loader), &settings, |folder| {
        let to = &folder.minecraft();
        Ok(fs::create_dir(to)?)
    });
    let instance = block_on(instance).unwrap();
    (root, forb, instance)
}

pub(super) fn project(id: &str) -> Project {
    Project {
        platform: Platform::Modrinth,
        kind: ProjectKind::Mod,
        id: id.into(),
        name: id.into(),
        summary: String::new(),
        author: String::new(),
        downloads: 0,
        icon: None,
        page: String::new(),
    }
}

pub(super) fn mods_folder(_forb: &Forb, instance: &Instance) -> PathBuf {
    instance.game_folder().minecraft().join("mods")
}

/// The names of the files in `folder`, sorted.
pub(super) fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap().map(|it| it.unwrap());
    let mut names: Vec<_> = entries
        .map(|it| it.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

pub(super) fn origin(project: &str, version: &str) -> InstalledProject {
    InstalledProject {
        platform: Platform::Modrinth,
        project: project.into(),
        version: version.into(),
    }
}

/// What others get when they open the exported file.
#[test]
fn exports_what_modrinth_has_as_links() {
    let server = modrinth();
    let (root, forb, instance) = forb(&server);
    let mods = mods_folder(&forb, &instance);
    fs::create_dir(&mods).unwrap();
    for name in ["zoom-1.jar", "api-1.jar.disabled"] {
        let text = jar(name.trim_end_matches(".disabled"));
        fs::write(mods.join(name), text).unwrap();
    }
    fs::write(mods.join("own.jar"), "own").unwrap();
    fs::write(mods.with_file_name("options.txt"), "fov:1\n").unwrap();

    let export = Export {
        notes: true,
        kind: ExportKind::Modrinth,
        name: "Pack".into(),
        version: "1.0".into(),
        author: String::new(),
        summary: String::new(),
        parts: vec!["mods".into(), "options.txt".into()],
    };
    let file = root.path().join("pack.mrpack");
    block_on(forb.export(&instance.id, &export, &file)).unwrap();

    let mut archive = ZipArchive::new(fs::File::open(&file).unwrap()).unwrap();
    let index = archive.by_name("modrinth.index.json").unwrap();
    let index: Value = serde_json::from_reader(index).unwrap();
    let needs = json!({"minecraft": VERSION, "fabric-loader": "0.18.0"});
    assert_eq!(index["dependencies"], needs);
    let files = index["files"].as_array().unwrap();
    let files: Vec<_> = files
        .iter()
        .map(|it| (it["path"].as_str().unwrap(), &it["env"]["client"]))
        .collect();
    let (needed, off) = (json!("required"), json!("optional"));
    assert_eq!(
        files,
        [("mods/api-1.jar", &off), ("mods/zoom-1.jar", &needed)]
    );
    let to = root.path().join("unpacked");
    pack::unpack(&file, &["overrides".into()], &to).unwrap();
    assert_eq!(names(&to), ["mods", "options.txt"]);
    assert_eq!(names(&to.join("mods")), ["own.jar"]);
}

#[test]
fn installs_what_a_mod_needs() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let mods = mods_folder(&forb, &instance);
    block_on(forb.install_project(&instance.id, &project("zoom"), None, None)).unwrap();

    // The newest one is a beta.
    assert_eq!(names(&mods), ["api-1.jar", "lib-1.jar", "zoom-2.jar"]);
    assert_eq!(
        fs::read_to_string(mods.join("api-1.jar")).unwrap(),
        jar("api-1.jar")
    );
    let installed = block_on(forb.installed_projects(&instance.id)).unwrap();
    assert_eq!(
        installed,
        [origin("api", "1"), origin("lib", "1"), origin("zoom", "2")]
    );
    assert!(forb.tasks().finished > 0);

    // Another version replaces it, even while it's switched off.
    block_on(forb.switch_file(&instance.id, "mods/zoom-2.jar", false)).unwrap();
    server.asked.lock().unwrap().clear();
    block_on(forb.install_project(&instance.id, &project("zoom"), Some("1"), None)).unwrap();
    assert_eq!(names(&mods), ["api-1.jar", "lib-1.jar", "zoom-1.jar"]);
    let asked = server.asked.lock().unwrap().join(" ");
    assert!(!asked.contains("/project/api"), "{asked}");

    fs::remove_file(mods.join("lib-1.jar")).unwrap();
    let installed = block_on(forb.installed_projects(&instance.id)).unwrap();
    assert_eq!(installed, [origin("api", "1"), origin("zoom", "1")]);
}

/// Two worlds can have different versions of the same data pack.
#[test]
fn each_world_has_its_own_data_packs() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let pack = Project {
        kind: ProjectKind::DataPack,
        ..project("terra")
    };
    let server = modrinth_with(&[
        ("terra", "2", "release", &[]),
        ("terra", "1", "release", &[]),
    ]);
    let forb = {
        let mut forb = forb;
        let inner = Arc::get_mut(&mut forb.inner).unwrap();
        inner.platforms.api = Api(server.url.clone());
        forb
    };
    let saves = instance.game_folder().minecraft().join("saves");
    for (world, version) in [("a", "1"), ("b", "2"), ("c", "2")] {
        let install = forb.install_project(&instance.id, &pack, Some(version), Some(world));
        block_on(install).unwrap();
    }
    let packs = |world: &str| names(&saves.join(world).join("datapacks"));
    assert_eq!(packs("a"), ["terra-1.jar"]);
    assert_eq!(packs("b"), ["terra-2.jar"]);
    assert_eq!(packs("c"), ["terra-2.jar"]);

    // In the same world, it's replaced.
    block_on(forb.install_project(&instance.id, &pack, Some("2"), Some("a"))).unwrap();
    assert_eq!(packs("a"), ["terra-2.jar"]);
    assert_eq!(packs("b"), ["terra-2.jar"]);
}

#[test]
fn switches_on_what_a_mod_needs() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    block_on(forb.install_project(&instance.id, &project("api"), None, None)).unwrap();
    block_on(forb.switch_file(&instance.id, "mods/api-1.jar", false)).unwrap();
    block_on(forb.install_project(&instance.id, &project("zoom"), None, None)).unwrap();
    let mods = mods_folder(&forb, &instance);
    assert_eq!(names(&mods), ["api-1.jar", "lib-1.jar", "zoom-2.jar"]);
}

#[test]
fn recognises_mods_from_elsewhere() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let mods = mods_folder(&forb, &instance);
    fs::create_dir(&mods).unwrap();
    fs::write(mods.join("renamed.jar"), jar("api-1.jar")).unwrap();
    fs::write(mods.join("homemade.jar"), "mine").unwrap();
    block_on(forb.install_project(&instance.id, &project("zoom"), None, None)).unwrap();
    assert_eq!(names(&mods), ["homemade.jar", "renamed.jar", "zoom-2.jar"]);

    // Nobody knows the homemade one.
    server.asked.lock().unwrap().clear();
    block_on(forb.installed_projects(&instance.id)).unwrap();
    assert!(server.asked.lock().unwrap().is_empty());
}

#[test]
fn installs_the_mod_that_a_resource_pack_needs() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let pack = Project {
        kind: ProjectKind::ResourcePack,
        ..project("zoom")
    };
    block_on(forb.install_project(&instance.id, &pack, None, None)).unwrap();
    let mods = names(&mods_folder(&forb, &instance));
    assert_eq!(mods, ["api-1.jar", "lib-1.jar", "zoom-2.jar"]);
    let asked = server.asked.lock().unwrap();
    let for_api = asked.iter().find(|it| it.starts_with("/project/api"));
    assert!(for_api.unwrap().contains("loaders="));
    let for_pack = asked.iter().find(|it| it.starts_with("/project/zoom"));
    assert!(!for_pack.unwrap().contains("loaders="));
}

#[test]
fn says_when_nothing_fits() {
    let server = modrinth();
    let (_root, forb, instance) = forb(&server);
    let result = block_on(forb.install_project(&instance.id, &project("other"), None, None));
    assert!(matches!(result, Err(ForbError::NothingFits(name)) if name == "other"));

    let settings = GameSettings::default();
    let vanilla = forb.add_filled_instance("Vanilla", VERSION, None, &settings, |_| Ok(()));
    let vanilla = block_on(vanilla).unwrap();
    let result = block_on(forb.install_project(&vanilla.id, &project("zoom"), None, None));
    assert!(matches!(result, Err(ForbError::NoLoader)));
}

#[test]
fn fills_an_instance() {
    let root = tempfile::tempdir().unwrap();
    let dir = Dir::at(root.path().join("forb")).unwrap();
    let file = |path: &str, off: bool| {
        let text = jar(path);
        let sha1 = sha1(&text);
        let stored = dir.store_file(&sha1).unwrap();
        fs::create_dir_all(stored.parent().unwrap()).unwrap();
        fs::write(stored, text).unwrap();
        ContentFile {
            path: path.into(),
            url: Some(String::new()),
            page: None,
            mirrors: Vec::new(),
            hash: Hash::sha1(&sha1),
            sha1,
            size: 0,
            origin: Some(origin(path, "1")),
            off,
        }
    };
    let files = vec![
        file("mods/a.jar", false),
        file("mods/b.jar", true),
        file("resourcepacks/c.zip", false),
    ];
    let pack = root.path().join("pack.mrpack");
    zip(&pack, &[("overrides/options.txt", "lang:ar_sa")]);

    let folder = GameFolder::new(root.path().join("instance"));
    let minecraft = folder.minecraft();
    fs::create_dir(root.path().join("instance")).unwrap();
    let (overrides, icon) = (["overrides".into()], b"\x89PNG and more".to_vec());
    let from = origin("pack", "7");
    let pack = ReadyPack {
        version_id: VERSION.into(),
        files,
        zip: pack,
        overrides: overrides.into(),
    };
    fill(&dir, &folder, pack, Some(from.clone()), Some(icon)).unwrap();

    assert_eq!(names(&minecraft), ["mods", "options.txt", "resourcepacks"]);
    // Optional mods start switched off.
    assert_eq!(names(&minecraft.join("mods")), ["a.jar", "b.jar.disabled"]);
    assert_eq!(names(&minecraft.join("resourcepacks")), ["c.zip"]);
    assert_eq!(folder.icon().unwrap().extension(), Some("png".as_ref()));
    let record = ContentRecord::load(&folder.content());
    assert_eq!(record.pack, Some(from));
    assert_eq!(record.files["mods/b.jar"], origin("mods/b.jar", "1"));
}

#[test]
#[ignore = "needs the internet"]
fn works_with_the_real_modrinth() {
    let server = modrinth();
    let (_root, mut forb, instance) = forb(&server);
    Arc::get_mut(&mut forb.inner).unwrap().platforms.api = Api::default();

    let search = ProjectSearch {
        platform: Platform::Modrinth,
        kind: ProjectKind::Mod,
        text: "sodium".into(),
        version_id: Some(VERSION.into()),
        loader: Some(LoaderKind::Fabric),
        categories: Vec::new(),
        sort: crate::ProjectSort::Best,
        skip: 0,
    };
    let found = block_on(forb.search_projects(&search)).unwrap();
    let sodium = found.projects.iter().find(|it| it.id == "AANobbMI");
    block_on(forb.install_project(&instance.id, sodium.unwrap(), None, None)).unwrap();
    let mods = names(&mods_folder(&forb, &instance));
    assert!(mods.iter().any(|it| it.starts_with("sodium")), "{mods:?}");
}
