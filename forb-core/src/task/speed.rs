//! How fast a task downloads, also to tell how much time is left.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// How far back the average goes.
const WINDOW: Duration = Duration::from_secs(5);
/// Chunks closer together than this share a sample.
const SAMPLE: Duration = Duration::from_millis(100);
/// Too early to tell before this.
const WARM_UP: Duration = Duration::from_secs(1);

/// The average speed over the last few seconds.
#[derive(Debug)]
pub(super) struct Speed {
    started: Instant,
    /// When bytes arrived and how many, oldest first.
    samples: VecDeque<(Instant, u64)>,
}

impl Speed {
    /// Starts measuring at `now`.
    pub(super) fn new(now: Instant) -> Self {
        Self {
            started: now,
            samples: VecDeque::new(),
        }
    }

    /// Adds the bytes that arrived at `now`, and forgets the ones that are too old to count.
    pub(super) fn add(&mut self, now: Instant, bytes: u64) {
        while self
            .samples
            .front()
            .is_some_and(|&(at, _)| now.duration_since(at) > WINDOW)
        {
            self.samples.pop_front();
        }

        match self.samples.back_mut() {
            Some((at, sum)) if now.duration_since(*at) < SAMPLE => *sum += bytes,
            _ => self.samples.push_back((now, bytes)),
        }
    }

    /// The bytes per second, or `None` while it's too early to tell.
    pub(super) fn per_second(&self, now: Instant) -> Option<u64> {
        let elapsed = now.duration_since(self.started);
        if elapsed < WARM_UP {
            return None;
        }

        let bytes: u64 = self
            .samples
            .iter()
            .filter(|&&(at, _)| now.duration_since(at) <= WINDOW)
            .map(|&(_, bytes)| bytes)
            .sum();
        Some((bytes as f64 / elapsed.min(WINDOW).as_secs_f64()) as u64)
    }
}

#[cfg(test)]
mod test_speed {
    use std::time::{Duration, Instant};

    use super::{Speed, WINDOW};

    #[test]
    fn averages_what_it_saw() {
        let start = Instant::now();
        let mut speed = Speed::new(start);
        for tenth in 0..20 {
            speed.add(start + Duration::from_millis(tenth * 100), 100);
        }

        assert_eq!(speed.per_second(start + Duration::from_millis(500)), None);
        assert_eq!(speed.per_second(start + Duration::from_secs(2)), Some(1000));
    }

    #[test]
    fn old_bytes_stop_counting() {
        let start = Instant::now();
        let mut speed = Speed::new(start);
        speed.add(start, 1_000_000);
        assert_eq!(speed.per_second(start + WINDOW * 2), Some(0));

        speed.add(start + WINDOW * 2, 500);
        assert_eq!(speed.samples.len(), 1);
        assert_eq!(speed.per_second(start + WINDOW * 2), Some(100));
    }
}
