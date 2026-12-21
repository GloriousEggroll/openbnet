// SPDX-License-Identifier: GPL-3.0-or-later
//! What the game page shows of the publisher's content: when to fetch it,
//! how the banner rotates and which links may be opened. No iced and no I/O
//! here.

use std::collections::HashSet;
use std::time::Duration;

use openbnet_account::Rating;
use openbnet_content::{Card, CardAction, Feed, ImageRef, Link, Page, Target};

use crate::shelf::Shelf;

/// How long fetched content is good for, in seconds.
const KEEP: u64 = 15 * 60;
/// How long to leave a server alone after a failure, in seconds. "Retry"
/// does not wait.
const PAUSE: u64 = 60;

/// When something was last fetched, and whether to do it again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetch {
    loading: bool,
    /// End of the last attempt, in seconds since the Unix epoch, and
    /// whether it worked.
    last: Option<(u64, bool)>,
}

impl Fetch {
    /// Marks a fetch as started if one is due at `now`.
    pub fn begin(&mut self, now: u64) -> bool {
        self.begin_after(KEEP, now)
    }

    /// The same for what is good for `keep` seconds.
    pub fn begin_after(&mut self, keep: u64, now: u64) -> bool {
        let due = match self.last {
            None => true,
            Some((at, worked)) => {
                let wait = if worked { keep } else { PAUSE };
                // A clock that was set back must not stop fetching for good.
                now < at || now - at >= wait
            }
        };
        let start = due && !self.loading;
        self.loading |= start;
        start
    }

    pub fn finish(&mut self, worked: bool, now: u64) {
        self.loading = false;
        self.last = Some((now, worked));
    }

    /// Makes a fetch due now, unless one is running.
    pub fn forget(&mut self) {
        self.last = None;
    }

    pub fn failed(&self) -> bool {
        !self.loading && matches!(self.last, Some((_, false)))
    }

    /// Whether there has been an answer, good or bad.
    pub fn answered(&self) -> bool {
        self.last.is_some()
    }
}

/// How long the word on trouble with a game is good for, in seconds, which
/// is what its server says.
pub const KEEP_ALERT: u64 = 5 * 60;

/// The same for an age rating, which hardly ever changes.
pub const KEEP_RATING: u64 = 24 * 60 * 60;

/// The picture of a ratings board's symbol.
pub fn symbol(rating: &Rating) -> ImageRef {
    ImageRef::Web { url: rating.image.clone() }
}

/// The age rating of a game, as far as it is known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RatingState {
    pub rating: Option<Rating>,
    pub fetch: Fetch,
}

/// What the publisher says is wrong with a game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Alert {
    pub text: Option<String>,
    pub fetch: Fetch,
}

/// One game page and how it came to be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageState {
    /// The last page fetched, from the cache or the network.
    pub page: Option<Page>,
    pub fetch: Fetch,
    pub more: More,
}

/// The articles after those that a page comes with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum More {
    #[default]
    Idle,
    Loading,
    Failed,
}

impl PageState {
    /// A page read from the disk cache only fills a gap.
    pub fn cached(&mut self, page: Option<Page>) {
        if self.page.is_none() {
            self.page = page;
        }
    }

    /// Takes the result of a fetch. A failure keeps the page there is.
    pub fn fetched(&mut self, result: Option<Page>, now: u64) {
        self.fetch.finish(result.is_some(), now);
        if result.is_some() {
            self.page = result;
            self.more = More::Idle;
        }
    }

    /// Marks further articles as loading. Returns which ones, if there are
    /// any and they are not on their way.
    pub fn begin_more(&mut self) -> Option<u64> {
        let next = self.page.as_ref()?.news.next?;
        if self.more == More::Loading {
            return None;
        }
        self.more = More::Loading;
        Some(next)
    }

