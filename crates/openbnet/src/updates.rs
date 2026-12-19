// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether installed games are out of date, and when and in which order to
//! ask the version service about them.

use std::collections::VecDeque;

use openbnet_core::ribbit::Region;

use crate::model::{Installed, Live};

/// How often the live versions of installed games are looked up, in seconds.
pub const CHECK_EVERY: u64 = 30 * 60;

/// How often the session is used so it does not lapse, in seconds. The site
/// renews a session only within about half an hour.
pub const KEEP_ALIVE_EVERY: u64 = 10 * 60;

/// Whether something last done at `last` is due again. Times are in seconds
/// of the wall clock, which unlike a timer goes on while the computer
/// sleeps; a clock that was set back makes everything due.
pub fn due(last: Option<u64>, now: u64, every: u64) -> bool {
    last.is_none_or(|last| now < last || now - last >= every)
}

/// The numbers of a version such as `1.23.8.9571-ptr`; `None` if it does not
/// look like one.
fn numbers(version: &str) -> Option<Vec<u64>> {
    version
        .trim()
        .split('.')
        .map(|part| {
            let digits = part.find(|c: char| !c.is_ascii_digit()).unwrap_or(part.len());
            part[..digits].parse().ok()
        })
        .collect()
}

/// Whether the live build is newer than the installed one. A live build that
/// is older is no update: regions get a new build at different times.
fn is_newer(live: &str, installed: &str) -> bool {
    match (numbers(live), numbers(installed)) {
        (Some(live), Some(installed)) => live > installed,
        _ => live.trim() != installed.trim(),
    }
}

pub fn update_available(installed: Option<&Installed>, live: Option<&Live>) -> bool {
    match (installed, live) {
        (Some(Installed::Present { version, .. }), Some(Live::Ready(live))) => {
            is_newer(live, version)
        }
        _ => false,
    }
}

/// A product and the region to look it up in.
pub type Lookup = (String, Region);

/// Most lookups at the same time.
const PARALLEL: usize = 2;

/// Lookups that wait and those that run.
#[derive(Debug, Default)]
pub struct Queue {
    waiting: VecDeque<Lookup>,
    running: Vec<Lookup>,
}

impl Queue {
    /// Adds a lookup unless it is on its way already. An `urgent` one, for
    /// the game on screen, goes first.
    pub fn add(&mut self, lookup: Lookup, urgent: bool) {
        if self.running.contains(&lookup) {
            return;
        }
        if urgent {
            self.waiting.retain(|waiting| *waiting != lookup);
            self.waiting.push_front(lookup);
        } else if !self.waiting.contains(&lookup) {
            self.waiting.push_back(lookup);
        }
    }

    /// The lookups to start now.
    pub fn start(&mut self) -> Vec<Lookup> {
        let free = PARALLEL.saturating_sub(self.running.len());
        let start: Vec<Lookup> = self.waiting.drain(..free.min(self.waiting.len())).collect();
        self.running.extend(start.iter().cloned());
        start
    }

    pub fn finish(&mut self, lookup: &Lookup) {
        self.running.retain(|running| running != lookup);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("2.5.10.70000", "2.5.9.69864"));
        assert!(is_newer("1.2.3.457", "1.2.3.456"));
        assert!(!is_newer("1.2.3.456", "1.2.3.456"));
        assert!(!is_newer("1.2.3.455", "1.2.3.456"));
        assert!(is_newer("3.5.1", "3.4"));
        assert!(!is_newer("1.23.8.9571-ptr", "1.23.8.9571"));
        // Not numbers: any difference counts.
        assert!(is_newer("next", "1.0"));
        assert!(!is_newer("same", "same"));
    }

    #[test]
    fn only_an_installed_game_with_a_known_live_version_can_be_updated() {
        let present = Installed::Present {
            root: PathBuf::from("/games/x"),
            version: "1.0".to_owned(),
            unfinished: None,
        };
        let missing = Installed::Missing {
            root: PathBuf::from("/games/x"),
        };
        let newer = Live::Ready("1.1".to_owned());
        assert!(update_available(Some(&present), Some(&newer)));
        assert!(!update_available(Some(&present), Some(&Live::Ready("1.0".to_owned()))));
        assert!(!update_available(Some(&present), Some(&Live::Loading)));
        assert!(!update_available(Some(&present), Some(&Live::Failed("x".to_owned()))));
        assert!(!update_available(Some(&present), None));
        assert!(!update_available(Some(&missing), Some(&newer)));
        assert!(!update_available(Some(&Installed::Checking), Some(&newer)));
        assert!(!update_available(None, Some(&newer)));
    }

    #[test]
    fn due_by_the_wall_clock() {
        assert!(due(None, 0, 600));
        assert!(!due(Some(1_000), 1_599, 600));
        assert!(due(Some(1_000), 1_600, 600));
        // After hours asleep, and after the clock was set back.
        assert!(due(Some(1_000), 50_000, 600));
        assert!(due(Some(1_000), 500, 600));
    }

    #[test]
    fn lookups_run_a_few_at_a_time_without_repeats() {
        let lookup = |product: &str| (product.to_owned(), Region::Us);
        let mut queue = Queue::default();
        for product in ["a", "b", "c", "c", "d"] {
            queue.add(lookup(product), false);
        }
        assert_eq!(queue.start(), [lookup("a"), lookup("b")]);
        assert!(queue.start().is_empty());

        queue.add(lookup("a"), true);
        queue.add(lookup("d"), true);
        queue.finish(&lookup("a"));
        assert_eq!(queue.start(), [lookup("d")]);
        queue.finish(&lookup("b"));
        queue.finish(&lookup("d"));
        assert_eq!(queue.start(), [lookup("c")]);

        // The same product in another region is another lookup.
        queue.add(("c".to_owned(), Region::Eu), false);
        assert_eq!(queue.start(), [("c".to_owned(), Region::Eu)]);
    }
}
