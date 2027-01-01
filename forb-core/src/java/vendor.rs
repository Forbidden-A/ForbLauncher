//! Javas from Azul and Adoptium, each downloaded as one archive:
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
    found::java_in_folder,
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
/// How long a saved answer is used without asking again.
const MAX_AGE: Duration = Duration::from_hours(24);

/// Azul's answer about the newest Zulu for one major version.
struct AzulItem {
    major_version: u32,
    platform: Platform,
}

/// Adoptium's answer about the newest Eclipse Temurin for one major version.
struct AdoptiumItem {
    major_version: u32,
    platform: Platform,
}

/// An archive to download, under Azul's names and Adoptium's.
#[derive(Debug, Deserialize)]
struct Package {
    /// Its file name.
    name: String,
    #[serde(alias = "link")]
    download_url: String,
    #[serde(alias = "checksum")]
    sha256_hash: String,
    size: u64,
}

/// One release in Adoptium's answer.
#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: Package,
}

/// A Java that comes as one archive.
#[derive(Debug, Clone)]
pub(crate) struct Archived {
    major_version: u32,
    /// The folder that it's unpacked to.
    root: PathBuf,
    /// The downloaded archive, which is gone once it's unpacked.
    archive: PathBuf,
    /// Where it's saved how big it was when it worked.
    record: PathBuf,
}

/// The major version that the vendors offer for a game that wants `wanted`.
pub(super) fn offered_version(wanted: u32) -> u32 {
    // Nobody supports 16 anymore, and what needs it runs on 17.
    if wanted == 16 { 17 } else { wanted }
}

/// Azul's and Adoptium's name for the processor of `platform`.
fn arch_name(platform: Platform) -> &'static str {
    match platform.arch {
        "x86_64" => "x64",
        arch => arch,
    }
}

