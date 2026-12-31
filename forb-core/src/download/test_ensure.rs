//! Tests for downloading and checking files.

use std::{assert_matches, fs, path::PathBuf, sync::Arc};

use futures::{executor::block_on, join, poll};
use tempfile::TempDir;

use crate::{
    Forb, ForbError, NetworkError, TaskKind, TaskPartKind,
    download::{Ensured, FileState, Hash, RemoteFile},
    http::{FakeServer, Network},
    task::TaskFile,
    testing::forb,
};

const HELLO_SHA1: &str = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d";
const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

/// The file `dest` with "hello" in it.
fn hello(dest: PathBuf) -> RemoteFile {
    fs::write(&dest, "hello").unwrap();
    RemoteFile {
        expected_hash: Some(Hash::sha1(HELLO_SHA1)),
        expected_size: Some(5),
        ..RemoteFile::new("hello", "", dest)
    }
}

/// A file with "hello" that `server` has and Forb doesn't.
fn remote() -> (TempDir, Forb, FakeServer, RemoteFile) {
    let (root, mut forb) = forb();
    Arc::get_mut(&mut forb.inner).unwrap().network = Network::for_tests();
    let server = FakeServer::start(Box::new(|_, _| (200, "hello".into())));
    let dest = forb.inner.dir.cache().join("hello");
    let file = RemoteFile {
        expected_hash: Some(Hash::sha1(HELLO_SHA1)),
        expected_size: Some(5),
        ..RemoteFile::new("hello", format!("{}/hello", server.url), dest)
    };
    (root, forb, server, file)
}

#[test]
fn verifies_files() {
    let root = tempfile::tempdir().unwrap();
    let sha1 = || Some(Hash::sha1(HELLO_SHA1));
    for (case, expected_hash, expected_size, expected) in [
        ("SHA-1", sha1(), Some(5), FileState::Valid),
        (
            "SHA-256",
            Some(Hash::sha256(HELLO_SHA256)),
            Some(5),
            FileState::Valid,
        ),
        (
            "wrong hash",
            Some(Hash::sha1("0000")),
            Some(5),
            FileState::WrongHash,
        ),
        ("wrong size", sha1(), Some(6), FileState::WrongSize),
        // Never valid.
        ("no hash", None, None, FileState::NoHash),
    ] {
        let file = RemoteFile {
            expected_hash,
            expected_size,
            ..hello(root.path().join("hello"))
        };
        assert_eq!(block_on(file.verify()).unwrap(), expected, "{case}");
    }

    let mut file = hello(root.path().join("hello"));
    fs::remove_file(&file.dest).unwrap();
    let state = block_on(file.verify()).unwrap();
    assert_eq!(state, FileState::Missing, "missing");

    file.dest = root.path().into();
    file.expected_size = None;
    let failed = block_on(file.verify());
    assert_matches!(failed, Err(ForbError::NotAFile(_)), "a folder");
}

/// More files than macOS lets a process open at once.
#[test]
fn many_files_verify() {
    let (root, forb) = forb();
    let files: Vec<_> = (0..2000)
        .map(|i| TaskFile {
            part: TaskPartKind::Assets,
            file: hello(root.path().join(i.to_string())),
        })
        .collect();

    let task = forb.start_task(TaskKind::PrepareVersion {
        version_id: "many".into(),
        loader: None,
    });
    block_on(task.ensure_all(files)).unwrap();
}

#[test]
fn tries_every_address() {
    let (_root, mut forb) = forb();
    Arc::get_mut(&mut forb.inner).unwrap().network = Network::for_tests();
    let server = FakeServer::start(Box::new(|path, _| match path {
        "/good" => (200, "hello".into()),
        _ => (404, String::new()),
    }));
    let at = |path: &str| format!("{}{path}", server.url);
    let file = |mirrors: &[&str]| RemoteFile {
        expected_hash: Some(Hash::sha1(HELLO_SHA1)),
        mirrors: mirrors.iter().map(|it| at(it)).collect(),
        ..RemoteFile::new("a", at("/first"), forb.inner.dir.cache().join("a"))
    };
    let failed = block_on(file(&["/second"]).ensure(forb.clone(), None));
    let Err(ForbError::Network(NetworkError::BadStatus { origin, .. })) = failed else {
        panic!("{failed:?}");
    };
    assert_eq!(origin, at("/first"));
    let found = block_on(file(&["/second", "/good"]).ensure(forb.clone(), None));
    assert!(matches!(found, Ok(Ensured::Downloaded { .. })));
}

/// A second lock on the same path waits for the first, then the entry is removed.
#[test]
fn path_lock_waits_and_cleans_up() {
    let (_root, forb) = forb();
    let path = PathBuf::from("same");

    block_on(async {
        let first = forb.acquire_path_lock(path.clone()).await;
        let mut second = Box::pin(forb.acquire_path_lock(path.clone()));
        assert!(poll!(&mut second).is_pending());

        drop(first);
        drop(second.await);
    });

    assert!(forb.inner.downloads.path_locks.lock().unwrap().is_empty());
}

#[test]
fn path_lock_other_path_doesnt_wait() {
    let (_root, forb) = forb();

    block_on(async {
        let _first = forb.acquire_path_lock(PathBuf::from("a")).await;
        let mut second = Box::pin(forb.acquire_path_lock(PathBuf::from("b")));
        assert!(poll!(&mut second).is_ready());
    });
}

