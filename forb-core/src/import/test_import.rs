//! Tests for importing from other launchers.

use std::{fs, path::Path};

use futures::executor::block_on;
use tempfile::TempDir;

use super::{ImportProblem, OtherLauncher, others, prism::Prism, shared_instance};
use crate::{
    Commands, Dir, Export, ExportKind, Forb, GameSettings, Loader, LoaderKind, StartIn,
    WindowSettings,
    testing::{forb, zip},
};

fn instance(root: &Path, folder: &str, config: &str, components: &str) {
    let path = root.join(folder);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("instance.cfg"), config).unwrap();
    let pack = format!(r#"{{"components":[{components}],"formatVersion":1}}"#);
    fs::write(path.join("mmc-pack.json"), pack).unwrap();
}

#[test]
fn lists_what_prism_has() {
    let root = tempfile::tempdir().unwrap();
    let instances = root.path().join("instances");
    let part = |uid: &str, version: &str| format!(r#"{{"uid":"{uid}","version":"{version}"}}"#);
    let minecraft = part("net.minecraft", "1.21.1");
    let lwjgl = part("org.lwjgl3", "3.3.3");
    let with = |other: String| format!("{lwjgl},{minecraft},{other}");

    instance(
        &instances,
        "a",
        "name=Zebra",
        &format!("{lwjgl},{minecraft}"),
    );
    instance(
        &instances,
        "b",
        "[General]\nname=All the Mods 10",
        &with(part("net.neoforged", "21.1.268")),
    );
    let fabric = part("net.fabricmc.fabric-loader", "0.16.10");
    let intermediary = part("net.fabricmc.intermediary", "1.21.1");
    instance(
        &instances,
        "c",
        "",
        &with(format!("{intermediary},{fabric}")),
    );
    instance(
        &instances,
        "d",
        "name=d",
        &with(part("net.minecraftforge", "47")),
    );
    instance(
        &instances,
        "e",
        "name=e",
        &with(part("org.example.agent", "1")),
    );
    instance(&instances, "f", "name=f", &lwjgl);
    let off = r#"{"uid":"net.minecraftforge","version":"47","disabled":true}"#;
    instance(&instances, "g", "name=g", &with(off.into()));
    fs::create_dir(instances.join("_LAUNCHER_TEMP")).unwrap();
    fs::write(instances.join("instgroups.json"), "{}").unwrap();

    let listed = |root: &Path| {
        let prism = Prism::at(root.into(), "prismlauncher.cfg");
        let found = prism.candidates(OtherLauncher::Prism).unwrap().into_iter();
        let mut found: Vec<_> = found.map(|it| it.instance).collect();
        found.sort_by_key(|it| it.name.to_lowercase());
        found
    };
    let loader = |kind, version: &str| {
        Some(Loader {
            kind,
            version: version.into(),
        })
    };
    let expected = [
        (
            "All the Mods 10",
            loader(LoaderKind::NeoForge, "21.1.268"),
            None,
        ),
        ("c", loader(LoaderKind::Fabric, "0.16.10"), None),
        ("d", loader(LoaderKind::Forge, "47"), None),
        (
            "e",
            None,
            Some(ImportProblem::OwnPart("org.example.agent".into())),
        ),
        ("f", None, Some(ImportProblem::Unreadable)),
        ("g", None, None),
        ("Zebra", None, None),
    ];
    let found = listed(root.path());
    assert_eq!(found.len(), expected.len());
    for (instance, (name, loader, problem)) in found.iter().zip(expected) {
        assert_eq!(instance.name, name);
        assert_eq!(instance.loader, loader, "{name}");
        assert_eq!(instance.problem, problem, "{name}");
        if name != "f" {
            assert_eq!(instance.version_id, "1.21.1");
        }
    }

    assert_eq!(listed(&root.path().join("missing")), []);
}

#[test]
fn takes_over_the_settings() {
    let root = tempfile::tempdir().unwrap();
    let read = |config: &str, of_prism: &str| {
        instance(&root.path().join("instances"), "a", config, "");
        fs::write(root.path().join("prismlauncher.cfg"), of_prism).unwrap();
        let prism = Prism::at(root.path().into(), "prismlauncher.cfg");
        let mut found = prism.candidates(OtherLauncher::Prism).unwrap();
        found.remove(0).settings
    };
    let of_prism = "[General]\nMaxMemAlloc=6144\nJvmArgs=-Dall=1\nEnv={}\n";

    let settings = read(
        "[General]\nOverrideMemory=true\nMaxMemAlloc=8192\nOverrideJavaArgs=true\n\
         JvmArgs=\"-XX:+UseZGC -Da=b\"\nOverrideEnv=true\nEnv=\"{\\\"A\\\":\\\"1\\\"}\"\n",
        of_prism,
    );
    assert_eq!(
        settings,
        GameSettings {
            memory_mb: Some(8192),
            java_arguments: Some(vec!["-XX:+UseZGC".into(), "-Da=b".into()]),
            environment: [("A".into(), "1".into())].into(),
            ..GameSettings::default()
        }
    );
    // Prism keeps values that are switched off, and uses its own ones instead.
    let off = "OverrideMemory=false\nMaxMemAlloc=8192\nJvmArgs=-Xmx1G\nEnv={}\n";
    assert_eq!(
        read(off, of_prism),
        GameSettings {
            memory_mb: Some(6144),
            java_arguments: Some(vec!["-Dall=1".into()]),
            ..GameSettings::default()
        }
    );
    assert_eq!(read(off, ""), GameSettings::default());

    let more = "[General]\nOverrideWindow=true\nMinecraftWinWidth=1280\nMinecraftWinHeight=720\n\
                OverrideCommands=true\nPreLaunchCommand=echo hi\nWrapperCommand=\n\
                JoinServerOnLaunch=true\nJoinServerOnLaunchAddress=a.net\n";
    assert_eq!(
        read(more, ""),
        GameSettings {
            window: WindowSettings {
                size: Some((1280, 720)),
                fullscreen: None,
            },
            commands: Commands {
                before: Some("echo hi".into()),
                ..Commands::default()
            },
            start_in: Some(StartIn::Server("a.net".into())),
            ..GameSettings::default()
        }
    );
}

#[test]
fn reads_other_launchers() {
    let root = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "curseforge/ATM/minecraftinstance.json",
        r#"{"name":"ATM 10","gameVersion":"1.21.1","isMemoryOverride":true,"allocatedMemory":8192,
            "baseModLoader":{"name":"neoforge-21.1.200"},"lastPlayed":"2026-12-01T10:00:00Z"}"#,
    );
    write(
        "gd/one/instance.json",
        r#"{"name":"GD","seconds_played":60,"last_played":null,"icon":null,"game_configuration":
            {"version":{"release":"1.20.1","modloaders":[{"type":"Forge","version":"1.20.1-47.2.0"}]}}}"#,
    );
    write(
        "at/two/instance.json",
        r#"{"id":"1.20.1","launcher":{"name":"AT","loaderVersion":{"type":"Fabric","version":"0.16.0"},
            "maximumMemory":4096}}"#,
    );
    write(
        "official/launcher_profiles.json",
        r#"{"profiles":{"a":{"name":"","lastVersionId":"latest-release"},
            "b":{"name":"Mods","lastVersionId":"fabric-loader-0.16.0-1.21.1","gameDir":"/x"}}}"#,
    );
    write(
        "official/versions/fabric-loader-0.16.0-1.21.1/fabric-loader-0.16.0-1.21.1.json",
        r#"{"inheritsFrom":"1.21.1","libraries":[{"name":"net.fabricmc:fabric-loader:0.16.0"}]}"#,
    );

    for name in [
        "assets/a",
        "launcher_accounts.json",
        "launcher_msa_credentials.bin",
    ] {
        write(&format!("official/{name}"), "");
    }

    let database = rusqlite::Connection::open(root.path().join("app.db")).unwrap();
    database
        .execute_batch(
            "CREATE TABLE profiles (path, name, icon_path, game_version, mod_loader,
                mod_loader_version, last_played, submitted_time_played, recent_time_played);
             INSERT INTO profiles VALUES
                ('Fast', 'Fast', NULL, '1.21.1', 'quilt', '0.27.0', 1700000000, 100, 20);",
        )
        .unwrap();
    drop(database);
    fs::create_dir_all(root.path().join("profiles/Fast")).unwrap();

    let found = |launcher, folder: &str| {
        let mut found: Vec<_> = others::candidates_in(launcher, &root.path().join(folder))
            .unwrap()
            .into_iter()
            .map(|it| {
                assert_eq!(it.instance.problem, None);
                let loader = it.instance.loader.map(|it| it.to_string());
                let about = (it.instance.name, it.instance.version_id, loader);
                (
                    about,
                    it.settings.memory_mb,
                    it.details.time_played.as_secs(),
                )
            })
            .collect();
        found.sort();
        found
    };
    let about = |name: &str, version: &str, loader: Option<&str>| {
        (name.into(), version.into(), loader.map(Into::into))
    };
    assert_eq!(
        found(OtherLauncher::CurseForge, "curseforge"),
        [(
            about("ATM 10", "1.21.1", Some("NeoForge 21.1.200")),
            Some(8192),
            0
        )]
    );
    assert_eq!(
        found(OtherLauncher::GdLauncher, "gd"),
        [(about("GD", "1.20.1", Some("Forge 47.2.0")), None, 60)]
    );
    assert_eq!(
        found(OtherLauncher::AtLauncher, "at"),
        [(about("AT", "1.20.1", Some("Fabric 0.16.0")), Some(4096), 0)]
    );
    assert_eq!(
        found(OtherLauncher::Official, "official"),
        [
            (about("Latest release", "latest-release", None), None, 0),
            (about("Mods", "1.21.1", Some("Fabric 0.16.0")), None, 0)
        ]
    );
    // Who's signed in there is nobody else's business.
    let official = root.path().join("official");
    let candidates = others::candidates_in(OtherLauncher::Official, &official).unwrap();
    for it in candidates {
        let mut left_out = it.left_out;
        left_out.sort();
        if it.minecraft == official {
            let expected = [
                "assets",
                "launcher_accounts.json",
                "launcher_msa_credentials.bin",
                "launcher_profiles.json",
                "versions",
            ];
            assert_eq!(left_out, expected);
        } else {
            assert!(left_out.is_empty());
        }
    }
    assert_eq!(
        found(OtherLauncher::ModrinthApp, ""),
        [(about("Fast", "1.21.1", Some("Quilt 0.27.0")), None, 120)]
    );
}

