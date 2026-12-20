// SPDX-License-Identifier: GPL-3.0-or-later
//! The queue of games being installed and updated. One runs at a time, the
//! others wait for it.

use openbnet_core::install::Languages;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use openbnet_core::install::Unfinished;
use openbnet_core::ribbit::Region;
use openbnet_core::transport::HttpTransport;
use openbnet_install::{Job, Order, Progress, State};
use serde::{Deserialize, Serialize};

use crate::app::unix_now;
use crate::limits::{Limit, Paced};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Install,
    Update,
}

impl Kind {
    /// What the big button says meanwhile.
    pub fn doing(self) -> &'static str {
        match self {
            Kind::Install => t!("Installing"),
            Kind::Update => t!("Updating"),
        }
    }
}

/// An entry as the settings keep it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub product: String,
    pub root: PathBuf,
    pub locale: String,
    /// The languages an update changes the game to.
    #[serde(default)]
    pub languages: Option<Languages>,
    /// Tags of optional parts, and whether the user wants them.
    #[serde(default)]
    pub packs: Option<BTreeMap<String, bool>>,
    pub kind: Kind,
    #[serde(default)]
    pub downloaded: u64,
    #[serde(default)]
    pub download_total: u64,
    #[serde(default)]
    pub written: u64,
    #[serde(default)]
    pub write_total: u64,
    /// When openbnet last worked on it, in seconds since 1970.
    #[serde(default)]
    pub worked: u64,
    /// The build that is downloaded ahead of its release, if it is that.
    #[serde(default)]
    pub ahead: Option<String>,
    /// openbnet began it by itself, and goes on with it the next time.
    #[serde(default)]
    pub auto: bool,
    /// The user paused it, rather than the end of openbnet.
    #[serde(default)]
    pub stopped: bool,
}

impl Saved {
    pub fn new(product: &str, root: PathBuf, locale: String, kind: Kind) -> Saved {
        Saved {
            product: product.to_owned(),
            root,
            locale,
            languages: None,
            packs: None,
            kind,
            downloaded: 0,
            download_total: 0,
            written: 0,
            write_total: 0,
            worked: 0,
            ahead: None,
            auto: false,
            stopped: false,
        }
    }
}

/// What an entry does, for the view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Waits for another, or for a game to end.
    Queued,
    /// Not much to show yet.
    Preparing,
    Running,
    Paused,
    Failed(String),
}

impl Stage {
    /// Whether it goes on without the user.
    pub fn is_active(&self) -> bool {
        matches!(self, Stage::Queued | Stage::Preparing | Stage::Running)
    }
}

/// [`Job`], or what stands in for one in tests.
trait Work: Send {
    fn progress(&self) -> Progress;
    fn pause(&self);
}

impl Work for Job {
    fn progress(&self) -> Progress {
        Job::progress(self)
    }

    fn pause(&self) {
        Job::pause(self);
    }
}

/// A job under one of the user's limits.
struct Limited {
    job: Job,
    pace: Arc<Paced>,
}

impl Work for Limited {
    fn progress(&self) -> Progress {
        let mut progress = self.job.progress();
        let speed = self.pace.speed().filter(|_| progress.state == State::Downloading);
        if let Some(speed) = speed {
            progress.download_rate = speed;
            let left = progress.download_total.saturating_sub(progress.downloaded);
            progress.seconds_left = if left == 0 { Some(0) } else { left.checked_div(speed) };
        }
        progress
    }

    fn pause(&self) {
        // In this order: what is cut short then counts as stopped.
        self.job.pause();
        self.pace.stop();
    }
}

impl Drop for Limited {
    fn drop(&mut self) {
        self.pause();
    }
}

pub struct Entry {
    saved: Saved,
    /// The user wants it to go on.
    wanted: bool,
    error: Option<String>,
    /// The official client began it. openbnet has not touched it yet.
    foreign: bool,
    job: Option<Box<dyn Work>>,
    /// What the job does is not what is wanted any more: another follows.
    again: bool,
    /// The latest look at the job. Its sizes stay when a new job does not
    /// know them yet.
    pub progress: Progress,
}

