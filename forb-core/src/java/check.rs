//! Checking that a Java runs, and which version it is.

use std::{
    io,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};

use crate::{ForbError, ForbResult, hidden::hidden};

/// Variables that change how Java starts.
const JAVA_VARIABLES: [&str; 3] = ["JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS"];

/// Starts `program`, without the player's own settings for every Java.
pub(crate) fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    for variable in JAVA_VARIABLES {
        command.env_remove(variable);
    }
    hidden(command)
}

/// The error for a Java that doesn't run as expected.
pub(super) fn broken(path: &Path, reason: impl Into<String>) -> ForbError {
    ForbError::BrokenJava {
        path: path.display().to_string(),
        reason: reason.into(),
    }
}

/// Runs `java -version`, and fails unless it reports `major_version`, blocking.
pub(super) fn check(java: &Path, major_version: u32) -> ForbResult<()> {
    let output = run(java, &["-version"]).map_err(|error| broken(java, error.to_string()))?;
    let text = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        let reason = format!("{}: {}", output.status, text.trim());
        return Err(broken(java, reason));
    }

    match reported_major(&text) {
        Some(major) if major == major_version => Ok(()),
        Some(major) => {
            let reason = format!("expected Java {major_version}, it reports Java {major}");
            Err(broken(java, reason))
        }
        None => {
            let reason = format!("no version in its answer: {}", text.trim());
            Err(broken(java, reason))
        }
    }
}

/// Runs `java` with `arguments` until it ends, blocking.
pub(super) fn run(java: &Path, arguments: &[&str]) -> io::Result<Output> {
    let mut command = command(java);
    command.args(arguments).stdin(Stdio::null());

    let mut tries = 0;
    loop {
        match command.output() {
            // Linux refuses to run a file someone still has open for writing.
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries < 10 => {
                tries += 1;
                thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// The major version in `java -version`'s answer.
fn reported_major(text: &str) -> Option<u32> {
    let (_, version) = text.split_once("version \"")?;
    major_of(version)
}

/// 21 for "21.0.9", and 8 for "1.8.0".
pub(super) fn major_of(version: &str) -> Option<u32> {
    let mut numbers = version.split(|c: char| !c.is_ascii_digit());

    match numbers.next()?.parse().ok()? {
        1 => numbers.next()?.parse().ok(),
        major => Some(major),
    }
}

#[cfg(test)]
mod test_check {
    use super::reported_major;

    #[test]
    fn reads_new_and_old_versions() {
        let new = "openjdk version \"25.0.5\" 2026-10-20 LTS\nOpenJDK Runtime Environment";
        assert_eq!(reported_major(new), Some(25));
        assert_eq!(reported_major("java version \"1.8.0_514\""), Some(8));
        assert_eq!(reported_major("openjdk version \"26-ea\""), Some(26));
        assert_eq!(reported_major("Segmentation fault"), None);
    }
}
