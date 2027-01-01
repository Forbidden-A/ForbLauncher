//! The Javas on this computer: where they can be, and what each one says that it is.

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

use directories::BaseDirs;
use futures::future::join_all;
use tracing::debug;

use super::check::{answer, broken, major_of};
use crate::{Forb, ForbResult};

/// How many folders deep Forb looks for a Java.
const MAX_DEPTH: usize = 6;
/// The file name of the program that starts Java.
const PROGRAM: &str = if cfg!(windows) { "java.exe" } else { "java" };

/// A Java on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundJava {
    /// The `java` program itself.
    pub path: PathBuf,
    /// e.g., "21.0.9".
    pub version: String,
    pub major_version: u32,
    /// Who made it, e.g., "Azul Systems, Inc.".
    pub vendor: String,
    /// Whether it was made for this computer's processor, unlike slower ones.
    pub native: bool,
}

impl FoundJava {
    /// Whether a game that was made for Java `wanted` runs on it.
    pub(crate) fn fits(&self, wanted: u32) -> bool {
        // Old versions and their mods use parts of Java that were removed later.
        let runs_on_newer = wanted > 8;
        self.major_version == wanted || (runs_on_newer && self.major_version > wanted)
    }
}

impl Forb {
    /// The Javas that are in the usual places on this computer and run, the newest first.
    pub async fn find_javas(&self) -> ForbResult<Vec<FoundJava>> {
        let forbs_folder = self.inner.dir.java();
        let programs = blocking::unblock(move || programs(&forbs_folder)).await;
        let identified = programs.into_iter().map(|program| {
            blocking::unblock(move || {
                let java = identify(&program);
                if let Err(error) = &java {
                    debug!("can't use one of the Javas: {error}");
                }
                java.ok()
            })
        });
        let mut javas: Vec<_> = join_all(identified).await.into_iter().flatten().collect();

        // Links and variables often lead to the same one.
        let mut seen_paths = HashSet::new();
        javas.retain(|java| seen_paths.insert(java.path.clone()));
        javas.sort_by(|a, b| {
            let order = b.major_version.cmp(&a.major_version);
            order.then_with(|| a.path.cmp(&b.path))
        });
        Ok(javas)
    }

    /// What the Java at `path` is, which can be its program or a folder that it's in.
    pub async fn look_at_java(&self, path: &Path) -> ForbResult<FoundJava> {
        let path = path.to_path_buf();
        blocking::unblock(move || {
            let program = if path.is_dir() {
                java_in_folder(&path).ok_or_else(|| broken(&path, "there's no Java in it"))?
            } else {
                path
            };
            identify(&program)
        })
        .await
    }
}

/// The `java` programs in the usual places and in `forbs_folder`, where one can be there more
/// than once, blocking.
fn programs(forbs_folder: &Path) -> Vec<PathBuf> {
    let mut programs = Vec::new();
    #[cfg(windows)]
    programs.extend(
        windows::registered()
            .iter()
            .filter_map(|it| java_in_folder(it)),
    );
    for folder in usual_folders(forbs_folder) {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            if can_be_java(&folder, &entry.file_name().to_string_lossy()) {
                programs.extend(java_in_folder(&entry.path()));
            }
        }
    }
    programs.extend(programs_in_variables());
    programs
}

/// The folders where Javas usually are, each in its own folder, and `forbs_folder`.
fn usual_folders(forbs_folder: &Path) -> Vec<PathBuf> {
    let mut folders = vec![forbs_folder.to_path_buf()];
    if let Some(dirs) = BaseDirs::new() {
        let (home, data) = (dirs.home_dir(), dirs.data_dir());
        folders.extend([
            home.join(".sdkman/candidates/java"),
            home.join(".asdf/installs/java"),
            home.join(".local/share/mise/installs/java"),
            home.join(".gradle/jdks"),
            home.join(".jdks"),
            home.join("Library/Java/JavaVirtualMachines"),
            data.join("PrismLauncher/java"),
            data.join("minecraft/runtime"),
            home.join(".minecraft/runtime"),
        ]);
    }
    #[cfg(windows)]
    folders.extend(windows::folders());
    #[cfg(unix)]
    folders.extend(
        [
            "/Library/Java/JavaVirtualMachines",
            "/opt/homebrew/opt",
            "/usr/local/opt",
            "/opt",
            "/opt/ibm",
            "/opt/jdk",
            "/opt/jdks",
            "/usr/java",
            "/usr/lib",
            "/usr/lib/jvm",
            "/usr/lib32/jvm",
            "/usr/lib64/jvm",
        ]
        .map(PathBuf::from),
    );
    folders
}

/// The `java` programs that `JAVA_HOME` and `PATH` lead to, blocking.
fn programs_in_variables() -> Vec<PathBuf> {
    let java_home = env::var_os("JAVA_HOME").map(|home| PathBuf::from(home).join("bin"));
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = java_home.into_iter().chain(env::split_paths(&path));
    // macOS has one that only says that there's no Java.
    let is_real = |folder: &PathBuf| !cfg!(target_os = "macos") || folder != Path::new("/usr/bin");
    folders
        .filter(is_real)
        .map(|folder| folder.join(PROGRAM))
        .filter(|program| program.is_file())
        .collect()
}