impl Entry {
    fn new(saved: Saved, wanted: bool) -> Entry {
        let progress = Progress {
            state: State::Paused,
            downloaded: saved.downloaded,
            download_total: saved.download_total,
            download_rate: 0,
            written: saved.written,
            write_total: saved.write_total,
            write_rate: 0,
            seconds_left: None,
        };
        Entry { saved, wanted, error: None, foreign: false, job: None, again: false, progress }
    }

    pub fn product(&self) -> &str {
        &self.saved.product
    }

    pub fn root(&self) -> &Path {
        &self.saved.root
    }

    pub fn kind(&self) -> Kind {
        self.saved.kind
    }

    /// The languages this changes the game to, if it does.
    pub fn languages(&self) -> Option<&Languages> {
        self.saved.languages.as_ref()
    }

    /// Whether it is for a build that is not released yet. The game can be
    /// played and is the latest.
    pub fn is_ahead(&self) -> bool {
        self.saved.ahead.is_some()
    }

    /// Whether openbnet began it by itself.
    pub fn is_auto(&self) -> bool {
        self.saved.auto
    }

    /// What it is doing, for the view.
    pub fn doing(&self) -> &'static str {
        if self.is_ahead() { t!("Downloading pre-release content") } else { self.kind().doing() }
    }

    /// Whether the official client began it, and openbnet did nothing yet.
    pub fn is_foreign(&self) -> bool {
        self.foreign
    }

    pub fn stage(&self) -> Stage {
        if let Some(error) = &self.error {
            return Stage::Failed(error.clone());
        }
        match (self.wanted, &self.job) {
            // Also while its job is still coming to its end.
            (false, _) => Stage::Paused,
            (true, None) => Stage::Queued,
            (true, Some(_)) => match self.progress.state {
                State::Preparing => Stage::Preparing,
                State::Paused => Stage::Queued,
                _ => Stage::Running,
            },
        }
    }

    /// Whole percents, of which there are 100 only at the end.
    pub fn percent(&self) -> u32 {
        (self.progress.fraction() * 100.0) as u32
    }

    fn look(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        self.saved.worked = if cfg!(test) { 60 } else { unix_now() };
        let mut next = job.progress();
        let known = next.download_total > 0 || next.write_total > 0;
        if !known && next.state != State::Done {
            next.downloaded = self.progress.downloaded;
            next.download_total = self.progress.download_total;
            next.written = self.progress.written;
            next.write_total = self.progress.write_total;
        }
        self.progress = next;
    }

    fn go_on(&mut self) {
        self.wanted = true;
        self.error = None;
        self.foreign = false;
        // The user's from now on: it keeps to no hours.
        self.saved.auto = false;
        self.saved.stopped = false;
    }

    /// Stops its job for now. It goes on by itself.
    fn hold(&self) {
        if let Some(job) = &self.job {
            job.pause();
        }
    }

    fn pause(&mut self) {
        self.wanted = false;
        self.saved.auto = false;
        if let Some(job) = &self.job {
            job.pause();
        }
    }

    /// Pauses it for the user, until they go on with it.
    fn stop(&mut self) {
        self.pause();
        self.saved.stopped = true;
    }
}

/// What a look at the queue found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The game is there. Its entry is gone.
    Done(Saved),
    Failed { product: String, error: String },
}

#[derive(Default)]
pub struct Downloads {
    entries: Vec<Entry>,
    /// For installs and updates, and for what comes ahead of its release.
    limit: Arc<Limit>,
    ahead_limit: Arc<Limit>,
    #[cfg(test)]
    pub fakes: Vec<(Order, tests::Fake)>,
}

impl Downloads {
    /// Those that the last run left. They wait for the user.
    pub fn restore(saved: &[Saved]) -> Downloads {
        Downloads {
            entries: saved.iter().map(|saved| Entry::new(saved.clone(), false)).collect(),
            ..Downloads::default()
        }
    }