    /// Adds the articles asked for with `asked`, unless the page has been
    /// loaded again since.
    pub fn finish_more(&mut self, asked: u64, result: Option<Feed>) {
        let Some(page) = self.page.as_mut().filter(|page| page.news.next == Some(asked)) else {
            return;
        };
        if self.more != More::Loading {
            return;
        }
        let Some(feed) = result else {
            self.more = More::Failed;
            return;
        };
        self.more = More::Idle;
        // Those published meanwhile have moved the others down.
        let known: HashSet<String> =
            page.news.cards.iter().map(|card| card.id.clone()).collect();
        let new = feed.cards.into_iter().filter(|card| !known.contains(&card.id));
        page.news.cards.extend(new);
        let full = page.news.cards.len() >= MAX_NEWS;
        page.news.next = feed.next.filter(|next| *next > asked && !full);
    }
}

/// What fills the right-hand side of the game page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News<'a> {
    Loading,
    /// There is nothing to show, and that is not a failure.
    Nothing,
    /// Could not be loaded, and nothing is cached.
    Failed,
    /// `stale`: refreshing it failed.
    Page { page: &'a Page, stale: bool },
}

/// `catalog` is the fetch of the publisher's catalog, which says where a
/// game's page is; `known`: there is a catalog, if only a cached one;
/// `page`: the state of the page the catalog names for the shown version.
pub fn news<'a>(catalog: &Fetch, known: bool, page: Option<&'a PageState>) -> News<'a> {
    match page {
        Some(state) => match &state.page {
            Some(page) if !is_empty(page) => News::Page {
                page,
                stale: state.fetch.failed(),
            },
            _ if state.fetch.failed() => News::Failed,
            Some(_) if state.fetch.answered() => News::Nothing,
            _ => News::Loading,
        },
        None if catalog.failed() => News::Failed,
        None if known || catalog.answered() => News::Nothing,
        None => News::Loading,
    }
}

/// Offers alone do not make a page.
fn is_empty(page: &Page) -> bool {
    page.features.is_empty()
        && page.banners.is_empty()
        && page.featured.is_empty()
        && page.videos.is_empty()
        && page.news.cards.is_empty()
}

/// Most cards shown on a page, which bounds the pictures in memory, as do
/// the following.
pub const MAX_CARDS: usize = 36;
/// Videos shown in a row.
pub const MAX_VIDEOS: usize = 24;
/// Articles, after which no more can be loaded.
const MAX_NEWS: usize = 240;
/// The official client leaves out the offers of games that have only a few.
pub const MIN_OFFERS: usize = 3;

/// How long a video is marked as new, in seconds.
const NEW: u64 = 7 * 24 * 60 * 60;

pub fn is_new(card: &Card, now: u64) -> bool {
    card.published.is_some_and(|at| at <= now && now - at < NEW)
}

/// `102K views`
pub fn views(count: u64) -> String {
    let short = match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => format!("{}K", count / 1000),
        _ => {
            let (millions, tenth) = (count / 1_000_000, count / 100_000 % 10);
            if millions < 10 && tenth > 0 {
                format!("{millions}.{tenth}M")
            } else {
                format!("{millions}M")
            }
        }
    };
    tn!(count, "1 view", "{number} views", number = short)
}

/// `November 24, 2026` for a moment in seconds since the Unix epoch.
pub fn long_date(at: u64) -> String {
    const MONTHS: [&str; 12] = [
        mark!("March"), mark!("April"), mark!("May"), mark!("June"), mark!("July"), mark!("August"), mark!("September"), mark!("October"), mark!("November"),
        mark!("December"), mark!("January"), mark!("February"),
    ];
    // Years that begin in March, so that the leap day is at their end, in
    // eras of 400 of them.
    let days = at / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let year = era * 400 + year + u64::from(month >= 10);
    t!("{month} {day}, {year}", month = crate::tr::text(MONTHS[month as usize]), day = day, year = year)
}

/// How long a banner stays.
pub const ROTATION: Duration = Duration::from_secs(8);

/// The rotating banner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Carousel {
    index: usize,
    /// Stopped with the pause button.
    pub paused: bool,
    /// The pointer is over the banner.
    pub hovered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Next,
    Previous,
    To(usize),
    TogglePause,
    Hover(bool),
    /// The time of the banner with this index is over.
    Elapsed(usize),
}