/// Where installers put Javas on Windows.
#[cfg(windows)]
mod windows {
    use std::{env, path::PathBuf};

    use directories::BaseDirs;
    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

    /// The registry's keys that have a key for each version, then the key inside of that one, and
    /// the name of the value with the Java's folder.
    const KEYS: [(&str, &str, &str); 15] = [
        (r"JavaSoft\Java Runtime Environment", "", "JavaHome"),
        (r"JavaSoft\Java Development Kit", "", "JavaHome"),
        (r"JavaSoft\JRE", "", "JavaHome"),
        (r"JavaSoft\JDK", "", "JavaHome"),
        (r"Eclipse Adoptium\JRE", r"hotspot\MSI", "Path"),
        (r"Eclipse Adoptium\JDK", r"hotspot\MSI", "Path"),
        (r"Eclipse Foundation\JDK", r"hotspot\MSI", "Path"),
        (r"AdoptOpenJDK\JRE", r"hotspot\MSI", "Path"),
        (r"AdoptOpenJDK\JDK", r"hotspot\MSI", "Path"),
        (r"Semeru\JRE", r"openj9\MSI", "Path"),
        (r"Semeru\JDK", r"openj9\MSI", "Path"),
        (r"Microsoft\JDK", r"hotspot\MSI", "Path"),
        (r"Azul Systems\Zulu", "", "InstallationPath"),
        (r"BellSoft\Liberica", "", "InstallationPath"),
        (r"Amazon Corretto", "", "Path"),
    ];
    /// The registry's keys for programs with 64 bit, and for those with 32 bit.
    const ROOTS: [&str; 2] = ["SOFTWARE", r"SOFTWARE\WOW6432Node"];
    /// The folders of vendors inside of a folder for programs, e.g., `Program Files`.
    const VENDORS: [&str; 10] = [
        "Java",
        "Eclipse Adoptium",
        "Eclipse Foundation",
        "AdoptOpenJDK",
        "Semeru",
        "Microsoft",
        "Zulu",
        "BellSoft",
        "Amazon Corretto",
        r"Minecraft Launcher\runtime",
    ];
    /// Where the Minecraft Launcher from Microsoft's store keeps its Javas.
    const STORE_LAUNCHER: &str =
        r"Packages\Microsoft.4297127D64EC6_8wekyb3d8bbwe\LocalCache\Local\runtime";

    /// The folders of every Java that its installer registered, blocking.
    pub(super) fn registered() -> Vec<PathBuf> {
        let mut found = Vec::new();
        // Programs of a single account are all in the first one.
        for (root, software_keys) in [(LOCAL_MACHINE, &ROOTS[..]), (CURRENT_USER, &ROOTS[..1])] {
            for software in software_keys {
                for (key, inside, value) in KEYS {
                    let Ok(versions) = root.open(format!(r"{software}\{key}")) else {
                        continue;
                    };
                    found.extend(homes(&versions, inside, value));
                }
            }
        }
        found
    }

    /// The folders of the Javas that the key `versions` lists, blocking.
    fn homes(versions: &Key, inside: &str, value: &str) -> Vec<PathBuf> {
        let names = versions.keys().into_iter().flatten();
        let homes = names.filter_map(|name| {
            let version = versions.open(name).ok()?;
            let home = match inside {
                "" => version.get_string(value),
                inside => version.open(inside).ok()?.get_string(value),
            };
            home.ok().map(PathBuf::from)
        });
        homes.collect()
    }

    /// The folders where installers put Javas, each in its own folder.
    pub(super) fn folders() -> Vec<PathBuf> {
        let variables = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"];
        let mut programs: Vec<PathBuf> = variables
            .iter()
            .filter_map(|it| env::var_os(it).map(Into::into))
            .collect();
        let mut folders = Vec::new();
        if let Some(dirs) = BaseDirs::new() {
            programs.push(dirs.data_local_dir().join("Programs"));
            folders.push(dirs.data_local_dir().join(STORE_LAUNCHER));
        }
        programs.sort();
        programs.dedup();
        let in_programs = programs
            .iter()
            .flat_map(|it| VENDORS.map(|vendor| it.join(vendor)));
        folders.extend(in_programs);
        folders
    }
}

/// Whether what's called `name` in `folder` can be a Java, as some of the usual folders have
/// other things too.
fn can_be_java(folder: &Path, name: &str) -> bool {
    #[cfg(windows)]
    if folder.ends_with(r"Program Files\Microsoft") {
        return name.starts_with("jdk");
    }
    let folder = folder.to_string_lossy();
    match folder.as_ref() {
        "/opt/homebrew/opt" | "/usr/local/opt" => name.starts_with("openjdk"),
        "/opt" | "/usr/lib" => ["java-", "jdk", "jre", "openj"]
            .iter()
            .any(|start| name.starts_with(start)),
        _ => true,
    }
}

/// The folders in `folder`, with links to folders, or none if it can't be read, blocking.
pub(super) fn folders_in(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|it| it.path()).filter(|it| it.is_dir())
}

