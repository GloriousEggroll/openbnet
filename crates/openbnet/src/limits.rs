// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Downloads › Download Limits: how fast games may be downloaded.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use openbnet_core::transport::Pace;

/// What each of several connections should have at least. A slow download
/// uses fewer, so that little is lost when it is paused: a request whose
/// answer has not come completely starts anew.
const SHARE: u64 = 512 << 10;
/// Speeds are the average of this time.
const WINDOW: Duration = Duration::from_secs(8);
/// The longest sleep in one go: limits change, and downloads are paused.
const NAP: Duration = Duration::from_millis(100);
/// How long the answers on their way have after a pause. What is not complete
/// then is dropped: on a slow line the rest would take a minute.
const REST: Duration = Duration::from_secs(2);

/// A limit that all connections share. It can change at any time.
#[derive(Default)]
pub struct Limit {
    /// Bytes a second; 0 is without a limit.
    rate: AtomicU64,
    /// When the next bytes may come.
    next: Mutex<Option<Instant>>,
    busy: Mutex<u64>,
    left: Condvar,
}

impl Limit {
    pub fn set(&self, rate: Option<u64>) {
        let rate = rate.unwrap_or(0);
        if self.rate.swap(rate, Ordering::Relaxed) != rate {
            *lock(&self.next) = None;
            self.left.notify_all();
        }
    }

    pub fn get(&self) -> Option<u64> {
        Some(self.rate.load(Ordering::Relaxed)).filter(|rate| *rate > 0)
    }

    /// When `bytes` that have just come are paid for.
    fn book(&self, bytes: usize, now: Instant) -> Option<Instant> {
        let rate = self.get()?;
        let mut next = lock(&self.next);
        let time = Duration::from_secs_f64(bytes as f64 / rate as f64);
        let until = next.filter(|next| *next > now).unwrap_or(now) + time;
        *next = Some(until);
        Some(until)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|held| held.into_inner())
}

/// One download under a [`Limit`].
pub struct Paced {
    limit: Arc<Limit>,
    stopped: OnceLock<Instant>,
    received: AtomicU64,
    samples: Mutex<VecDeque<(Instant, u64)>>,
}

impl Paced {
    pub fn new(limit: Arc<Limit>) -> Paced {
        Paced {
            limit,
            stopped: OnceLock::new(),
            received: AtomicU64::new(0),
            samples: Mutex::default(),
        }
    }

    pub fn stop(&self) {
        self.stop_at(Instant::now());
        self.limit.left.notify_all();
    }

    fn is_stopped(&self) -> bool {
        self.stopped.get().is_some()
    }

    fn stop_at(&self, now: Instant) {
        // Only the first counts.
        let _ = self.stopped.set(now);
    }

    /// Bytes a second as they come, while there is a limit. A job counts
    /// whole requests, of which a slow download ends one now and then.
    pub fn speed(&self) -> Option<u64> {
        self.speed_at(Instant::now())
    }

    fn speed_at(&self, now: Instant) -> Option<u64> {
        let mut samples = lock(&self.samples);
        samples.push_back((now, self.received.load(Ordering::Relaxed)));
        while samples.len() > 2 && now.duration_since(samples[1].0) >= WINDOW {
            samples.pop_front();
        }
        self.limit.get()?;
        let (then, before) = *samples.front()?;
        let time = now.duration_since(then).as_secs_f64();
        let bytes = self.received.load(Ordering::Relaxed) - before;
        Some(if time > 0.2 { (bytes as f64 / time) as u64 } else { 0 })
    }
}

impl Pace for Paced {
    fn begin(&self) {
        let mut busy = lock(&self.limit.busy);
        while !self.is_stopped()
            && self.limit.get().is_some_and(|rate| *busy >= (rate / SHARE).max(1))
        {
            let wait = self.limit.left.wait_timeout(busy, NAP);
            busy = wait.unwrap_or_else(|held| held.into_inner()).0;
        }
        *busy += 1;
    }

    fn end(&self) {
        *lock(&self.limit.busy) -= 1;
        self.limit.left.notify_one();
    }