    /// How fast games may be downloaded, in bytes a second.
    pub fn limit(&self, updates: Option<u64>, ahead: Option<u64>) {
        self.limit.set(updates);
        self.ahead_limit.set(ahead);
    }

    pub fn saved(&self) -> Vec<Saved> {
        let own = self.entries.iter().filter(|entry| !entry.foreign);
        let entries = own.map(|entry| Saved {
            downloaded: entry.progress.downloaded,
            download_total: entry.progress.download_total,
            written: entry.progress.written,
            write_total: entry.progress.write_total,
            ..entry.saved.clone()
        });
        entries.collect()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, product: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.saved.product == product)
    }

    fn get_mut(&mut self, product: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.saved.product == product)
    }

    /// Whether something needs looking at from time to time.
    pub fn is_busy(&self) -> bool {
        self.entries.iter().any(|entry| entry.job.is_some() || entry.wanted)
    }

    /// Whether a job is at work, and not only told to stop.
    pub fn is_loading(&self) -> bool {
        self.entries.iter().any(|entry| entry.job.is_some() && entry.wanted)
    }

    /// The product that is being changed in `root`, if any.
    pub fn at_work_in(&self, root: &Path) -> Option<&str> {
        let busy = |entry: &&Entry| entry.job.is_some() && entry.saved.root == root;
        self.entries.iter().find(busy).map(|entry| entry.saved.product.as_str())
    }

    /// Whether what is being done in `root` can make way for a game: the
    /// game's own files are not touched by it.
    pub fn may_make_way(&self, root: &Path) -> bool {
        let busy = |entry: &&Entry| entry.job.is_some() && entry.saved.root == root;
        self.entries.iter().filter(busy).all(Entry::is_ahead)
    }

    /// Stops what is at work in `root`, or everywhere, for as long as that
    /// is in use.
    pub fn hold(&self, root: Option<&Path>) {
        let there = |entry: &&Entry| root.is_none_or(|root| entry.saved.root == root);
        self.entries.iter().filter(there).for_each(Entry::hold);
    }

    /// Stops those that openbnet began by itself, outside their hours.
    pub fn hold_auto(&self) {
        self.entries.iter().filter(|entry| entry.saved.auto).for_each(Entry::hold);
    }

    /// Stops all before openbnet ends or the user signs out. Those that
    /// openbnet began by itself go on after [`Downloads::wake`].
    pub fn rest(&mut self) {
        for entry in &mut self.entries {
            let auto = entry.saved.auto && entry.wanted;
            entry.pause();
            entry.saved.auto = auto;
        }
    }

    /// Goes on with those that only stopped because openbnet ended. Returns
    /// whether there were any.
    pub fn take_up(&mut self) -> bool {
        let left = |entry: &&mut Entry| {
            entry.stage() == Stage::Paused && !entry.saved.stopped && !entry.foreign
        };
        let mut any = false;
        for entry in self.entries.iter_mut().filter(left) {
            entry.wanted = true;
            any = true;
        }
        any
    }

    pub fn wake(&mut self) {
        for entry in self.entries.iter_mut().filter(|entry| entry.saved.auto) {
            entry.wanted = true;
        }
    }

    /// Puts one at the end of the queue. One that is there goes on.
    pub fn add(&mut self, saved: Saved) {
        if let Some(entry) = self.get_mut(&saved.product) {
            let auto = saved.auto;
            entry.go_on();
            entry.saved.auto = auto;
            // Released meanwhile: the update finds what came ahead of it.
            if entry.is_ahead() && saved.ahead.is_none() {
                entry.again = entry.job.is_some();
                entry.hold();
                entry.saved = saved;
            }
            return;
        }
        self.entries.push(Entry::new(saved, true));
    }

    /// Takes over what the official client has left, as far as it got. `None`
    /// if nothing is left.
    pub fn found(&mut self, saved: Saved, unfinished: Option<Unfinished>) {
        let index = self.entries.iter().position(|entry| entry.saved.product == saved.product);
        let Some(Unfinished { done, total, at, .. }) = unfinished else {
            if let Some(index) = index.filter(|index| self.entries[*index].foreign) {
                self.entries.remove(index);
            }
            return;
        };
        let saved = Saved { downloaded: done, download_total: total, ..saved };
        let entry = || Entry { foreign: true, ..Entry::new(saved, false) };
        match index {
            None => self.entries.push(entry()),
            // Whoever worked on it last knows how far it is.
            Some(index) => {
                let known = &self.entries[index];
                let at = at.duration_since(UNIX_EPOCH).map_or(0, |at| at.as_secs());
                let is_idle = known.job.is_none() && !known.wanted;
                if known.foreign || is_idle && at > known.saved.worked {
                    self.entries[index] = entry();
                }
            }
        }
    }

    /// Whether some are the official client's, which may go on with them.
    pub fn has_foreign(&self) -> bool {
        self.entries.iter().any(|entry| entry.foreign)
    }

    /// Goes on with one before all others: the one running waits for it.
    pub fn resume(&mut self, product: &str) {
        let Some(index) = self.entries.iter().position(|entry| entry.saved.product == product)
        else {
            return;
        };
        let mut entry = self.entries.remove(index);
        entry.go_on();
        for other in &self.entries {
            if let Some(job) = &other.job {
                job.pause();
            }
        }
        self.entries.insert(0, entry);
    }

    /// The place of the one before `product` among those that go on without
    /// the user, if `product` waits for its turn.
    fn one_before(&self, product: &str) -> Option<(usize, usize)> {
        let index = self.entries.iter().position(|entry| entry.saved.product == product)?;
        let waits = self.entries[index].stage() == Stage::Queued;
        let before = self.entries[..index].iter().rposition(|entry| entry.stage().is_active());
        before.filter(|_| waits).map(|before| (before, index))
    }

    pub fn can_move_up(&self, product: &str) -> bool {
        self.one_before(product).is_some()
    }

    /// Moves a waiting one before the one above it. If that is the one at
    /// work, it makes way and waits, unless the folder of the other is in use.
    pub fn move_up(&mut self, product: &str, is_free: impl Fn(&Path) -> bool) {
        let Some((before, index)) = self.one_before(product) else {
            return;
        };
        self.entries.swap(before, index);
        if is_free(&self.entries[before].saved.root)
            && let Some(job) = &self.entries[index].job
        {
            job.pause();
        }
    }

    pub fn pause(&mut self, product: &str) {
        if let Some(entry) = self.get_mut(product) {
            entry.stop();
        }
    }

    pub fn pause_all(&mut self) {
        self.entries.iter_mut().for_each(Entry::stop);
    }

    pub fn start_all(&mut self) {
        for entry in &mut self.entries {
            entry.go_on();
        }
    }

    /// Takes one out of the queue. Its files stay.
    pub fn cancel(&mut self, product: &str) -> Option<Saved> {
        let index = self.entries.iter().position(|entry| entry.saved.product == product)?;
        // Dropping a job stops it.
        Some(self.entries.remove(index).saved)
    }

    /// Takes out paused updates that something else has done meanwhile.
    /// Returns whether there were any.
    pub fn forget(&mut self, needless: impl Fn(&str) -> bool) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| {
            entry.saved.kind == Kind::Install
                || entry.saved.languages.is_some()
                || entry.saved.packs.is_some()
                || entry.is_ahead()
                || entry.job.is_some()
                || !needless(&entry.saved.product)
        });
        self.entries.len() != before
    }

    /// Looks at the jobs, and starts the next when none is left. `may_run`
    /// says whether nothing uses its folder, and whether it is time for it.
    pub fn turn(
        &mut self,
        region: Region,
        transport: &HttpTransport,
        may_run: impl Fn(&Entry) -> bool,
    ) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        self.entries.retain_mut(|entry| {
            entry.look();
            if entry.job.is_none() || !entry.progress.state.is_over() {
                return true;
            }
            entry.job = None;
            if std::mem::take(&mut entry.again) {
                return true;
            }
            match &entry.progress.state {
                State::Done => {
                    outcomes.push(Outcome::Done(entry.saved.clone()));
                    false
                }
                State::Failed(error) => {
                    let (product, error) = (entry.saved.product.clone(), error.clone());
                    entry.wanted = false;
                    entry.error = Some(error.clone());
                    outcomes.push(Outcome::Failed { product, error });
                    true
                }
                // Made way for another, unless the user paused it.
                _ => true,
            }
        });
        if self.entries.iter().all(|entry| entry.job.is_none()) {
            let next = |entry: &Entry| entry.wanted && may_run(entry);
            if let Some(index) = self.entries.iter().position(next) {
                let saved = &self.entries[index].saved;
                let limit = if saved.ahead.is_some() { &self.ahead_limit } else { &self.limit };
                let limit = limit.clone();
                let order = Order {
                    product: saved.product.clone(),
                    region,
                    root: saved.root.clone(),
                    locale: saved.locale.clone(),
                    languages: saved.languages.clone(),
                    packs: saved.packs.clone(),
                    ahead: saved.ahead.is_some(),
                };
                let job = self.begin(order, transport, limit);
                self.entries[index].job = Some(job);
                self.entries[index].look();
            }
        }
        outcomes
    }

    #[cfg(not(test))]
    fn begin(&mut self, order: Order, transport: &HttpTransport, limit: Arc<Limit>) -> Box<dyn Work> {
        let pace = Arc::new(Paced::new(limit));
        let job = Job::start(order, Arc::new(transport.paced(pace.clone())));
        Box::new(Limited { job, pace })
    }

    #[cfg(test)]
    fn begin(&mut self, order: Order, _: &HttpTransport, _: Arc<Limit>) -> Box<dyn Work> {
        let fake = tests::Fake::default();
        self.fakes.push((order, fake.clone()));
        Box::new(fake)
    }
}