/// The first `java` program that's found in `folder` or the folders inside, blocking.
pub(super) fn java_in_folder(folder: &Path) -> Option<PathBuf> {
    // Looking into every folder of the player would take too long.
    let has_home = BaseDirs::new().is_some_and(|it| it.home_dir().starts_with(folder));
    let first_depth = if has_home { MAX_DEPTH } else { 0 };
    let mut to_visit = vec![(folder.to_path_buf(), first_depth)];
    while let Some((folder, depth)) = to_visit.pop() {
        for bin in ["bin", "Contents/Home/bin", "jre.bundle/Contents/Home/bin"] {
            let program = folder.join(bin).join(PROGRAM);
            if program.is_file() {
                return Some(program);
            }
        }
        if depth < MAX_DEPTH {
            to_visit.extend(folders_in(&folder).map(|inside| (inside, depth + 1)));
        }
    }
    None
}

/// Starts `java` to hear what it is, blocking.
fn identify(java: &Path) -> ForbResult<FoundJava> {
    let properties = answer(java, &["-XshowSettings:properties", "-version"])?;
    read_properties(java, &properties).ok_or_else(|| broken(java, "it doesn't say what it is"))
}

/// What `java` is by its `properties`, lines like "    java.vendor = Azul Systems, Inc.", or
/// `None` if an important one is missing, blocking.
fn read_properties(java: &Path, properties: &str) -> Option<FoundJava> {
    let property = |wanted: &str| {
        let mut pairs = properties
            .lines()
            .filter_map(|line| line.trim().split_once(" = "));
        pairs
            .find(|(name, _)| *name == wanted)
            .map(|(_, value)| value)
    };
    let version = property("java.version")?;
    // The program can be a link, or something that finds the real one.
    let real_program = property("java.home")
        .map(|home| Path::new(home).join("bin").join(PROGRAM))
        .filter(|it| it.is_file());
    let arch = match property("os.arch")? {
        "arm64" => "aarch64",
        "amd64" => "x86_64",
        arch => arch,
    };
    Some(FoundJava {
        path: real_program.unwrap_or_else(|| java.to_path_buf()),
        version: version.into(),
        major_version: major_of(version)?,
        vendor: property("java.vendor").unwrap_or_default().into(),
        native: arch == env::consts::ARCH,
    })
}

#[cfg(all(test, unix))]
mod test_found {
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    use futures::executor::block_on;

    use super::{FoundJava, can_be_java, java_in_folder, read_properties};
    use crate::ForbError;

    const ANSWER: &str = "Property settings:
    file.separator = /
    java.home = /not/there
    java.vendor = Azul Systems, Inc.
    java.version = 1.8.0_472
    os.arch = made-up

openjdk version \"1.8.0_472\"";

    #[test]
    fn reads_what_java_says() {
        let java = read_properties(Path::new("/a/java"), ANSWER).unwrap();
        assert_eq!(java.path, Path::new("/a/java"));
        assert_eq!((java.major_version, java.native), (8, false));
        assert_eq!(java.vendor, "Azul Systems, Inc.");
        assert_eq!(java.version, "1.8.0_472");
        assert_eq!(
            read_properties(Path::new("/a"), "Unrecognized option"),
            None
        );
    }

    #[test]
    fn knows_folders_with_more_than_javas() {
        for (folder, name, expected) in [
            ("/usr/lib/jvm", "zulu-21", true),
            ("/usr/lib", "openjdk-21", true),
            ("/usr/lib", "python3", false),
            ("/opt/homebrew/opt", "openjdk@21", true),
            ("/opt/homebrew/opt", "jdkman", false),
        ] {
            assert_eq!(
                can_be_java(Path::new(folder), name),
                expected,
                "{folder}/{name}"
            );
        }
    }

    #[test]
    fn old_versions_need_their_own_java() {
        let java = |major_version| FoundJava {
            path: "/a".into(),
            version: String::new(),
            major_version,
            vendor: String::new(),
            native: true,
        };
        assert!(java(8).fits(8) && java(21).fits(21) && java(25).fits(21));
        assert!(!java(17).fits(8) && !java(17).fits(21));
    }

    #[test]
    fn finds_forbs_own_and_looks_into_folders() {
        let (root, forb) = crate::testing::forb();
        let folder = root.path().join("java/someone/jdk-9/x.jdk");
        let bin = folder.join("Contents/Home/bin");
        fs::create_dir_all(&bin).unwrap();
        let program = bin.join("java");
        fs::write(&program, format!("#!/bin/sh\ncat >&2 <<'E'\n{ANSWER}\nE\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(java_in_folder(root.path()), Some(program.clone()));
        let found = block_on(forb.look_at_java(&folder)).unwrap();
        assert_eq!(found.path, program);
        assert!(block_on(forb.find_javas()).unwrap().contains(&found));

        let empty = root.path().join("empty");
        fs::create_dir(&empty).unwrap();
        let error = block_on(forb.look_at_java(&empty)).unwrap_err();
        assert!(matches!(error, ForbError::BrokenJava { .. }));
    }
}
