//! When a failed download is tried again, and when a provider gets a break.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use tracing::warn;

use crate::{ForbError, ForbResult, NetworkError, RemoteProvider};

/// How often a download is tried again after the wait that its server asked for.
const RETRY_AFTER_LIMIT: u32 = 4;
/// The longest wait that a server can ask for before Forb gives up instead.
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(60);
/// The waits before each try, if the server doesn't ask for one.
const BACKOFF_WAITS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(9),
    Duration::from_secs(27),
];
/// How often a broken connection is retried, as the player waits without knowing why.
const CONNECTION_RETRIES: u32 = 3;

/// How long an error counts for the breaker.
const BREAKER_WINDOW: Duration = Duration::from_mins(3);
/// How many errors of one kind block a provider.
const BREAKER_THRESHOLD: usize = 4;
/// The shortest first block of a provider whose servers fail.
const DOWN_BLOCK_MIN: Duration = Duration::from_mins(2);
/// The longest first block of a provider whose servers fail.
const DOWN_BLOCK_MAX: Duration = Duration::from_mins(5);
/// How many times as long the block of failing servers can get, growing with each one.
const MAX_DOWN_TRIPS: u32 = 3;
/// How long a provider is blocked if Forb can't connect to it.
const UNREACHABLE_BLOCK: Duration = Duration::from_secs(30);

/// How a failed download is retried.
pub(super) enum RetryPolicy {
    /// Up to `RETRY_AFTER_LIMIT` retries, each after what the server's `Retry-After` says.
    RetryAfter(Duration),
    /// One retry after the first of `BACKOFF_WAITS`.
    Once,
    /// A retry after the first `CONNECTION_RETRIES` of `BACKOFF_WAITS`.
    Connection,
    /// A retry after each of `BACKOFF_WAITS`.
    Backoff,
    Never,
}

impl RetryPolicy {
    /// The wait before the next try after this many `retries`, or `None` to give up.
    pub(super) fn wait(&self, retries: u32) -> Option<Duration> {
        match self {
            Self::Connection if retries >= CONNECTION_RETRIES => None,
            Self::Backoff | Self::Connection => BACKOFF_WAITS
                .get(retries as usize)
                .map(|&wait| jittered(wait, 0.75)),
            Self::Once if retries == 0 => Some(jittered(BACKOFF_WAITS[0], 0.75)),
            Self::RetryAfter(wait) if retries < RETRY_AFTER_LIMIT => Some(jittered(*wait, 1.0)),
            _ => None,
        }
    }
}

/// `wait` times a random factor from `min` to 1.25.
fn jittered(wait: Duration, min: f64) -> Duration {
    wait.mul_f64(min + fastrand::f64() * (1.25 - min))
}

impl ForbError {
    /// How this error is retried.
    pub(super) fn retry_policy(&self) -> RetryPolicy {
        match self {
            ForbError::Network(
                NetworkError::ConnectionReset { .. } | NetworkError::Timeout { .. },
            ) => RetryPolicy::Connection,

            ForbError::Network(NetworkError::BadStatus {
                status: 429 | 503 | 408 | 500 | 502 | 504,
                ..
            }) => RetryPolicy::Backoff,

            ForbError::HashMismatch { .. }
            | ForbError::InvalidContent { .. }
            | ForbError::Network(NetworkError::ConnectionFailed { .. })
            | ForbError::Network(NetworkError::HostNotFound { .. }) => RetryPolicy::Once,

            ForbError::Network(NetworkError::RateLimited { retry_after, .. })
                if *retry_after <= LONGEST_RETRY_AFTER =>
            {
                RetryPolicy::RetryAfter(*retry_after)
            }

            _ => RetryPolicy::Never,
        }
    }

    /// What this error counts as for the breaker, or `None` if it doesn't.
    pub(super) fn breaker_hit(&self) -> Option<BreakerHit> {
        match self {
            ForbError::Network(NetworkError::BadStatus {
                status: 500 | 502 | 503 | 504,
                ..
            }) => Some(BreakerHit::Down),

            ForbError::Network(NetworkError::HostNotFound { .. })
            | ForbError::Network(NetworkError::ConnectionFailed { .. }) => {
                Some(BreakerHit::Unreachable)
            }

            _ => None,
        }
    }
}

/// The kinds of errors that can block a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BreakerHit {
    /// The server answered that something is wrong with itself.
    Down,
    /// The server wasn't found, or didn't accept the connection.
    Unreachable,
}

/// Blocks a provider for a while after too many errors of one kind.
#[derive(Debug, Default)]
pub(crate) struct Breaker {
    down_hits: VecDeque<Instant>,
    unreachable_hits: VecDeque<Instant>,
    /// When the last block ends, and why there was one.
    blocked_until: Option<(Instant, BreakerHit)>,
    /// How often failing servers led to a block so far, up to `MAX_DOWN_TRIPS`.
    down_trips: u32,
}

impl Breaker {
    /// Fails while `provider` is blocked.
    pub(super) fn check(&self, provider: RemoteProvider) -> ForbResult<()> {
        let Some((until, hit)) = self.blocked_until else {
            return Ok(());
        };
        let now = Instant::now();
        if until <= now {
            return Ok(());
        }

        let retry_in = until - now;
        Err(match hit {
            BreakerHit::Down => ForbError::ProviderDown { provider, retry_in },
            BreakerHit::Unreachable => ForbError::ProviderUnreachable { provider, retry_in },
        })
    }

