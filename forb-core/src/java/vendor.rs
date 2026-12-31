//! Javas from Azul and Adoptium, each one archive:
//! <https://docs.azul.com/core/install/metadata-api>, <https://api.adoptium.net>.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use flate2::read::GzDecoder;
use serde::Deserialize;
use tracing::info;

use super::{
    Java,
    check::{broken, check},
    found::in_folder,
};
use crate::{
    Dir, Forb, ForbError, ForbResult, Hash, JavaVendor, MetadataKind,
    archive::unzip,
    download::RemoteFile,
    if_there::IfThere,
    java::FutureJava,
    metadata::MetadataItem,
    mojang::models::{OsName, Platform},
    walk::{real_files_in, size_of},
    write::sync_folder,
};

const AZUL: &str = "https://api.azul.com/metadata/v1/zulu/packages/";
const ADOPTIUM: &str = "https://api.adoptium.net/v3/assets/latest";
const MAX_AGE: Duration = Duration::from_hours(24);

/// The newest Azul Zulu for one major version.
struct AzulItem {
    major_version: u32,
    platform: Platform,
}

/// The newest Eclipse Temurin for one major version.
struct AdoptiumItem {
    major_version: u32,
    platform: Platform,
}

/// The first one is the newest.
#[derive(Debug, Deserialize)]
struct AzulPackage {
    name: String,
    download_url: String,
    sha256_hash: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: AdoptiumPackage,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    name: String,
    link: String,
    checksum: String,
    size: u64,
}

/// A Java that comes as one archive.
#[derive(Debug)]
pub(crate) struct Archived {
    major_version: u32,
    /// Where it's unpacked to.
    root: PathBuf,
    archive: PathBuf,
    /// Where it's saved how big it was when it worked.
    record: PathBuf,
}

/// Whether all of the Java in `root` is still there, blocking.
fn is_whole(root: &Path, record: &Path, major_version: u32) -> bool {
    let Some(java) = in_folder(root) else {
        return false;
    };
    let size = size_of(root);
    match fs::read_to_string(record) {
        Ok(saved) => {
            let saved = saved.trim();
            saved == size.to_string()
                || saved == size.saturating_sub(finders_size(root)).to_string()
        }
        // An older Forb unpacked it.
        Err(_) => check(&java, major_version).is_ok() && note_size(size, record).is_ok(),
    }
}

/// How many bytes Finder added to `root` with its own files, blocking.
fn finders_size(root: &Path) -> u64 {
    let files = real_files_in(root).unwrap_or_default().into_iter();
    let finders = files.filter(|it| it.ends_with(".DS_Store"));
    finders.map(|it| size_of(&it)).sum()
}

/// Unpacks a zip or a tar.gz into `to`, blocking.
fn unpack(archive: &Path, to: &Path) -> ForbResult<()> {
    if archive.extension().is_some_and(|it| it == "zip") {
        return unzip(archive, to);
    }
    Ok(tar::Archive::new(GzDecoder::new(File::open(archive)?)).unpack(to)?)
}

/// Remembers how big an unpacked Java was, blocking.
fn note_size(size: u64, record: &Path) -> io::Result<()> {
    fs::write(record, size.to_string())
}

/// A vendor's answer, saved in the cache.
fn listing(name: &str, origin: String, dir: &Dir) -> RemoteFile {
    RemoteFile::new(name, origin, dir.java_cache().join(name))
}

impl MetadataItem for AzulItem {
    type Output = Vec<AzulPackage>;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::Javas(JavaVendor::Azul)
    }

    /// The newest Zulu for the platform and version.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        let os = match self.platform.os {
            OsName::Osx => "macos",
            OsName::Windows => "windows",
            OsName::Linux | OsName::Unknown => "linux-glibc",
        };
        let arch = match self.platform.arch {
            "x86_64" => "x64",
            arch => arch,
        };
        // Most versions for Windows have no other.
        let archive_type = match self.platform.os {
            OsName::Windows => "zip",
            _ => "tar.gz",
        };
        let major_version = self.major_version;
        let origin = format!(
            "{AZUL}?java_version={major_version}&os={os}&arch={arch}&archive_type={archive_type}\
             &java_package_type=jre&javafx_bundled=false&crac_supported=false&latest=true\
             &release_status=ga&availability_types=ca&page=1&page_size=1\
             &include_fields=sha256_hash,size"
        );
        // An older Forb asked for another type.
        let name = format!("azul-java-{major_version}-{archive_type}.json");
        listing(&name, origin, dir)
    }

    /// How long the saved answer is used without asking again.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