#[test]
fn ensure_downloads_then_skips() {
    let (_root, forb, _server, file) = remote();

    block_on(async {
        assert_matches!(
            forb.ensure(&file).await.unwrap(),
            Ensured::Downloaded { .. }
        );
        assert_eq!(forb.ensure(&file).await.unwrap(), Ensured::AlreadyValid);
    });
}

/// A wait that's cancelled leaves nothing, whether the lock is free already or not.
#[test]
fn cancelled_path_lock_cleans_up() {
    for is_free in [false, true] {
        let (_root, forb) = forb();
        let path = PathBuf::from("same");
        block_on(async {
            let first = forb.acquire_path_lock(path.clone()).await;
            let mut second = Box::pin(forb.acquire_path_lock(path.clone()));
            assert!(poll!(&mut second).is_pending());
            if is_free {
                drop(first);
                drop(second);
            } else {
                drop(second);
                drop(first);
            }
        });
        let path_locks = forb.inner.downloads.path_locks.lock().unwrap();
        assert!(path_locks.is_empty(), "free: {is_free}");
    }
}

/// Two ensures of one file at once download it once.
#[test]
fn ensure_same_file_at_once() {
    let (_root, forb, _server, file) = remote();

    let (first, second) = block_on(async { join!(forb.ensure(&file), forb.ensure(&file)) });
    let downloads = [first.unwrap(), second.unwrap()]
        .into_iter()
        .filter(|ensured| matches!(ensured, Ensured::Downloaded { .. }))
        .count();

    assert_eq!(downloads, 1);
    assert!(forb.inner.downloads.path_locks.lock().unwrap().is_empty());
}

#[test]
fn ensure_replaces_corrupted_file() {
    let (_root, forb, _server, file) = remote();
    fs::create_dir_all(file.dest.parent().unwrap()).unwrap();
    fs::write(&file.dest, "corrupted").unwrap();

    assert_matches!(
        block_on(forb.ensure(&file)).unwrap(),
        Ensured::Downloaded { .. }
    );
    assert_eq!(block_on(file.verify()).unwrap(), FileState::Valid);
}

/// A wrong hash fails and leaves nothing in staging.
#[test]
fn ensure_wrong_hash_fails() {
    let (_root, forb, _server, mut file) = remote();
    file.expected_hash = Some(Hash::sha1("0000"));

    assert_matches!(
        block_on(forb.ensure(&file)),
        Err(ForbError::HashMismatch { .. })
    );
    let mut staged = fs::read_dir(forb.inner.dir.staging()).unwrap();
    assert!(staged.next().is_none());
    assert!(!file.dest.exists());
}

/// A no-hash file sends its ETag and gets a `304`.
#[test]
fn ensure_not_modified() {
    let (_root, forb, _server, mut file) = remote();
    file.expected_hash = None;
    file.expected_size = None;

    block_on(async {
        let Ensured::Downloaded { etag: Some(etag) } = forb.ensure(&file).await.unwrap() else {
            panic!("expected a download with an ETag");
        };
        file.etag = Some(etag);
        assert_eq!(forb.ensure(&file).await.unwrap(), Ensured::NotModified);
    });
}

/// A cached file that fails `validate` is downloaded again despite its ETag.
#[test]
fn ensure_invalid_cache_ignores_etag() {
    let (_root, forb, _server, mut file) = remote();
    file.expected_hash = None;
    file.expected_size = None;
    file.validate = Some(|path| fs::read_to_string(path).is_ok_and(|text| text == "hello"));

    block_on(async {
        let Ensured::Downloaded { etag: Some(etag) } = forb.ensure(&file).await.unwrap() else {
            panic!("expected a download with an ETag");
        };
        file.etag = Some(etag);
        fs::write(&file.dest, "corrupted").unwrap();
        assert_matches!(
            forb.ensure(&file).await.unwrap(),
            Ensured::Downloaded { .. }
        );
    });
    assert_eq!(fs::read_to_string(&file.dest).unwrap(), "hello");
}

/// An ETag without `dest` downloads normally.
#[test]
fn ensure_etag_without_file_downloads() {
    let (_root, forb, _server, mut file) = remote();
    file.expected_hash = None;
    file.etag = Some("\"forb\"".into());

    assert_matches!(
        block_on(forb.ensure(&file)).unwrap(),
        Ensured::Downloaded { .. }
    );
    assert!(file.dest.exists());
}

/// Content that fails `validate` never replaces `dest`.
#[test]
fn ensure_invalid_content_keeps_dest() {
    let (_root, forb, _server, mut file) = remote();
    file.expected_hash = None;
    file.validate = Some(|_| false);
    fs::create_dir_all(file.dest.parent().unwrap()).unwrap();
    fs::write(&file.dest, "cached").unwrap();

    assert_matches!(
        block_on(forb.ensure(&file)),
        Err(ForbError::InvalidContent { .. })
    );
    assert_eq!(fs::read_to_string(&file.dest).unwrap(), "cached");
    let mut staged = fs::read_dir(forb.inner.dir.staging()).unwrap();
    assert!(staged.next().is_none());
}