#[test]
fn opens_what_it_exported() {
    let (root, forb) = forb();
    let loader = Loader {
        kind: LoaderKind::Quilt,
        version: "0.27.0".into(),
    };
    let settings = GameSettings::default();
    let instance = forb.add_filled_instance("Mine", "1.21.1", Some(&loader), &settings, |folder| {
        let to = &folder.minecraft();
        fs::create_dir_all(to.join("saves/World"))?;
        fs::write(to.join("saves/World/level.dat"), "world")?;
        fs::create_dir(to.join("logs"))?;
        fs::write(to.join("options.txt"), "lang:ar_sa")?;
        Ok(fs::write(to.with_file_name("notes.md"), "a\\b\nc")?)
    });
    let instance = block_on(instance).unwrap();

    let parts = block_on(forb.export_parts(&instance.id)).unwrap();
    let names: Vec<_> = parts.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["options.txt", "saves"]);
    let export = Export {
        notes: true,
        kind: ExportKind::Instance,
        name: "Shared".into(),
        version: String::new(),
        author: String::new(),
        summary: String::new(),
        parts: names.into_iter().map(Into::into).collect(),
    };
    let zip = root.path().join("shared.zip");
    block_on(forb.export(&instance.id, &export, &zip)).unwrap();

    let opened = shared_instance(&zip, &forb.inner.dir.staging()).unwrap();
    let (_staged, found) = opened.unwrap();
    assert_eq!(found.instance.name, "Shared");
    assert_eq!(found.instance.version_id, "1.21.1");
    assert_eq!(found.instance.loader, Some(loader));
    assert_eq!(found.instance.problem, None);
    assert_eq!(found.details.notes, "a\\b\nc");
    let level = found.minecraft.join("saves/World/level.dat");
    assert_eq!(fs::read_to_string(level).unwrap(), "world");
}