impl MetadataItem for AdoptiumItem {
    type Output = Vec<AdoptiumAsset>;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::Javas(JavaVendor::Adoptium)
    }

    /// The newest Temurin for the platform and version.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        let os = match self.platform.os {
            OsName::Osx => "mac",
            OsName::Windows => "windows",
            OsName::Linux | OsName::Unknown => "linux",
        };
        let arch = match self.platform.arch {
            "x86_64" => "x64",
            arch => arch,
        };
        let major_version = self.major_version;
        let origin = format!(
            "{ADOPTIUM}/{major_version}/hotspot?architecture={arch}&image_type=jre&os={os}\
             &vendor=eclipse"
        );
        let name = format!("adoptium-java-{major_version}.json");
        listing(&name, origin, dir)
    }

    /// How long the saved answer is used without asking again.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

impl Forb {
    /// Finds `vendor`'s Java `major_version`, and its archive if it isn't installed yet.
    pub(super) async fn find_archived(
        &self,
        major_version: u32,
        vendor: JavaVendor,
        platform: Platform,
    ) -> ForbResult<(FutureJava, Vec<RemoteFile>)> {
        // Nobody supports 16 anymore, and what needs it runs on 17.
        let major_version = if major_version == 16 {
            17
        } else {
            major_version
        };
        let missing = ForbError::JavaUnavailable { major_version };
        let (name, origin, sha256, size) = if vendor == JavaVendor::Adoptium {
            let item = AdoptiumItem {
                major_version,
                platform,
            };
            let found = self.load_metadata(&item).await?;
            let package = found.into_iter().next().ok_or(missing)?.binary.package;
            (package.name, package.link, package.checksum, package.size)
        } else {
            let item = AzulItem {
                major_version,
                platform,
            };
            let found = self.load_metadata(&item).await?;
            let it = found.into_iter().next().ok_or(missing)?;
            (it.name, it.download_url, it.sha256_hash, it.size)
        };

        let dir = &self.inner.dir;
        let folder = [".tar.gz", ".zip"]
            .iter()
            .find_map(|it| name.strip_suffix(it))
            .unwrap_or(&name);
        let archived = Archived {
            major_version,
            root: dir.java_runtime(vendor.id(), folder)?,
            record: dir.java_check_record(vendor.id(), folder)?,
            archive: dir.java_cache().join(&name),
        };
        let file = RemoteFile {
            expected_hash: Some(Hash::sha256(sha256)),
            expected_size: Some(size),
            ..RemoteFile::new(name, origin, archived.archive.clone())
        };
        let is_there = blocking::unblock({
            let (root, record) = (archived.root.clone(), archived.record.clone());
            move || is_whole(&root, &record, major_version)
        });
        let is_there = is_there.await;
        let files = if is_there { Vec::new() } else { vec![file] };
        Ok((FutureJava::Archived(archived), files))
    }

    /// Unpacks `java` unless it's there already, keeping it only if it runs.
    pub(super) async fn unpack_java(&self, java: Archived) -> ForbResult<Java> {
        let _lock = self.acquire_path_lock(java.root.clone()).await;
        let staging = self.inner.dir.staging();
        blocking::unblock(move || {
            let Archived {
                major_version,
                root,
                archive,
                record,
            } = java;
            let nothing = || broken(&root, "there's no Java in it");
            if !is_whole(&root, &record, major_version) {
                let staged = tempfile::tempdir_in(staging)?;
                let unpacked = staged.path().join("java");
                unpack(&archive, &unpacked)?;
                check(&in_folder(&unpacked).ok_or_else(nothing)?, major_version)?;

                let folder = root.parent().unwrap_or(&root);
                fs::create_dir_all(folder)?;
                // What's left of a damaged one.
                fs::remove_dir_all(&root).if_there()?;
                fs::rename(&unpacked, &root)?;
                note_size(size_of(&root), &record)?;
                sync_folder(folder)?;
                let _ = fs::remove_file(archive);
                info!("unpacked Java {major_version} to '{}'", root.display());
            }
            let path = in_folder(&root).ok_or_else(nothing)?;
            Ok(Java {
                path,
                major_version,
            })
        })
        .await
    }
}

