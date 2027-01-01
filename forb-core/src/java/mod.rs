//! Java: finding, downloading and checking the one that a game needs.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};
use tracing::info;

use crate::{
    Forb, ForbError, ForbResult, GameSettings, GameSwitch, JavaChoice, JavaVendor,
    download::RemoteFile,
    if_there::IfThere,
    java::{files::RuntimeFiles, vendor::Archived},
    metadata::read_json,
    mojang::{
        JavaRuntimesItem,
        models::{JavaFiles, JavaVersion, OsName, Platform},
    },
    write::write_safe,
};

pub use arguments::ArgumentProblem;
pub(crate) use check::command;
pub use found::FoundJava;

mod arguments;
mod check;
mod files;
mod found;
mod pick;
mod vendor;

/// The folder of Mojang's Javas.
const MOJANG: &str = "mojang";
/// The format of `CheckRecord`, where one with another number doesn't count.
const RECORD_VERSION: u32 = 1;

/// A Java that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Java {
    /// The `java` program itself.
    pub path: PathBuf,
    pub major_version: u32,
}

/// Remembers which file list passed `java -version`.
#[derive(Debug, Serialize, Deserialize)]
struct CheckRecord {
    version: u32,
    /// Hash of the file list.
    file_list: String,
}

/// A Java that was found, but whose files may still have to be downloaded.
#[derive(Debug)]
pub(crate) enum FutureJava {
    Mojang(Box<Runtime>),
    Archived(Archived),
}

/// A runtime of Mojang that may still have to be installed, repaired or checked.
#[derive(Debug)]
pub(crate) struct Runtime {
    component: String,
    java: Java,
    root: PathBuf,
    files: RuntimeFiles,
    /// Hash of the file list.
    file_list: String,
    /// Where the `CheckRecord` is.
    record: PathBuf,
    /// Whether its folder had files that aren't in the list, so it has to be checked again.
    leftovers_deleted: bool,
}

/// Where a runtime of Mojang keeps its `java` program.
fn java_program(platform: Platform) -> &'static str {
    match platform.os {
        OsName::Osx => "jre.bundle/Contents/Home/bin/java",
        OsName::Windows => "bin/java.exe",
        OsName::Linux | OsName::Unknown => "bin/java",
    }
}

impl Forb {
    /// The player's own Java, if they chose one, failing if it doesn't fit `wanted` while
    /// warnings are on.
    pub(crate) async fn own_java(
        &self,
        wanted: &JavaVersion,
        settings: &GameSettings,
    ) -> ForbResult<Option<Java>> {
        let Some(JavaChoice::Own(path)) = &settings.java else {
            return Ok(None);
        };

        let java = self.look_at_java(path).await?;
        if !java.fits(wanted.major_version) && settings.is_on(GameSwitch::Warnings, None) {
            return Err(ForbError::WrongJava {
                found: java.major_version,
                wanted: wanted.major_version,
            });
        }
        info!("using Java {} from '{}'", java.version, java.path.display());
        Ok(Some(Java {
            path: java.path,
            major_version: java.major_version,
        }))
    }

    /// Finds a Java for `wanted` and what it needs downloaded, from Azul if Mojang has
    /// none.
    pub(crate) async fn find_java(
        &self,
        wanted: &JavaVersion,
        vendor: JavaVendor,
        platform: Platform,
    ) -> ForbResult<(FutureJava, Vec<RemoteFile>)> {
        let major_version = wanted.major_version;
        if vendor != JavaVendor::Mojang {
            return self.find_archived(major_version, vendor, platform).await;
        }
        match self.find_runtime(wanted, platform).await {
            Ok((runtime, files)) => Ok((FutureJava::Mojang(Box::new(runtime)), files)),
            Err(ForbError::JavaUnavailable { .. }) => {
                self.find_archived(major_version, JavaVendor::Azul, platform)
                    .await
            }
            Err(error) => Err(error),
        }
    }

    /// Finishes a Java once its files are there, where `downloaded` says whether some of them
    /// are new.
    pub(crate) async fn finish_java(&self, java: FutureJava, downloaded: bool) -> ForbResult<Java> {
        match java {
            FutureJava::Mojang(runtime) => self.finish_runtime(*runtime, downloaded).await,
            FutureJava::Archived(archived) => self.unpack_java(archived).await,
        }
    }

