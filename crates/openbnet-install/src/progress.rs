// SPDX-License-Identifier: GPL-3.0-or-later
//! How far an install is, for other threads to look at.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Speeds are the average of this time.
const WINDOW: Duration = Duration::from_secs(8);
/// Less often than this, two measurements say little.
const STEP: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Finds out what there is to do.
    Preparing,
    Downloading,
    /// Everything is there; the last files are put in their places.
    Finishing,
    /// Stopped by [`crate::Job::pause`]. What is done stays.
    Paused,
    Done,
    Failed(String),
}

impl State {
    pub fn is_over(&self) -> bool {
        matches!(self, State::Paused | State::Done | State::Failed(_))
    }
}

/// A look at a [`crate::Job`]. Sizes are bytes, speeds bytes a second.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub state: State,
    /// Of `download_total`, counting what earlier runs downloaded.
    pub downloaded: u64,
    /// 0 until it is known.
    pub download_total: u64,
    pub download_rate: u64,
    pub written: u64,
    pub write_total: u64,
    pub write_rate: u64,
    pub seconds_left: Option<u64>,
}

impl Progress {
    /// 0 to 1.
    pub fn fraction(&self) -> f32 {
        if self.state == State::Done {
            return 1.0;
        }
        let total = self.download_total.saturating_add(self.write_total);
        if total == 0 {
            return 0.0;
        }
        let done = self.downloaded.saturating_add(self.written);
        (done as f64 / total as f64).min(1.0) as f32
    }
}

/// What the threads of a job count.
pub(crate) struct Counters {
    pub downloaded: AtomicU64,
    pub download_total: AtomicU64,
    pub written: AtomicU64,
    pub write_total: AtomicU64,
    stop: AtomicBool,
    state: Mutex<State>,
    samples: Mutex<VecDeque<(Instant, u64, u64)>>,
}

impl Counters {
    pub fn new() -> Counters {
        Counters {
            downloaded: AtomicU64::new(0),
            download_total: AtomicU64::new(0),
            written: AtomicU64::new(0),
            write_total: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            state: Mutex::new(State::Preparing),
            samples: Mutex::new(VecDeque::new()),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn set(&self, state: State) {
        *self.state.lock().unwrap_or_else(|held| held.into_inner()) = state;
    }

    pub fn look(&self) -> Progress {
        self.look_at(Instant::now())
    }

    fn look_at(&self, now: Instant) -> Progress {
        let get = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        let state = self.state.lock().unwrap_or_else(|held| held.into_inner()).clone();
        let (downloaded, written) = (get(&self.downloaded), get(&self.written));
        let (download_total, write_total) = (get(&self.download_total), get(&self.write_total));
        let (mut download_rate, mut write_rate) = (0, 0);
        let mut samples = self.samples.lock().unwrap_or_else(|held| held.into_inner());
        if state == State::Downloading {
            if samples.back().is_none_or(|last| now.duration_since(last.0) >= STEP) {
                samples.push_back((now, downloaded, written));
            }
            while samples.len() > 2 && now.duration_since(samples[1].0) >= WINDOW {
                samples.pop_front();
            }
            if let Some(first) = samples.front() {
                let time = now.duration_since(first.0).as_secs_f64();
                if time >= STEP.as_secs_f64() {
                    let rate = |now: u64, then: u64| (now.saturating_sub(then) as f64 / time) as u64;
                    download_rate = rate(downloaded, first.1);
                    write_rate = rate(written, first.2);
                }
            }
        } else {
            samples.clear();
        }
        let left = |done: u64, total: u64, rate: u64| {
            let left = total.saturating_sub(done);
            if left == 0 { Some(0) } else { left.checked_div(rate) }
        };
        let seconds_left = left(downloaded, download_total, download_rate)
            .zip(left(written, write_total, write_rate))
            .map(|(download, write)| download.max(write))
            .filter(|_| state == State::Downloading);
        Progress {
            state,
            downloaded,
            download_total,
            download_rate,
            written,
            write_total,
            write_rate,
            seconds_left,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_and_time_left_follow_the_counters() {
        let counters = Counters::new();
        let start = Instant::now();
        assert_eq!(counters.look_at(start).fraction(), 0.0);
        counters.download_total.store(1000, Ordering::Relaxed);
        counters.write_total.store(1000, Ordering::Relaxed);
        counters.set(State::Downloading);
        assert_eq!(counters.look_at(start).seconds_left, None);
        counters.downloaded.store(200, Ordering::Relaxed);
        counters.written.store(100, Ordering::Relaxed);
        let look = counters.look_at(start + Duration::from_secs(2));
        assert_eq!((look.download_rate, look.write_rate), (100, 50));
        assert_eq!(look.seconds_left, Some(18));
        assert_eq!(look.fraction(), 0.15);
        counters.set(State::Paused);
        assert_eq!(counters.look_at(start + Duration::from_secs(3)).download_rate, 0);
    }
}
