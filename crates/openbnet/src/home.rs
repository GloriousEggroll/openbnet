// SPDX-License-Identifier: GPL-3.0-or-later
//! Rules of the home page: how its big banner goes round, and how far its
//! rows are scrolled.

use std::time::{Duration, Instant};

use openbnet_content::Home;

use crate::news::{Carousel, Fetch, Turn};
use crate::slides::{Clock, Leaving};

/// How long a slide stays, which the line on its tile shows.
pub const STAY: Duration = Duration::from_secs(7);

/// The banner, with the tiles below it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Heroes {
    pub carousel: Carousel,
    /// The time of the current slide.
    pub clock: Clock,
    /// The slide that is being pushed out.
    pub leaving: Option<Leaving>,
    /// The tile under the pointer.
    hovered: Option<usize>,
}

impl Heroes {
    /// The slide whose tile is marked: until another has taken its place.
    pub fn marked(&self, count: usize) -> usize {
        self.leaving.map_or(self.carousel.current(count), |leaving| leaving.index)
    }

    /// The time of slide `index` is over.
    pub fn over(&mut self, index: usize, count: usize, now: Instant) {
        if index == self.carousel.current(count)
            && self.carousel.rotates(count)
            && self.clock.read(now) >= STAY
        {
            self.turn(Turn::Next, count, now);
        }
    }

    pub fn turn(&mut self, turn: Turn, count: usize, now: Instant) {
        let before = self.carousel.current(count);
        self.carousel.turn(turn, count);
        let current = self.carousel.current(count);
        if current != before {
            self.leaving = Some(Leaving::new(before, current, turn, now));
        } else if matches!(turn, Turn::To(_)) && self.leaving.is_none() {
            self.clock = Clock::default();
        }
    }

    /// The slide that was pushed out is gone, and the time of the other
    /// begins.
    pub fn arrived(&mut self) {
        if self.leaving.take().is_some() {
            self.clock = Clock::default();
        }
    }

    /// The pointer is on the tile of slide `index`, or no longer. Time stands
    /// still while it is on one.
    pub fn hover(&mut self, index: usize, on: bool) {
        if on {
            self.hovered = Some(index);
        } else if self.hovered == Some(index) {
            // Else it is on the next one already.
            self.hovered = None;
        }
        self.carousel.hovered = self.hovered.is_some();
    }

    /// Another page shows.
    pub fn leave(&mut self) {
        self.arrived();
        self.hovered = None;
        self.carousel.hovered = false;
    }

    /// Lets the time pass if the page shows and nothing else holds it.
    pub fn run(&mut self, shows: bool, count: usize, now: Instant) {
        let runs = shows && self.leaving.is_none() && self.carousel.rotates(count);
        self.clock.run(runs, now);
    }
}

/// The home page and how it came to be.
#[derive(Debug, Clone, Default)]
pub struct HomeState {
    pub home: Option<Home>,
    pub fetch: Fetch,
}

/// What fills the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown<'a> {
    Loading,
    Failed,
    /// `stale`: refreshing it failed.
    Home { home: &'a Home, stale: bool },
}

impl HomeState {
    /// A page read from the disk cache only fills a gap.
    pub fn cached(&mut self, home: Option<Home>) {
        if self.home.is_none() {
            self.home = home;
        }
    }

    /// Takes the result of a fetch. A failure keeps what there is.
    pub fn fetched(&mut self, result: Option<Home>, now: u64) {
        self.fetch.finish(result.is_some(), now);
        if result.is_some() {
            self.home = result;
        }
    }

    pub fn shown(&self) -> Shown<'_> {
        match &self.home {
            Some(home) => Shown::Home {
                home,
                stale: self.fetch.failed(),
            },
            None if self.fetch.failed() => Shown::Failed,
            None => Shown::Loading,
        }
    }

    pub fn heroes(&self) -> usize {
        self.home.as_ref().map_or(0, |home| home.heroes.len())
    }
}

/// Between the cards of a row.
pub const GAP: f32 = 10.0;
/// Cards shown in a row, which bounds the pictures in memory.
pub const MAX_CARDS: usize = 12;

/// Width of a card in a row this wide. Part of a further card shows, as a
/// sign that there are more.
pub fn card_width(row: f32) -> f32 {
    width_of((row / 290.0).floor().clamp(2.0, 6.0), row)
}

/// The same on the narrower page of a game.
pub fn game_card_width(row: f32) -> f32 {
    width_of((row / 250.0).floor().clamp(if row < 560.0 { 2.0 } else { 3.0 }, 6.0), row)
}

/// Width for this many cards to show.
fn width_of(cards: f32, row: f32) -> f32 {
    ((row - cards * GAP) / (cards + 0.15)).max(1.0)
}

/// How far a row of `count` cards of this width can be scrolled.
fn furthest(count: usize, card: f32, row: f32) -> f32 {
    let cards = count as f32 * (card + GAP) - GAP;
    (cards - row).max(0.0)
}

