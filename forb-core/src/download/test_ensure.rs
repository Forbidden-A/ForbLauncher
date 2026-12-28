use std::{assert_matches, fs, path::PathBuf, sync::Arc};

use directories::BaseDirs;
use futures::{executor::block_on, join, poll};

use crate::{
    Dir, Forb, ForbError, NetworkError, TaskKind, TaskPartKind,
    download::{Ensured, FileState, Hash, RemoteFile},
    http::{FakeServer, Network},
    task::TaskFile,
    testing::forb,
};

const HELLO_SHA1: &str = "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d";
const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
const README_ORIGIN: &str = "https://raw.githubusercontent.com/PrismLauncher/PrismLauncher/768ddbb61f78841cc0913055a6d87f179fd8b70f/README.md";
const README_SHA1: &str = "5f2becce4bbd56c6ea9ba580b29c11e14cebde8f";
const README_SIZE: u64 = 6992;

/// A test folder under the cache folder.
fn test_root(name: &str) -> PathBuf {
    BaseDirs::new().unwrap().cache_dir().join("Forb").join(name)
}

/// A local file containing "hello".
fn hello(name: &str, expected_hash: Option<&str>, expected_size: Option<u64>) -> RemoteFile {
    let root = test_root("TestingVerify");
    fs::create_dir_all(&root).unwrap();
    let dest = root.join(name);
    fs::write(&dest, "hello").unwrap();

    RemoteFile {
        expected_hash: expected_hash.map(Hash::sha1),
        expected_size,
        ..RemoteFile::new(name, "", dest)
    }
}

/// Prism's README at a fixed commit.
fn readme(forb: &Forb) -> RemoteFile {
    RemoteFile {
        expected_hash: Some(Hash::sha1(README_SHA1)),
        expected_size: Some(README_SIZE),
        ..RemoteFile::new(
            "README.md",
            README_ORIGIN,
            forb.inner.dir.cache().join("README.md"),
        )
    }
}

#[test]
fn verify_matching_file() {
    let file = hello("match", Some(HELLO_SHA1), Some(5));
    assert_eq!(block_on(file.verify()).unwrap(), FileState::Valid);
}

#[test]
fn verify_uppercase_hash() {
    let file = hello("uppercase", Some(&HELLO_SHA1.to_uppercase()), Some(5));
    assert_eq!(block_on(file.verify()).unwrap(), FileState::Valid);
}

#[test]
fn verify_sha256() {
    let mut file = hello("sha256", None, Some(5));
    file.expected_hash = Some(Hash::sha256(HELLO_SHA256));
    assert_eq!(block_on(file.verify()).unwrap(), FileState::Valid);
}

#[test]
fn verify_wrong_hash() {
    let file = hello("wrong_hash", Some("0000"), Some(5));
    assert_eq!(block_on(file.verify()).unwrap(), FileState::WrongHash);
}

#[test]
fn verify_wrong_size() {
    let file = hello("wrong_size", Some(HELLO_SHA1), Some(6));
    assert_eq!(block_on(file.verify()).unwrap(), FileState::WrongSize);
}

#[test]
fn verify_missing_file() {
    let file = hello("missing", Some(HELLO_SHA1), Some(5));
    fs::remove_file(&file.dest).unwrap();
    assert_eq!(block_on(file.verify()).unwrap(), FileState::Missing);
}

/// No hash means never valid.
#[test]
fn verify_without_hash() {
    let file = hello("no_hash", None, None);
    assert_eq!(block_on(file.verify()).unwrap(), FileState::NoHash);
}