impl Carousel {
    /// The banner showing, of `count`. The page may have shrunk since.
    pub fn current(&self, count: usize) -> usize {
        if self.index < count { self.index } else { 0 }
    }

    /// Whether the banner changes by itself.
    pub fn rotates(&self, count: usize) -> bool {
        count > 1 && !self.paused && !self.hovered
    }

    pub fn turn(&mut self, turn: Turn, count: usize) {
        let current = self.current(count);
        let next = (current + 1).checked_rem(count).unwrap_or(0);
        match turn {
            Turn::Next => self.index = next,
            Turn::Previous => {
                self.index = current.checked_sub(1).unwrap_or(count.saturating_sub(1));
            }
            Turn::To(index) if index < count => self.index = index,
            Turn::To(_) => {}
            Turn::TogglePause => self.paused = !self.paused,
            Turn::Hover(hovered) => self.hovered = hovered,
            // One that arrives after the banner was changed by hand, or
            // stopped, is void.
            Turn::Elapsed(index) => {
                if index == current && self.rotates(count) {
                    self.index = next;
                }
            }
        }
    }

    /// Another page shows: start over, but stay paused if the user said so.
    pub fn restart(&mut self) {
        *self = Carousel {
            paused: self.paused,
            ..Carousel::default()
        };
    }
}

/// Longest address worth opening.
const MAX_URL: usize = 4096;

/// Whether an address from the publisher's content may be handed to the
/// browser: plain `https`, with a host and without anything that could be
/// read as more than one argument or as a login.
pub fn is_safe_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.split(':').next().unwrap_or_default();
    url.len() <= MAX_URL
        && url.chars().all(|c| c.is_ascii_graphic())
        && !url.contains(['\\', '"', '\'', '<', '>', '`'])
        && !authority.contains('@')
        && host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

/// The publisher's shop. Its pages are to open inside openbnet one day.
pub fn is_shop_url(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next());
    let is_shop = |host: &str| host == "shop.battle.net" || host.ends_with(".shop.battle.net");
    is_safe_url(url)
        && (host.is_some_and(is_shop)
            || url.starts_with("https://nydus.battle.net/App/") && url.contains("/client/shop/"))
}

/// The section of the shop that a game's link into it stands for. Some lead
/// to the game itself instead, which has the same name there as its section
/// if that is also what its page (`content_id`) is called.
pub fn shop_section(url: &str, content_id: Option<&str>) -> Option<String> {
    if !is_shop_url(url) {
        return None;
    }
    if let Some((shop, name)) = url.split_once("/product/")
        && name.split(['/', '?', '#']).next() == content_id
    {
        return Some(format!("{shop}/family/{name}"));
    }
    Some(url.to_owned())
}

/// Whether a card is about something to buy.
pub fn is_offer(card: &Card) -> bool {
    matches!(&card.action, Some(action)
        if matches!(&action.target, Target::Url(url) if is_shop_url(url)))
}

/// Whether following `target` opens the browser.
pub fn leaves(target: &Target) -> bool {
    matches!(target, Target::Url(url)
        if !is_shop_url(url) && !openbnet_content::patch_notes::is_page(url))
}

/// What clicking a card does, if anything.
pub fn card_target<'a>(shelf: &Shelf, card: &'a Card) -> Option<&'a Target> {
    card.action
        .as_ref()
        .map(|action| &action.target)
        .filter(|target| shelf.is_usable(target))
}

/// The buttons on a banner: at most two that work.
pub fn banner_buttons<'a>(shelf: &Shelf, card: &'a Card) -> Vec<&'a CardAction> {
    let mut buttons: Vec<&CardAction> = Vec::new();
    for action in card.action.iter().chain(&card.more) {
        let is_new = !action.label.is_empty() && !buttons.contains(&action);
        if is_new && shelf.is_usable(&action.target) {
            buttons.push(action);
        }
    }
    buttons.truncate(2);
    buttons
}

/// Links that the official client only has in the menu, however few there are.
const MENU_LINKS: [&str; 2] = ["support", "website"];

