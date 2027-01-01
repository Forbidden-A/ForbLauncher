//! What macOS writes in its log about things that the sandbox blocked.

use std::path::Path;

use async_process::{Child, ChildStdout, Command, Stdio};
use futures::{
    AsyncBufReadExt, StreamExt,
    io::{BufReader, Lines},
};
use serde::Deserialize;
use tracing::debug;

/// Runs the system's own program for reading its log until this one's input closes, which also
/// happens when Forb crashes.
const LOG_PROGRAM: &str = "/usr/bin/log \"$@\" & exec >&-; read -r _; kill $!";

/// Something that the sandbox didn't allow.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Report {
    /// What the system calls it, e.g., "file-read-data".
    pub(crate) operation: String,
    /// Usually a path, empty if the system doesn't say.
    pub(crate) target: String,
}

impl Report {
    /// Reads a message like "Sandbox: java(4242) deny(1) file-read-data /Users/me/x",
    /// which can start with how often that happened.
    fn read(message: &str) -> Option<Self> {
        let (_, denied) = message.lines().next()?.split_once("Sandbox: ")?;
        let (_, denied) = denied.split_once(" deny(")?;
        let (_, denied) = denied.split_once(") ")?;
        let (operation, target) = denied.split_once(' ').unwrap_or((denied, ""));
        Some(Self {
            operation: operation.into(),
            target: target.into(),
        })
    }

    /// The file or folder that the game couldn't use, and whether it wanted to change it.
    pub(crate) fn file(&self) -> Option<(&Path, bool)> {
        let write = self.operation.starts_with("file-write");
        let read = matches!(self.operation.as_str(), "file-read-data" | "file-read*");
        ((read || write) && self.target.starts_with('/')).then(|| (Path::new(&self.target), write))
    }
}

/// A line of `log stream --style ndjson`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogLine {
    event_message: String,
}

/// Every report about one game, as long as this exists.
pub(crate) struct Reports {
    lines: Lines<BufReader<ChildStdout>>,
    /// Its input closes on drop.
    _program: Child,
}

impl Reports {
    /// Starts listening to the system's log, or returns `None` if that can't be read.
    pub(super) fn listen(tag: &str) -> Option<Self> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", LOG_PROGRAM, "log"]);
        // Only the kernel has the process number 0.
        let wanted = format!("processID == 0 AND eventMessage CONTAINS \"{tag}\"");
        command.args(["stream", "--style", "ndjson", "--predicate", &wanted]);
        Self::from(command)
    }

    /// Reads the output of `command`, or returns `None` if it can't start.
    pub(crate) fn from(mut command: Command) -> Option<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut program = match command.spawn() {
            Ok(program) => program,
            Err(error) => {
                debug!("can't read the sandbox's reports: {error}");
                return None;
            }
        };
        Some(Self {
            lines: BufReader::new(program.stdout.take()?).lines(),
            _program: program,
        })
    }

    /// The next one, or `None` once there won't be more, where dropping the future loses
    /// nothing.
    pub(crate) async fn next(&mut self) -> Option<Report> {
        while let Some(line) = self.lines.next().await {
            // The first line says what's being filtered.
            let line = serde_json::from_str::<LogLine>(&line.ok()?);
            if let Some(report) = line.ok().and_then(|it| Report::read(&it.event_message)) {
                return Some(report);
            }
        }
        None
    }
}

#[cfg(test)]
mod test_reports {
    use std::path::Path;

    use super::Report;

    #[test]
    fn reads_what_the_system_says() {
        let read = |text: &str| Report::read(text).map(|it| (it.operation, it.target));
        let expected = |operation: &str, target: &str| Some((operation.into(), target.into()));
        assert_eq!(
            read("Sandbox: java(4242) deny(1) file-read-data /Users/me/My Files/a.txt\nforb-x"),
            expected("file-read-data", "/Users/me/My Files/a.txt")
        );
        assert_eq!(
            read("3 duplicate reports for Sandbox: java(1) deny(1) mach-lookup com.apple.x"),
            expected("mach-lookup", "com.apple.x")
        );
        assert_eq!(
            read("Sandbox: sh(7) deny(1) lsopen\nforb-x"),
            expected("lsopen", "")
        );
        assert_eq!(read("Sandbox: java(1) allow file-read-data /a"), None);
        assert_eq!(read("something else"), None);
    }

    /// Otherwise, each crash of Forb would leave one behind.
    #[cfg(unix)]
    #[test]
    fn the_program_ends_with_forb() {
        use std::{
            io::Read,
            process::{Command, Stdio},
        };

        let script = super::LOG_PROGRAM.replace("/usr/bin/log", "/bin/sleep");
        let mut program = Command::new("/bin/sh")
            .args(["-c", &script, "log", "60"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        drop(program.stdin.take());
        // Closed once nobody has it anymore.
        let mut output = String::new();
        program
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        let start = std::time::Instant::now();
        program.wait().unwrap();
        assert!(start.elapsed().as_secs() < 10);
    }

    #[test]
    fn knows_files() {
        let file = |operation: &str, target: &str| {
            let report = Report {
                operation: operation.into(),
                target: target.into(),
            };
            report.file().map(|(path, write)| (path.to_owned(), write))
        };
        let path = Path::new("/a").to_owned();
        assert_eq!(file("file-read-data", "/a"), Some((path.clone(), false)));
        assert_eq!(file("file-write-create", "/a"), Some((path, true)));
        assert_eq!(file("file-read-xattr", "/a"), None);
        assert_eq!(file("mach-lookup", "/a"), None);
        assert_eq!(file("file-read-data", ""), None);
    }
}
