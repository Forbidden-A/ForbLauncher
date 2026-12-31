//! Whether Java understands the arguments that a player typed.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tracing::debug;

use super::{check::run, found::in_folder};
use crate::{
    Forb, ForbResult, InstanceId, JavaChoice, opinions::java_to_download, system::total_memory_mb,
};

/// What's wrong with an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentProblem {
    /// Java would take it for the name of a program.
    NoDash(String),
    /// More memory than the computer has.
    TooMuchMemory { wanted_mb: u64, total_mb: u64 },
    /// In the words of Java itself.
    FromJava {
        major_version: u32,
        message: String,
        /// Whether Java refuses to start, instead of ignoring it.
        stops: bool,
    },
}

/// Arguments that do something when Java starts, like running a program or writing a file.
const NOT_TRIED: [&str; 16] = [
    "-Xbootclasspath",
    "-Xlog",
    "-Xrun",
    "-Xshare",
    "-XX:AOT",
    "-XX:+AlwaysPreTouch",
    "-XX:Archive",
    "-XX:Flags",
    "-XX:FlightRecorder",
    "-XX:LogFile",
    "-XX:+LogVMOutput",
    "-XX:On",
    "-XX:PerfDataSaveFile",
    "-XX:SharedArchiveFile",
    "-XX:StartFlightRecording",
    "-XX:VMOptionsFile",
];

/// The arguments that are safe to try out.
fn safe(arguments: &[String]) -> Vec<&str> {
    let arguments = arguments.iter().map(String::as_str).filter(|argument| {
        argument.starts_with("-X")
            && !argument.contains(['/', '\\'])
            && !NOT_TRIED
                .iter()
                .any(|unsafe_one| argument.starts_with(unsafe_one))
    });
    arguments.collect()
}

/// 6144 for "-Xmx6G".
fn most_memory_mb(argument: &str) -> Option<u64> {
    let size = argument
        .strip_prefix("-Xmx")
        .or_else(|| argument.strip_prefix("-XX:MaxHeapSize="))?;
    let unit = size.trim_start_matches(|it: char| it.is_ascii_digit());
    let number: u64 = size[..size.len() - unit.len()].parse().ok()?;
    match unit.to_ascii_lowercase().as_str() {
        "" => Some(number / 1024 / 1024),
        "k" => Some(number / 1024),
        "m" => Some(number),
        "g" => number.checked_mul(1024),
        "t" => number.checked_mul(1024 * 1024),
        _ => None,
    }
}

/// What Forb can tell without Java.
fn obvious(arguments: &[String], total_mb: Option<u64>) -> Vec<ArgumentProblem> {
    /// The next argument belongs to these.
    const WITH_VALUE: [&str; 8] = [
        "-cp",
        "-classpath",
        "--add-exports",
        "--add-modules",
        "--add-opens",
        "--add-reads",
        "--class-path",
        "--module-path",
    ];

    let mut problems = Vec::new();
    let mut last = "";
    for argument in arguments {
        if !argument.starts_with(['-', '@']) && !WITH_VALUE.contains(&last) {
            problems.push(ArgumentProblem::NoDash(argument.clone()));
        }
        if let (Some(wanted_mb), Some(total_mb)) = (most_memory_mb(argument), total_mb)
            && wanted_mb > total_mb
        {
            problems.push(ArgumentProblem::TooMuchMemory {
                wanted_mb,
                total_mb,
            });
        }
        last = argument;
    }
    problems
}

/// The interesting part of what Java writes when it doesn't start.
fn message(text: &str) -> String {
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|it| !it.is_empty())
        .filter(|line| {
            !line.starts_with("Error occurred during initialization of VM")
                && !line.starts_with("Error: Could not create the Java Virtual Machine")
                && !line.starts_with("Error: A fatal exception has occurred")
        })
        .collect();
    lines.join(" ")
}

/// Asks the `java` program what it thinks about `arguments`, blocking.
fn ask(java: &Path, arguments: &[&str]) -> Vec<(String, bool)> {
    let mut all = arguments.to_vec();
    all.push("-version");
    let output = match run(java, &all) {
        Ok(output) => output,
        Err(error) => {
            debug!("can't ask '{}': {error}", java.display());
            return Vec::new();
        }
    };
    let bytes = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&bytes);
    if !output.status.success() {
        return vec![(message(&text), true)];
    }
    let warnings = text.lines().filter_map(|it| it.split_once("VM warning: "));
    warnings.map(|(_, it)| (it.to_owned(), false)).collect()
}

/// Whether Forb downloads Java `major_version` for a game that wants `wanted`.
fn can_stand_in(major_version: u32, wanted: u32) -> bool {
    // Not everyone offers Java 16.
    major_version == wanted || (wanted == 16 && major_version == 17)
}

/// The `java` programs that Forb downloaded, blocking.
fn downloaded(folder: &Path) -> Vec<PathBuf> {
    let folders = |path: &Path| {
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|it| it.path())
            .filter(|it| it.is_dir())
    };
    let javas = folders(folder).flat_map(|vendor| folders(&vendor).collect::<Vec<_>>());
    javas.filter_map(|it| in_folder(&it)).collect()
}

