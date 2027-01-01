//! Which folders a game may never use, or only if the player insists.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use directories::BaseDirs;

use crate::{ForbError, ForbResult};

/// The only parts of `~/Library` and hidden folders that a game may use.
#[cfg(not(any(target_os = "linux", windows)))]
const FINE: [&str; 7] = [
    "Library/Application Support/PrismLauncher/instances",
    "Library/Application Support/minecraft/resourcepacks",
    "Library/Application Support/minecraft/saves",
    "Library/Application Support/minecraft/schematics",
    "Library/Application Support/minecraft/screenshots",
    "Library/Application Support/minecraft/shaderpacks",
    "Library/Mobile Documents/com~apple~CloudDocs",
];
#[cfg(target_os = "linux")]
const FINE: [&str; 7] = [
    ".local/share/PrismLauncher/instances",
    ".minecraft/resourcepacks",
    ".minecraft/saves",
    ".minecraft/schematics",
    ".minecraft/screenshots",
    ".minecraft/shaderpacks",
    ".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances",
];
#[cfg(windows)]
const FINE: [&str; 6] = [
    r"AppData\Roaming\.minecraft\resourcepacks",
    r"AppData\Roaming\.minecraft\saves",
    r"AppData\Roaming\.minecraft\schematics",
    r"AppData\Roaming\.minecraft\screenshots",
    r"AppData\Roaming\.minecraft\shaderpacks",
    r"AppData\Roaming\PrismLauncher\instances",
];
/// The folder of the home folder with every app's data.
const PRIVATE: &str = if cfg!(windows) { "AppData" } else { "Library" };
/// Folders with the data of so many apps that not even the player can open them to a game.
#[cfg(not(any(target_os = "linux", windows)))]
const OF_EVERY_APP: [&str; 2] = ["Library", "Library/Application Support"];
#[cfg(target_os = "linux")]
const OF_EVERY_APP: [&str; 5] = [".config", ".local", ".local/share", ".var", ".var/app"];
#[cfg(windows)]
const OF_EVERY_APP: [&str; 4] = [
    "AppData",
    r"AppData\Local",
    r"AppData\LocalLow",
    r"AppData\Roaming",
];
/// Where Windows and its programs are on a drive, which a game can read already.
#[cfg(windows)]
const OF_WINDOWS: [&str; 5] = [
    "$Recycle.Bin",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
    "Windows",
];
/// Where a Linux system keeps its own things, of which a game already has what it needs.
const OF_SYSTEM: [&str; 9] = [
    "/boot", "/dev", "/etc", "/proc", "/run", "/snap", "/sys", "/usr", "/var",
];
/// Where Linux puts other drives and, on some systems, home folders.
const FINE_IN_SYSTEM: [&str; 2] = ["/run/media", "/var/home"];
/// Parts of `~/Library` that the system's own code doesn't look at from within a game.
const TELLING_IN_LIBRARY: [&str; 8] = [
    "Library/Application Support",
    "Library/Cookies",
    "Library/Group Containers",
    "Library/LaunchAgents",
    "Library/Mail",
    "Library/Messages",
    "Library/Mobile Documents",
    "Library/Safari",
];

/// The player's home folder, blocking.
pub(super) fn home_folder() -> ForbResult<PathBuf> {
    let dirs = BaseDirs::new().ok_or(ForbError::NoHomeDir)?;
    let home = dirs.home_dir();
    // Paths are compared by where links end.
    Ok(real(home).unwrap_or_else(|_| home.to_path_buf()))
}

