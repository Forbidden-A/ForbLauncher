//! When and how long instances were played.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

use chrono::{Days, Local, NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{Day, Forb, if_there::IfThere, lock::lock};

const PLAYED_VERSION: u32 = 1;

/// When and how long an instance was played.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Played {
    pub(crate) last: Option<SystemTime>,
    pub(crate) time: Duration,
    /// How long on each day.
    pub(crate) days: BTreeMap<NaiveDate, Duration>,
}

impl Forb {
    /// How long the player played on each of the last `count` days, today last, without the games
    /// that are running now.
    pub fn playtime_by_day(&self, count: usize) -> Vec<(Day, Duration)> {
        let instances = self.instances().instances;
        let today = Local::now().date_naive();
        let days = (0..count as u64)
            .rev()
            .filter_map(|ago| today.checked_sub_days(Days::new(ago)));
        days.map(|day| {
            let times = instances.iter().filter_map(|it| it.days.get(&day));
            (Day::date(day), times.sum())
        })
        .collect()
    }

    /// How long the player has played today if it's time to remind them of a break, which is once
    /// a day, while a game runs and after at least `minutes`.
    pub fn take_break_reminder(&self, minutes: u32) -> Option<Duration> {
        let today = Local::now().date_naive();
        let played = self.played_today();
        let mut last_reminder = lock(&self.inner.last_break);
        let is_time = played >= Duration::from_secs(u64::from(minutes) * 60)
            && *last_reminder != Some(today)
            && self.games().is_playing();
        is_time.then(|| {
            *last_reminder = Some(today);
            played
        })
    }

    /// How long the player has played today, with the games that are running now.
    pub fn played_today(&self) -> Duration {
        let now = Local::now();
        let today = now.date_naive();
        let midnight = today
            .and_time(NaiveTime::MIN)
            .and_local_timezone(Local)
            .earliest();
        let since_midnight = midnight.and_then(|it| (now - it).to_std().ok());
        let snapshot = self.instances();
        let finished = snapshot
            .instances
            .iter()
            .filter_map(|it| it.days.get(&today));
        // Nobody plays for two hours in one, with two accounts.
        let counted = self.games().games.into_iter().filter(|game| {
            let instance = snapshot.get(&game.instance_id);
            game.beside.is_none() && instance.is_some_and(|it| it.counts_playtime)
        });
        let running = counted
            .filter_map(|it| it.started_at?.elapsed().ok())
            .map(|it| it.min(since_midnight.unwrap_or(it)));
        finished.sum::<Duration>() + running.sum()
    }
}

/// What's in a `played.json`.
#[derive(Serialize, Deserialize)]
struct PlayedFile {
    version: u32,
    /// In seconds since 1970.
    last_played: u64,
    seconds_played: u64,
    /// The seconds on each day.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    days: BTreeMap<NaiveDate, u64>,
}

impl Played {
    /// Reads the `played.json` at `path`, where a missing or broken one means never, blocking.
    pub(crate) fn load(path: &Path) -> Self {
        let Some(text) = fs::read(path).if_there().transpose() else {
            return Self::default();
        };
        match text.and_then(|it| Ok(serde_json::from_slice::<PlayedFile>(&it)?)) {
            Ok(file) => Self {
                last: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(file.last_played)),
                time: Duration::from_secs(file.seconds_played),
                days: file
                    .days
                    .into_iter()
                    .map(|(day, seconds)| (day, Duration::from_secs(seconds)))
                    .collect(),
            },
            Err(error) => {
                warn!("can't read when '{}' was played: {error}", path.display());
                Self::default()
            }
        }
    }

    /// The text of `played.json`.
    pub(crate) fn to_json(&self) -> serde_json::Result<Vec<u8>> {
        let last = self.last.unwrap_or(SystemTime::UNIX_EPOCH);
        let since_1970 = last.duration_since(SystemTime::UNIX_EPOCH);
        serde_json::to_vec_pretty(&PlayedFile {
            version: PLAYED_VERSION,
            last_played: since_1970.unwrap_or_default().as_secs(),
            seconds_played: self.time.as_secs(),
            days: self
                .days
                .iter()
                .map(|(day, time)| (*day, time.as_secs()))
                .collect(),
        })
    }
}

#[cfg(test)]
mod test_played {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    use futures::executor::block_on;

    use super::Played;
    use crate::testing::{add, forb};

    #[test]
    fn counts_the_time() {
        let (_root, forb) = forb();
        let (first, second) = (add(&forb, "a", |_| Ok(())), add(&forb, "b", |_| Ok(())));
        let play = |it: &crate::Instance, seconds| {
            block_on(forb.note_played(&it.id, Duration::from_secs(seconds))).unwrap();
        };
        play(&first, 60);
        play(&first, 30);
        play(&second, 5);
        // Only remembers when.
        block_on(forb.set_counts_playtime(&second.id, false)).unwrap();
        play(&second, 100);

        let instances = forb.instances().instances;
        let times: Vec<_> = instances
            .iter()
            .map(|it| it.time_played.as_secs())
            .collect();
        assert_eq!(times, [90, 5]);
        assert!(instances.iter().all(|it| it.last_played.is_some()));
        // This can only be wrong at midnight.
        assert_eq!(forb.played_today(), Duration::from_secs(95));
        let days = forb.playtime_by_day(7);
        assert_eq!(days.len(), 7);
        assert_eq!(days[6].1, Duration::from_secs(95));
    }

    #[test]
    fn a_broken_file_means_never() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("played.json");
        assert_eq!(Played::load(&path), Played::default());
        fs::write(&path, "{").unwrap();
        assert_eq!(Played::load(&path), Played::default());

        let played = Played {
            last: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000)),
            time: Duration::from_secs(5),
            ..Played::default()
        };
        fs::write(&path, played.to_json().unwrap()).unwrap();
        assert_eq!(Played::load(&path), played);
    }
}
