use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime},
};

use async_process::{Command, Stdio};
use chrono::Local;
use futures::{
    executor::block_on,
    future::{join, select},
    pin_mut,
};
use serde_json::json;
use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{
    GameFolder, GameLink, MAX_LOG_ENTRIES, PlayState, Redactor, ensure_playable, log::Parsed,
    running::SANDBOX,
};
use crate::{
    Forb, ForbError, GameSettings, InstanceId, TaskPhase,
    instance::Played,
    mojang::models::VersionJson,
    sandbox::Reports,
    testing::{add, forb},
};

pub(super) fn redactor() -> Redactor {
    Redactor::new(None, &[])
}

/// A shell script in a game's place.
fn script(text: &str, folder: &TempDir) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", text])
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// The background `sleep` keeps the output open.
#[test]
#[cfg_attr(windows, ignore = "needs a Unix shell")]
fn collects_output_and_ends_with_the_game() {
    let (root, forb) = forb();
    let (handle, quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    let command = script("echo out; printf '\\377x\\n' >&2; sleep 5 & exit 3", &root);

    let start = Instant::now();
    let status = block_on(handle.run(command, quit_asked, &redactor())).unwrap();
    assert_eq!(status.code(), Some(3));
    assert!(start.elapsed() < Duration::from_secs(4));

    let mut texts: Vec<_> = handle.take_log().into_iter().map(|it| it.text).collect();
    texts.sort();
    assert_eq!(texts, ["out", "\u{fffd}x"]);
}

#[test]
#[cfg_attr(windows, ignore = "needs a Unix shell")]
fn runs_the_players_commands() {
    let (root, forb) = forb();
    let (handle, _quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    let file = root.path().join("made by it");
    let variables = [
        ("INST_NAME", "My World".into()),
        ("FILE", file.clone().into()),
    ];
    let redactor = redactor();
    let run = |command| block_on(handle.run_command(command, &variables, &redactor));

    run("echo \"$INST_NAME\"; touch \"$FILE\"; sleep 5 &").unwrap();
    assert!(file.exists());
    run(" ").unwrap();
    let error = run("echo no >&2; exit 4").unwrap_err();
    assert!(matches!(&error, ForbError::CommandFailed { command, .. } if command.ends_with('4')));
    let texts: Vec<_> = handle.take_log().into_iter().map(|it| it.text).collect();
    assert_eq!(texts, ["My World", "no"]);
}

#[test]
#[cfg_attr(windows, ignore = "needs a Unix shell")]
fn a_quitting_game_still_saves_and_logs() {
    let (root, forb) = forb();
    let (handle, quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    let id = handle.id;
    let command = script(
        "trap 'echo saved; exit 7' TERM; echo ready; while true; do sleep 0.05; done",
        &root,
    );

    // Too early, it hasn't started.
    forb.quit_game(id);
    let redactor = redactor();
    let run = handle.run(command, quit_asked, &redactor);
    let quit = async {
        let mut seen = 0;
        while forb.game_log(id, 0).is_empty() {
            seen = forb.wait_for_change(seen).await;
        }
        assert!(!forb.games().games[0].quitting);
        forb.quit_game(id);
        forb.quit_game(id);
        assert!(forb.games().games[0].quitting);
    };
    let (status, ()) = block_on(join(run, quit));

    assert_eq!(status.unwrap().code(), Some(7));
    let texts: Vec<_> = handle.take_log().into_iter().map(|it| it.text).collect();
    assert_eq!(texts, ["ready", "saved"]);
}

#[test]
#[cfg_attr(windows, ignore = "needs a Unix shell")]
fn dropping_lets_the_game_save_and_keeps_its_lock() {
    let (root, forb) = forb();
    let folder = GameFolder::new(root.path().join("game"));
    fs::create_dir(root.path().join("game")).unwrap();
    let (handle, quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    let mut command = script(
        "trap 'sleep 0.5; echo world > saved; exit 0' TERM; echo ready; \
             while true; do sleep 0.05; done",
        &root,
    );
    command.stdin(Stdio::from(folder.lock().unwrap()));

    {
        let redactor = redactor();
        let run = handle.run(command, quit_asked, &redactor);
        let ready = async {
            let mut seen = 0;
            while forb.game_log(handle.id, 0).is_empty() {
                seen = forb.wait_for_change(seen).await;
            }
        };
        pin_mut!(run, ready);
        block_on(select(run, ready));
    }
    assert!(matches!(
        folder.lock().unwrap_err(),
        ForbError::InstanceInUse(_)
    ));

    let start = Instant::now();
    while folder.lock().is_err() && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        fs::read_to_string(root.path().join("saved")).unwrap(),
        "world\n"
    );
}

/// The game keeps the lock after Forb is gone.
#[cfg(windows)]
#[test]
fn a_game_keeps_its_lock_and_its_output_is_read() {
    let (root, forb) = forb();
    let folder = GameFolder::new(root.path().join("game"));
    fs::create_dir(root.path().join("game")).unwrap();
    let (handle, quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    let mut command = Command::new("cmd");
    command
        .args(["/D", "/C", "echo ready& ping -n 3 127.0.0.1 >nul& exit 3"])
        .stdin(Stdio::from(folder.lock().unwrap()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let redactor = redactor();
    let run = handle.run(command, quit_asked, &redactor);
    let is_locked = async {
        let mut seen = 0;
        while forb.game_log(handle.id, 0).is_empty() {
            seen = forb.wait_for_change(seen).await;
        }
        matches!(folder.lock(), Err(ForbError::InstanceInUse(_)))
    };
    let (status, is_locked) = block_on(join(run, is_locked));
    assert!(is_locked);
    assert_eq!(status.unwrap().code(), Some(3));
    let texts: Vec<_> = handle.take_log().into_iter().map(|it| it.text).collect();
    assert_eq!(texts, ["ready"]);
    folder.lock().unwrap();
}

#[test]
fn log_forgets_the_oldest_and_keeps_counting() {
    let (_root, forb) = forb();
    let (handle, _quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    let entry = |_| Parsed {
        time: None,
        source: None,
        text: String::new(),
    };
    handle.log((0..MAX_LOG_ENTRIES + 5).map(entry), &redactor());

    let last = u64::try_from(MAX_LOG_ENTRIES).unwrap() + 4;
    let log = forb.game_log(handle.id, 0);
    assert_eq!(log.len(), MAX_LOG_ENTRIES);
    assert_eq!(log[0].number, 5);
    assert_eq!(forb.game_log(handle.id, last).len(), 1);
    assert!(forb.game_log(handle.id, last + 1).is_empty());
}

#[test]
fn games_leave_with_their_handle() {
    let (_root, forb) = forb();
    let (handle, _quit_asked) = forb.add_game(&InstanceId::random(), "test", None);
    assert!(forb.games().games[0].started_at.is_none());
    drop(handle);
    assert!(forb.games().games.is_empty());
}

#[test]
fn old_versions_are_playable() {
    for id in ["26.1.2", "1.12.2", "b1.7.3"] {
        ensure_playable(&VersionJson::fixture(id)).unwrap();
    }
}

/// What `log stream` writes for each of `files`.
pub(super) fn reports(files: &[&str], folder: &TempDir) -> Reports {
    let lines: Vec<_> = files
        .iter()
        .map(|file| {
            let message = format!("Sandbox: java(1) deny(1) file-read-data {file}\nforb-x");
            json!({ "eventMessage": message, "processID": 0 }).to_string()
        })
        .collect();
    let text = format!("Filtering the log data\n{}\n", lines.join("\n"));
    fs::write(folder.path().join("reports"), text).unwrap();
    let mut command = script("cat reports; sleep 10", folder);
    command.stderr(Stdio::null());
    Reports::from(command).unwrap()
}

#[test]
#[cfg_attr(windows, ignore = "needs a Unix shell")]
fn remembers_what_was_blocked_and_by_whom() {
    let (root, forb) = forb();
    let settings = GameSettings::default();
    let instance = forb.add_filled_instance("Mine", "26.1.2", None, &settings, |folder| {
        let minecraft = folder.minecraft();
        fs::create_dir_all(minecraft.join("mods"))?;
        let mut jar = ZipWriter::new(File::create(minecraft.join("mods/maps.jar"))?);
        jar.start_file("fabric.mod.json", SimpleFileOptions::default())
            .unwrap();
        jar.write_all(br#"{"id": "maps", "name": "Maps"}"#)?;
        jar.start_file("org/maps/Maps.class", SimpleFileOptions::default())
            .unwrap();
        jar.finish().unwrap();
        Ok(())
    });
    let instance = block_on(instance).unwrap();
    let (mut handle, quit_asked) = forb.add_game(&instance.id, "26.1.2", None);
    handle.sandboxed_in = Some(instance.minecraft_folder());

    let file = "/Users/someone/Pictures/a.png";
    let game = format!(
        r#"echo '<log4j:Event logger="a" timestamp="1" level="ERROR" thread="b">'
            echo '<log4j:Message><![CDATA[No {file}]]></log4j:Message>'
            echo '<log4j:Throwable><![CDATA[java.io.IOException: {file}'
            printf '\tat knot//org.maps.Maps.load(Maps.java:1)\n'
            echo ']]></log4j:Throwable></log4j:Event>'
            echo '<log4j:Event logger="a" timestamp="1" level="ERROR" thread="b"><log4j:Message><![CDATA[Failed to open uri https://a.net: x]]></log4j:Message></log4j:Event>'
            sleep 2"#
    );
    let reports = reports(&[file, file, "/System/x"], &root);
    let redactor = redactor();
    let run = handle.run_and_watch(
        script(&game, &root),
        quit_asked,
        &redactor,
        &instance.id,
        Some(reports),
    );
    block_on(run).unwrap();

    let blocked = forb.instances().instances[0].blocked.clone();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].path, Path::new("/Users/someone/Pictures"));
    assert_eq!(blocked[0].suspect.as_deref(), Some("Maps"));
    let website = GameLink::Website("https://a.net".into());
    assert_eq!(forb.take_links(), [website]);
    let log = handle
        .take_log()
        .into_iter()
        .filter(|it| it.source.as_ref().is_some_and(|it| it.logger == SANDBOX));
    let texts: Vec<_> = log.map(|it| it.text).collect();
    assert_eq!(
        texts,
        [
            "blocked file-read-data /Users/someone/Pictures/a.png",
            "blocked file-read-data /System/x"
        ]
    );
}

#[test]
fn says_what_an_instance_does() {
    let (_root, forb) = forb();
    let id = InstanceId::random();
    let state = |forb: &Forb| forb.games().state_of(&id, &forb.tasks());
    assert_eq!(state(&forb), PlayState::Ready);
    let (handle, _quit_asked) = forb.add_game(&id, "26.4.1", None);
    assert_eq!(
        state(&forb),
        PlayState::Preparing(TaskPhase::Starting, None)
    );
    assert!(!forb.games().is_playing());

    let start = SystemTime::now();
    handle.update(|it| it.game.started_at = Some(start));
    assert_eq!(state(&forb), PlayState::Running);
    for (seconds, is_slow) in [(5, false), (60, true)] {
        let ready = start + Duration::from_secs(seconds);
        handle.update(|it| it.game.ready_at = Some(ready));
        assert_eq!(forb.games().games[0].started_slowly(), is_slow);
    }

    forb.quit_game(handle.id);
    assert_eq!(state(&forb), PlayState::Quitting);
    let end = block_on(handle.end(Some(1), PathBuf::new()));
    // The player wanted that.
    assert!(end.was_stopped && !end.has_crashed());
}

#[test]
fn suggests_a_break_once_a_day() {
    let (_root, forb) = forb();
    let instance = add(&forb, "Long", |_| Ok(()));
    let today = Local::now().date_naive();
    let played = Played {
        days: [(today, Duration::from_secs(61 * 60))].into(),
        ..Played::default()
    };
    let path = instance.game_folder().played();
    fs::write(path, played.to_json().unwrap()).unwrap();
    block_on(forb.refresh_instances()).unwrap();
    // Nobody plays right now.
    assert_eq!(forb.take_break_reminder(60), None);

    let (handle, _quit_asked) = forb.add_game(&instance.id, "26.4.1", None);
    handle.update(|it| it.game.started_at = Some(SystemTime::now()));
    assert_eq!(forb.take_break_reminder(120), None);
    assert!(forb.take_break_reminder(60).is_some());
    assert_eq!(forb.take_break_reminder(60), None);
}
