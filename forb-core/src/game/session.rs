//! How a game runs: what it takes from the computer, and when it hung.

use std::{
    collections::VecDeque,
    fs,
    path::Path,
    time::{Duration, Instant},
};

use async_io::Timer;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use super::running::GameHandle;
use crate::{
    Forb, ForbResult, InstanceId, if_there::IfThere, lock::lock, sandbox::game_in,
    system::ProcessMeter, write::write_safe,
};

const SESSION_VERSION: u32 = 1;
/// How often Forb looks at a running game.
const INTERVAL: Duration = Duration::from_secs(2);
/// How often to look for the game while its sandbox is being set up, and how many times.
const LOOK_INTERVAL: Duration = Duration::from_millis(100);
const MOST_LOOKS: usize = 50;
/// How many samples a session has before two neighbours become one.
const MOST_SAMPLES: usize = 360;
/// The shortest pause that counts, as shorter ones are hard to notice.
const SHORTEST_SPIKE: Duration = Duration::from_millis(100);
/// How long the start of the game takes, whose pauses don't count.
const START_PHASE: Duration = Duration::from_secs(5);
const MOST_SPIKES: usize = 200;

/// How a game ran, from its start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    version: u32,
    /// How long it ran, in milliseconds.
    millis: u64,
    /// The time between two samples, in milliseconds.
    step: u64,
    pub samples: Vec<Sample>,
    /// The ones that become the next of `samples` once there are enough for `step`.
    #[serde(skip)]
    waiting: Vec<Sample>,
    pub spikes: VecDeque<Spike>,
}

/// What a game took at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// How much of all cores, from 0 to 1.
    pub cpu: f32,
    /// In bytes.
    pub memory: u64,
}

/// A moment when the game hung.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spike {
    /// In milliseconds since the start.
    at: u64,
    /// In milliseconds.
    took: u64,
    pub cause: SpikeCause,
}

/// Why a game hung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpikeCause {
    /// Java stopped everything to clean up its memory.
    Java,
    /// The world had more to do than it could.
    World,
}

impl Spike {
    /// When it happened, counted from the start of the game.
    pub fn at(self) -> Duration {
        Duration::from_millis(self.at)
    }

    /// How long the game hung.
    pub fn took(self) -> Duration {
        Duration::from_millis(self.took)
    }
}

impl Session {
    /// How long the game ran.
    pub fn length(&self) -> Duration {
        Duration::from_millis(self.millis)
    }

    /// When a sample was taken, from the start on.
    pub fn time_of(&self, sample: usize) -> Duration {
        Duration::from_millis(self.step.saturating_mul(sample as u64 + 1))
    }

    /// What the game took on average.
    pub fn average(&self) -> Option<Sample> {
        average(&self.samples)
    }

    /// The longest time that the game hung.
    pub fn longest_spike(&self) -> Option<Spike> {
        self.spikes.iter().copied().max_by_key(|it| it.took)
    }

    /// A session that starts now.
    fn new() -> Self {
        Self {
            version: SESSION_VERSION,
            step: INTERVAL.as_millis() as u64,
            ..Self::default()
        }
    }

    /// Adds a sample, halving how many there are once there would be too many.
    fn add_sample(&mut self, sample: Sample) {
        self.waiting.push(sample);
        if (self.waiting.len() as u64) < self.step / INTERVAL.as_millis() as u64 {
            return;
        }
        self.samples.extend(average(&self.waiting));
        self.waiting.clear();
        if self.samples.len() >= MOST_SAMPLES {
            self.samples = self.samples.chunks(2).filter_map(average).collect();
            self.step *= 2;
        }
    }

    /// Adds a pause if it's long enough and after the start, dropping the oldest one if there are
    /// too many.
    fn add_spike(&mut self, at: Duration, took: Duration, cause: SpikeCause) {
        if took < SHORTEST_SPIKE || at < START_PHASE {
            return;
        }
        if self.spikes.len() == MOST_SPIKES {
            self.spikes.pop_front();
        }
        self.spikes.push_back(Spike {
            at: at.as_millis() as u64,
            took: took.as_millis() as u64,
            cause,
        });
    }