    /// Finds the runtime of Mojang for `wanted` and what it needs downloaded, and deletes what
    /// doesn't belong in its folder.
    async fn find_runtime(
        &self,
        wanted: &JavaVersion,
        platform: Platform,
    ) -> ForbResult<(Runtime, Vec<RemoteFile>)> {
        let dir = &self.inner.dir;
        let runtimes = self.load_metadata(&JavaRuntimesItem).await?;
        let picked = pick::pick(&runtimes, platform, wanted).ok_or(ForbError::JavaUnavailable {
            major_version: wanted.major_version,
        })?;

        let list_file = picked.runtime.remote_file(dir, MOJANG, picked.component)?;
        self.ensure(&list_file).await?;
        let list: JavaFiles = read_json(list_file.dest.clone()).await?;

        let root = dir.java_runtime(MOJANG, picked.component)?;
        let (files, downloads) = RuntimeFiles::new(root.clone(), list)?;

        // Before the downloads, a folder in a file's place would block them.
        let leftovers = files.clone();
        let _lock = self.acquire_path_lock(root.clone()).await;
        let leftovers_deleted = blocking::unblock(move || leftovers.delete_leftovers()).await?;

        let runtime = Runtime {
            component: picked.component.into(),
            java: Java {
                path: root.join(java_program(platform)),
                major_version: picked.major_version,
            },
            root,
            files,
            file_list: picked.runtime.manifest.sha1.clone(),
            record: dir.java_check_record(MOJANG, picked.component)?,
            leftovers_deleted,
        };
        Ok((runtime, downloads))
    }

    /// Finishes `runtime` once its files are there, and checks that it runs if something changed
    /// since the last check, deleting it if it doesn't.
    async fn finish_runtime(&self, runtime: Runtime, downloaded: bool) -> ForbResult<Java> {
        let _lock = self.acquire_path_lock(runtime.root.clone()).await;

        let files = runtime.files.clone();
        let placed = blocking::unblock(move || files.put_in_place()).await?;
        let changed = downloaded || placed || runtime.leftovers_deleted;
        if !changed && runtime.passed_before().await {
            return Ok(runtime.java);
        }

        let java = runtime.java.clone();
        let checked = blocking::unblock(move || check::check(&java.path, java.major_version)).await;
        if let Err(error) = checked {
            runtime.delete().await?;
            return Err(error);
        }

        let record = CheckRecord {
            version: RECORD_VERSION,
            file_list: runtime.file_list,
        };
        write_safe(
            &self.inner.dir,
            &runtime.record,
            serde_json::to_vec(&record)?,
        )
        .await?;
        info!(
            "Java {} ({}) works",
            runtime.java.major_version, runtime.component
        );

        Ok(runtime.java)
    }
}

impl Runtime {
    /// Whether this exact file list already passed the check.
    async fn passed_before(&self) -> bool {
        read_json::<CheckRecord>(self.record.clone())
            .await
            .is_ok_and(|record| {
                record.version == RECORD_VERSION && record.file_list == self.file_list
            })
    }

    /// Deletes the runtime and its record, so that the next try starts from nothing.
    async fn delete(&self) -> ForbResult<()> {
        let root = self.root.clone();
        let record = self.record.clone();

        blocking::unblock(move || {
            fs::remove_file(record).if_there()?;
            fs::remove_dir_all(root).if_there()?;
            Ok(())
        })
        .await
    }
}

#[cfg(all(test, unix))]
mod test_java {
    use std::{fs, path::PathBuf};

    use futures::executor::block_on;
    use serde_json::json;
    use sha1::{Digest, Sha1};
    use tempfile::TempDir;

    use crate::{
        Forb, ForbError, ForbResult, Java,
        metadata::mark_fresh,
        mojang::models::{JavaVersion, OsName, Platform},
    };

    const LINUX: Platform = Platform {
        os: OsName::Linux,
        arch: "x86_64",
    };

    fn sha1(text: &str) -> String {
        hex::encode(Sha1::digest(text))
    }

    /// A Java that answers `-version` with `answer`, and counts how often it's asked.
    fn script(answer: &str) -> String {
        format!("#!/bin/sh\necho x >> \"$0.runs\"\necho '{answer}' >&2\n")
    }

    /// A Forb whose cache has one runtime, `program` being its `java`.
    struct Setup {
        _root: TempDir,
        forb: Forb,
        runtime: PathBuf,
        program: String,
    }

