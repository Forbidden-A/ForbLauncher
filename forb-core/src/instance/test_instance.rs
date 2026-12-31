//! Tests for making, changing and deleting instances.

use std::{
    fs,
    time::{Duration, SystemTime},
};

use futures::executor::block_on;

use super::{Instance, STAGED_NAME, config, staged_folder};
use crate::{
    Channel, CopyParts, Follows, Forb, ForbError, Game, GameVersion, GameVersions, InstanceId,
    InstancesSnapshot, LibrarySort, Loader, LoaderKind, PlayOptions, SettingsProblem, VersionKind,
    game::GameFolder, testing::forb,
};

/// Like `create_instance`, without the downloads.
fn add(forb: &Forb, name: &str) -> Instance {
    let staged = staged_folder(&forb.inner.dir.staging()).unwrap();
    fs::create_dir(staged.path().join(STAGED_NAME)).unwrap();
    let id = InstanceId::random();
    let text = config::new_config(&id, name, "26.1.2", None);
    block_on(forb.add_instance(staged, text, id, name)).unwrap()
}

pub(super) fn path(forb: &Forb, folder: &str) -> std::path::PathBuf {
    forb.inner.dir.instances().join(folder)
}

#[test]
fn same_names_get_their_own_folders() {
    let (_root, forb) = forb();
    let first = add(&forb, "My World");
    let second = add(&forb, "My World");
    assert_eq!(first.folder, "my-world");
    assert_eq!(second.folder, "my-world-2");
    assert_ne!(first.id, second.id);
    let arabic = add(&forb, "عالم");
    assert!(arabic.folder.starts_with(arabic.id.short()));

    assert_eq!(forb.instances().instances.len(), 3);
    let staging = forb.inner.dir.staging();
    assert_eq!(fs::read_dir(staging).unwrap().count(), 0);
}