impl Forb {
    /// Looks for mistakes in Java's arguments with `java`, or with the downloaded ones that the
    /// instance `id` can run on, or all without an instance.
    pub async fn check_java_arguments(
        &self,
        arguments: Vec<String>,
        java: Option<&JavaChoice>,
        id: Option<&InstanceId>,
    ) -> ForbResult<Vec<ArgumentProblem>> {
        let own = match java {
            Some(JavaChoice::Own(path)) => Some(path.clone()),
            _ => None,
        };
        let mut problems = obvious(&arguments, total_memory_mb());
        let tried: Vec<String> = safe(&arguments).into_iter().map(str::to_owned).collect();
        if tried.is_empty() {
            return Ok(problems);
        }
        let wanted = match id {
            Some(id) if own.is_none() => match self.wanted_java(id, java).await {
                Ok(major_version) => Some(major_version),
                Err(error) => {
                    debug!("can't tell which Java '{id}' runs on: {error}");
                    return Ok(problems);
                }
            },
            _ => None,
        };
        let folder = self.inner.dir.java();
        let javas = blocking::unblock(move || match own {
            Some(path) if path.is_dir() => Vec::from_iter(in_folder(&path)),
            Some(path) => vec![path],
            None => downloaded(&folder),
        })
        .await;
        problems.extend(self.ask_javas(javas, wanted, tried).await);
        Ok(problems)
    }

    /// The major version of the Java that Forb downloads for the instance `id`.
    async fn wanted_java(&self, id: &InstanceId, choice: Option<&JavaChoice>) -> ForbResult<u32> {
        let instance = self.find_instance(id).await?;
        let version = self.version_json(&instance.version_id).await?;
        let loader = instance.loader.as_ref();
        let (java, _) = java_to_download(&version.java_version, loader, choice);
        Ok(java.major_version)
    }

    /// Tries the arguments with one Java of each version, or only with what fits `wanted`.
    async fn ask_javas(
        &self,
        javas: Vec<PathBuf>,
        wanted: Option<u32>,
        tried: Vec<String>,
    ) -> Vec<ArgumentProblem> {
        let mut problems = Vec::new();
        let mut seen = Vec::new();
        for path in javas {
            let Ok(java) = self.look_at_java(&path).await else {
                // A broken one gets repaired before the next game.
                continue;
            };
            let is_used = wanted.is_none_or(|it| can_stand_in(java.major_version, it));
            if !is_used || seen.contains(&java.major_version) {
                continue;
            }
            seen.push(java.major_version);
            let tried = tried.clone();
            let answers = blocking::unblock(move || {
                let tried: Vec<_> = tried.iter().map(String::as_str).collect();
                ask(&java.path, &tried)
            });
            for (message, stops) in answers.await {
                problems.push(ArgumentProblem::FromJava {
                    major_version: java.major_version,
                    message,
                    stops,
                });
            }
        }
        problems
    }
}

#[cfg(test)]
mod test_arguments {
    use super::{ArgumentProblem, message, most_memory_mb, obvious, safe};

    fn arguments(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn only_tries_what_does_nothing() {
        let all = arguments(
            "-Xmx4G -XX:+UseZGC -XX:OnError=reboot -XX:OnOutOfMemoryError=x -javaagent:a.jar \
             -XX:Flags=x @file -Dx=y -Xlog:gc:x.log -XX:+AlwaysPreTouch -XX:HeapDumpPath=/x",
        );
        assert_eq!(safe(&all), ["-Xmx4G", "-XX:+UseZGC"]);
    }

    #[test]
    fn finds_what_is_obvious() {
        let all = arguments("-Xmx64g Xms2G --add-opens a/b=c -XX:+UseZGC");
        let too_much = ArgumentProblem::TooMuchMemory {
            wanted_mb: 65536,
            total_mb: 24576,
        };
        let no_dash = ArgumentProblem::NoDash("Xms2G".into());
        assert_eq!(obvious(&all, Some(24576)), [too_much, no_dash]);
        assert_eq!(most_memory_mb("-Xmx512m"), Some(512));
        assert_eq!(most_memory_mb("-Xmx1073741824"), Some(1024));
        assert_eq!(most_memory_mb("-Xmxabc"), None);
    }

    #[cfg(unix)]
    #[test]
    fn only_asks_the_java_that_an_instance_runs_on() {
        use std::{fs, os::unix::fs::PermissionsExt};

        use futures::executor::block_on;

        let (root, forb) = crate::testing::forb();
        let java = |version: &str| {
            let path = root.path().join(version);
            let script = format!(
                "#!/bin/sh\ncase \"$1\" in -XX*) echo Unrecognized >&2; exit 1;; esac\n\
                 echo '    java.version = {version}' >&2\necho '    os.arch = aarch64' >&2\n"
            );
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let javas = [java("1.8.0_402"), java("17.0.1"), java("25.0.5")];
        let asked = |wanted| {
            let tried = arguments("-XX:+UseZGC");
            let problems = block_on(forb.ask_javas(javas.to_vec(), wanted, tried));
            let versions = problems.into_iter().map(|it| match it {
                ArgumentProblem::FromJava { major_version, .. } => major_version,
                other => panic!("{other:?}"),
            });
            versions.collect::<Vec<_>>()
        };
        assert_eq!(asked(Some(25)), [25]);
        assert_eq!(asked(Some(16)), [17]);
        assert!(asked(Some(21)).is_empty());
        assert_eq!(asked(None), [8, 17, 25]);
    }

    #[test]
    fn shortens_messages() {
        let text = "Unrecognized VM option 'UseZGG'\nDid you mean '(+/-)UseZGC'?\n\
                    Error: Could not create the Java Virtual Machine.\n\
                    Error: A fatal exception has occurred. Program will exit.\n";
        assert_eq!(
            message(text),
            "Unrecognized VM option 'UseZGG' Did you mean '(+/-)UseZGC'?"
        );
    }
}
