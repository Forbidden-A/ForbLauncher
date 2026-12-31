//! Games that an earlier Forb started, and that went on when it quit or crashed.

use std::{
    fs, io,
    path::Path,
    time::{Duration, SystemTime},
};

use async_io::Timer;
use chrono::{DateTime, Utc};
use futures::{
    channel::oneshot,
    future::{Either, join, select},
    pin_mut,
};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::{GameFolder, GameHandle, battery, running::ask_to_quit, session::Watched};
use crate::{
    AccountId, Forb, ForbError, ForbResult, InstanceId, if_there::IfThere, metadata::parse_json,
};

/// How often to look whether the game is still there.
const INTERVAL: Duration = Duration::from_secs(1);

/// `running.json`: the game that has the instance's lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct GameNote {
    process: u32,
    started_at: DateTime<Utc>,
}

impl GameNote {
    /// Notes a game that just started, blocking.
    pub(super) fn save(path: &Path, process: u32, started_at: SystemTime) -> io::Result<()> {
        let note = Self {
            process,
            started_at: started_at.into(),
        };
        fs::write(path, serde_json::to_vec(&note)?)
    }

    /// Reads the note at `path`, or returns `None` if that fails, blocking.
    fn load(path: &Path) -> Option<Self> {
        parse_json(path).ok()
    }

    /// Deletes the note at `path`, blocking.
    pub(super) fn forget(path: &Path) -> io::Result<()> {
        fs::remove_file(path).if_there().map(drop)
    }
}

/// A game that an earlier Forb started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftGame {
    pub instance: InstanceId,
    /// Like `Game::beside`.
    pub beside: Option<AccountId>,
}

/// Whether a game has the lock of `folder`, blocking.
fn is_running(folder: &GameFolder) -> bool {
    match folder.lock() {
        Ok(lock) => {
            let _ = lock.unlock();
            false
        }
        Err(error) => matches!(error, ForbError::InstanceInUse(_)),
    }
}

/// When the game last wrote its log, blocking.
fn last_sign(folder: &GameFolder) -> Option<SystemTime> {
    let log = folder.minecraft().join("logs/latest.log");
    fs::metadata(log).ok()?.modified().ok()
}

impl Forb {
    /// The games that an earlier Forb started, where some can be over.
    pub async fn left_games(&self) -> ForbResult<Vec<LeftGame>> {
        self.refresh_instances().await?;
        let instances = self.instances().instances;
        Ok(blocking::unblock(move || {
            let mut left = Vec::new();
            for instance in instances {
                let folder = instance.game_folder();
                let beside = folder.beside().unwrap_or_default();
                let beside = beside.into_iter().map(|(id, it)| (Some(id), it));
                for (beside, folder) in beside.chain([(None, folder)]) {
                    if folder.running().is_file() {
                        left.push(LeftGame {
                            instance: instance.id.clone(),
                            beside,
                        });
                    }
                }
            }
            left
        })
        .await)
    }

    /// Shows the game that an earlier Forb started in an instance like any other until it's
    /// over, but without its log, how it ended and the command for after a game, leaving it
    /// alone if the future is dropped.
    pub async fn take_over_game(&self, left: &LeftGame) -> ForbResult<()> {
        let id = &left.instance;
        let instance = self.find_instance(id).await?;
        let folder = match &left.beside {
            Some(account) => instance.game_folder().of_account(account),
            None => instance.game_folder(),
        };
        let (note, runs) = blocking::unblock({
            let folder = folder.clone();
            move || (GameNote::load(&folder.running()), is_running(&folder))
        })
        .await;
        let Some(note) = note else {
            return Ok(());
        };

        let started_at = SystemTime::from(note.started_at);
        let mut end = SystemTime::now();
        let mut session = None;
        if runs {
            info!("a game from before still runs in '{}'", instance.folder);
            let (handle, quit_asked) = self.add_game(id, &instance.version_id, left.beside.clone());
            handle.update(|running| {
                running.game.started_at = Some(started_at);
                running.watched = Watched::new();
            });
            handle.wait_for(note.process, &folder, quit_asked).await;
            end = SystemTime::now();
            session = self.session(id).filter(|_| left.beside.is_none());
        } else {
            let folder = folder.clone();
            let last = blocking::unblock(move || last_sign(&folder)).await;
            // Without a sign, only the start is known.
            end = last
                .filter(|it| *it > started_at && *it <= end)
                .unwrap_or(started_at);
        }

        if left.beside.is_none() {
            let time = end.duration_since(started_at).unwrap_or_default();
            self.note_played_until(id, time, end).await?;
        }
        if let Some(session) = session {
            self.save_session(&folder.session(), &session).await?;
        }
        blocking::unblock({
            let folder = folder.clone();
            move || {
                battery::restore(&folder)?;
                ForbResult::Ok(GameNote::forget(&folder.running())?)
            }
        })
        .await?;
        if instance.problem_search.is_none() && left.beside.is_none() {
            self.take_shared(&instance).await?;
        }
        info!("the game from before in '{}' is over", instance.folder);
        Ok(())
    }
}

