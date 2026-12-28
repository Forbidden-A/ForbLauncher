//! What a program in the sandbox can really do.

#[cfg(unix)]
use std::env;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use async_process::Stdio;
use futures::executor::block_on;
use tempfile::TempDir;

use super::{Sandbox, forget};
use crate::{Dir, GameSettings, InstanceId, SandboxSettings, game::GameFolder};

struct Confined {
    _root: TempDir,
    root: PathBuf,
    dir: Dir,
    folder: GameFolder,
    id: InstanceId,
    sandbox: Sandbox,
}

impl Drop for Confined {
    fn drop(&mut self) {
        let _ = forget(&self.id, &self.folder);
    }
}

/// The folders that the player allowed in `root`, and a variable with all of it, which has
/// more than any game may read.
fn settings(root: &Path) -> GameSettings {
    GameSettings {
        sandbox: SandboxSettings {
            on: None,
            read: vec![root.join("reading")],
            write: vec![root.join("writing")],
            read_anyway: Vec::new(),
        },
        environment: BTreeMap::from([("PROJECT".into(), root.display().to_string())]),
        ..GameSettings::default()
    }
}

/// An instance next to a secret, and a folder that the player allowed.
fn confined() -> Confined {
    // The system's own temporary folder has other rules.
    let home = super::home_folder().unwrap();
    let root = tempfile::Builder::new()
        .prefix("forb test ")
        .tempdir_in(home)
        .unwrap();
    let path = super::limits::real(root.path()).unwrap();
    fs::write(path.join("secret"), "secret").unwrap();
    for name in ["reading", "writing"] {
        fs::create_dir(path.join(name)).unwrap();
        fs::write(path.join(name).join("file"), "file").unwrap();
    }

    let dir = Dir::at(path.join("forb")).unwrap();
    fs::create_dir_all(dir.asset_objects()).unwrap();
    fs::create_dir_all(dir.libraries()).unwrap();
    fs::create_dir_all(dir.asset_index("a").parent().unwrap()).unwrap();
    fs::write(dir.asset_index("a"), "index").unwrap();
    fs::write(dir.libraries().join("library"), "library").unwrap();
    fs::write(dir.accounts(), "accounts").unwrap();
    let folder = GameFolder::new(dir.instances().join("test"));
    fs::create_dir_all(dir.instances().join("test")).unwrap();
    fs::write(folder.config(), "config").unwrap();
    folder
        .prepare("1", &dir.asset_index("a"), &dir.asset_objects())
        .unwrap();

    let id = InstanceId::random();
    let settings = settings(&path);
    let java = Path::new("/not/there/bin/java");
    let sandbox = Sandbox::new(&dir, &folder, &id, &settings, java, &[]).unwrap();
    Confined {
        _root: root,
        root: path,
        dir,
        folder,
        id,
        sandbox,
    }
}

impl Confined {
    #[cfg(windows)]
    fn settings(&self) -> GameSettings {
        settings(&self.root)
    }

    fn run(&self, script: &str) -> Option<String> {
        block_on(self.run_async(script))
    }