#[cfg(unix)]
#[test]
fn copies_what_links_point_to() {
    use std::os::unix::fs::symlink;

    use crate::game::copy_with_links;

    let root = tempfile::tempdir().unwrap();
    let from = root.path().join("minecraft");
    let shared = root.path().join("shared");
    fs::create_dir_all(from.join("saves/World")).unwrap();
    fs::create_dir(&shared).unwrap();
    fs::write(from.join("saves/World/level.dat"), "world").unwrap();
    fs::write(shared.join("mod.jar"), "mod").unwrap();
    symlink(&shared, from.join("mods")).unwrap();
    symlink(shared.join("mod.jar"), from.join("one.jar")).unwrap();
    symlink(root.path().join("gone"), from.join("broken")).unwrap();
    symlink(&from, shared.join("loop")).unwrap();

    let to = root.path().join("copy");
    copy_with_links(&from, &to).unwrap();
    for (path, text) in [
        ("saves/World/level.dat", "world"),
        ("mods/mod.jar", "mod"),
        ("one.jar", "mod"),
    ] {
        assert_eq!(fs::read_to_string(to.join(path)).unwrap(), text);
        assert!(!to.join(path).is_symlink());
    }
    assert!(!to.join("mods").is_symlink());
    assert!(!to.join("broken").exists());
    assert_eq!(fs::read_dir(to.join("mods/loop")).unwrap().count(), 0);

    // An instance that never ran has no folder yet.
    copy_with_links(&root.path().join("missing"), &root.path().join("empty")).unwrap();
    assert!(root.path().join("empty").is_dir());
}