/// `191.38 MB`, as drives are sold.
pub fn size(bytes: u64) -> String {
    const UNITS: [(&str, f64); 4] = [("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("KB", 1e3)];
    let value = bytes as f64;
    match UNITS.iter().find(|(_, unit)| value >= *unit) {
        Some((name, unit)) => format!("{:.2} {name}", value / unit),
        None => format!("{bytes} B"),
    }
}

pub fn amount(done: u64, total: u64) -> String {
    format!("{} / {}", size(done), size(total))
}

pub fn speed(rate: u64) -> String {
    format!("{}/s", size(rate))
}

pub fn time_left(seconds: u64) -> String {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => t!("Less than a minute left").to_owned(),
        (0, minutes) => t!("{minutes}m left", minutes = minutes),
        (hours @ 1..24, minutes) => t!("{hours}h {minutes}m left", hours = hours, minutes = minutes),
        (hours, _) => t!("{days}d {hours}h left", days = hours / 24, hours = hours % 24),
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::Mutex;

    use super::*;

    /// A job that does what the test says.
    #[derive(Clone)]
    pub struct Fake(Arc<Mutex<(Progress, bool)>>);

    impl Default for Fake {
        fn default() -> Fake {
            let entry = Entry::new(saved("", Kind::Install), false);
            let progress = Progress { state: State::Preparing, ..entry.progress };
            Fake(Arc::new(Mutex::new((progress, false))))
        }
    }

    impl Fake {
        pub fn set(&self, progress: Progress) {
            self.0.lock().unwrap().0 = progress;
        }

        pub fn state(&self, state: State) {
            self.0.lock().unwrap().0.state = state;
        }

        pub fn is_told_to_stop(&self) -> bool {
            self.0.lock().unwrap().1
        }
    }

    impl Work for Fake {
        fn progress(&self) -> Progress {
            self.0.lock().unwrap().0.clone()
        }

        fn pause(&self) {
            self.0.lock().unwrap().1 = true;
        }
    }

    pub fn saved(product: &str, kind: Kind) -> Saved {
        Saved::new(product, format!("/games/{product}").into(), "enUS".to_owned(), kind)
    }

    /// A quarter of 40 GB.
    pub fn loading() -> Progress {
        Progress {
            state: State::Downloading,
            downloaded: 5_000_000_000,
            download_total: 20_000_000_000,
            download_rate: 62_930_000,
            written: 5_000_000_000,
            write_total: 20_000_000_000,
            write_rate: 70_000_000,
            seconds_left: Some(87 * 60),
        }
    }

    fn turn(queue: &mut Downloads) -> Vec<Outcome> {
        queue.turn(Region::Us, &HttpTransport::new(), |_| true)
    }

    fn stages(queue: &Downloads) -> Vec<(&str, Stage)> {
        queue.entries.iter().map(|entry| (entry.product(), entry.stage())).collect()
    }

    #[test]
    fn what_comes_ahead_gives_way_to_the_update() {
        let mut queue = Downloads::default();
        let root = PathBuf::from("/games/a");
        let ahead = Saved { ahead: Some("ab".to_owned()), auto: true, ..saved("a", Kind::Update) };
        queue.add(ahead);
        turn(&mut queue);
        let job = queue.fakes[0].1.clone();
        assert!(queue.fakes[0].0.ahead && queue.may_make_way(&root));
        assert!(!queue.forget(|_| true), "the game is the latest all the while");
        queue.add(saved("a", Kind::Update));
        assert!(job.is_told_to_stop());
        // It may come to its end all the same, which is not the update's.
        job.state(State::Done);
        assert_eq!(turn(&mut queue), []);
        assert_eq!(queue.fakes.len(), 2);
        assert!(!queue.fakes[1].0.ahead && !queue.may_make_way(&root));
        queue.fakes[1].1.state(State::Done);
        assert_eq!(turn(&mut queue), [Outcome::Done(Saved { worked: 60, ..saved("a", Kind::Update) })]);
    }

    #[test]
    fn what_openbnet_began_goes_on_the_next_time() {
        let mut queue = Downloads::default();
        for product in ["a", "b", "c"] {
            queue.add(Saved { auto: product != "c", ..saved(product, Kind::Update) });
        }
        turn(&mut queue);
        queue.pause("b");
        queue.rest();
        assert!(queue.fakes[0].1.is_told_to_stop() && !queue.is_loading());
        let mut queue = Downloads::restore(&queue.saved());
        assert!(!queue.is_busy());
        queue.wake();
        let active = |queue: &Downloads| -> Vec<bool> {
            queue.entries.iter().map(|entry| entry.stage().is_active()).collect()
        };
        assert_eq!(active(&queue), [true, false, false]);
        // Held, it waits without being the user's to start.
        turn(&mut queue);
        queue.hold_auto();
        let job = queue.fakes[0].1.clone();
        assert!(job.is_told_to_stop());
        job.state(State::Paused);
        let none = queue.turn(Region::Us, &HttpTransport::new(), |entry| !entry.is_auto());
        assert!(none.is_empty() && queue.fakes.len() == 1);
        assert_eq!(queue.entries[0].stage(), Stage::Queued);
        // Until they say so.
        queue.resume("a");
        assert!(!queue.entries[0].is_auto());
    }

    #[test]
    fn one_runs_at_a_time() {
        let mut queue = Downloads::default();
        queue.add(saved("a", Kind::Update));
        queue.add(saved("b", Kind::Install));
        queue.add(saved("a", Kind::Update));
        assert!(turn(&mut queue).is_empty());
        assert_eq!(stages(&queue), [("a", Stage::Preparing), ("b", Stage::Queued)]);
        queue.fakes[0].1.set(loading());
        turn(&mut queue);
        assert_eq!((queue.entries[0].stage(), queue.entries[0].percent()), (Stage::Running, 25));
        assert_eq!(queue.fakes.len(), 1);
        queue.fakes[0].1.state(State::Done);
        let done = Saved { worked: 60, ..saved("a", Kind::Update) };
        assert_eq!(turn(&mut queue), [Outcome::Done(done)]);
        assert_eq!(stages(&queue), [("b", Stage::Preparing)]);
        queue.fakes[1].1.state(State::Failed("no space".to_owned()));
        let failed = Outcome::Failed { product: "b".to_owned(), error: "no space".to_owned() };
        assert_eq!(turn(&mut queue), [failed]);
        assert_eq!(stages(&queue), [("b", Stage::Failed("no space".to_owned()))]);
        assert!(!queue.is_busy());
        // Only told once, and started again only by the user.
        assert!(turn(&mut queue).is_empty());
        queue.start_all();
        turn(&mut queue);
        assert_eq!(stages(&queue), [("b", Stage::Preparing)]);
    }

    #[test]
    fn going_on_with_one_puts_it_before_the_others() {
        let mut queue = Downloads::default();
        for product in ["a", "b"] {
            queue.add(saved(product, Kind::Update));
        }
        turn(&mut queue);
        queue.pause("b");
        assert_eq!(stages(&queue), [("a", Stage::Preparing), ("b", Stage::Paused)]);
        queue.resume("b");
        let first = queue.fakes[0].1.clone();
        assert!(first.is_told_to_stop());
        // It has to end before the next can begin.
        turn(&mut queue);
        assert_eq!(queue.fakes.len(), 1);
        first.state(State::Paused);
        turn(&mut queue);
        assert_eq!(stages(&queue), [("b", Stage::Preparing), ("a", Stage::Queued)]);
        queue.fakes[1].1.state(State::Done);
        turn(&mut queue);
        assert_eq!(stages(&queue), [("a", Stage::Preparing)]);
    }

    #[test]
    fn those_waiting_move_up_and_take_the_first_s_place() {
        let mut queue = Downloads::default();
        for product in ["a", "b", "c", "d"] {
            queue.add(saved(product, Kind::Update));
        }
        turn(&mut queue);
        queue.pause("c");
        let first = queue.fakes[0].1.clone();
        // Past the paused one, which is in another list.
        assert!(!queue.can_move_up("a") && !queue.can_move_up("c") && queue.can_move_up("d"));
        queue.move_up("d", |_| true);
        let order = |queue: &Downloads| {
            let active = queue.entries.iter().filter(|entry| entry.stage().is_active());
            active.map(|entry| entry.product().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(order(&queue), ["a", "d", "b"]);
        turn(&mut queue);
        assert!(!first.is_told_to_stop() && queue.fakes.len() == 1);

        queue.move_up("d", |_| true);
        assert!(first.is_told_to_stop());
        assert_eq!(order(&queue), ["d", "a", "b"]);
        first.state(State::Paused);
        turn(&mut queue);
        assert_eq!(queue.fakes[1].0.product, "d");
        assert_eq!(queue.get("a").unwrap().stage(), Stage::Queued);
        // Nothing stops for one that cannot start.
        queue.move_up("a", |_| false);
        assert!(!queue.fakes[1].1.is_told_to_stop());
        assert_eq!(order(&queue), ["a", "d", "b"]);
    }

    #[test]
    fn a_pause_keeps_the_place_and_the_numbers() {
        let mut queue = Downloads::default();
        queue.add(saved("a", Kind::Update));
        turn(&mut queue);
        queue.fakes[0].1.set(loading());
        turn(&mut queue);
        queue.pause_all();
        assert_eq!(stages(&queue), [("a", Stage::Paused)]);
        assert!(queue.is_busy() && !queue.is_loading());
        // Going on while the job is still ending waits for that.
        queue.resume("a");
        turn(&mut queue);
        assert_eq!(queue.fakes.len(), 1);
        queue.fakes[0].1.state(State::Paused);
        turn(&mut queue);
        assert_eq!(queue.fakes.len(), 2);
        assert_eq!((queue.entries[0].stage(), queue.entries[0].percent()), (Stage::Preparing, 25));

        // After a restart.
        let json = serde_json::to_string(&queue.saved()).unwrap();
        let mut queue = Downloads::restore(&serde_json::from_str::<Vec<Saved>>(&json).unwrap());
        assert_eq!((queue.entries[0].stage(), queue.entries[0].percent()), (Stage::Paused, 25));
        turn(&mut queue);
        assert!(queue.fakes.is_empty());
    }

    #[test]
    fn folders_in_use_are_left_alone() {
        let mut queue = Downloads::default();
        queue.add(saved("a", Kind::Update));
        queue.add(saved("b", Kind::Update));
        let a = PathBuf::from("/games/a");
        queue.turn(Region::Us, &HttpTransport::new(), |entry| entry.root() != a);
        assert_eq!(stages(&queue), [("a", Stage::Queued), ("b", Stage::Preparing)]);
        assert_eq!(queue.at_work_in(Path::new("/games/b")), Some("b"));
        assert_eq!(queue.at_work_in(&a), None);
    }

    #[test]
    fn needless_updates_go_and_installs_stay() {
        let mut queue = Downloads::restore(&[saved("a", Kind::Update), saved("b", Kind::Install)]);
        assert!(queue.forget(|_| true));
        assert_eq!(stages(&queue), [("b", Stage::Paused)]);
        assert_eq!(queue.cancel("b"), Some(saved("b", Kind::Install)));
        assert_eq!(queue.cancel("b"), None);
    }

    #[test]
    fn numbers_read_like_those_of_the_official_client() {
        assert_eq!(amount(191_380_000, 47_024_408_761), "191.38 MB / 47.02 GB");
        assert_eq!(speed(8_980_000), "8.98 MB/s");
        assert_eq!((size(0), size(999)), ("0 B".to_owned(), "999 B".to_owned()));
        assert_eq!(time_left(87 * 60 + 5), "1h 27m left");
        assert_eq!(time_left(21 * 60), "21m left");
        assert_eq!(time_left(59), "Less than a minute left");
        assert_eq!(time_left(50 * 3600), "2d 2h left");
    }

    #[test]
    fn what_the_official_client_left_is_not_kept_until_it_goes_on() {
        let at = |seconds| UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        let left = |done| Some(Unfinished {
            playable: true,
            done,
            total: 100,
            available: 40,
            optimal: 60,
            at: at(50),
        });
        let mut queue = Downloads::default();
        queue.found(saved("a", Kind::Update), left(60));
        queue.found(saved("a", Kind::Update), left(68));
        assert_eq!(stages(&queue), [("a", Stage::Paused)]);
        assert_eq!(queue.entries[0].percent(), 68);
        assert!(queue.has_foreign() && queue.saved().is_empty());
        queue.found(saved("a", Kind::Update), None);
        assert!(queue.entries.is_empty());

        queue.found(saved("a", Kind::Update), left(70));
        queue.resume("a");
        assert!(!queue.has_foreign());
        assert_eq!(queue.saved()[0].downloaded, 70);
        // An older record does not change the work of openbnet.
        turn(&mut queue);
        queue.fakes[0].1.set(Progress { state: State::Paused, ..loading() });
        queue.pause("a");
        turn(&mut queue);
        queue.found(saved("a", Kind::Update), left(80));
        queue.found(saved("a", Kind::Update), None);
        assert_eq!(queue.entries[0].percent(), 25);
        // The official client went on after that.
        let newer = Unfinished { at: at(70), ..left(90).unwrap() };
        queue.found(saved("a", Kind::Update), Some(newer));
        assert_eq!(queue.entries[0].percent(), 90);
    }
}