    /// Reads a saved session, or returns `None` if there's none that Forb understands, blocking.
    fn load(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).if_there().transpose()?;
        match bytes.and_then(|it| Ok(serde_json::from_slice::<Self>(&it)?)) {
            Ok(session) if session.version == SESSION_VERSION => Some(session),
            Ok(_) => None,
            Err(error) => {
                warn!("can't read '{}': {error}", path.display());
                None
            }
        }
    }
}

/// The average of some samples, or `None` without any.
fn average(samples: &[Sample]) -> Option<Sample> {
    let count = samples.len();
    let cpu: f32 = samples.iter().map(|it| it.cpu).sum();
    let memory: u64 = samples.iter().map(|it| it.memory).sum();
    (count > 0).then(|| Sample {
        cpu: cpu / count as f32,
        memory: memory / count as u64,
    })
}

/// A running game's session, and when it started.
#[derive(Debug)]
pub(super) struct Watched {
    started: Instant,
    pub(super) session: Session,
}

impl Watched {
    /// Starts watching a game.
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            session: Session::new(),
        }
    }

    /// The session until now.
    pub(super) fn so_far(&self) -> Session {
        Session {
            millis: self.started.elapsed().as_millis() as u64,
            ..self.session.clone()
        }
    }

    /// Notes a pause that just ended.
    pub(super) fn note_pause(&mut self, took: Duration, cause: SpikeCause) {
        let at = self.started.elapsed().saturating_sub(took);
        self.session.add_spike(at, took, cause);
    }
}

/// What Java writes about its memory, which isn't part of the game's log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum JavaLine {
    Pause(Duration),
    Other,
}

/// The argument that makes Java 9 and newer say how long each cleanup stopped the game.
pub(super) const LOG_PAUSES: &str = "-Xlog:gc:stdout:uptime,tags";

impl JavaLine {
    /// Reads, e.g., "[12.345s][gc] GC(3) Pause Young (Normal) 90M->30M(256M) 12.345ms".
    pub(super) fn read(line: &str) -> Option<Self> {
        let rest = line.strip_prefix('[')?;
        let (time, rest) = rest.split_once("s][gc")?;
        if time.is_empty()
            || !time
                .bytes()
                .all(|it| it.is_ascii_digit() || b".,".contains(&it))
        {
            return None;
        }
        // Tags can have more letters and spaces after them.
        let (_, text) = rest.split_once(']')?;
        let millis = text
            .contains(" Pause ")
            .then(|| text.rsplit(' ').next()?.strip_suffix("ms")?.parse().ok())
            .flatten();
        let took = millis.and_then(|it: f64| Duration::try_from_secs_f64(it / 1000.).ok());
        Some(took.map_or(Self::Other, Self::Pause))
    }
}

/// How far a world was behind, from, e.g., "Can't keep up! Is the server overloaded? Running
/// 2034ms or 40 ticks behind".
pub(super) fn lag_in(text: &str) -> Option<Duration> {
    let (_, rest) = text.split_once("Can't keep up!")?;
    let (_, rest) = rest.split_once("Running ")?;
    let (millis, _) = rest.split_once("ms")?;
    Some(Duration::from_millis(millis.parse().ok()?))
}

impl GameHandle {
    /// Measures the game's process until it's gone.
    pub(super) async fn measure(&self, process: u32) {
        let mut game = None;
        for _ in 0..MOST_LOOKS {
            game = blocking::unblock(move || game_in(process)).await;
            if game.is_some() {
                break;
            }
            Timer::after(LOOK_INTERVAL).await;
        }
        let mut meter = ProcessMeter::new(game.unwrap_or(process));
        loop {
            Timer::after(INTERVAL).await;
            let (back, sample) = blocking::unblock(move || {
                let sample = meter.measure();
                (meter, sample)
            })
            .await;
            meter = back;
            let Some(sample) = sample else {
                debug!("process {process} is gone, nothing to measure");
                return;
            };
            self.update(|running| running.watched.session.add_sample(sample));
        }
    }
}

