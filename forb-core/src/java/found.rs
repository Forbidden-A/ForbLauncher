//! Javas on this computer that Forb didn't choose.

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

use directories::BaseDirs;
use futures::future::join_all;
use tracing::debug;

use super::check::{broken, major_of, run};
use crate::{Forb, ForbResult};

/// How deep a Java can be in a folder that has several.
const MAX_DEPTH: usize = 6;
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
    /// Whether Minecraft versions that were made for `wanted` run on it.
    pub(crate) fn fits(&self, wanted: u32) -> bool {
        // Old versions and their mods use parts of Java that were removed later.
        let runs_on_newer = wanted > 8;
        self.major_version == wanted || (runs_on_newer && self.major_version > wanted)
    }
}

impl Forb {
    /// Every Java on this computer with the ones that Forb downloaded, the newest first.
    pub async fn find_javas(&self) -> ForbResult<Vec<FoundJava>> {
        let own = self.inner.dir.java();
        let programs = blocking::unblock(move || programs(&own)).await;
        let asked = programs.into_iter().map(|program| {
            blocking::unblock(move || {
                let found = ask(&program);
                if let Err(error) = &found {
                    debug!("can't use one of the Javas: {error}");
                }
                found.ok()
            })
        });
        let mut javas: Vec<_> = join_all(asked).await.into_iter().flatten().collect();

        let mut seen = HashSet::new();
        javas.retain(|java| seen.insert(java.path.clone()));
        javas.sort_by(|a, b| {
            let order = b.major_version.cmp(&a.major_version);
            order.then_with(|| a.path.cmp(&b.path))
        });
        Ok(javas)
    }

    /// What the Java at `path` is, which can also be the folder that it's in.
    pub async fn look_at_java(&self, path: &Path) -> ForbResult<FoundJava> {
        let path = path.to_path_buf();
        blocking::unblock(move || {
            let program = if path.is_dir() {
                in_folder(&path).ok_or_else(|| broken(&path, "there's no Java in it"))?
            } else {
                path
            };
            ask(&program)
        })
        .await
    }
}

/// Every `java` program in the usual places, blocking.
fn programs(own: &Path) -> Vec<PathBuf> {
    let mut folders = vec![own.to_path_buf()];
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

    let mut programs = Vec::new();
    #[cfg(windows)]
    programs.extend(windows::registered().iter().filter_map(|it| in_folder(it)));
    for folder in folders {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            if is_java(&folder, &entry.file_name().to_string_lossy()) {
                programs.extend(in_folder(&entry.path()));
            }
        }
    }
    let home = env::var_os("JAVA_HOME").map(|home| PathBuf::from(home).join("bin"));
    let path = env::var_os("PATH").unwrap_or_default();
    let folders = home.into_iter().chain(env::split_paths(&path));
    // macOS has one that only says that there's no Java.
    let folders =
        folders.filter(|folder| folder != Path::new("/usr/bin") || cfg!(not(target_os = "macos")));
    programs.extend(folders.map(|it| it.join(PROGRAM)).filter(|it| it.is_file()));
    programs
}

/// Where installers put Javas on Windows.
#[cfg(windows)]
mod windows {
    use std::{env, path::PathBuf};

    use directories::BaseDirs;
    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

    /// Keys with one key for each version, what's inside of that one, and the value with the
    /// Java's folder.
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
    /// Where programs for 64 bit are, and those for 32 bit.
    const ROOTS: [&str; 2] = ["SOFTWARE", r"SOFTWARE\WOW6432Node"];
    /// The folders of vendors in the ones for programs.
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
        for (root, player) in [(LOCAL_MACHINE, false), (CURRENT_USER, true)] {
            for software in ROOTS.iter().take(if player { 1 } else { ROOTS.len() }) {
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

    /// The folders of the Javas that a key in the registry lists.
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

    /// Folders with several Javas.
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

/// Whether what's called `name` in `folder` can be a Java, as some have everything else in
/// there too.
fn is_java(folder: &Path, name: &str) -> bool {
    #[cfg(windows)]
    if folder.ends_with(r"Program Files\Microsoft") {
        return name.starts_with("jdk");
    }
    let folder = folder.to_string_lossy();
    match folder.as_ref() {
        "/opt/homebrew/opt" | "/usr/local/opt" => name.starts_with("openjdk"),
        "/opt" | "/usr/lib" => ["java-", "jdk", "jre", "openj"]
            .iter()
            .any(|it| name.starts_with(it)),
        _ => true,
    }
}

/// The first `java` program in `folder`, blocking.
pub(super) fn in_folder(folder: &Path) -> Option<PathBuf> {
    // Every folder of the player would take too long.
    let home = BaseDirs::new().map(|it| it.home_dir().to_path_buf());
    let is_home = home.is_some_and(|it| it.starts_with(folder));
    let depth = if is_home { MAX_DEPTH } else { 0 };
    let mut folders = vec![(folder.to_path_buf(), depth)];
    while let Some((folder, depth)) = folders.pop() {
        for bin in ["bin", "Contents/Home/bin", "jre.bundle/Contents/Home/bin"] {
            let program = folder.join(bin).join(PROGRAM);
            if program.is_file() {
                return Some(program);
            }
        }
        if depth < MAX_DEPTH {
            let inside = fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|it| it.is_dir());
            folders.extend(inside.map(|path| (path, depth + 1)));
        }
    }
    None
}

/// Starts `java` to hear what it is, blocking.
fn ask(java: &Path) -> ForbResult<FoundJava> {
    let output = run(java, &["-XshowSettings:properties", "-version"])
        .map_err(|error| broken(java, error.to_string()))?;
    let text = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(broken(java, format!("{}: {}", output.status, text.trim())));
    }
    read(java, &text).ok_or_else(|| broken(java, "it doesn't say what it is"))
}

/// Reads lines like "    java.vendor = Azul Systems, Inc.".
fn read(java: &Path, text: &str) -> Option<FoundJava> {
    let property = |name: &str| {
        let mut lines = text
            .lines()
            .filter_map(|line| line.trim().split_once(" = "));
        lines.find(|(found, _)| *found == name).map(|(_, it)| it)
    };
    let version = property("java.version")?;
    // The program can be a link, or something that finds the real one.
    let home = property("java.home").map(Path::new);
    let real = home
        .map(|home| home.join("bin").join(PROGRAM))
        .filter(|it| it.is_file());
    let arch = match property("os.arch")? {
        "arm64" => "aarch64",
        "amd64" => "x86_64",
        arch => arch,
    };
    Some(FoundJava {
        path: real.unwrap_or_else(|| java.to_path_buf()),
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

    use super::{FoundJava, in_folder, is_java, read};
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
        let java = read(Path::new("/a/java"), ANSWER).unwrap();
        assert_eq!(java.path, Path::new("/a/java"));
        assert_eq!((java.major_version, java.native), (8, false));
        assert_eq!(java.vendor, "Azul Systems, Inc.");
        assert_eq!(java.version, "1.8.0_472");
        assert_eq!(read(Path::new("/a"), "Unrecognized option"), None);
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
                is_java(Path::new(folder), name),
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

        assert_eq!(in_folder(root.path()), Some(program.clone()));
        let found = block_on(forb.look_at_java(&folder)).unwrap();
        assert_eq!(found.path, program);
        assert!(block_on(forb.find_javas()).unwrap().contains(&found));

        let empty = root.path().join("empty");
        fs::create_dir(&empty).unwrap();
        let error = block_on(forb.look_at_java(&empty)).unwrap_err();
        assert!(matches!(error, ForbError::BrokenJava { .. }));
    }
}