    fn take(&self, bytes: usize) -> bool {
        self.received.fetch_add(bytes as u64, Ordering::Relaxed);
        let rate = self.limit.get();
        let Some(until) = self.limit.book(bytes, Instant::now()) else {
            // Without a limit the rest may soon be there, and can be kept.
            return self.stopped.get().is_none_or(|since| since.elapsed() < REST);
        };
        while self.limit.get() == rate {
            if self.is_stopped() {
                return false;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(NAP));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_booked_one_after_the_other() {
        let limit = Limit::default();
        let now = Instant::now();
        assert_eq!(limit.book(1000, now), None);
        limit.set(Some(1000));
        assert_eq!(limit.book(500, now), Some(now + Duration::from_millis(500)));
        assert_eq!(limit.book(500, now), Some(now + Duration::from_secs(1)));
        // Time that was not used is gone.
        let later = now + Duration::from_secs(60);
        assert_eq!(limit.book(1000, later), Some(later + Duration::from_secs(1)));
        limit.set(Some(2000));
        assert_eq!(limit.book(1000, now), Some(now + Duration::from_millis(500)));
    }

    #[test]
    fn a_limit_holds_for_all_connections_together() {
        let limit = Arc::new(Limit::default());
        limit.set(Some(1 << 20));
        let paced = Paced::new(limit.clone());
        let start = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    paced.begin();
                    (0..4).for_each(|_| assert!(paced.take(16 << 10)));
                    paced.end();
                });
            }
        });
        // 256 KiB at 1 MiB a second.
        assert!(start.elapsed() >= Duration::from_millis(230), "{:?}", start.elapsed());
        assert_eq!(*lock(&limit.busy), 0);
    }

    #[test]
    fn a_paused_download_does_not_wait() {
        let limit = Arc::new(Limit::default());
        limit.set(Some(1));
        let paced = Paced::new(limit.clone());
        paced.stop();
        assert!(!paced.take(1 << 20));
        paced.begin();
        paced.begin();
        limit.set(None);
        assert!(paced.take(1 << 20), "what comes fast may as well come");
        let paced = Paced::new(limit);
        paced.stop_at(Instant::now() - REST);
        paced.stop();
        assert!(!paced.take(1), "but it is not waited for");
    }

    #[test]
    fn speed_is_what_came_lately() {
        let limit = Arc::new(Limit::default());
        let paced = Paced::new(limit.clone());
        let start = Instant::now();
        assert_eq!(paced.speed_at(start), None);
        limit.set(Some(1 << 40));
        paced.take(3000);
        assert_eq!(paced.speed_at(start + Duration::from_secs(3)), Some(1000));
        assert_eq!(paced.speed_at(start + Duration::from_secs(60)), Some(0));
    }

    /// A part of a game from the public content servers, at 1 MB/s.
    #[test]
    #[ignore = "needs network"]
    fn the_real_servers_bear_a_limit() {
        use openbnet_core::ribbit::{Region, Ribbit};
        use openbnet_core::transport::{HttpTransport, Transport};
        let plain = HttpTransport::new();
        let ribbit = Ribbit::new(plain.clone(), Region::Us);
        let (version, cdn) = (ribbit.version("fenris").unwrap(), ribbit.cdn("fenris").unwrap());
        let url = |kind: &str, hash: &str| {
            let (a, b) = (&hash[..2], &hash[2..4]);
            format!("http://{}/{}/{kind}/{a}/{b}/{hash}", cdn.hosts[0], cdn.path)
        };
        let config = plain.get(&url("config", &version.cdn_config), 1 << 24).unwrap();
        let config = String::from_utf8(config).unwrap();
        let archives = config.lines().find_map(|line| line.strip_prefix("archives = ")).unwrap();
        let archive = url("data", archives.split(' ').next().unwrap());

        let limit = Arc::new(Limit::default());
        limit.set(Some(1_000_000));
        let paced = Arc::new(Paced::new(limit.clone()));
        let slow = plain.paced(paced.clone());
        let start = Instant::now();
        assert_eq!(slow.get_range(&archive, 0, 5_000_000).unwrap().len(), 5_000_000);
        let time = start.elapsed().as_secs_f64();
        println!("5 MB in {time:.2} s");
        assert!((4.9..6.5).contains(&time));
        limit.set(Some(10_000));
        let stop = paced.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            stop.stop();
        });
        let start = Instant::now();
        assert!(slow.get_range(&archive, 0, 5_000_000).is_err());
        assert!(start.elapsed() < Duration::from_secs(3), "a pause does not wait for it");
    }

    /// Downloads a little over a gigabyte of `OPENBNET_PRODUCT` into
    /// `OPENBNET_FOLDER`, in two runs; `OPENBNET_BYTES` is for each.
    #[test]
    #[ignore = "downloads from the publisher"]
    fn a_game_of_huge_files_is_paused_and_goes_on() {
        use openbnet_core::{ribbit::Region, transport::HttpTransport};
        use openbnet_install::{Job, Order, State};
        let order = Order {
            product: std::env::var("OPENBNET_PRODUCT").unwrap(),
            region: Region::Us,
            root: std::env::var_os("OPENBNET_FOLDER").unwrap().into(),
            locale: "enUS".into(),
            languages: None,
            packs: None,
            ahead: false,
        };
        let memory = || {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            status.lines().find(|line| line.starts_with("VmHWM")).unwrap().to_owned()
        };
        let step = std::env::var("OPENBNET_BYTES").map_or(700_000_000, |bytes| bytes.parse().unwrap());
        let transport = HttpTransport::new();
        for run in 1..=2u64 {
            let pace = Arc::new(Paced::new(Arc::default()));
            let start = Instant::now();
            let job = Job::start(order.clone(), Arc::new(transport.paced(pace.clone())));
            let mut first = None;
            let reached = loop {
                std::thread::sleep(Duration::from_millis(50));
                let now = job.progress();
                assert!(!now.state.is_over(), "{:?}", now.state);
                if now.state == State::Downloading {
                    let begun = first.get_or_insert_with(|| (start.elapsed(), now.downloaded));
                    if now.downloaded > step * run {
                        println!("run {run}: began at {begun:?}, {} after {:?}", now.downloaded, start.elapsed());
                        break now.downloaded;
                    }
                }
                assert!(start.elapsed() < Duration::from_secs(280), "{now:?}");
            };
            let start = Instant::now();
            job.pause();
            pace.stop();
            while !job.progress().state.is_over() {
                std::thread::sleep(Duration::from_millis(10));
            }
            println!("   {:?} after {:?}, {} more, {}", job.progress().state, start.elapsed(),
                job.progress().downloaded - reached, memory());
            println!("   received {}", pace.received.load(Ordering::Relaxed));
            assert_eq!(job.progress().state, State::Paused);
        }
    }
}