    /// Counts an error, and blocks `provider` if that's one too many, but does nothing while
    /// it's blocked already.
    pub(super) fn record(&mut self, provider: RemoteProvider, hit: BreakerHit) {
        let now = Instant::now();
        if self.blocked_until.is_some_and(|(until, _)| until > now) {
            return;
        }

        let hits = match hit {
            BreakerHit::Down => &mut self.down_hits,
            BreakerHit::Unreachable => &mut self.unreachable_hits,
        };
        while hits
            .front()
            .is_some_and(|&at| now.duration_since(at) > BREAKER_WINDOW)
        {
            hits.pop_front();
        }
        hits.push_back(now);
        if hits.len() < BREAKER_THRESHOLD {
            return;
        }
        hits.clear();

        let block = match hit {
            BreakerHit::Down => {
                self.down_trips = (self.down_trips + 1).min(MAX_DOWN_TRIPS);
                let min = DOWN_BLOCK_MIN * self.down_trips;
                let max = DOWN_BLOCK_MAX * self.down_trips;
                min + (max - min).mul_f64(fastrand::f64())
            }
            BreakerHit::Unreachable => UNREACHABLE_BLOCK,
        };
        self.blocked_until = Some((now + block, hit));

        let kind = match hit {
            BreakerHit::Down => "server",
            BreakerHit::Unreachable => "connection",
        };
        warn!(
            "{provider} blocked for {}s after {BREAKER_THRESHOLD} {kind} errors",
            block.as_secs()
        );
    }
}

#[cfg(test)]
mod test_retry {
    use std::time::Duration;

    use crate::{
        ForbError, RemoteProvider,
        download::retry::{Breaker, BreakerHit, RetryPolicy},
    };

    fn assert_between(wait: Option<Duration>, min: f64, max: f64) {
        let wait = wait.unwrap().as_secs_f64();
        assert!((min..=max).contains(&wait), "{wait} not in {min}..={max}");
    }

    #[test]
    fn backoff_waits_then_gives_up() {
        for (retries, base) in [1.0, 3.0, 9.0, 27.0].into_iter().enumerate() {
            assert_between(
                RetryPolicy::Backoff.wait(retries as u32),
                base * 0.75,
                base * 1.25,
            );
        }
        assert!(RetryPolicy::Backoff.wait(4).is_none());
        assert_between(RetryPolicy::Connection.wait(2), 6.75, 11.25);
        assert!(RetryPolicy::Connection.wait(3).is_none());
    }

    #[test]
    fn once_only_first() {
        assert_between(RetryPolicy::Once.wait(0), 0.75, 1.25);
        assert!(RetryPolicy::Once.wait(1).is_none());
    }

    /// Never earlier than the server asked.
    #[test]
    fn retry_after_waits_at_least_that_long() {
        let policy = RetryPolicy::RetryAfter(Duration::from_secs(10));
        for retries in 0..4 {
            assert_between(policy.wait(retries), 10.0, 12.5);
        }
        assert!(policy.wait(4).is_none());
    }

    #[test]
    fn breaker_trips_on_fourth_server_hit() {
        let mut breaker = Breaker::default();
        for _ in 0..3 {
            breaker.record(RemoteProvider::Mojang, BreakerHit::Down);
        }
        assert!(breaker.check(RemoteProvider::Mojang).is_ok());

        breaker.record(RemoteProvider::Mojang, BreakerHit::Down);
        match breaker.check(RemoteProvider::Mojang) {
            Err(ForbError::ProviderDown { retry_in, .. }) => {
                let secs = retry_in.as_secs_f64();
                assert!(secs > 119.0 && secs <= 300.0);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn breaker_offline_blocks_30_s() {
        let mut breaker = Breaker::default();
        for _ in 0..4 {
            breaker.record(RemoteProvider::Mojang, BreakerHit::Unreachable);
        }
        match breaker.check(RemoteProvider::Mojang) {
            Err(ForbError::ProviderUnreachable { retry_in, .. }) => {
                let secs = retry_in.as_secs_f64();
                assert!(secs > 29.0 && secs <= 30.0);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn breaker_kinds_dont_add_up() {
        let mut breaker = Breaker::default();
        for _ in 0..2 {
            breaker.record(RemoteProvider::Mojang, BreakerHit::Down);
            breaker.record(RemoteProvider::Mojang, BreakerHit::Unreachable);
        }
        assert!(breaker.check(RemoteProvider::Mojang).is_ok());
    }

    /// Files that fail during a block don't trip it again.
    #[test]
    fn breaker_ignores_hits_while_blocked() {
        let mut breaker = Breaker::default();
        for _ in 0..8 {
            breaker.record(RemoteProvider::Mojang, BreakerHit::Down);
        }
        assert_eq!(breaker.down_trips, 1);
        assert!(breaker.down_hits.is_empty());
    }

    #[test]
    fn breaker_block_grows_to_three_times() {
        let mut breaker = Breaker::default();
        for trip in 1..=4u32 {
            breaker.blocked_until = None;
            for _ in 0..4 {
                breaker.record(RemoteProvider::Mojang, BreakerHit::Down);
            }
            let factor = f64::from(trip.min(3));
            let Err(ForbError::ProviderDown { retry_in, .. }) =
                breaker.check(RemoteProvider::Mojang)
            else {
                panic!("not blocked");
            };
            let secs = retry_in.as_secs_f64();
            assert!(secs > 120.0 * factor - 1.0 && secs <= 300.0 * factor);
        }
    }
}