#[test]
fn knows_what_was_made_from_a_modpack() {
    let (_root, forb) = forb();
    let instance = add(&forb, "Pack");
    assert!(!instance.is_modpack);
    let record = path(&forb, "pack").join("content.json");
    let pack = r#"{"platform":"modrinth","project":"a","version":"1"}"#;
    for (text, expected) in [
        (
            format!(r#"{{"version":1,"pack":{pack},"files":{{}}}}"#),
            true,
        ),
        (r#"{"version":1,"files":{}}"#.into(), false),
    ] {
        fs::write(&record, text).unwrap();
        block_on(forb.refresh_instances()).unwrap();
        assert_eq!(forb.instances().instances[0].is_modpack, expected);
    }
}

#[test]
fn renames_only_the_name() {
    let (_root, forb) = forb();
    let old = add(&forb, "Old");
    let config = path(&forb, "old").join("instance.kdl");
    let text = fs::read_to_string(&config).unwrap() + "// Mine.\n";
    fs::write(&config, text).unwrap();

    block_on(forb.rename_instance(&old.id, " New ")).unwrap();
    let new = forb.instances().instances.remove(0);
    assert_eq!((new.name.as_str(), new.folder.as_str()), ("New", "old"));
    assert_eq!(new.id, old.id);

    let text = fs::read_to_string(&config).unwrap();
    assert!(text.ends_with("// Mine.\n"));

    assert!(matches!(
        block_on(forb.rename_instance(&old.id, " ")),
        Err(ForbError::InvalidName(_))
    ));
}

#[test]
fn a_duplicate_has_its_own_worlds() {
    let (_root, forb) = forb();
    let first = add(&forb, "First");
    let world = |folder: &str| path(&forb, folder).join("minecraft/saves/world");
    fs::create_dir_all(world("first").parent().unwrap()).unwrap();
    fs::write(world("first"), "level").unwrap();

    let second =
        block_on(forb.duplicate_instance(&first.id, "Second", CopyParts::default())).unwrap();
    assert_eq!(
        (second.name.as_str(), second.folder.as_str()),
        ("Second", "second")
    );
    assert_ne!(first.id, second.id);

    fs::write(world("second"), "changed").unwrap();
    assert_eq!(fs::read_to_string(world("first")).unwrap(), "level");
    assert_eq!(forb.instances().instances.len(), 2);
}

#[test]
fn deletes_only_the_one() {
    let (_root, forb) = forb();
    let first = add(&forb, "First");
    add(&forb, "Second");
    block_on(forb.delete_instance(&first.id)).unwrap();
    assert!(!path(&forb, "first").exists());
    assert_eq!(forb.instances().instances[0].name, "Second");
    assert!(matches!(
        block_on(forb.delete_instance(&first.id)),
        Err(ForbError::UnknownInstance(_))
    ));
}

#[test]
fn running_servers_keep_their_instance() {
    let (_root, forb) = forb();
    let first = add(&forb, "First");
    let server = GameFolder::new(path(&forb, "first").join("server"));
    server.prepare_server().unwrap();
    let lock = server.lock().unwrap();
    assert!(matches!(
        block_on(forb.delete_instance(&first.id)),
        Err(ForbError::InstanceInUse(name)) if name == "first"
    ));
    assert!(path(&forb, "first").exists());

    drop(lock);
    block_on(forb.delete_instance(&first.id)).unwrap();
    assert!(!path(&forb, "first").exists());
}

#[test]
fn a_deleted_one_comes_back() {
    let (_root, forb) = forb();
    let first = add(&forb, "First");
    fs::write(path(&forb, "first").join("notes.md"), "mine").unwrap();
    block_on(forb.delete_instance(&first.id)).unwrap();
    assert_eq!(forb.instances().deleted.as_deref(), Some("First"));

    // Its folder is taken meanwhile.
    add(&forb, "First");
    block_on(forb.undo_delete()).unwrap();
    assert_eq!(forb.instances().deleted, None);
    let back = block_on(forb.find_instance(&first.id)).unwrap();
    assert_eq!(back.folder, "first-2");
    assert_eq!(block_on(forb.notes(&first.id)).unwrap(), "mine");
    block_on(forb.undo_delete()).unwrap();
    assert_eq!(forb.instances().instances.len(), 2);
}

#[test]
fn keeps_what_the_player_sorted() {
    let (root, forb) = forb();
    let (first, second) = (add(&forb, "First"), add(&forb, "Second"));
    let now = |id: &InstanceId| block_on(forb.find_instance(id)).unwrap();
    for it in [&first, &second] {
        block_on(forb.set_group(&it.id, Some("Old"))).unwrap();
    }
    block_on(forb.rename_group("Old", "With \"friends\"")).unwrap();
    assert_eq!(now(&second.id).group.as_deref(), Some("With \"friends\""));
    block_on(forb.set_group(&second.id, None)).unwrap();
    assert_eq!(now(&second.id).group, None);

    block_on(forb.set_follows(&first.id, Some(Follows::Snapshots))).unwrap();
    block_on(forb.set_channel(&first.id, Channel::Beta)).unwrap();
    block_on(forb.set_counts_playtime(&first.id, false)).unwrap();
    block_on(forb.save_notes(&first.id, "a\nb".into())).unwrap();
    let it = now(&first.id);
    assert_eq!(
        (it.follows, it.channel),
        (Some(Follows::Snapshots), Channel::Beta)
    );
    assert!(!it.counts_playtime);
    assert!(it.group.is_some());
    assert_eq!(block_on(forb.notes(&first.id)).unwrap(), "a\nb");
    assert_eq!(block_on(forb.notes(&second.id)).unwrap(), "");

    let picture = root.path().join("cat.PNG");
    fs::write(&picture, "cat").unwrap();
    // The name alone doesn't make it a picture.
    assert!(block_on(forb.set_icon(&first.id, Some(&picture))).is_err());
    let format = image::ImageFormat::Png;
    image::RgbaImage::new(2, 2)
        .save_with_format(&picture, format)
        .unwrap();
    block_on(forb.set_icon(&first.id, Some(&picture))).unwrap();
    let old = now(&first.id).icon.unwrap();
    block_on(forb.set_icon(&first.id, Some(&picture))).unwrap();
    assert!(!old.exists() && now(&first.id).icon.unwrap().exists());
    let text = root.path().join("cat.txt");
    let error = block_on(forb.set_icon(&first.id, Some(&text)));
    assert!(matches!(error, Err(ForbError::NotAPicture(_))));
    assert!(now(&first.id).icon.is_some());
    block_on(forb.set_icon(&first.id, None)).unwrap();
    assert_eq!(now(&first.id).icon, None);
}

#[test]
fn a_running_game_keeps_its_folder() {
    let (_root, forb) = forb();
    let instance = add(&forb, "Playing");
    let lock = instance.game_folder().lock().unwrap();

    let id = &instance.id;
    block_on(forb.rename_instance(id, "Renamed")).unwrap();
    for result in [
        block_on(forb.duplicate_instance(id, "Copy", CopyParts::default())).map(drop),
        block_on(forb.delete_instance(id)),
        block_on(forb.play(id, PlayOptions::default())).map(drop),
    ] {
        assert!(matches!(result, Err(ForbError::InstanceInUse(_))));
    }

    drop(lock);
    block_on(forb.duplicate_instance(id, "Copy", CopyParts::default())).unwrap();
}

#[test]
fn broken_ones_are_listed_apart() {
    let (_root, forb) = forb();
    add(&forb, "Good");
    fs::create_dir(path(&forb, "empty")).unwrap();
    fs::create_dir(path(&forb, "typo")).unwrap();
    fs::write(path(&forb, "typo").join("instance.kdl"), "nam a").unwrap();
    fs::create_dir(path(&forb, "good copy")).unwrap();
    fs::copy(
        path(&forb, "good").join("instance.kdl"),
        path(&forb, "good copy").join("instance.kdl"),
    )
    .unwrap();

    block_on(forb.refresh_instances()).unwrap();
    let snapshot = forb.instances();
    assert_eq!(snapshot.instances[0].folder, "good");
    assert_eq!(snapshot.instances.len(), 1);
    assert_eq!(snapshot.broken.len(), 2);
    assert!(matches!(
        snapshot.broken[0].error,
        ForbError::RepeatedInstance(_)
    ));
    assert!(matches!(
        &snapshot.broken[1].error,
        ForbError::InvalidSettings { problem: SettingsProblem::Unknown(name), .. } if name == "nam"
    ));

    // A copied folder can become an instance of its own.
    block_on(forb.give_new_id(&snapshot.broken[0])).unwrap();
    let snapshot = forb.instances();
    assert_eq!((snapshot.instances.len(), snapshot.broken.len()), (2, 1));
    assert_ne!(snapshot.instances[0].id, snapshot.instances[1].id);
}

#[test]
fn sorts_the_library() {
    let (_root, forb) = forb();
    let day = |count: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(count * 24 * 60 * 60);
    let mut library = InstancesSnapshot::default();
    for (name, version_id, time_played, last_played, group) in [
        ("beta", "26.1.2", 5, Some(day(1)), None),
        ("Alpha", "26.2", 0, None, None),
        ("Gamma", "own version", 9, Some(day(3)), None),
        ("Pack", "1.21.1", 1, Some(day(2)), Some("Friends")),
    ] {
        library.instances.push(Instance {
            version_id: version_id.into(),
            time_played: Duration::from_secs(time_played),
            last_played,
            group: group.map(Into::into),
            ..add(&forb, name)
        });
    }
    let release = |id: &str| GameVersion {
        id: id.into(),
        kind: VersionKind::Release,
    };
    let versions = GameVersions {
        latest_release: "26.2".into(),
        latest_snapshot: "26.2".into(),
        versions: ["26.2", "26.1.2", "1.21.1"].map(release).to_vec(),
    };
    let names = |instances: Vec<&Instance>| -> Vec<String> {
        instances.into_iter().map(|it| it.name.clone()).collect()
    };

    for (sort, expected) in [
        (LibrarySort::Name, ["Alpha", "beta", "Gamma", "Pack"]),
        (LibrarySort::LastPlayed, ["Gamma", "Pack", "beta", "Alpha"]),
        (LibrarySort::Playtime, ["Gamma", "beta", "Pack", "Alpha"]),
        (LibrarySort::Version, ["Alpha", "beta", "Pack", "Gamma"]),
    ] {
        let sorted = library.sorted(sort, Some(&versions));
        assert_eq!(names(sorted), expected, "{sort:?}");
    }
    assert_eq!(
        library.folders().into_iter().collect::<Vec<_>>(),
        [("Friends".into(), 1)]
    );

    assert_eq!(library.last_played().unwrap().name, "Gamma");
    assert_eq!(names(library.most_played()), ["Gamma", "beta", "Pack"]);
    let mut games = forb.games();
    assert_eq!(names(library.recent(&games))[0], "Gamma");
    let running = library.instances.iter().find(|it| it.name == "Alpha");
    games.games.push(Game {
        beside: None,
        id: 0,
        instance_id: running.unwrap().id.clone(),
        version_id: "26.2".into(),
        started_at: None,
        ready_at: None,
        quitting: false,
    });
    assert_eq!(names(library.recent(&games))[..2], ["Alpha", "Gamma"]);
}

#[test]
fn finds_instances_in_the_library() {
    let (_root, forb) = forb();
    let mut instance = add(&forb, "My World");
    instance.loader = Some(Loader {
        kind: LoaderKind::Fabric,
        version: "0.18.0".into(),
    });
    for text in ["", "WORLD", "26.1", "fab"] {
        assert!(instance.matches(text), "{text}");
    }
    assert!(!instance.matches("0.18"));
}