/// Whether the Java in `root` is still as big as `record` says, or runs if an older Forb left
/// no record, which is made up for then, blocking.
fn is_whole(root: &Path, record: &Path, major_version: u32) -> bool {
    let Some(java) = java_in_folder(root) else {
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
    let finders_files = files.filter(|it| it.ends_with(".DS_Store"));
    finders_files.map(|it| size_of(&it)).sum()
}

/// Unpacks `archive`, a zip or else a tar.gz, into `to`, blocking.
fn unpack(archive: &Path, to: &Path) -> ForbResult<()> {
    if archive.extension().is_some_and(|it| it == "zip") {
        return unzip(archive, to);
    }
    Ok(tar::Archive::new(GzDecoder::new(File::open(archive)?)).unpack(to)?)
}

/// Saves in `record` how big an unpacked Java is, blocking.
fn note_size(size: u64, record: &Path) -> io::Result<()> {
    fs::write(record, size.to_string())
}

/// The file for a vendor's answer, saved as `name` in the cache.
fn listing(name: &str, origin: String, dir: &Dir) -> RemoteFile {
    RemoteFile::new(name, origin, dir.java_cache().join(name))
}

impl MetadataItem for AzulItem {
    /// The newest one, or nothing if there's none.
    type Output = Vec<Package>;

    /// What's being loaded, for messages about it.
    fn kind(&self) -> MetadataKind {
        MetadataKind::Javas(JavaVendor::Azul)
    }

    /// Azul's answer, which only has the newest Zulu for the platform and version.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        let os = match self.platform.os {
            OsName::Osx => "macos",
            OsName::Windows => "windows",
            OsName::Linux | OsName::Unknown => "linux-glibc",
        };
        let arch = arch_name(self.platform);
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
        // The type is in the name, as an older Forb saved answers about another one.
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

    /// Adoptium's answer, which only has the newest Temurin for the platform and version.
    fn remote_file(&self, dir: &Dir) -> RemoteFile {
        let os = match self.platform.os {
            OsName::Osx => "mac",
            OsName::Windows => "windows",
            OsName::Linux | OsName::Unknown => "linux",
        };
        let arch = arch_name(self.platform);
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
    /// The newest archive with Java `major_version` that Adoptium offers, or Azul for every
    /// other `vendor`, or `None` if there's none for `platform`.
    async fn newest_package(
        &self,
        major_version: u32,
        vendor: JavaVendor,
        platform: Platform,
    ) -> ForbResult<Option<Package>> {
        if vendor == JavaVendor::Adoptium {
            let assets = self
                .load_metadata(&AdoptiumItem {
                    major_version,
                    platform,
                })
                .await?;
            return Ok(assets.into_iter().next().map(|it| it.binary.package));
        }
        let packages = self
            .load_metadata(&AzulItem {
                major_version,
                platform,
            })
            .await?;
        Ok(packages.into_iter().next())
    }

    /// Finds `vendor`'s Java for what wants `major_version`, and its archive if it isn't
    /// installed yet or is damaged.
    pub(super) async fn find_archived(
        &self,
        major_version: u32,
        vendor: JavaVendor,
        platform: Platform,
    ) -> ForbResult<(FutureJava, Vec<RemoteFile>)> {
        let major_version = offered_version(major_version);
        let Package {
            name,
            download_url,
            sha256_hash,
            size,
        } = self
            .newest_package(major_version, vendor, platform)
            .await?
            .ok_or(ForbError::JavaUnavailable { major_version })?;

        let dir = &self.inner.dir;
        let folder = [".tar.gz", ".zip"]
            .iter()
            .find_map(|ending| name.strip_suffix(ending))
            .unwrap_or(&name);
        let archived = Archived {
            major_version,
            root: dir.java_runtime(vendor.id(), folder)?,
            record: dir.java_check_record(vendor.id(), folder)?,
            archive: dir.java_cache().join(&name),
        };
        let file = RemoteFile {
            expected_hash: Some(Hash::sha256(sha256_hash)),
            expected_size: Some(size),
            ..RemoteFile::new(name, download_url, archived.archive.clone())
        };
        let installed = archived.clone();
        let is_installed = blocking::unblock(move || installed.is_whole()).await;
        let files = if is_installed { Vec::new() } else { vec![file] };
        Ok((FutureJava::Archived(archived), files))
    }

    /// Unpacks `java` unless it's there already, keeping it only if it runs.
    pub(super) async fn unpack_java(&self, java: Archived) -> ForbResult<Java> {
        let _lock = self.acquire_path_lock(java.root.clone()).await;
        let staging = self.inner.dir.staging();
        blocking::unblock(move || {
            if !java.is_whole() {
                java.install(&staging)?;
            }
            Ok(Java {
                path: java.program_in(&java.root)?,
                major_version: java.major_version,
            })
        })
        .await
    }
}

impl Archived {
    /// Whether it's installed and not damaged, blocking.
    fn is_whole(&self) -> bool {
        is_whole(&self.root, &self.record, self.major_version)
    }

    /// The `java` program in `folder`, failing if there's none, blocking.
    fn program_in(&self, folder: &Path) -> ForbResult<PathBuf> {
        java_in_folder(folder).ok_or_else(|| broken(&self.root, "there's no Java in it"))
    }

    /// Unpacks the archive in `staging`, and only puts it in place and deletes the archive if it
    /// runs, blocking.
    fn install(&self, staging: &Path) -> ForbResult<()> {
        let staged = tempfile::tempdir_in(staging)?;
        let unpacked = staged.path().join("java");
        unpack(&self.archive, &unpacked)?;
        check(&self.program_in(&unpacked)?, self.major_version)?;

        let root = &self.root;
        let vendor_folder = root.parent().unwrap_or(root);
        fs::create_dir_all(vendor_folder)?;
        // What's left of a damaged one.
        fs::remove_dir_all(root).if_there()?;
        fs::rename(&unpacked, root)?;
        note_size(size_of(root), &self.record)?;
        sync_folder(vendor_folder)?;
        let _ = fs::remove_file(&self.archive);
        info!(
            "unpacked Java {} to '{}'",
            self.major_version,
            root.display()
        );
        Ok(())
    }
}

#[cfg(test)]
mod test_vendor {
    use std::{
        fs::{self, File},
        io::Write,
    };

    use flate2::{Compression, write::GzEncoder};
    use futures::executor::block_on;
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::{AzulItem, is_whole, java_in_folder, note_size, unpack};
    use crate::{
        JavaVendor,
        java::FutureJava,
        metadata::MetadataItem,
        mojang::models::{OsName, Platform},
        testing::forb,
    };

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
        let (_root, forb) = forb();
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
            assert_eq!(java_in_folder(&to), Some(to.join(&program)));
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