    impl Setup {
        fn new(program: String) -> Self {
            let (root, forb) = crate::testing::forb();
            let dir = &forb.inner.dir;

            let list = json!({ "files": {
                "bin": { "type": "directory" },
                "bin/java": { "type": "file", "executable": true, "downloads": { "raw": {
                    "sha1": sha1(&program),
                    "size": program.len(),
                    "url": "https://forb.invalid/java",
                }}},
            }})
            .to_string();
            let runtimes = json!({ "linux": { "java-runtime-epsilon": [{
                "manifest": {
                    "sha1": sha1(&list),
                    "size": list.len(),
                    "url": "https://forb.invalid/list",
                },
                "version": { "name": "25.0.5.1-1" },
            }]}})
            .to_string();

            let list_path = dir
                .java_file_list("mojang", "java-runtime-epsilon")
                .unwrap();
            for (path, text) in [(dir.mojang_runtimes(), runtimes), (list_path, list)] {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            mark_fresh(dir, &dir.mojang_runtimes());
            let runtime = dir.java_runtime("mojang", "java-runtime-epsilon").unwrap();
            let setup = Self {
                _root: root,
                forb,
                runtime,
                program,
            };
            setup.write_program();
            setup
        }

        /// Puts `bin/java` there, as the downloader would.
        fn write_program(&self) {
            fs::create_dir_all(self.runtime.join("bin")).unwrap();
            fs::write(self.runtime.join("bin/java"), &self.program).unwrap();
        }

        fn prepare(&self, downloaded: bool) -> ForbResult<Java> {
            let wanted = JavaVersion {
                component: "java-runtime-epsilon".into(),
                major_version: 25,
            };
            block_on(async {
                let (runtime, _) = self.forb.find_runtime(&wanted, LINUX).await?;
                self.forb.finish_runtime(runtime, downloaded).await
            })
        }

        /// How often `java` ran since the last call.
        fn runs(&self) -> usize {
            let path = self.runtime.join("bin/java.runs");
            let runs = fs::read_to_string(&path).map_or(0, |text| text.lines().count());
            let _ = fs::remove_file(path);
            runs
        }
    }

    #[test]
    fn checks_once_until_something_changes() {
        let setup = Setup::new(script("openjdk version \"25.0.5\""));

        let java = setup.prepare(true).unwrap();
        assert_eq!(java.major_version, 25);
        assert_eq!(java.path, setup.runtime.join("bin/java"));
        assert_eq!(setup.runs(), 1);

        setup.prepare(false).unwrap();
        assert_eq!(setup.runs(), 0);

        fs::write(setup.runtime.join("leftover"), "text").unwrap();
        setup.prepare(false).unwrap();
        assert_eq!(setup.runs(), 1);
        assert!(!setup.runtime.join("leftover").exists());
    }

    /// Without its record a runtime is checked again, e.g., after a crash.
    #[test]
    fn missing_record_checks_again() {
        let setup = Setup::new(script("openjdk version \"25.0.5\""));
        setup.prepare(true).unwrap();
        setup.runs();

        let dir = &setup.forb.inner.dir;
        fs::remove_file(
            dir.java_check_record("mojang", "java-runtime-epsilon")
                .unwrap(),
        )
        .unwrap();
        setup.prepare(false).unwrap();
        assert_eq!(setup.runs(), 1);
    }

    #[test]
    fn broken_java_is_deleted() {
        for program in [
            "#!/bin/sh\necho 'cannot start' >&2\nexit 1\n".to_owned(),
            script("openjdk version \"21.0.1\""),
            script("no idea"),
        ] {
            let setup = Setup::new(program);
            let error = setup.prepare(true).unwrap_err();

            assert!(matches!(error, ForbError::BrokenJava { .. }), "{error}");
            assert!(!setup.runtime.exists());
        }
    }

    #[test]
    fn java_8_is_unavailable_here() {
        let setup = Setup::new(script("openjdk version \"25.0.5\""));
        let wanted = JavaVersion {
            component: "jre-legacy".into(),
            major_version: 8,
        };
        let error = block_on(setup.forb.find_runtime(&wanted, LINUX)).unwrap_err();
        assert!(matches!(
            error,
            ForbError::JavaUnavailable { major_version: 8 }
        ));
    }
}
