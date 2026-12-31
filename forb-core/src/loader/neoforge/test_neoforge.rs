//! Tests for NeoForge's installers.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use futures::executor::block_on;
use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{Installer, NeoForgeVersions, filled, version_prefix};
use crate::{
    Forb, ForbError, Loader, LoaderKind, TaskKind, mojang::models::VersionJson, testing::forb,
};

const TOOL: &str = "test/tool/1/tool-1.jar";
/// What the installer makes.
const PATCHED: &str = "net/neoforged/neoforge/21.1.268/neoforge-21.1.268-client.jar";
const TOOL_SHA1: &str = "0000000000000000000000000000000000000000";

fn loader() -> Loader {
    Loader {
        kind: LoaderKind::NeoForge,
        version: "21.1.268".into(),
    }
}

fn jar(path: &Path, files: &[(&str, &str)]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut jar = ZipWriter::new(File::create(path).unwrap());
    for (name, text) in files {
        jar.start_file(*name, SimpleFileOptions::default()).unwrap();
        jar.write_all(text.as_bytes()).unwrap();
    }
    jar.finish().unwrap();
}

/// An installer with one processor for each side.
fn installer_jar(forb: &Forb) -> PathBuf {
    let install = format!(
        r#"{{
            "minecraft": "1.21.1",
            "data": {{
                "PATCHED": {{ "client": "[net.neoforged:neoforge:21.1.268:client]" }},
                "UNUSED": {{ "client": "[test:unused:1]" }},
                "PATCHES": {{ "client": "/data/client.lzma" }},
                "WORD": {{ "client": "'a word'" }}
            }},
            "processors": [
                {{ "sides": ["server"], "jar": "test:missing:1", "args": [] }},
                {{
                    "jar": "test:tool:1",
                    "classpath": ["test:tool:1"],
                    "args": ["{{MINECRAFT_JAR}}", "{{PATCHES}}", "{{WORD}}", "[test:tool:1]", "{{PATCHED}}", "{{ROOT}}/libraries/"]
                }}
            ],
            "libraries": [{{
                "name": "test:tool:1",
                "downloads": {{ "artifact": {{ "path": "{TOOL}", "url": "https://maven.invalid/tool.jar", "sha1": "{TOOL_SHA1}", "size": 1 }} }}
            }}]
        }}"#
    );
    // Forge lists what its installer makes, without an address.
    let version = format!(
        r#"{{ "id": "neoforge-21.1.268", "mainClass": "a.B", "libraries": [{{
            "name": "net.neoforged:neoforge:21.1.268:client",
            "downloads": {{ "artifact": {{ "path": "{PATCHED}", "url": "", "sha1": "{TOOL_SHA1}", "size": 1 }} }}
        }}] }}"#
    );
    let path = forb.inner.dir.loader_cache().join("installer.jar");
    jar(
        &path,
        &[
            ("install_profile.json", &install),
            ("version.json", &version),
            ("data/client.lzma", "patches"),
        ],
    );

    let tool = forb.inner.dir.library(TOOL).unwrap();
    let manifest = "Manifest-Version: 1.0\r\nMain-Class: tool.Main\r\n";
    jar(&tool, &[("META-INF/MANIFEST.MF", manifest)]);
    path
}