impl Forb {
    /// How the running game of an instance does, or `None` without one.
    pub fn session(&self, id: &InstanceId) -> Option<Session> {
        let games = lock(&self.inner.games.running);
        let running = games.iter().find(|it| it.game.is_own_of(id))?;
        running.game.started_at?;
        Some(running.watched.so_far())
    }

    /// How the last game of an instance went.
    pub async fn last_session(&self, id: &InstanceId) -> ForbResult<Option<Session>> {
        let path = self.find_instance(id).await?.game_folder().session();
        Ok(blocking::unblock(move || Session::load(&path)).await)
    }

    /// Saves how a game ran.
    pub(super) async fn save_session(&self, path: &Path, session: &Session) -> ForbResult<()> {
        write_safe(&self.inner.dir, path, serde_json::to_vec(session)?).await
    }
}

#[cfg(test)]
mod test_session {
    use std::time::Duration;

    use futures::executor::block_on;

    use super::{JavaLine, MOST_SAMPLES, Sample, Session, SpikeCause, lag_in};
    use crate::testing::{add, forb};

    #[test]
    fn reads_what_java_says() {
        let pause = "[12.345s][gc] GC(3) Pause Young (Normal) (G1 Evacuation Pause) 90M->30M(256M) 120.500ms";
        let expected = JavaLine::Pause(Duration::from_micros(120_500));
        assert_eq!(JavaLine::read(pause), Some(expected));
        for line in [
            "[0.008s][gc] Using G1",
            "[0,008s][gc] Using The Z Garbage Collector",
            "[1.200s][gc          ] GC(0) Garbage Collection (Warmup) 200M(10%)->50M(2%)",
            "[1.200s][gc] GC(0) Concurrent Mark Cycle 12.000ms",
        ] {
            assert_eq!(JavaLine::read(line), Some(JavaLine::Other), "{line}");
        }
        for line in [
            "[12:01:02] [Render thread/INFO]: Hello",
            "[main/INFO]: gc",
            "[gc] mine",
            "",
        ] {
            assert_eq!(JavaLine::read(line), None, "{line}");
        }
    }

    #[test]
    fn finds_worlds_that_lag() {
        let lag = "Can't keep up! Is the server overloaded? Running 2034ms or 40 ticks behind";
        assert_eq!(lag_in(lag), Some(Duration::from_millis(2034)));
        assert_eq!(lag_in("<Steve> Can't keep up!"), None);
    }

    #[test]
    fn long_sessions_stay_small() {
        let mut session = Session::new();
        for index in 0..5000 {
            session.add_sample(Sample {
                cpu: 0.5,
                memory: index,
            });
        }
        assert!(session.samples.len() <= MOST_SAMPLES);
        let last = session.time_of(session.samples.len() - 1);
        assert!(last > Duration::from_secs(9900) && last <= Duration::from_secs(10_000));
        assert_eq!(session.average().unwrap().cpu, 0.5);
    }

    #[test]
    fn keeps_only_real_spikes() {
        let mut session = Session::new();
        let mut add = |at, took| {
            let (at, took) = (Duration::from_secs(at), Duration::from_millis(took));
            session.add_spike(at, took, SpikeCause::Java);
        };
        add(1, 900);
        add(20, 12);
        add(30, 300);
        add(40, 200);
        assert_eq!(session.spikes.len(), 2);
        let longest = session.longest_spike().unwrap();
        assert_eq!(longest.took(), Duration::from_millis(300));
        assert_eq!(longest.at(), Duration::from_secs(30));
    }

    #[test]
    fn remembers_the_last_one() {
        let (_root, forb) = forb();
        let mine = add(&forb, "Mine", |_| Ok(()));
        assert_eq!(block_on(forb.last_session(&mine.id)).unwrap(), None);
        let mut session = Session::new();
        session.add_sample(Sample {
            cpu: 0.25,
            memory: 7,
        });
        let path = mine.game_folder().session();
        block_on(forb.save_session(&path, &session)).unwrap();
        let last = block_on(forb.last_session(&mine.id)).unwrap();
        assert_eq!(last, Some(session));
    }
}