    /// Runs a script of Windows in the game's place, and returns what it wrote if it worked.
    #[cfg(windows)]
    async fn run_async(&self, script: &str) -> Option<String> {
        // As an argument, the quotes would need others around them.
        fs::write(
            self.folder.minecraft().join("run.cmd"),
            format!("@{script}"),
        )
        .unwrap();
        let shell = Path::new(r"C:\Windows\System32\cmd.exe");
        let mut command = self.sandbox.command(shell, &BTreeMap::new()).unwrap();
        command
            .args(["/D", "/C", "run.cmd"])
            .current_dir(self.folder.minecraft())
            .stdin(Stdio::null());
        let output = command.output().await.unwrap();
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        eprintln!(
            "{script}: {} {text} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        output.status.success().then_some(text)
    }

    /// Runs a shell script in the game's place, and returns what it wrote if it worked.
    #[cfg(unix)]
    async fn run_async(&self, script: &str) -> Option<String> {
        let shell = Path::new("/bin/sh");
        let mut command = self.sandbox.command(shell, &BTreeMap::new()).unwrap();
        command
            .args(["-c", script])
            .current_dir(self.folder.minecraft())
            .stdin(Stdio::null());
        let output = command.output().await.unwrap();
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        output.status.success().then_some(text)
    }

    fn can_read(&self, path: &Path) -> bool {
        let read = if cfg!(windows) {
            format!("type \"{}\"", path.display())
        } else {
            format!("cat '{}'", path.display())
        };
        self.run(&read).is_some()
    }

    fn can_write(&self, path: &Path) -> bool {
        let write = if cfg!(windows) {
            // Otherwise, it only fails with a message.
            format!("(echo x> \"{}\") || exit /b 1", path.display())
        } else {
            format!("echo x > '{}'", path.display())
        };
        self.run(&write).is_some()
    }
}

#[cfg(unix)]
#[test]
fn a_hidden_folder_needs_the_player_to_insist() {
    let home = super::home_folder().unwrap();
    let hidden = tempfile::Builder::new()
        .prefix(".forb test ")
        .tempdir_in(home)
        .unwrap();
    let file = hidden.path().join("file");
    fs::write(&file, "file").unwrap();

    let mut it = confined();
    let variable = BTreeMap::from([("DRIVER".into(), file.display().to_string())]);
    let folder = vec![hidden.path().to_path_buf()];
    let accounts = vec![it.dir.root().to_path_buf()];
    for (case, environment, read, write, read_anyway, expected) in [
        ("variable", &variable, &vec![], &vec![], &vec![], false),
        ("read", &BTreeMap::new(), &folder, &vec![], &vec![], false),
        ("write", &BTreeMap::new(), &vec![], &folder, &vec![], false),
        (
            "insisted",
            &BTreeMap::new(),
            &vec![],
            &vec![],
            &folder,
            true,
        ),
        ("both", &variable, &vec![], &folder, &folder, true),
        (
            "Forb's",
            &BTreeMap::new(),
            &vec![],
            &vec![],
            &accounts,
            false,
        ),
    ] {
        let settings = GameSettings {
            sandbox: SandboxSettings {
                on: None,
                read: read.clone(),
                write: write.clone(),
                read_anyway: read_anyway.clone(),
            },
            environment: environment.clone(),
            ..GameSettings::default()
        };
        let java = Path::new("/not/there/bin/java");
        it.sandbox = Sandbox::new(&it.dir, &it.folder, &it.id, &settings, java, &[]).unwrap();
        assert_eq!(it.can_read(&file), expected, "{case}");
        assert!(!it.can_write(&file), "{case}");
        assert!(!it.can_read(&it.dir.accounts()), "{case}");
    }
}

#[test]
fn a_game_only_reaches_its_own_files() {
    let it = confined();
    assert_eq!(it.run("echo works").as_deref(), Some("works"));

    let library = it.dir.libraries().join("library");
    assert!(it.can_read(&library) && !it.can_write(&library));
    let own = it.folder.minecraft().join("own");
    assert!(it.can_write(&own) && it.can_read(&own));
    assert!(it.can_write(&it.folder.skins().join("skin")));
    assert!(!it.can_write(&it.folder.assets().join("other")));

    // It could switch its own sandbox off there.
    assert!(!it.can_read(&it.folder.config()) && !it.can_write(&it.folder.config()));
    assert!(!it.can_read(&it.dir.accounts()));
    assert!(!it.can_read(&it.root.join("secret")));
    assert!(!it.can_write(&it.root.join("new")));

    let (reading, writing) = (
        it.root.join("reading").join("file"),
        it.root.join("writing").join("file"),
    );
    assert!(it.can_read(&reading) && !it.can_write(&reading));
    assert!(it.can_read(&writing) && it.can_write(&writing));
}

#[cfg(unix)]
#[test]
fn a_game_cannot_get_out() {
    let it = confined();
    let secret = it.root.join("secret");
    let secret = secret.display();
    for script in [
        // Forb would follow it later.
        format!("ln -s '{secret}' link"),
        format!("ln '{secret}' link"),
        format!("mv '{}' elsewhere", it.folder.minecraft().display()),
        format!("/bin/sh -c \"cat '{secret}'\""),
    ] {
        assert_eq!(it.run(&script), None, "{script}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_game_cannot_use_other_apps() {
    let it = confined();
    for script in [
        // These would start something outside of the sandbox.
        "/usr/bin/open -g .",
        // AppleScript knows the name of an app without asking it.
        "/usr/bin/osascript -e 'tell application \"Finder\" to get name of startup disk'",
    ] {
        assert_eq!(it.run(script), None, "{script}");
    }

    // The way that newer versions of the game open links, which would open the Finder.
    let open = "ObjC.import(\"AppKit\"); \
        $.NSWorkspace.sharedWorkspace.openURL($.NSURL.fileURLWithPath(\".\"))";
    let opened = it.run(&format!("/usr/bin/osascript -l JavaScript -e '{open}'"));
    assert_ne!(opened.as_deref(), Some("true"));
}

#[cfg(unix)]
#[test]
fn a_game_has_its_own_home_and_little_else() {
    let it = confined();
    let home = it.folder.home();
    assert_eq!(it.run("echo $HOME").as_deref(), home.to_str());
    assert!(
        it.run("echo x > \"$HOME/file\" && echo x > \"$TMPDIR/file\"")
            .is_some()
    );
    // On Linux, it's another folder with the same name.
    let elsewhere = env::temp_dir().join("forb-test");
    assert!(!it.can_write(&elsewhere) || cfg!(target_os = "linux"));
    assert!(!elsewhere.exists());

    let variables = it.run("env").unwrap();
    let names: Vec<_> = variables
        .lines()
        .filter_map(|it| it.split_once('='))
        .map(|(name, _)| name)
        .collect();
    assert!(names.contains(&"PATH"));
    assert!(!names.iter().any(|it| it.starts_with("CARGO")), "{names:?}");
}

/// Only administrators can read the system's log.
#[cfg(target_os = "macos")]
#[test]
fn hears_what_was_blocked() {
    use std::time::Duration;

    use async_io::Timer;
    use futures::{
        future::{Either, select},
        pin_mut,
    };

    let it = confined();
    let Some(mut reports) = it.sandbox.reports() else {
        return;
    };
    let secret = it.root.join("secret");
    let read = format!("cat '{}'", secret.display());
    let found = async {
        while let Some(report) = reports.next().await {
            if report.file().is_some_and(|(path, _)| path == secret) {
                return true;
            }
        }
        false
    };
    let tries = async {
        // The system's program needs a moment, and doesn't say when it listens.
        for number in 0..10 {
            Timer::after(Duration::from_secs(1)).await;
            it.run_async(&read).await;
            eprintln!("tried to read the secret {} times", number + 1);
        }
    };
    pin_mut!(found, tries);
    match block_on(select(found, tries)) {
        Either::Left((found, _)) => {
            if !found {
                eprintln!("the system's log can't be read, are you an administrator?");
            }
        }
        Either::Right(_) => panic!("nobody reported the secret"),
    }
}

#[cfg(target_os = "linux")]
mod test_bubblewrap {
    use std::{fs, os::unix::fs::symlink, time::Duration};

    use async_io::Timer;
    use async_process::Stdio;
    use futures::{AsyncReadExt, executor::block_on};
    use rustix::process::{Pid, Signal, kill_process};

    use super::{BTreeMap, Path, Sandbox, confined};
    use crate::{
        GameSettings,
        sandbox::{end, game_in},
    };

    #[test]
    fn a_game_sees_no_other_processes() {
        let it = confined();
        let processes = it.run("ls -d /proc/[0-9]*").unwrap();
        // Bubblewrap and ls.
        assert_eq!(processes.lines().count(), 2, "{processes}");
    }

    #[test]
    fn a_game_gets_the_system_and_little_else() {
        let it = confined();
        for path in ["/etc/passwd", "/etc/resolv.conf"] {
            assert!(it.can_read(Path::new(path)), "{path}");
        }
        let secret = it.root.parent().unwrap();
        assert_eq!(
            it.run(&format!("ls -A '{}'", secret.display()))
                .unwrap()
                .lines()
                .count(),
            1
        );
        for script in [
            "ls /boot",
            "cat /etc/shadow",
            "touch /new",
            "touch /usr/new",
            // Links in websites would open outside of the sandbox.
            "xdg-open https://example.com",
            "unshare --user true",
        ] {
            assert_eq!(it.run(script), None, "{script}");
        }
    }

    #[test]
    fn links_to_shared_folders_work() {
        let mut it = confined();
        let link = it.root.join("link");
        symlink(it.root.join("writing"), &link).unwrap();
        symlink(
            it.root.join("reading"),
            it.folder.minecraft().join("shared"),
        )
        .unwrap();
        let mut settings = GameSettings::default();
        settings.sandbox.write = vec![link.clone()];
        settings.sandbox.read = vec![it.folder.minecraft().join("shared")];
        let java = Path::new("/not/there/bin/java");
        it.sandbox = Sandbox::new(&it.dir, &it.folder, &it.id, &settings, java, &[]).unwrap();
        assert!(it.can_write(&link.join("new")));
        assert!(it.root.join("writing/new").exists());
        let shared = it.folder.minecraft().join("shared/file");
        assert!(it.can_read(&shared) && !it.can_write(&shared));
    }

    #[test]
    fn a_game_can_be_asked_to_quit() {
        let it = confined();
        let start = |script: &str| {
            let mut command = it
                .sandbox
                .command(Path::new("/bin/sh"), &BTreeMap::new())
                .unwrap();
            command.args(["-c", script]).stdout(Stdio::piped());
            command.spawn().unwrap()
        };
        let game = |process| async move {
            loop {
                if let Some(game) = game_in(process) {
                    return game;
                }
                Timer::after(Duration::from_millis(10)).await;
            }
        };
        block_on(async {
            let save = "trap 'echo saved; exit 3' TERM; echo ready; while :; do sleep 0.1; done";
            let mut child = start(save);
            let mut output = child.stdout.take().unwrap();
            output.read_exact(&mut [0; 6]).await.unwrap();
            let process = game(child.id()).await;
            assert_ne!(process, child.id());
            let name = fs::read_to_string(format!("/proc/{process}/comm")).unwrap();
            assert_eq!(name.trim(), "sh");
            let pid = Pid::from_raw(process.try_into().unwrap()).unwrap();
            kill_process(pid, Signal::TERM).unwrap();
            let mut text = String::new();
            output.read_to_string(&mut text).await.unwrap();
            assert_eq!(text.trim(), "saved");
            assert_eq!(child.status().await.unwrap().code(), Some(3));

            let mut child = start("trap '' TERM; while :; do sleep 0.1; done");
            game(child.id()).await;
            end(child.id());
            assert!(!child.status().await.unwrap().success());
        });
    }
}

#[cfg(windows)]
mod test_windows {
    use std::{fs, os::windows::fs::symlink_file, time::Duration};

    use async_io::Timer;
    use async_process::Stdio;
    use futures::executor::block_on;

    use super::{BTreeMap, Path, confined};
    use crate::sandbox::{Sandbox, game_in};

    #[test]
    fn a_game_on_windows_cannot_get_out() {
        let it = confined();
        let (root, secret) = (it.root.display(), it.root.join("secret"));
        let secret = secret.display();
        let minecraft = it.folder.minecraft();
        let minecraft = minecraft.display();
        fs::create_dir(it.root.join("private")).unwrap();
        for script in [
            // Forb would follow these later.
            format!("mklink /J link \"{root}\""),
            format!("mklink /H link \"{secret}\""),
            format!("mklink link \"{secret}\""),
            format!("cd .. && move \"{minecraft}\" \"{minecraft}\\..\\natives\\moved\""),
            format!("cmd /D /C type \"{secret}\""),
            // Only the names right in the folders above are visible.
            format!("dir \"{root}\\private\""),
            format!("icacls \"{secret}\" /grant *S-1-15-2-1:F"),
            // Only the player's own programs may read this.
            "reg query HKCU\\Software\\Microsoft\\Office".into(),
        ] {
            assert_eq!(it.run(&script), None, "{script}");
        }
    }

    #[test]
    fn a_game_on_windows_has_its_own_home() {
        let it = confined();
        assert_eq!(
            it.run("echo %USERPROFILE%").as_deref(),
            it.folder.home().to_str()
        );
        for variable in ["TEMP", "APPDATA", "LOCALAPPDATA"] {
            let folder = it.run(&format!("echo %{variable}%")).unwrap();
            assert!(
                Path::new(&folder).starts_with(it.root.join("forb")),
                "{variable}: {folder}"
            );
            assert!(it.can_write(&Path::new(&folder).join("file")), "{variable}");
        }
        let variables = it.run("set").unwrap();
        assert!(!variables.contains("CARGO"), "{variables}");
        assert!(it.run("exit /b 3").is_none());
    }

    /// Windows keeps the permissions that a file had in its old folder.
    #[test]
    fn a_game_can_use_what_was_moved_in() {
        let mut it = confined();
        let own = it.folder.minecraft().join("mods");
        let jar = own.join("new").join("a.jar");
        fs::create_dir(&own).unwrap();
        fs::create_dir(it.root.join("new")).unwrap();
        fs::write(it.root.join("new/a.jar"), "a").unwrap();
        fs::rename(it.root.join("new"), own.join("new")).unwrap();
        assert!(!it.can_read(&jar));
        let settings = it.settings();
        let java = Path::new("/not/there/bin/java");
        it.sandbox = Sandbox::new(&it.dir, &it.folder, &it.id, &settings, java, &[]).unwrap();
        assert!(it.can_read(&jar) && it.can_write(&jar));
        let _ = symlink_file(it.root.join("secret"), own.join("link"));
        assert!(!it.can_read(&own.join("link")));

        // The player doesn't want these anymore.
        let settings = crate::GameSettings::default();
        it.sandbox = Sandbox::new(&it.dir, &it.folder, &it.id, &settings, java, &[]).unwrap();
        assert!(!it.can_read(&it.root.join("reading").join("file")));
        assert!(!it.can_write(&it.root.join("writing").join("file")));
    }

    #[test]
    fn ending_forb_ends_the_game() {
        let it = confined();
        fs::write(
            it.folder.minecraft().join("run.cmd"),
            "@echo ready\n@set /p wait=",
        )
        .unwrap();
        let shell = Path::new(r"C:\Windows\System32\cmd.exe");
        let mut command = it.sandbox.command(shell, &BTreeMap::new()).unwrap();
        command
            .args(["/D", "/C", "run.cmd"])
            .current_dir(it.folder.minecraft())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        block_on(async {
            use futures::AsyncReadExt;

            let mut child = command.spawn().unwrap();
            let mut output = child.stdout.take().unwrap();
            output.read_exact(&mut [0; 5]).await.unwrap();
            let game = game_in(child.id()).unwrap();
            assert_ne!(game, child.id());
            child.kill().unwrap();
            child.status().await.unwrap();
            // The game has the other end of this.
            output.read_to_end(&mut Vec::new()).await.unwrap();
            // Windows needs a moment to forget it.
            for _ in 0..100 {
                if game_in(game).is_none() {
                    return;
                }
                Timer::after(Duration::from_millis(50)).await;
            }
            panic!("the game still runs");
        });
    }
}