#[test]
fn fills_a_new_instance() {
    let root: TempDir = tempfile::tempdir().unwrap();
    let forb = Forb::new(Dir::at(root.path()).unwrap()).unwrap();
    let settings = GameSettings {
        memory_mb: Some(8192),
        ..GameSettings::default()
    };
    let loader = Loader {
        kind: LoaderKind::Fabric,
        version: "0.16.10".into(),
    };
    let instance =
        block_on(
            forb.add_filled_instance("Mine", "1.21.1", Some(&loader), &settings, |folder| {
                let to = &folder.minecraft();
                fs::create_dir(to)?;
                Ok(fs::write(to.join("options.txt"), "lang:ar_sa")?)
            }),
        )
        .unwrap();

    assert_eq!(instance.loader, Some(loader));
    let read = block_on(forb.instance_settings(&instance.id)).unwrap();
    assert_eq!(read, settings);
    let folder = instance.minecraft_folder();
    assert!(folder.join("options.txt").is_file());
}

#[test]
fn knows_every_neoforge() {
    let root = tempfile::tempdir().unwrap();
    let id = "neoforge-21.1.268";
    let version = root.path().join("versions").join(id);
    fs::create_dir_all(&version).unwrap();
    let real = "tests/fixtures/loaders/neoforge-21.1.268-version.json";
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join(real);
    fs::copy(real, version.join(format!("{id}.json"))).unwrap();
    let profiles = format!(r#"{{"profiles":{{"a":{{"lastVersionId":"{id}"}}}}}}"#);
    fs::write(root.path().join("launcher_profiles.json"), profiles).unwrap();
    let found = others::candidates_in(OtherLauncher::Official, root.path()).unwrap();
    assert_eq!(found[0].instance.problem, None);
    let loader = found[0].instance.loader.as_ref().map(ToString::to_string);
    assert_eq!(loader.as_deref(), Some("NeoForge 21.1.268"));

    // The first one was still a version of Forge.
    let folder = root.path().join("old/a");
    fs::create_dir_all(&folder).unwrap();
    let old = r#"{"gameVersion":"1.20.1","baseModLoader":{"name":"neoforge-47.1.106"}}"#;
    fs::write(folder.join("minecraftinstance.json"), old).unwrap();
    let old = root.path().join("old");
    let found = others::candidates_in(OtherLauncher::CurseForge, &old).unwrap();
    let problem = ImportProblem::Loader("NeoForge 1.20.1".into());
    assert_eq!(found[0].instance.problem, Some(problem));
}

#[test]
fn modpacks_can_bring_an_instance_cfg() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("pack.zip");
    for index in ["modrinth.index.json", "manifest.json"] {
        zip(
            &path,
            &[("overrides/instance.cfg", "name=a"), (index, "{}")],
        );
        assert!(
            shared_instance(&path, root.path()).unwrap().is_none(),
            "{index}"
        );
    }
}
