//! What the sandbox blocked, and what the player decided about it.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::limits::{home_folder, is_never_allowed, is_off_limits, is_telling, real};
use crate::{Forb, ForbError, ForbResult, InstanceId, if_there::IfThere};

const BLOCKED_VERSION: u32 = 1;
/// More than this doesn't help anyone decide.
const MAX_BLOCKED: usize = 50;

/// A folder or file outside of its own folder that a sandboxed game wanted to use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocked {
    pub path: PathBuf,
    /// Whether it wanted to change something, not only read it.
    pub write: bool,
    /// The name of the mod that wanted it, if the game's log says so.
    pub suspect: Option<String>,
    /// Whether the player already said no.
    pub dismissed: bool,
    /// Forb doesn't offer to allow it, like logins and programs that start by themselves.
    #[serde(skip)]
    pub off_limits: bool,
}

/// `blocked.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct BlockedList {
    version: u32,
    blocked: Vec<Blocked>,
}

impl BlockedList {
    /// What was blocked, or nothing for a missing or broken file, with Forb's own folder
    /// `root`, blocking.
    pub(crate) fn load(path: &Path, root: &Path) -> Vec<Blocked> {
        let Some(read) = fs::read(path).if_there().transpose() else {
            return Vec::new();
        };
        let mut list = read
            .and_then(|bytes| Ok(serde_json::from_slice::<Self>(&bytes)?))
            .unwrap_or_else(|error| {
                warn!("can't read '{}': {error}", path.display());
                Self::default()
            });
        if let Ok(home) = home_folder() {
            for blocked in &mut list.blocked {
                blocked.off_limits = is_off_limits(&blocked.path, &home, root);
            }
        }
        list.blocked
    }

    /// A list for the newest format.
    pub(crate) fn new(blocked: Vec<Blocked>) -> Self {
        Self {
            version: BLOCKED_VERSION,
            blocked,
        }
    }

    /// The text of `blocked.json`.
    pub(crate) fn to_json(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec_pretty(self)
    }

    /// Adds `new`, or what it says to the folder that it's in, returning whether that
    /// changed anything.
    fn add(&mut self, new: Blocked) -> bool {
        // A folder that can't be allowed doesn't decide about what's in it.
        let is_same_kind = |it: &Blocked| it.off_limits == new.off_limits;
        let mut known = self.blocked.iter_mut();
        if let Some(known) = known.find(|it| is_same_kind(it) && new.path.starts_with(&it.path)) {
            let old = known.clone();
            known.write |= new.write;
            known.suspect = known.suspect.take().or(new.suspect);
            return *known != old;
        }

        self.blocked
            .retain(|it| !(is_same_kind(it) && it.path.starts_with(&new.path)));
        let has_space = self.blocked.len() < MAX_BLOCKED;
        if has_space {
            self.blocked.push(new);
        }
        has_space
    }
}

/// What to ask the player about if a game wanted `path`, which is the folder that it's in,
/// blocking.
fn worth_asking(path: &Path, home: &Path) -> PathBuf {
    let folder = path.parent().filter(|_| !path.is_dir());
    // Their home folder has everything in it.
    let folder = folder.filter(|folder| !home.starts_with(folder));
    folder.unwrap_or(path).to_path_buf()
}

impl Forb {
    /// Remembers that a game couldn't use `path`, returning whether that's something the
    /// player should hear about.
    pub(crate) async fn note_blocked(
        &self,
        id: &InstanceId,
        path: &Path,
        write: bool,
        suspect: Option<String>,
    ) -> ForbResult<bool> {
        let home = home_folder()?;
        if !is_telling(path, &home) {
            return Ok(false);
        }

        let settings = self.instance_settings(id).await?.sandbox;
        if settings.allows(path, write) {
            // That counts from the next start.
            return Ok(false);
        }

        let path = path.to_path_buf();
        let path = blocking::unblock(move || worth_asking(&path, &home)).await;
        info!("the sandbox blocked '{}'", path.display());
        let home = home_folder()?;
        let new = Blocked {
            off_limits: is_off_limits(&path, &home, self.inner.dir.root()),
            path,
            write,
            suspect,
            dismissed: false,
        };
        self.change_blocked(id, |list| list.add(new)).await?;
        Ok(true)
    }

    /// Whether the player has to insist before a game may use `path`, failing if that doesn't
    /// help either, blocking shortly.
    pub fn check_folder(&self, path: &Path) -> ForbResult<bool> {
        let (home, root) = (home_folder()?, real(self.inner.dir.root())?);
        let ends_at = real(path)?;
        if is_never_allowed(&ends_at, &home, &root) {
            return Err(ForbError::OffLimits(path.display().to_string()));
        }
        Ok(is_off_limits(&ends_at, &home, &root))
    }

    /// Doesn't ask about `path` again, which stays blocked.
    pub async fn dismiss_blocked(&self, id: &InstanceId, path: &Path) -> ForbResult<()> {
        info!("'{}' stays blocked in '{id}'", path.display());
        self.change_blocked(id, |list| {
            let mut found = list.blocked.iter_mut().filter(|it| it.path == path);
            found.next().is_some_and(|blocked| {
                blocked.dismissed = true;
                true
            })
        })
        .await
    }

