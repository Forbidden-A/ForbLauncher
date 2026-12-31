//! Links and files that a sandboxed game asks Forb to open.

use std::{
    mem,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::sandbox::real;

/// How long a game has to wait before it can open something again.
const PAUSE: Duration = Duration::from_secs(1);

/// Something that a sandboxed game wanted to open, which only Forb can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameLink {
    /// The address of a website.
    Website(String),
    /// A file or folder of the game that's only shown in the file manager.
    File(PathBuf),
}

/// What games wanted to open.
#[derive(Debug, Default)]
pub(super) struct GameLinks {
    waiting: Vec<GameLink>,
    last_at: Option<Instant>,
}

impl GameLinks {
    /// Keeps a link for the window to open, returning whether enough time passed since the last
    /// one.
    pub(super) fn add(&mut self, link: GameLink, now: Instant) -> bool {
        let is_fine = self.last_at.is_none_or(|last| now - last >= PAUSE);
        if is_fine {
            self.last_at = Some(now);
            self.waiting.push(link);
        }
        is_fine
    }

    /// Takes the links that wait to be opened.
    pub(super) fn take(&mut self) -> Vec<GameLink> {
        mem::take(&mut self.waiting)
    }
}

/// The link that a game couldn't open, if that's what it writes in its log, with files only
/// from `minecraft`, blocking.
pub(super) fn wanted(message: &str, minecraft: &Path) -> Option<GameLink> {
    // Minecraft 26.3 and newer, then the ones before.
    let link = match message.strip_prefix("Failed to open uri ") {
        Some(rest) => rest.split_once(": ").map_or(rest, |(link, _)| link),
        None => {
            let (_, rest) = message.strip_prefix("Couldn't open ")?.split_once('\'')?;
            rest.split_once('\'')?.0
        }
    };
    if link.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return None;
    }

    if link.starts_with("https://") || link.starts_with("http://") {
        return Some(GameLink::Website(link.into()));
    }
    let path = link.strip_prefix("file:")?;
    let path = path.strip_prefix("//").unwrap_or(path);
    let path = decoded(path)?;
    let path = without_slash(&path)
        .filter(|_| cfg!(windows))
        .unwrap_or(&path);
    let path = real(Path::new(path)).ok()?;
    let is_its_own = path.starts_with(real(minecraft).ok()?);
    is_its_own.then_some(GameLink::File(path))
}

/// "C:/a" for "/C:/a", as links have a slash in front of the drive.
fn without_slash(path: &str) -> Option<&str> {
    let path = path.strip_prefix('/')?;
    let mut start = path.chars();
    let has_drive = start.next()?.is_ascii_alphabetic() && start.next() == Some(':');
    has_drive.then_some(path)
}

/// `text` with "%20" as a space, and so on.
fn decoded(text: &str) -> Option<String> {
    let mut parts = text.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (code, rest) = part.split_at_checked(2)?;
        bytes.push(u8::from_str_radix(code, 16).ok()?);
        bytes.extend(rest.as_bytes());
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod test_link {
    use std::{
        fs,
        time::{Duration, Instant},
    };

    use super::{GameLink, GameLinks, wanted, without_slash};
    use crate::sandbox::real;

    #[test]
    fn finds_websites() {
        let root = tempfile::tempdir().unwrap();
        let wanted = |message: &str| match wanted(message, root.path()) {
            Some(GameLink::Website(link)) => link,
            _ => String::new(),
        };
        assert_eq!(
            wanted("Failed to open uri https://a.net/?b=c:d: not permitted"),
            "https://a.net/?b=c:d"
        );
        assert_eq!(
            wanted("Couldn't open location 'http://a.net/'\njava.io.IOException: x"),
            "http://a.net/"
        );
        for message in [
            "[CHAT] Failed to open uri https://a.net: x",
            "Failed to open uri javascript:alert(1): x",
            "Failed to open uri https://a.net /b: x",
            "Couldn't open the file",
            "",
        ] {
            assert_eq!(wanted(message), "", "{message}");
        }
    }

    #[test]
    fn finds_the_drive_of_a_link() {
        assert_eq!(without_slash("/C:/a b"), Some("C:/a b"));
        for path in ["/home/a", "C:/a", "/", "//server/a"] {
            assert_eq!(without_slash(path), None, "{path}");
        }
    }

    #[test]
    fn only_shows_files_of_the_game() {
        let root = tempfile::tempdir().unwrap();
        let root = real(root.path()).unwrap();
        let minecraft = root.join("minecraft");
        fs::create_dir_all(minecraft.join("resource packs")).unwrap();
        fs::write(root.join("secret"), "").unwrap();
        let wanted = |path: &str| {
            let root = root.to_string_lossy().replace('\\', "/");
            let root = root.trim_start_matches('/');
            let message = format!("Failed to open uri file:///{root}/{path}: x");
            wanted(&message, &minecraft)
        };
        let folder = minecraft.join("resource packs");
        assert_eq!(
            wanted("minecraft/resource%20packs/"),
            Some(GameLink::File(folder))
        );
        for path in ["secret", "minecraft/../secret", "minecraft/missing", "%zz"] {
            assert_eq!(wanted(path), None, "{path}");
        }
    }

    #[test]
    fn slows_down() {
        let mut links = GameLinks::default();
        let link = || GameLink::Website("https://a.net".into());
        let now = Instant::now();
        assert!(links.add(link(), now));
        assert!(!links.add(link(), now + Duration::from_millis(10)));
        assert!(links.add(link(), now + Duration::from_secs(2)));
        assert_eq!(links.take().len(), 2);
        assert!(links.take().is_empty());
    }
}
