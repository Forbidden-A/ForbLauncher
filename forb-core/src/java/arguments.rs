//! Finding mistakes in the arguments for Java that a player typed.

use std::path::{Path, PathBuf};

use tracing::debug;

use super::{
    check::run,
    found::{folders_in, java_in_folder},
    vendor::offered_version,
};
use crate::{
    Forb, ForbResult, FoundJava, InstanceId, JavaChoice, opinions::java_to_download,
    system::total_memory_mb,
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

/// The starts of arguments that do more than change Java itself, e.g., run a program or write a
/// file, so Forb never tries them.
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

/// The arguments about Java itself that aren't in `NOT_TRIED` and don't contain a path.
fn safe_to_try(arguments: &[String]) -> Vec<&str> {
    let arguments = arguments.iter().map(String::as_str).filter(|argument| {
        argument.starts_with("-X")
            && !argument.contains(['/', '\\'])
            && !NOT_TRIED.iter().any(|start| argument.starts_with(start))
    });
    arguments.collect()
}

/// The most memory that `argument` allows, e.g., 6144 for "-Xmx6G", or `None` if it isn't about
/// that.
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

/// The mistakes that Forb finds without asking a Java.
fn obvious_problems(arguments: &[String], total_mb: Option<u64>) -> Vec<ArgumentProblem> {
    /// Arguments whose value is the next argument.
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
    let mut previous = "";
    for argument in arguments {
        if !argument.starts_with(['-', '@']) && !WITH_VALUE.contains(&previous) {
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
        previous = argument;
    }
    problems
}

/// The reason in what Java writes when it doesn't start, without the lines that are always
/// there.
fn reason_in(output: &str) -> String {
    let lines: Vec<_> = output
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with("Error occurred during initialization of VM")
                && !line.starts_with("Error: Could not create the Java Virtual Machine")
                && !line.starts_with("Error: A fatal exception has occurred")
        })
        .collect();
    lines.join(" ")
}

/// Starts `java` with `arguments` to hear what it doesn't like about them, blocking.
fn problems_of(java: &FoundJava, arguments: &[String]) -> Vec<ArgumentProblem> {
    let mut all: Vec<_> = arguments.iter().map(String::as_str).collect();
    all.push("-version");
    let output = match run(&java.path, &all) {
        Ok(output) => output,
        Err(error) => {
            debug!("can't ask '{}': {error}", java.path.display());
            return Vec::new();
        }
    };
    let problem = |message, stops| ArgumentProblem::FromJava {
        major_version: java.major_version,
        message,
        stops,
    };
    let bytes = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&bytes);
    if !output.status.success() {
        return vec![problem(reason_in(&text), true)];
    }
    let warnings = text.lines().filter_map(|it| it.split_once("VM warning: "));
    warnings
        .map(|(_, warning)| problem(warning.to_owned(), false))
        .collect()
}

/// Whether Forb downloads Java `major_version` for a game that wants `wanted`.
fn can_stand_in(major_version: u32, wanted: u32) -> bool {
    major_version == wanted || major_version == offered_version(wanted)
}

/// The `java` programs that Forb downloaded into `folder`, which has a folder for each vendor,
/// blocking.
fn downloaded(folder: &Path) -> Vec<PathBuf> {
    let runtimes = folders_in(folder).flat_map(|vendor| folders_in(&vendor));
    runtimes.filter_map(|it| java_in_folder(&it)).collect()
}

impl Forb {
    /// Finds mistakes in `arguments` by trying them with the player's own Java if that's what
    /// `java` is, or else with the downloaded ones that the instance `id` can run on, or with
    /// every downloaded version if there's no instance.
    pub async fn check_java_arguments(
        &self,
        arguments: Vec<String>,
        java: Option<&JavaChoice>,
        id: Option<&InstanceId>,
    ) -> ForbResult<Vec<ArgumentProblem>> {
        let mut problems = obvious_problems(&arguments, total_memory_mb());
        let to_try: Vec<String> = safe_to_try(&arguments)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if to_try.is_empty() {
            return Ok(problems);
        }
        if let Some(JavaChoice::Own(path)) = java {
            problems.extend(self.ask_javas(vec![path.clone()], None, &to_try).await);
            return Ok(problems);
        }

        let wanted = match id {
            Some(id) => match self.wanted_java(id, java).await {
                Ok(major_version) => Some(major_version),
                Err(error) => {
                    debug!("can't tell which Java '{id}' runs on: {error}");
                    return Ok(problems);
                }
            },
            None => None,
        };
        let folder = self.inner.dir.java();
        let javas = blocking::unblock(move || downloaded(&folder)).await;
        problems.extend(self.ask_javas(javas, wanted, &to_try).await);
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

    /// Tries `arguments` with one Java of each major version, leaving out those that Forb
    /// wouldn't use for a game that wants `wanted`.
    async fn ask_javas(
        &self,
        javas: Vec<PathBuf>,
        wanted: Option<u32>,
        arguments: &[String],
    ) -> Vec<ArgumentProblem> {
        let mut problems = Vec::new();
        let mut asked_versions = Vec::new();
        for path in javas {
            let Ok(java) = self.look_at_java(&path).await else {
                // A broken one gets repaired before the next game.
                continue;
            };
            let is_used = wanted.is_none_or(|it| can_stand_in(java.major_version, it));
            if !is_used || asked_versions.contains(&java.major_version) {
                continue;
            }
            asked_versions.push(java.major_version);
            let arguments = arguments.to_vec();
            problems.extend(blocking::unblock(move || problems_of(&java, &arguments)).await);
        }
        problems
    }
}

#[cfg(test)]
mod test_arguments {
    use super::{ArgumentProblem, most_memory_mb, obvious_problems, reason_in, safe_to_try};

    fn arguments(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn only_tries_what_does_nothing() {
        let all = arguments(
            "-Xmx4G -XX:+UseZGC -XX:OnError=reboot -XX:OnOutOfMemoryError=x -javaagent:a.jar \
             -XX:Flags=x @file -Dx=y -Xlog:gc:x.log -XX:+AlwaysPreTouch -XX:HeapDumpPath=/x",
        );
        assert_eq!(safe_to_try(&all), ["-Xmx4G", "-XX:+UseZGC"]);
    }

    #[test]
    fn finds_what_is_obvious() {
        let all = arguments("-Xmx64g Xms2G --add-opens a/b=c -XX:+UseZGC");
        let too_much = ArgumentProblem::TooMuchMemory {
            wanted_mb: 65536,
            total_mb: 24576,
        };
        let no_dash = ArgumentProblem::NoDash("Xms2G".into());
        assert_eq!(obvious_problems(&all, Some(24576)), [too_much, no_dash]);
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
            let to_try = arguments("-XX:+UseZGC");
            let problems = block_on(forb.ask_javas(javas.to_vec(), wanted, &to_try));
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
            reason_in(text),
            "Unrecognized VM option 'UseZGG' Did you mean '(+/-)UseZGC'?"
        );
    }
}