    /// Lets the instance use a blocked folder or file from the next start on.
    pub async fn allow_blocked(&self, id: &InstanceId, path: &Path) -> ForbResult<()> {
        let instance = self.find_instance(id).await?;
        let blocked = instance.blocked.iter().find(|it| it.path == path);
        let Some(blocked) = blocked else {
            return Ok(());
        };
        if blocked.off_limits {
            return Err(ForbError::OffLimits(path.display().to_string()));
        }

        let mut settings = self.instance_settings(id).await?;
        settings.sandbox.allow(path, blocked.write);
        self.save_instance_settings(id, &settings).await?;
        info!("'{id}' can use '{}' now", path.display());
        self.change_blocked(id, |list| {
            let before = list.blocked.len();
            list.blocked.retain(|it| it.path != path);
            list.blocked.len() != before
        })
        .await
    }
}

#[cfg(test)]
mod test_blocked {
    use crate::testing::forb;
    use std::{fs, path::Path};

    use futures::executor::block_on;

    use super::{Blocked, BlockedList, worth_asking};
    use crate::{Forb, ForbError, GameSettings, Instance};

    fn blocked(path: &str) -> Blocked {
        Blocked {
            path: path.into(),
            write: false,
            suspect: None,
            dismissed: false,
            off_limits: false,
        }
    }

    fn paths(list: &BlockedList) -> Vec<&Path> {
        list.blocked.iter().map(|it| it.path.as_path()).collect()
    }

    #[test]
    fn keeps_the_outermost_folder() {
        let mut list = BlockedList::default();
        assert!(list.add(blocked("/a/b")));
        assert!(list.add(blocked("/a/c")));
        assert!(list.add(blocked("/a")));
        assert!(!list.add(blocked("/a/d")));
        assert_eq!(paths(&list), [Path::new("/a")]);

        let news = Blocked {
            write: true,
            suspect: Some("Maps".into()),
            ..blocked("/a/d")
        };
        assert!(list.add(news.clone()));
        assert!(!list.add(news));
        assert!(list.blocked[0].write);
        assert_eq!(list.blocked[0].suspect.as_deref(), Some("Maps"));
    }

    #[test]
    fn asks_about_folders_inside_of_forbidden_ones() {
        let mut list = BlockedList::default();
        let home = Blocked {
            off_limits: true,
            ..blocked("/home")
        };
        assert!(list.add(blocked("/home/music")));
        assert!(list.add(home.clone()));
        assert!(list.add(blocked("/home/pictures")));
        assert!(!list.add(home));
        assert_eq!(list.blocked.len(), 3);
    }

    #[test]
    fn asks_about_the_folder_of_a_file() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        fs::create_dir(home.join("music")).unwrap();
        for (path, asked) in [
            ("music", "music"),
            ("music/song.ogg", "music"),
            ("notes.txt", "notes.txt"),
        ] {
            assert_eq!(worth_asking(&home.join(path), home), home.join(asked));
        }
        assert_eq!(worth_asking(home, home), home);
    }

    fn setup() -> (tempfile::TempDir, Forb, Instance) {
        let (root, forb) = forb();
        let settings = GameSettings::default();
        let instance = forb.add_filled_instance("Mine", "26.1.2", None, &settings, |_| Ok(()));
        let instance = block_on(instance).unwrap();
        (root, forb, instance)
    }

    #[test]
    fn remembers_what_the_player_said() {
        let (_root, forb, instance) = setup();
        let id = &instance.id;
        let blocked = || forb.instances().instances[0].blocked.clone();
        let note = |path: &str, write| {
            block_on(forb.note_blocked(id, Path::new(path), write, None)).unwrap()
        };
        assert!(note("/Users/someone/Music/a.ogg", true));
        assert!(note("/Volumes/Disk/Maps/b.png", false));
        assert!(!note("/Library/Preferences/c.plist", false));
        let music = Path::new("/Users/someone/Music");
        let maps = Path::new("/Volumes/Disk/Maps");
        assert_eq!(blocked().len(), 2);
        assert!(blocked()[0].write && !blocked()[1].write);

        block_on(forb.allow_blocked(id, music)).unwrap();
        block_on(forb.dismiss_blocked(id, maps)).unwrap();
        let settings = block_on(forb.instance_settings(id)).unwrap().sandbox;
        assert_eq!(settings.write, [music]);
        assert!(settings.read.is_empty());
        assert_eq!(blocked().len(), 1);
        assert!(blocked()[0].dismissed);

        // The running game still can't use it, but the player knows.
        assert!(!note("/Users/someone/Music/d.ogg", true));
        assert!(note("/Volumes/Disk/Maps/e.png", false));
        assert_eq!(blocked().len(), 1);
        assert!(blocked()[0].dismissed);
    }

    #[test]
    fn never_allows_forbs_own_files() {
        let (root, forb, instance) = setup();
        let accounts = root.path().join("accounts.json");
        let noted = forb.note_blocked(&instance.id, &accounts, false, None);
        // It isn't in anyone's home folder here.
        if !block_on(noted).unwrap() {
            return;
        }
        let blocked = forb.instances().instances[0].blocked[0].clone();
        assert!(blocked.off_limits);
        let allowed = block_on(forb.allow_blocked(&instance.id, &blocked.path));
        assert!(matches!(allowed, Err(ForbError::OffLimits(_))));
    }
}