#[cfg(test)]
mod test_vendor {
    use std::{
        fs::{self, File},
        io::Write,
    };

    use flate2::{Compression, write::GzEncoder};
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::{AzulItem, in_folder, is_whole, note_size, unpack};

    #[test]
    fn notices_missing_files() {
        let root = tempfile::tempdir().unwrap();
        let (java, record) = (root.path().join("java"), root.path().join("java.json"));
        let program = java
            .join("bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" });
        fs::create_dir_all(java.join("bin")).unwrap();
        fs::write(&program, "java").unwrap();
        fs::write(java.join("modules"), "modules").unwrap();
        // It isn't really one, so only the record says that it's fine.
        assert!(!is_whole(&java, &record, 21));
        note_size(11, &record).unwrap();
        assert!(is_whole(&java, &record, 21));
        // Finder leaves these everywhere.
        fs::write(java.join(".DS_Store"), "Finder").unwrap();
        assert!(is_whole(&java, &record, 21));
        // An older Forb could count it.
        note_size(17, &record).unwrap();
        assert!(is_whole(&java, &record, 21));
        fs::write(java.join("modules"), "").unwrap();
        assert!(!is_whole(&java, &record, 21));
    }

    #[test]
    fn keeps_answers_for_each_kind_of_archive_apart() {
        let (_root, forb) = crate::testing::forb();
        let saved = |os| {
            let item = AzulItem {
                major_version: 21,
                platform: Platform { os, arch: "x86_64" },
            };
            item.remote_file(&forb.inner.dir).dest
        };
        assert_ne!(saved(OsName::Windows), saved(OsName::Linux));
        assert!(!saved(OsName::Windows).ends_with("azul-java-21.json"));
    }

    #[test]
    fn unpacks_what_each_system_gets() {
        let root = tempfile::tempdir().unwrap();
        let program = if cfg!(windows) { "java.exe" } else { "java" };
        let program = format!("java-21-jre/bin/{program}");

        let zip = root.path().join("java-21.zip");
        let mut writer = ZipWriter::new(File::create(&zip).unwrap());
        writer
            .start_file(&*program, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"java").unwrap();
        writer.finish().unwrap();

        let tar = root.path().join("java-21.tar.gz");
        let file = GzEncoder::new(File::create(&tar).unwrap(), Compression::default());
        let mut builder = tar::Builder::new(file);
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o755);
        builder
            .append_data(&mut header, &program, b"java".as_slice())
            .unwrap();
        builder.into_inner().unwrap().finish().unwrap();

        for (archive, to) in [(zip, "from-zip"), (tar, "from-tar")] {
            let to = root.path().join(to);
            unpack(&archive, &to).unwrap();
            assert_eq!(in_folder(&to), Some(to.join(&program)));
        }
    }

    #[test]
    #[ignore = "needs the internet"]
    fn finds_archives_for_windows() {
        let (_root, forb) = forb();
        let platform = Platform {
            os: OsName::Windows,
            arch: "x86_64",
        };
        for (major_version, vendor) in [
            (8, JavaVendor::Azul),
            (21, JavaVendor::Azul),
            (25, JavaVendor::Azul),
            (21, JavaVendor::Adoptium),
        ] {
            let found = forb.find_archived(major_version, vendor, platform);
            let (_, files) = block_on(found).unwrap();
            let name = files[0].dest.to_string_lossy().into_owned();
            assert!(name.ends_with(".zip"), "{vendor:?} {major_version}: {name}");
        }
    }

    use crate::testing::forb;
    use futures::executor::block_on;

    use crate::{
        JavaVendor,
        java::FutureJava,
        metadata::MetadataItem,
        mojang::models::{OsName, Platform},
    };

    #[test]
    #[ignore = "needs the internet"]
    fn finds_archives() {
        let (_root, forb) = forb();
        for (major_version, vendor) in [
            (8, JavaVendor::Azul),
            (17, JavaVendor::Azul),
            (21, JavaVendor::Adoptium),
            (25, JavaVendor::Adoptium),
        ] {
            let found = forb.find_archived(major_version, vendor, Platform::current());
            let (java, files) = block_on(found).unwrap();
            assert!(matches!(java, FutureJava::Archived(_)));
            assert_eq!(files.len(), 1, "{vendor:?} {major_version}");
        }
    }
}