/// Splits the links above the page into buttons and menu entries. `offered`:
/// whether the account gets to see an offer.
pub fn split_links(
    links: &[Link],
    offered: impl Fn(&Link) -> bool,
) -> (Vec<&Link>, Vec<&Link>) {
    links
        .iter()
        .filter(|link| is_safe_url(&link.url) || link.code.is_some())
        .filter(|link| !link.label.is_empty() && (!link.offer || offered(link)))
        .partition(|link| !MENU_LINKS.contains(&link.id.as_str()))
}

/// The name that the product a link leads to has in the shop.
pub fn shop_product(url: &str) -> Option<&str> {
    let (_, name) = url.split_once("/product/").filter(|_| is_shop_url(url))?;
    name.split(['/', '?', '#']).next().filter(|name| !name.is_empty())
}

/// How many cards each row of the grid has, for a page this wide. As in the
/// official client, three small ones come first and then two larger ones a
/// row. Another row of three makes it come out even.
pub fn card_rows(count: usize, width: f32) -> Vec<usize> {
    if width < 560.0 {
        let mut rows = vec![2; count / 2];
        rows.extend((count % 2 == 1).then_some(1));
        return rows;
    }
    let threes = match count {
        0 | 1 | 2 | 4 => 0,
        _ if count % 2 == 1 => 1,
        _ => 2,
    };
    let rest = count - 3 * threes;
    let mut rows = vec![3; threes];
    rows.extend(std::iter::repeat_n(2, rest / 2));
    rows.extend((rest % 2 == 1).then_some(1));
    rows
}