/// More files than macOS lets a process open at once.
#[test]
fn many_files_verify() {
    let (root, forb) = forb();
    let files: Vec<_> = (0..2000)
        .map(|i| {
            let dest = root.path().join(i.to_string());
            fs::write(&dest, "hello").unwrap();
            TaskFile {
                part: TaskPartKind::Assets,
                file: RemoteFile {
                    dest,
                    ..hello("many", Some(HELLO_SHA1), Some(5))
                },
            }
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

#[test]
fn verify_folder_fails() {
    let mut file = hello("folder_parent", Some(HELLO_SHA1), None);
    file.dest = test_root("TestingVerify");
    assert_matches!(block_on(file.verify()), Err(ForbError::NotAFile(_)));
}

/// A second lock on the same path waits for the first, then the entry is removed.
#[test]
fn path_lock_waits_and_cleans_up() {
    let forb = Forb::new(Dir::at(test_root("TestingPathLock")).unwrap()).unwrap();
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
    let forb = Forb::new(Dir::at(test_root("TestingPathLockOther")).unwrap()).unwrap();

    block_on(async {
        let _first = forb.acquire_path_lock(PathBuf::from("a")).await;
        let mut second = Box::pin(forb.acquire_path_lock(PathBuf::from("b")));
        assert!(poll!(&mut second).is_ready());
    });
}

#[test]
#[ignore]
fn ensure_downloads_then_skips() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsure")).unwrap()).unwrap();
    let file = readme(&forb);
    let _ = fs::remove_file(&file.dest);

    block_on(async {
        assert_matches!(
            forb.ensure(&file).await.unwrap(),
            Ensured::Downloaded { .. }
        );
        assert_eq!(forb.ensure(&file).await.unwrap(), Ensured::AlreadyValid);
    });
}

/// Two ensures of one file at once download it once.
#[test]
#[ignore]
fn ensure_same_file_at_once() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureJoin")).unwrap()).unwrap();
    let file = readme(&forb);
    let _ = fs::remove_file(&file.dest);

    let (first, second) = block_on(async { join!(forb.ensure(&file), forb.ensure(&file)) });
    let downloads = [first.unwrap(), second.unwrap()]
        .into_iter()
        .filter(|ensured| matches!(ensured, Ensured::Downloaded { .. }))
        .count();

    assert_eq!(downloads, 1);
    assert!(forb.inner.downloads.path_locks.lock().unwrap().is_empty());
}

#[test]
#[ignore]
fn ensure_replaces_corrupted_file() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureCorrupt")).unwrap()).unwrap();
    let file = readme(&forb);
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
#[ignore]
fn ensure_wrong_hash_fails() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureWrongHash")).unwrap()).unwrap();
    let mut file = readme(&forb);
    file.expected_hash = Some(Hash::sha1(HELLO_SHA1));
    let _ = fs::remove_file(&file.dest);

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
#[ignore]
fn ensure_not_modified() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureEtag")).unwrap()).unwrap();
    let mut file = readme(&forb);
    file.expected_hash = None;
    file.expected_size = None;
    let _ = fs::remove_file(&file.dest);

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
#[ignore]
fn ensure_invalid_cache_ignores_etag() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureEtagInvalid")).unwrap()).unwrap();
    let mut file = readme(&forb);
    file.expected_hash = None;
    file.expected_size = None;
    file.validate = Some(|path| fs::read_to_string(path).is_ok_and(|text| text.contains("Prism")));
    let _ = fs::remove_file(&file.dest);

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
    assert!(fs::read_to_string(&file.dest).unwrap().contains("Prism"));
}

/// An ETag without `dest` downloads normally.
#[test]
#[ignore]
fn ensure_etag_without_file_downloads() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureEtagMissing")).unwrap()).unwrap();
    let mut file = readme(&forb);
    file.expected_hash = None;
    file.etag = Some("\"forb\"".into());
    let _ = fs::remove_file(&file.dest);

    assert_matches!(
        block_on(forb.ensure(&file)).unwrap(),
        Ensured::Downloaded { .. }
    );
    assert!(file.dest.exists());
}

/// Content that fails `validate` never replaces `dest`.
#[test]
#[ignore]
fn ensure_invalid_content_keeps_dest() {
    let forb = Forb::new(Dir::at(test_root("TestingEnsureInvalid")).unwrap()).unwrap();
    let mut file = readme(&forb);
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
