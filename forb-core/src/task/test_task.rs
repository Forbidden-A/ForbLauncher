//! Tests for tasks and their progress.

use std::{
    fs,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use futures::{executor::block_on, future::Either};
use tempfile::TempDir;

use super::{TaskFile, TaskHandle, TaskKind, TaskPart, TaskPartKind, TaskPhase};
use crate::{
    Forb, TasksSnapshot,
    download::{Hash, RemoteFile},
    task::speed::Speed,
    testing::forb,
};

const HELLO_SHA1: &str = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d";
/// Prism's README at a fixed commit.
const README_ORIGIN: &str = "https://raw.githubusercontent.com/PrismLauncher/PrismLauncher/768ddbb61f78841cc0913055a6d87f179fd8b70f/README.md";
const README_SHA1: &str = "5f2becce4bbd56c6ea9ba580b29c11e14cebde8f";
const README_SIZE: u64 = 6992;

fn start(forb: &Forb) -> TaskHandle {
    forb.start_task(TaskKind::PrepareVersion {
        version_id: "test".into(),
        loader: None,
    })
}

pub(super) fn file(
    root: &TempDir,
    part: TaskPartKind,
    name: &str,
    sha1: &str,
    size: u64,
) -> TaskFile {
    TaskFile {
        part,
        file: RemoteFile {
            expected_hash: Some(Hash::sha1(sha1)),
            expected_size: Some(size),
            ..RemoteFile::new(name, README_ORIGIN, root.path().join(name))
        },
    }
}

#[test]
fn lives_until_the_handle_drops() {
    let (_root, forb) = forb();
    let first = start(&forb);
    let second = start(&forb);

    let tasks = forb.tasks().tasks;
    assert_eq!(tasks.len(), 2);
    assert_ne!(tasks[0].id, tasks[1].id);
    assert_eq!(tasks[0].phase, TaskPhase::Starting);
    assert_eq!(tasks[0].fraction(), None);
    assert_eq!(forb.tasks().fraction(), None);

    let before = forb.inner.change_counter.load(Ordering::SeqCst);
    drop(first);
    assert_eq!(forb.tasks().tasks.len(), 1);
    assert_ne!(forb.inner.change_counter.load(Ordering::SeqCst), before);
    assert_eq!(forb.tasks().finished, 0);
    second.finish();
    assert!(forb.tasks().tasks.is_empty());
    assert_eq!(forb.tasks().finished, 1);
}

#[test]
fn counts_start_over_with_each_phase() {
    let (root, forb) = forb();
    let task = start(&forb);
    let files = [
        file(&root, TaskPartKind::ClientJar, "a", HELLO_SHA1, 60),
        file(&root, TaskPartKind::Libraries, "b", HELLO_SHA1, 20),
        file(&root, TaskPartKind::Libraries, "c", HELLO_SHA1, 20),
    ];

    task.start_phase(TaskPhase::Checking, &files);
    task.progress(TaskPartKind::ClientJar).finish_file(60);
    let snapshot = forb.tasks().tasks.remove(0);
    assert_eq!(snapshot.fraction(), Some(0.6));
    assert_eq!(snapshot.parts[0].fraction(), 1.0);
    assert_eq!(snapshot.parts[1].files_total, 2);

    // Only one library failed the check.
    task.start_phase(TaskPhase::Downloading, &files[2..]);
    let snapshot = forb.tasks().tasks.remove(0);
    assert_eq!(snapshot.fraction(), Some(0.0));
    assert_eq!(
        snapshot.parts,
        [
            TaskPart {
                kind: TaskPartKind::ClientJar,
                files_done: 0,
                files_total: 0,
                bytes_done: 0,
                bytes_total: 0,
            },
            TaskPart {
                kind: TaskPartKind::Libraries,
                files_done: 0,
                files_total: 1,
                bytes_done: 0,
                bytes_total: 20,
            },
        ]
    );
    assert_eq!(snapshot.parts[0].fraction(), 1.0);
}

#[test]
fn failed_attempt_gives_its_bytes_back() {
    let (root, forb) = forb();
    let task = start(&forb);
    let part = TaskPartKind::ClientJar;
    task.start_phase(
        TaskPhase::Downloading,
        &[file(&root, part, "a", HELLO_SHA1, 100)],
    );
    let bytes = || forb.tasks().tasks[0].parts[0].bytes_done;

    let mut failed = task.progress(part).start_attempt();
    failed.add(70);
    assert_eq!(bytes(), 70);
    drop(failed);
    assert_eq!(bytes(), 0);

    let mut good = task.progress(part).start_attempt();
    good.add(100);
    good.keep();
    assert_eq!(bytes(), 100);
}

#[test]
fn time_left_follows_the_speed() {
    let (root, forb) = forb();
    let task = start(&forb);
    let part = TaskPartKind::ClientJar;
    task.start_phase(
        TaskPhase::Downloading,
        &[file(&root, part, "a", HELLO_SHA1, 1000)],
    );
    let now = Instant::now();
    task.update(|task| {
        task.speed = Speed::new(now);
        task.speed.add(now, 200);
        task.part(part).bytes_done = 200;
    });

    forb.update_tasks(|tasks| {
        let snapshot = tasks[0].snapshot(now + Duration::from_secs(2));
        assert_eq!(snapshot.bytes_per_second, Some(100));
        assert_eq!(snapshot.time_left, Some(Duration::from_secs(8)));

        let too_early = tasks[0].snapshot(now);
        assert_eq!(
            (too_early.bytes_per_second, too_early.time_left),
            (None, None)
        );
    });
}

#[test]
fn several_tasks_add_up() {
    let (root, forb) = forb();
    let part = TaskPartKind::Assets;
    let small = start(&forb);
    let big = start(&forb);
    let _starting = start(&forb);
    small.start_phase(
        TaskPhase::Checking,
        &[file(&root, part, "a", HELLO_SHA1, 100)],
    );
    big.start_phase(
        TaskPhase::Checking,
        &[file(&root, part, "b", HELLO_SHA1, 300)],
    );
    small.progress(part).finish_file(100);

    assert_eq!(forb.tasks().fraction(), Some(0.25));
}

/// One good file, one broken and one missing, where only the last two are downloaded.
#[test]
#[ignore]
fn downloads_only_what_failed() {
    let (root, forb) = forb();
    fs::write(root.path().join("good"), "hello").unwrap();
    fs::write(root.path().join("broken"), "x".repeat(README_SIZE as usize)).unwrap();
    let files = vec![
        file(&root, TaskPartKind::ClientJar, "good", HELLO_SHA1, 5),
        file(
            &root,
            TaskPartKind::Libraries,
            "broken",
            README_SHA1,
            README_SIZE,
        ),
        file(
            &root,
            TaskPartKind::Assets,
            "missing",
            README_SHA1,
            README_SIZE,
        ),
    ];

    let task = start(&forb);
    let mut seen: Vec<TasksSnapshot> = Vec::new();
    let mut names = Vec::new();
    block_on(async {
        let run = Box::pin(task.ensure_all(files));
        let watch = Box::pin(async {
            let mut change = 0;
            loop {
                change = forb.wait_for_change(change).await;
                seen.push(forb.tasks());
                names.extend(forb.downloads().active.into_iter().map(|file| file.name));
            }
        });
        match futures::future::select(run, watch).await {
            Either::Left((result, _)) => result.unwrap(),
            Either::Right(((), _)) => unreachable!(),
        }
    });

    let last = forb.tasks().tasks.remove(0);
    assert_eq!(last.phase, TaskPhase::Downloading);
    assert_eq!(last.fraction(), Some(1.0));
    assert_eq!(last.parts[0].files_total, 0);
    for part in &last.parts[1..] {
        assert_eq!((part.files_done, part.files_total), (1, 1));
        assert_eq!(
            (part.bytes_done, part.bytes_total),
            (README_SIZE, README_SIZE)
        );
    }
    assert!(names.contains(&"broken".into()) && names.contains(&"missing".into()));
    assert!(!names.contains(&"good".into()));
    assert!(seen.iter().all(|snapshot| {
        snapshot.tasks[0]
            .parts
            .iter()
            .all(|part| part.bytes_done <= part.bytes_total)
    }));

    let task = start(&forb);
    let files = vec![file(
        &root,
        TaskPartKind::Libraries,
        "broken",
        README_SHA1,
        README_SIZE,
    )];
    block_on(task.ensure_all(files)).unwrap();
    // Nothing is left to download after the check.
    assert_eq!(forb.tasks().tasks[1].phase, TaskPhase::Checking);
}