/// Lines a text takes when broken between words into lines of `letters`
/// letters.
pub fn wrapped_lines(text: &str, letters: usize) -> usize {
    let letters = letters.max(1);
    let (mut lines, mut used) = (0, 0);
    for word in text.split_whitespace() {
        let length = word.chars().count();
        if lines > 0 && used + 1 + length <= letters {
            used += 1 + length;
        } else {
            lines += length.div_ceil(letters);
            used = (length - 1) % letters + 1;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(url: &str) -> Target {
        Target::Url(url.to_owned())
    }

    fn play(product: Option<&str>) -> Target {
        Target::Play {
            product: product.map(str::to_owned),
        }
    }

    fn action(label: &str, target: Target) -> CardAction {
        CardAction {
            label: label.to_owned(),
            target,
        }
    }

    fn card(action: Option<CardAction>, more: Vec<CardAction>) -> Card {
        Card {
            id: "1".to_owned(),
            title: "Example".to_owned(),
            action,
            more,
            ..Card::default()
        }
    }

    #[test]
    fn fetches_are_spaced_and_do_not_overlap() {
        let mut fetch = Fetch::default();
        assert!(!fetch.answered());
        assert!(fetch.begin(1000));
        assert!(!fetch.begin(1000), "already running");
        fetch.finish(true, 1005);
        assert!(fetch.answered() && !fetch.failed());
        assert!(!fetch.begin(1005 + KEEP - 1));
        assert!(fetch.begin(1005 + KEEP));

        // A failure is retried sooner, or at once when asked to.
        fetch.finish(false, 3000);
        assert!(fetch.failed());
        assert!(!fetch.begin(3000 + PAUSE - 1));
        fetch.forget();
        assert!(fetch.begin(3001));
        assert!(!fetch.failed(), "trying again");
        fetch.finish(true, 3002);
        assert!(fetch.begin(10), "clock set back");
    }

    #[test]
    fn a_failed_fetch_keeps_the_page() {
        let page = |id: &str| Page {
            banners: vec![Card {
                id: id.to_owned(),
                ..card(None, vec![])
            }],
            ..Page::default()
        };
        let mut state = PageState::default();
        state.cached(Some(page("cached")));
        assert_eq!(state.page, Some(page("cached")));
        state.fetched(None, 5);
        assert_eq!(state.page, Some(page("cached")));
        state.fetched(Some(page("new")), 6);
        state.cached(Some(page("cached")));
        assert_eq!(state.page, Some(page("new")));
    }

    #[test]
    fn what_the_page_area_shows() {
        let mut ok = Fetch::default();
        ok.finish(true, 1);
        let mut failed = Fetch::default();
        failed.finish(false, 1);
        let idle = Fetch::default();

        assert_eq!(news(&idle, false, None), News::Loading);
        assert_eq!(news(&failed, false, None), News::Failed);
        assert_eq!(news(&ok, true, None), News::Nothing);
        // A cached catalog that does not list the game.
        assert_eq!(news(&idle, true, None), News::Nothing);

        let full = Page {
            featured: vec![card(None, vec![])],
            ..Page::default()
        };
        let state = |page: Option<&Page>, fetch: &Fetch| PageState {
            page: page.cloned(),
            fetch: fetch.clone(),
            ..PageState::default()
        };
        let shown = state(Some(&full), &ok);
        assert_eq!(news(&ok, true, Some(&shown)), News::Page { page: &full, stale: false });
        let stale = state(Some(&full), &failed);
        assert_eq!(news(&ok, true, Some(&stale)), News::Page { page: &full, stale: true });
        let empty = Page::default();
        assert_eq!(news(&ok, true, Some(&state(Some(&empty), &ok))), News::Nothing);
        assert_eq!(news(&ok, true, Some(&state(Some(&empty), &failed))), News::Failed);
        assert_eq!(news(&ok, true, Some(&state(None, &failed))), News::Failed);
        assert_eq!(news(&ok, true, Some(&state(None, &idle))), News::Loading);
    }

    #[test]
    fn carousel_wraps_both_ways() {
        let mut carousel = Carousel::default();
        carousel.turn(Turn::Previous, 3);
        assert_eq!(carousel.current(3), 2);
        carousel.turn(Turn::Next, 3);
        assert_eq!(carousel.current(3), 0);
        carousel.turn(Turn::To(1), 3);
        carousel.turn(Turn::To(7), 3);
        assert_eq!(carousel.current(3), 1);
        // The page got shorter.
        assert_eq!(carousel.current(1), 0);
        for turn in [Turn::Next, Turn::Previous, Turn::Elapsed(0)] {
            let mut none = Carousel::default();
            none.turn(turn, 0);
            assert_eq!(none.current(0), 0);
        }
    }

    #[test]
    fn carousel_rotates_unless_paused_or_hovered() {
        let mut carousel = Carousel::default();
        assert!(carousel.rotates(2) && !carousel.rotates(1) && !carousel.rotates(0));
        carousel.turn(Turn::Elapsed(0), 2);
        assert_eq!(carousel.current(2), 1);
        // Late: that banner is gone already.
        carousel.turn(Turn::Elapsed(0), 2);
        assert_eq!(carousel.current(2), 1);

        carousel.turn(Turn::Hover(true), 2);
        assert!(!carousel.rotates(2));
        carousel.turn(Turn::Elapsed(1), 2);
        assert_eq!(carousel.current(2), 1);
        carousel.turn(Turn::Hover(false), 2);
        carousel.turn(Turn::TogglePause, 2);
        assert!(!carousel.rotates(2));
        carousel.restart();
        assert!(carousel.paused);
        assert_eq!(carousel.current(2), 0);
        carousel.turn(Turn::TogglePause, 2);
        assert!(carousel.rotates(2));
    }

    #[test]
    fn only_plain_https_addresses_are_opened() {
        for good in [
            "https://example.com",
            "https://shop.example.com/en-us/product?a=1&b=2#top",
            "https://example.com:443/x",
            "https://example.com/user@example",
        ] {
            assert!(is_safe_url(good), "{good}");
        }
        for bad in [
            "",
            "http://example.com",
            "HTTPS://example.com",
            "https://",
            "https:///etc/passwd",
            "https://-x.example",
            "https://user@example.com",
            "https://example.com/a b",
            "https://example.com/\n",
            "https://example.com/\"x",
            "https://example.com\\@other",
            "https://ex\u{e4}mple.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "--help",
            " https://example.com",
        ] {
            assert!(!is_safe_url(bad), "{bad}");
        }
        assert!(!is_safe_url(&format!("https://example.com/{}", "a".repeat(MAX_URL))));
    }

    #[test]
    fn shop_addresses() {
        for shop in [
            "https://shop.battle.net/",
            "https://shop.battle.net/product/example?p=1",
            "https://us.shop.battle.net/en-us/product/example",
            "https://nydus.battle.net/App/enUS/client/shop/family/example?targetRegion=US",
        ] {
            assert!(is_shop_url(shop), "{shop}");
        }
        for other in [
            "http://shop.battle.net/",
            "https://shop.battle.net.example/",
            "https://notshop.battle.net/",
            "https://gear.example.com/?to=https://shop.battle.net/",
            "https://nydus.battle.net/App/enUS/client/forums",
        ] {
            assert!(!is_shop_url(other), "{other}");
        }
    }

    #[test]
    fn only_the_shop_opens_in_the_window() {
        let url = |url: &str| Target::Url(url.to_owned());
        assert!(leaves(&url("https://elsewhere.example/")));
        assert!(!leaves(&url("https://shop.battle.net/product/a")));
        assert!(!leaves(&play(Some("wow_classic"))));
    }

    #[test]
    fn buttons_that_cannot_work_are_left_out() {
        let shelf = &Shelf::default();
        assert!(shelf.is_usable(&play(Some("wow_classic"))));
        assert!(!shelf.is_usable(&play(Some("nope"))));
        assert!(!shelf.is_usable(&play(None)));

        let read = action("Read", url("https://example.com/1"));
        let insecure = action("Bad", url("http://example.com/1"));
        let go = action("Play", play(Some("fenris")));
        let more = action("More", url("https://example.com/2"));
        let full = card(
            Some(read.clone()),
            vec![read.clone(), insecure.clone(), go.clone(), more],
        );
        assert_eq!(banner_buttons(shelf, &full), [&read, &go]);
        assert_eq!(card_target(shelf, &full), Some(&read.target));
        assert_eq!(card_target(shelf, &card(Some(insecure), vec![])), None);
        assert!(banner_buttons(shelf, &card(None, vec![])).is_empty());
    }

    #[test]
    fn support_and_the_website_go_into_the_menu() {
        let link = |id: &str, url: &str| Link {
            id: id.to_owned(),
            label: id.to_owned(),
            url: url.to_owned(),
            icon: None,
            external: false,
            offer: id == "upgrade",
            code: None,
        };
        let good = "https://example.com/";
        let links = [
            link("upgrade", good),
            link("bad", "http://example.com/"),
            link("shop", good),
            link("support", good),
            link("forums", good),
            link("patch_notes", good),
            link("website", good),
        ];
        let ids = |links: &[&Link]| links.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        let (shown, rest) = split_links(&links, |_| true);
        assert_eq!(ids(&shown), ["upgrade", "shop", "forums", "patch_notes"]);
        assert_eq!(ids(&rest), ["support", "website"]);
        let (shown, _) = split_links(&links, |_| false);
        assert_eq!(ids(&shown), ["shop", "forums", "patch_notes"]);

        let saga = "https://nydus.battle.net/App/enUS/client/shop/product/saga-2?targetRegion=US";
        assert_eq!(shop_product(saga), Some("saga-2"));
        assert_eq!(shop_product("https://us.shop.battle.net/en-us/family/saga"), None);
        assert_eq!(shop_product("https://example.com/product/saga"), None);
    }

    #[test]
    fn text_wraps_between_words() {
        assert_eq!(wrapped_lines("", 10), 0);
        assert_eq!(wrapped_lines("one two", 7), 1);
        assert_eq!(wrapped_lines("one two", 6), 2);
        assert_eq!(wrapped_lines("a bb ccc dddd", 4), 3);
        // Longer than a line: broken within the word.
        assert_eq!(wrapped_lines("abcdefghij k", 4), 3);
        assert_eq!(wrapped_lines("x", 0), 1);
    }

    #[test]
    fn rows_of_cards_come_out_even() {
        assert_eq!(card_rows(5, 800.0), [3, 2]);
        assert_eq!(card_rows(7, 800.0), [3, 2, 2]);
        assert_eq!(card_rows(6, 800.0), [3, 3]);
        assert_eq!(card_rows(8, 800.0), [3, 3, 2]);
        assert_eq!(card_rows(5, 450.0), [2, 2, 1]);
        for width in [450.0, 800.0] {
            for count in 0..40 {
                let rows = card_rows(count, width);
                assert_eq!(rows.iter().sum::<usize>(), count);
                let alone = rows.iter().filter(|cards| **cards == 1).count();
                assert!(alone == 0 || count == 1 || width < 560.0, "{count}: {rows:?}");
            }
        }
    }

    #[test]
    fn sections_of_the_shop() {
        let url = |path: &str| {
            format!("https://nydus.battle.net/App/enUS/client/shop/{path}?targetRegion=US")
        };
        let section = |path: &str| shop_section(&url(path), Some("saga"));
        assert_eq!(section("family/saga-2"), Some(url("family/saga-2")));
        assert_eq!(section("product/saga"), Some(url("family/saga")));
        // Nobody knows what its section is called.
        assert_eq!(section("product/saga-2"), Some(url("product/saga-2")));
        assert_eq!(shop_section(&url("product/saga"), None), Some(url("product/saga")));
        assert_eq!(shop_section("https://example.com/product/saga", Some("saga")), None);
    }

    #[test]
    fn views_and_dates() {
        for (count, shown) in [
            (0, "0 views"),
            (1, "1 view"),
            (999, "999 views"),
            (102_106, "102K views"),
            (999_999, "999K views"),
            (1_250_000, "1.2M views"),
            (3_000_000, "3M views"),
            (45_600_000, "45M views"),
        ] {
            assert_eq!(views(count), shown);
        }
        for (at, shown) in [
            (0, "January 1, 1970"),
            (951_827_405, "February 29, 2000"),
            (951_868_800, "March 1, 2000"),
            (1_796_752_800, "December 8, 2026"),
            (1_798_761_599, "December 31, 2026"),
            (1_798_761_600, "January 1, 2027"),
        ] {
            assert_eq!(long_date(at), shown);
        }
        let card = Card {
            published: Some(1000),
            ..Card::default()
        };
        assert!(is_new(&card, 1000) && is_new(&card, 999 + NEW));
        assert!(!is_new(&card, 1000 + NEW) && !is_new(&card, 999));
        assert!(!is_new(&Card::default(), 1000));
    }

    #[test]
    fn further_articles_follow_the_first() {
        let feed = |ids: &[&str], next| Feed {
            cards: ids
                .iter()
                .map(|id| Card {
                    id: (*id).to_owned(),
                    ..Card::default()
                })
                .collect(),
            next,
        };
        let page = |next| Page {
            news: feed(&["a", "b"], next),
            ..Page::default()
        };
        let mut state = PageState::default();
        assert_eq!(state.begin_more(), None);
        state.fetched(Some(page(Some(2))), 5);
        assert_eq!(state.begin_more(), Some(2));
        assert_eq!(state.begin_more(), None, "on its way");
        state.finish_more(2, None);
        assert_eq!(state.more, More::Failed);
        // "b" again, because something new came before it.
        assert_eq!(state.begin_more(), Some(2));
        state.finish_more(2, Some(feed(&["b", "c"], Some(4))));
        let ids = |state: &PageState| -> Vec<String> {
            let page = state.page.as_ref().unwrap();
            page.news.cards.iter().map(|card| card.id.clone()).collect()
        };
        assert_eq!(ids(&state), ["a", "b", "c"]);
        // One for a page that was loaded again meanwhile comes too late.
        assert_eq!(state.begin_more(), Some(4));
        state.fetched(Some(page(Some(2))), 9);
        state.finish_more(4, Some(feed(&["d"], None)));
        assert_eq!((ids(&state).len(), state.more), (2, More::Idle));
        state.begin_more();
        state.finish_more(2, Some(feed(&["d"], None)));
        assert_eq!((ids(&state).len(), state.begin_more()), (3, None));
        // An answer that leads nowhere ends it.
        state.fetched(Some(page(Some(2))), 9);
        state.begin_more();
        state.finish_more(2, Some(feed(&["d"], Some(2))));
        assert_eq!(state.begin_more(), None);
    }
}