/// Where the arrows beside a row's heading lead from `offset`: back and
/// forward by as many cards as show in full. `None` at the end.
pub fn arrows(offset: f32, count: usize, card: f32, row: f32) -> (Option<f32>, Option<f32>) {
    let furthest = furthest(count, card, row);
    let pitch = card + GAP;
    let page = (row / pitch).floor().max(1.0) * pitch;
    // After a window was made wider, the row may be scrolled less.
    let offset = offset.min(furthest);
    let back = (offset > 1.0).then(|| (offset - page).max(0.0));
    let forward = (offset < furthest - 1.0).then(|| (offset + page).min(furthest));
    (back, forward)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slide_has_its_time_and_the_next_follows() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut heroes = Heroes::default();
        heroes.run(true, 3, at(0));
        heroes.over(0, 3, at(5));
        assert_eq!(heroes.carousel.current(3), 0, "not yet");
        // The pointer on a tile stops it, also on the way to the next one.
        heroes.hover(0, true);
        heroes.run(true, 3, at(5));
        heroes.hover(1, true);
        heroes.hover(0, false);
        heroes.run(true, 3, at(50));
        assert_eq!(heroes.clock.read(at(60)), Duration::from_secs(5));
        heroes.hover(1, false);
        heroes.run(true, 3, at(60));
        heroes.over(2, 3, at(62));
        assert_eq!(heroes.carousel.current(3), 0, "that of another slide");
        heroes.over(0, 3, at(62));
        heroes.run(true, 3, at(62));
        assert_eq!((heroes.carousel.current(3), heroes.marked(3)), (1, 0));
        assert!(heroes.leaving.unwrap().forward && heroes.clock.since.is_none());
        heroes.arrived();
        heroes.run(true, 3, at(63));
        assert_eq!((heroes.marked(3), heroes.clock.read(at(64))), (1, Duration::from_secs(1)));
    }

    #[test]
    fn slides_come_from_the_side_they_are_on() {
        let now = Instant::now();
        let mut heroes = Heroes::default();
        heroes.turn(Turn::To(2), 3, now);
        assert!(heroes.leaving.unwrap().forward);
        heroes.arrived();
        heroes.turn(Turn::Next, 3, now);
        assert_eq!(heroes.carousel.current(3), 0);
        assert!(heroes.leaving.unwrap().forward, "round and on");
        heroes.arrived();
        heroes.turn(Turn::To(1), 3, now);
        heroes.arrived();
        heroes.turn(Turn::To(0), 3, now);
        assert!(!heroes.leaving.unwrap().forward);
        heroes.leave();
        assert_eq!(heroes.leaving, None);
        // Chosen again: its time starts over.
        heroes.run(true, 3, now);
        heroes.turn(Turn::To(0), 3, now + Duration::from_secs(3));
        assert_eq!((heroes.leaving, heroes.clock), (None, Clock::default()));
        // Stopped, or with nothing to go to, it stands still.
        heroes.run(true, 1, now);
        assert_eq!(heroes.clock.since, None);
        heroes.turn(Turn::TogglePause, 3, now);
        heroes.run(true, 3, now);
        assert_eq!(heroes.clock.since, None);
    }

    #[test]
    fn the_cached_page_shows_until_there_is_a_new_one() {
        let page = |name: &str| Home {
            sections: vec![(name.to_owned(), Vec::new())],
            ..Home::default()
        };
        let mut state = HomeState::default();
        assert_eq!(state.shown(), Shown::Loading);
        state.fetched(None, 5);
        assert_eq!(state.shown(), Shown::Failed);
        state.cached(Some(page("old")));
        assert_eq!(state.shown(), Shown::Home { home: &page("old"), stale: true });
        state.fetched(Some(page("new")), 6);
        state.cached(Some(page("old")));
        assert_eq!(state.shown(), Shown::Home { home: &page("new"), stale: false });
    }

    #[test]
    fn arrows_stop_at_the_ends() {
        let row = 900.0;
        let pitch = card_width(row) + GAP;
        assert_eq!((row / pitch) as usize, 3);
        let (back, forward) = arrows(0.0, 10, card_width(row), row);
        assert_eq!(back, None);
        assert!((forward.unwrap() - 3.0 * pitch).abs() < 0.01);
        let end = furthest(10, card_width(row), row);
        let (back, forward) = arrows(end, 10, card_width(row), row);
        assert_eq!((back, forward), (Some(end - 3.0 * pitch), None));
        assert_eq!(arrows(end - 5.0, 10, card_width(row), row).1, Some(end));
        assert_eq!(arrows(0.0, 3, card_width(row), row), (None, None), "all show");
    }

    #[test]
    fn cards_keep_a_sensible_width() {
        for row in [600.0, 730.0, 980.0, 1300.0, 2200.0] {
            assert!((190.0..370.0).contains(&card_width(row)), "{row}: {}", card_width(row));
            let game = game_card_width(row);
            assert!((180.0..370.0).contains(&game), "{row}: {game}");
        }
    }
}