/// Where the links in `path` end, blocking.
pub(crate) fn real(path: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    // Windows writes this in front, which nobody else does.
    let short = real.to_str().and_then(|it| it.strip_prefix(r"\\?\"));
    match short.filter(|it| cfg!(windows) && !it.starts_with("UNC")) {
        Some(short) => Ok(short.into()),
        None => Ok(real),
    }
}

/// Whether no game may use `path` unless the player insists, like logins, programs that start
/// by themselves and everything that `is_never_allowed`.
pub(super) fn is_off_limits(path: &Path, home: &Path, root: &Path) -> bool {
    if is_never_allowed(path, home, root) {
        return true;
    }
    let Ok(inside) = path.strip_prefix(home) else {
        return false;
    };
    let is_private = inside.starts_with(PRIVATE) && !cfg!(target_os = "linux");
    (is_private || is_hidden(inside)) && !FINE.iter().any(|it| inside.starts_with(it))
}

/// Whether no game may use `path` even if the player insists, like the system's own folders
/// and Forb's folder `root`.
pub(super) fn is_never_allowed(path: &Path, home: &Path, root: &Path) -> bool {
    if home.starts_with(path) || root.starts_with(path) || path.starts_with(root) {
        return true;
    }
    #[cfg(windows)]
    if is_of_windows(path) {
        return true;
    }
    let is_in = |folders: &[&str]| folders.iter().any(|it| path.starts_with(it));
    match path.strip_prefix(home) {
        Ok(inside) => OF_EVERY_APP.iter().any(|it| inside == Path::new(it)),
        Err(_) => cfg!(target_os = "linux") && is_in(&OF_SYSTEM) && !is_in(&FINE_IN_SYSTEM),
    }
}

/// Whether the player should hear that a game wanted `path`, unlike what the system's own
/// code tries.
pub(super) fn is_telling(path: &Path, home: &Path) -> bool {
    let Ok(inside) = path.strip_prefix(home) else {
        return path.starts_with("/Volumes") || path.starts_with("/Users");
    };
    if !inside.starts_with("Library") {
        return true;
    }
    let is_apples = inside.components().any(|it| {
        let name = it.as_os_str().to_string_lossy();
        name.starts_with("com.apple.") || name == "CrashReporter"
    });
    !is_apples && TELLING_IN_LIBRARY.iter().any(|it| inside.starts_with(it))
}

/// Whether `path` is in a folder of Windows itself.
#[cfg(windows)]
fn is_of_windows(path: &Path) -> bool {
    // The drive and its root come first.
    let first = path.components().nth(2);
    let first = first.map(|it| it.as_os_str().to_string_lossy());
    first.is_some_and(|first| OF_WINDOWS.iter().any(|it| it.eq_ignore_ascii_case(&first)))
}

/// Whether the first part of `inside` is hidden.
fn is_hidden(inside: &Path) -> bool {
    let first = inside.components().next();
    first.is_some_and(|it| it.as_os_str().to_string_lossy().starts_with('.'))
}

#[cfg(test)]
mod test_limits {
    use std::path::Path;

    #[cfg(target_os = "macos")]
    use super::is_never_allowed;
    #[cfg(target_os = "macos")]
    use super::real;
    use super::{is_off_limits, is_telling};

    #[cfg(target_os = "linux")]
    #[test]
    fn keeps_logins_on_linux_safe() {
        let root = Path::new("/home/me/.local/share/Forb");
        let is_off_limits =
            |path: &str| is_off_limits(Path::new(path), Path::new("/home/me"), root);
        for path in [
            "/etc/ssh",
            "/home/me/.config",
            "/home/me/.local/share",
            "/home/me/.minecraft",
            "/home/me/.mozilla",
            "/run/user/1000",
            "/var/lib/docker",
        ] {
            assert!(is_off_limits(path), "{path}");
        }
        for path in [
            "/home/me/Library",
            "/home/me/.minecraft/schematics",
            "/mnt/disk",
            "/run/media/me/disk",
        ] {
            assert!(!is_off_limits(path), "{path}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn keeps_logins_on_windows_safe() {
        let root = Path::new(r"C:\Users\me\AppData\Roaming\Forb");
        let is_off_limits =
            |path: &str| is_off_limits(Path::new(path), Path::new(r"C:\Users\me"), root);
        for path in [
            r"C:\",
            r"C:\Users",
            r"C:\Users\me",
            r"C:\Users\me\.ssh",
            r"C:\Users\me\AppData",
            r"C:\Users\me\AppData\Local\Google\Chrome",
            r"C:\Users\me\AppData\Roaming\.minecraft",
            r"C:\Users\me\AppData\Roaming\Forb\minecraft",
            r"C:\WINDOWS\Temp",
            r"C:\Program Files\Some app",
        ] {
            assert!(is_off_limits(path), "{path}");
        }
        for path in [
            r"C:\Users\me\Documents",
            r"C:\Users\me\AppData\Roaming\.minecraft\saves",
            r"D:\Schematics",
        ] {
            assert!(!is_off_limits(path), "{path}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keeps_logins_safe() {
        let root = Path::new("/Users/me/Library/Application Support/Forb");
        let is_off_limits =
            |path: &str| is_off_limits(Path::new(path), Path::new("/Users/me"), root);
        for path in [
            "/",
            "/Users",
            "/Users/me",
            "/Users/me/.ssh",
            "/Users/me/.config/gh",
            "/Users/me/Library",
            "/Users/me/Library/Application Support/Google/Chrome",
            "/Users/me/Library/Application Support/PrismLauncher",
            "/Users/me/Library/Application Support/Forb/minecraft/instances/other",
        ] {
            assert!(is_off_limits(path), "{path}");
        }
        for path in [
            "/Users/me/Documents",
            "/Users/me/Music/.hidden",
            "/Volumes/Disk/Schematics",
            "/Users/me/Library/Application Support/minecraft/schematics",
        ] {
            assert!(!is_off_limits(path), "{path}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_player_can_insist_on_single_folders() {
        let root = Path::new("/Users/me/Library/Application Support/Forb");
        for (path, expected) in [
            ("/Users", true),
            ("/Users/me", true),
            ("/Users/me/Library", true),
            ("/Users/me/Library/Application Support", true),
            ("/Users/me/Library/Application Support/Forb", true),
            ("/Users/me/Library/Application Support/Forb/java", true),
            ("/Users/me/Library/Application Support/Other", false),
            ("/Users/me/.local/share/vulkan", false),
            ("/Users/me/.ssh", false),
        ] {
            let never = is_never_allowed(Path::new(path), Path::new("/Users/me"), root);
            assert_eq!(never, expected, "{path}");
        }
    }

    /// Macs ignore whether letters are capital, so paths are compared as the disk has them.
    #[cfg(target_os = "macos")]
    #[test]
    fn other_capital_letters_change_nothing() {
        let root = tempfile::tempdir().unwrap();
        let home = real(root.path()).unwrap();
        std::fs::create_dir_all(home.join("Library/Keychains")).unwrap();
        let typed = home.join("library/KEYCHAINS");
        if !typed.exists() {
            // Only on a disk that somebody formatted differently.
            return;
        }
        assert_eq!(real(&typed).unwrap(), home.join("Library/Keychains"));
        assert!(is_off_limits(
            &real(&typed).unwrap(),
            &home,
            Path::new("/x")
        ));
    }

    #[test]
    fn leaves_out_the_systems_own_code() {
        let is_telling = |path: &str| is_telling(Path::new(path), Path::new("/Users/me"));
        assert!(is_telling("/Users/me/Documents/a.txt"));
        assert!(is_telling("/Users/me/.ssh/id_ed25519"));
        assert!(is_telling(
            "/Users/me/Library/Application Support/discord/a"
        ));
        assert!(is_telling("/Volumes/Disk"));
        assert!(!is_telling("/Users/me/Library/Preferences/a.plist"));
        assert!(!is_telling(
            "/Users/me/Library/Application Support/com.apple.x/a"
        ));
        assert!(!is_telling("/Library/Preferences/a.plist"));
    }
}