impl GameHandle {
    /// Waits until a game that isn't Forb's child is gone, measuring it and passing on `quit_game`.
    async fn wait_for(&self, process: u32, folder: &GameFolder, quit_asked: oneshot::Receiver<()>) {
        let gone = async {
            loop {
                Timer::after(INTERVAL).await;
                let folder = folder.clone();
                if !blocking::unblock(move || is_running(&folder)).await {
                    return;
                }
            }
        };
        let quit = async {
            if quit_asked.await.is_ok() && !ask_to_quit(process) {
                warn!("game {} has no window to close", self.id);
            }
        };
        let meanwhile = async {
            join(quit, self.measure(process)).await;
            futures::future::pending::<()>().await;
        };
        pin_mut!(gone, meanwhile);
        match select(gone, meanwhile).await {
            Either::Left(_) | Either::Right(_) => {}
        }
    }
}

#[cfg(all(test, unix))]
mod test_left {
    use std::{
        fs,
        process::{Command, Stdio},
        time::{Duration, SystemTime},
    };

    use futures::{
        executor::block_on,
        future::{join, ready},
    };

    use super::{GameNote, LeftGame};
    use crate::testing::{add, forb};

    /// The game holds the lock, not the Forb that started it.
    #[test]
    fn takes_over_and_stops_a_game() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        let folder = mine.game_folder();
        let lock = folder.lock().unwrap();
        let mut game = Command::new("sleep")
            .arg("60")
            .stdin(Stdio::from(lock))
            .spawn()
            .unwrap();
        let started_at = SystemTime::now() - Duration::from_secs(600);
        GameNote::save(&folder.running(), game.id(), started_at).unwrap();
        let left = LeftGame {
            instance: mine.id.clone(),
            beside: None,
        };
        assert_eq!(
            block_on(forb.left_games()).unwrap(),
            std::slice::from_ref(&left)
        );

        let stop = async {
            while forb.games().games.is_empty() {
                async_io::Timer::after(Duration::from_millis(20)).await;
            }
            let game = forb.games().games[0].clone();
            assert!(game.started_at.is_some());
            forb.quit_game(game.id);
            ready(()).await;
        };
        // Its parent has to notice that it ended.
        let reap = blocking::unblock(move || game.wait().unwrap());
        let (over, (_, status)) = block_on(join(forb.take_over_game(&left), join(stop, reap)));
        over.unwrap();
        assert!(!status.success());
        assert!(forb.games().games.is_empty());
        assert!(!folder.running().exists());
        let played = block_on(forb.find_instance(&mine.id)).unwrap().time_played;
        assert!(played >= Duration::from_secs(600), "{played:?}");
    }

    /// It ended while no Forb was there.
    #[test]
    fn counts_a_game_that_is_over() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        let folder = mine.game_folder();
        let started_at = SystemTime::now() - Duration::from_secs(600);
        GameNote::save(&folder.running(), 1, started_at).unwrap();
        fs::create_dir_all(folder.minecraft().join("logs")).unwrap();
        fs::write(folder.minecraft().join("logs/latest.log"), "").unwrap();
        let left = block_on(forb.left_games()).unwrap();
        block_on(forb.take_over_game(&left[0])).unwrap();
        assert!(!folder.running().exists());
        let played = block_on(forb.find_instance(&mine.id)).unwrap().time_played;
        assert!(played.as_secs().abs_diff(600) < 5, "{played:?}");
    }
}