/// A script in Java's place.
fn java(root: &TempDir, script: &str) -> PathBuf {
    let path = root.path().join("java");
    fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn install(forb: &Forb, java: &Path) -> crate::ForbResult<()> {
    let task = forb.start_task(TaskKind::PrepareVersion {
        version_id: "1.21.1".into(),
        loader: Some(loader()),
    });
    let jar = installer_jar(forb);
    let installer = block_on(Installer::read(loader(), "1.21.1", jar))?;
    block_on(installer.run(forb, java, &task))
}

#[test]
fn runs_the_processors_and_remembers_what_they_made() {
    let (root, forb) = forb();
    // -cp, the classpath, the class, then the processor's own arguments.
    let java = java(
        &root,
        "[ \"$3\" = tool.Main ] || exit 1\n[ \"$6\" = 'a word' ] || exit 2\n[ -f \"$7\" ] || exit 3\n\
         [ \"$(cat \"$5\")\" = patches ] || exit 4\nprintf patched > \"$8\"\n\
         mkdir -p \"$9/deep\"; printf extra > \"$9/deep/extra.jar\"\n",
    );
    install(&forb, &java).unwrap();

    let dir = &forb.inner.dir;
    let patched = dir.library(PATCHED).unwrap();
    assert_eq!(fs::read_to_string(&patched).unwrap(), "patched");

    let saved = || block_on(forb.saved_profile(&loader(), "1.21.1")).unwrap();
    let profile = saved().unwrap();
    let made: Vec<_> = profile.made.iter().map(|it| it.path.as_str()).collect();
    assert_eq!(made, ["deep/extra.jar", PATCHED]);
    assert_eq!(profile.main_class, "a.B");
    assert_eq!(fs::read_dir(dir.staging()).unwrap().count(), 0);

    // A damaged file means installing it again.
    fs::write(&patched, "broken").unwrap();
    assert_eq!(saved(), None);
    install(&forb, &java).unwrap();
    assert!(saved().is_some());
}

#[test]
fn an_installer_has_to_make_what_the_game_needs() {
    let (root, forb) = forb();
    match install(&forb, &java(&root, "exit 0")).unwrap_err() {
        ForbError::BrokenLoader { reason, .. } => assert!(reason.contains(PATCHED)),
        error => panic!("{error}"),
    }
    assert_eq!(
        block_on(forb.saved_profile(&loader(), "1.21.1")).unwrap(),
        None
    );
}

#[test]
fn a_failed_processor_leaves_nothing_behind() {
    let (root, forb) = forb();
    let java = java(&root, "printf half > \"$8\"; echo why >&2; exit 1");
    match install(&forb, &java).unwrap_err() {
        ForbError::BrokenLoader { reason, .. } => {
            assert_eq!(reason, "test:tool:1 failed: why");
        }
        error => panic!("{error}"),
    }
    assert!(!forb.inner.dir.libraries().join("net").exists());
    assert_eq!(
        block_on(forb.saved_profile(&loader(), "1.21.1")).unwrap(),
        None
    );
}

#[test]
fn refuses_an_installer_for_another_version() {
    let (_root, forb) = forb();
    let jar = installer_jar(&forb);
    let result = block_on(Installer::read(loader(), "1.21.4", jar));
    assert!(matches!(result, Err(ForbError::BrokenLoader { .. })));
}

/// NeoForge's real files on top of Mojang's 1.21.1.
#[test]
fn changes_minecraft_1_21_1() {
    let (_root, forb) = forb();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/loaders");
    let read = |name| fs::read_to_string(fixtures.join(name)).unwrap();
    let path = forb.inner.dir.loader_cache().join("installer.jar");
    let install = read("neoforge-21.1.268-install_profile.json");
    let version = read("neoforge-21.1.268-version.json");
    jar(
        &path,
        &[
            ("install_profile.json", &install),
            ("version.json", &version),
        ],
    );

    let installer = block_on(Installer::read(loader(), "1.21.1", path)).unwrap();
    assert_eq!(installer.library_files(&forb.inner.dir).unwrap().len(), 70);

    let mut version = VersionJson::fixture("1.21.1");
    let before = version.libraries.len();
    installer.profile.apply(&mut version);
    assert_eq!(
        version.main_class,
        "cpw.mods.bootstraplauncher.BootstrapLauncher"
    );
    assert_eq!(version.launch_name.as_deref(), Some("neoforge-21.1.268"));
    assert!(version.libraries.len() < before + 47);
    // No library is there in two versions.
    let names: Vec<_> = version
        .libraries
        .iter()
        .map(|it| {
            let parts: Vec<_> = it.name.split(':').collect();
            let classifier = parts.get(3).copied().unwrap_or_default();
            format!("{}:{}:{classifier}", parts[0], parts[1])
        })
        .collect();
    let unique: HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
}

#[test]
fn lists_the_versions_for_a_minecraft_version() {
    let versions = [
        "21.0.167",
        "21.1.1-beta",
        "21.1.9",
        "21.1.10",
        "21.10.5",
        "26.1.0.0-alpha.1+snapshot-1",
        "26.1.0.5-beta",
        "26.1.2.3",
        "26.4.1.5-beta",
    ];
    let versions = NeoForgeVersions {
        versions: versions.map(Into::into).into(),
    };
    let listed = |id| {
        let listed = versions
            .listed(id)
            .into_iter()
            .map(|it| (it.version, it.stable));
        listed.collect::<Vec<_>>()
    };
    let expected = |version: &str, stable| (version.to_owned(), stable);

    assert_eq!(listed("1.21"), [expected("21.0.167", true)]);
    assert_eq!(
        listed("1.21.1"),
        [
            expected("21.1.10", true),
            expected("21.1.9", true),
            expected("21.1.1-beta", false)
        ]
    );
    assert_eq!(listed("1.21.10"), [expected("21.10.5", true)]);
    assert_eq!(listed("26.1"), [expected("26.1.0.5-beta", false)]);
    assert_eq!(listed("26.1.2"), [expected("26.1.2.3", true)]);
    assert_eq!(listed("26.4.1"), [expected("26.4.1.5-beta", false)]);
    for id in ["1.20.1", "1.8.9", "26.1-snapshot-3", "b1.7.3", ""] {
        assert_eq!(listed(id), []);
    }
}

#[test]
fn prefixes() {
    assert_eq!(version_prefix("1.20.2").as_deref(), Some("20.2."));
    assert_eq!(version_prefix("26.1").as_deref(), Some("26.1.0."));
}

#[test]
fn fills_names() {
    let values = [("ROOT".to_owned(), "/r".to_owned())].into();
    for (argument, expected) in [
        ("{ROOT}/libraries/", "/r/libraries/"),
        ("--x", "--x"),
        ("{NEW}{ROOT}", "{NEW}/r"),
        ("a{", "a{"),
    ] {
        assert_eq!(filled(argument, &values), expected);
    }
}
