//! The player's own commands around a game.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

use async_process::Command;

#[cfg(windows)]
use crate::hidden::hidden;
use crate::{ForbResult, Instance, game::GameFolder};

#[cfg(unix)]
const SHELL: &str = "/bin/sh";
/// Where package managers put programs, which isn't in the `PATH` of apps.
#[cfg(unix)]
const PROGRAM_FOLDERS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// What a command can use, e.g., `$INST_NAME`, with the same names as in Prism Launcher.
pub(super) fn variables(
    instance: &Instance,
    folder: &GameFolder,
    java: &Path,
) -> Vec<(&'static str, OsString)> {
    let root = folder.config().parent().map(Path::to_path_buf);
    vec![
        ("INST_NAME", instance.name.clone().into()),
        ("INST_ID", instance.folder.clone().into()),
        ("INST_DIR", root.unwrap_or_default().into()),
        ("INST_MC_DIR", folder.minecraft().into()),
        ("INST_JAVA", java.into()),
        ("PATH", path()),
    ]
}

/// The folders where the player's commands are looked for.
#[cfg(windows)]
fn path() -> OsString {
    env::var_os("PATH").unwrap_or_default()
}

/// The folders where the player's commands are looked for.
#[cfg(unix)]
fn path() -> OsString {
    let path = env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<_> = env::split_paths(&path).collect();
    for folder in PROGRAM_FOLDERS.map(PathBuf::from) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    env::join_paths(folders).unwrap_or(path)
}

/// `command` for a shell.
#[cfg(unix)]
pub(super) fn shell(command: &str) -> ForbResult<Command> {
    let mut shell = Command::new(SHELL);
    shell.args(["-c", command]);
    Ok(shell)
}

/// `command` for a shell.
#[cfg(windows)]
pub(super) fn shell(command: &str) -> ForbResult<Command> {
    use std::os::windows::process::CommandExt;

    let mut shell = std::process::Command::new("cmd.exe");
    // The shell only takes away the outer quotes, as it has its own rules for others.
    shell.args(["/D", "/S", "/C"]);
    shell.raw_arg(format!("\"{command}\""));
    Ok(hidden(shell).into())
}

/// The program that starts `java` through `wrapper` and becomes the game in the end, and
/// its first arguments.
#[cfg(windows)]
pub(super) fn wrapped(java: &Path, wrapper: Option<&str>) -> (PathBuf, Vec<OsString>) {
    // A shell would read the game's own arguments too.
    let mut parts = split(wrapper.unwrap_or_default()).into_iter();
    match parts.next() {
        Some(program) => {
            let arguments = parts.map(OsString::from).chain([java.into()]);
            (program.into(), arguments.collect())
        }
        None => (java.into(), Vec::new()),
    }
}

/// The parts of a command, which can have spaces inside of quotes.
#[cfg(windows)]
fn split(command: &str) -> Vec<String> {
    let (mut parts, mut part, mut is_quoted) = (Vec::new(), None::<String>, false);
    for c in command.chars() {
        match c {
            '"' => {
                is_quoted = !is_quoted;
                part.get_or_insert_default();
            }
            c if c.is_whitespace() && !is_quoted => parts.extend(part.take()),
            c => part.get_or_insert_default().push(c),
        }
    }
    parts.extend(part);
    parts
}

/// The program that starts `java` through `wrapper` and becomes the game in the end, and
/// its first arguments.
#[cfg(unix)]
pub(super) fn wrapped(java: &Path, wrapper: Option<&str>) -> (PathBuf, Vec<OsString>) {
    match wrapper.filter(|it| !it.trim().is_empty()) {
        Some(wrapper) => {
            let script = format!("exec {wrapper} \"$@\"");
            let arguments = ["-c".into(), script.into(), "sh".into(), java.into()];
            (SHELL.into(), arguments.into())
        }
        None => (java.into(), Vec::new()),
    }
}

#[cfg(all(test, unix))]
mod test_shell {
    use std::{path::Path, process::Command};

    use super::wrapped;

    #[test]
    fn a_wrapper_starts_the_game() {
        let run = |wrapper| {
            let (program, first) = wrapped(Path::new("/bin/echo"), wrapper);
            let mut command = Command::new(program);
            let output = command.args(first).args(["a b", "$HOME"]).output();
            String::from_utf8(output.unwrap().stdout).unwrap()
        };
        assert_eq!(run(None), "a b $HOME\n");
        assert_eq!(run(Some("  ")), "a b $HOME\n");
        assert_eq!(run(Some("env X=1")), "a b $HOME\n");
        assert_eq!(run(Some("echo 'c  d'")), "c  d /bin/echo a b $HOME\n");
    }
}

#[cfg(all(test, windows))]
mod test_windows {
    use std::path::Path;

    use futures::executor::block_on;

    use super::{shell, wrapped};

    #[test]
    fn a_wrapper_can_have_spaces() {
        let java = Path::new(r"C:\Java\java.exe");
        assert_eq!(wrapped(java, Some("  ")), (java.into(), Vec::new()));
        let (program, first) = wrapped(java, Some(r#""C:\My tools\run.exe" -a "b c" """#));
        assert_eq!(program, Path::new(r"C:\My tools\run.exe"));
        assert_eq!(first, ["-a", "b c", "", r"C:\Java\java.exe"]);
    }

    #[test]
    fn a_shell_understands_quotes_and_variables() {
        let run = |command: &str| {
            let mut shell = shell(command).unwrap();
            let output = block_on(shell.env("NAME", "a b").output()).unwrap();
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        assert_eq!(run(r#"echo "%NAME%" && echo c"#), "\"a b\" \r\nc");
    }
}
