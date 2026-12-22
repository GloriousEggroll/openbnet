// SPDX-License-Identifier: GPL-3.0-or-later
//! The publisher's web pages inside the window: opening the one pane that
//! shows them, and what is known about its page.

use std::sync::Arc;

use iced::futures::channel::mpsc;
use openbnet_account::Account;
use openbnet_pane::{Cookie, Event, Menu, Options, Pane, Wish};

use crate::app::WebPage;
use crate::web_pane::Hints;

/// How long a page that is not showing is kept, in seconds: it takes
/// several hundred megabytes.
pub const KEEP_HIDDEN: u64 = 5 * 60;

/// In the address of a shop page that is made for showing in a client.
const EMBEDDED: &str = "/embedded/";

/// News of a pane.
#[derive(Debug, Clone)]
pub enum WebEvent {
    Opened(Arc<Pane>),
    /// It could not be opened at all.
    Refused(String),
    Pane(Event),
}

/// The pane and its page. The address and the copied text can be private:
/// neither may be logged.
#[derive(Debug, Default)]
pub struct Web {
    /// Tells the events of this pane from those of earlier ones.
    number: u64,
    /// `None` also while it is opening, and after it has closed.
    pub pane: Option<Arc<Pane>>,
    /// Where to go once the pane has opened.
    next: Option<String>,
    opening: bool,
    /// Where the pane was told to go, until it says where it is.
    heading: Option<String>,
    /// The tab it was opened for.
    pub tab: Option<WebPage>,
    /// Another page covers it since, in seconds since the Unix epoch.
    hidden: Option<u64>,
    pub hints: Hints,
    pub title: String,
    address: Option<String>,
    /// There has been something to see.
    pub drawn: bool,
    pub back: bool,
    pub forward: bool,
    pub menu: Option<Menu>,
    pub failure: Option<String>,
}

/// What is left to do after an event.
#[derive(Clone, PartialEq, Eq)]
pub enum Then {
    Nothing,
    OpenInBrowser(String),
    Copy(String),
    /// The page showing is another one.
    Arrived(String),
    Failed,
    Fulfil(Wish),
}

impl Web {
    /// Whether there is a pane, or one on its way.
    pub fn is_open(&self) -> bool {
        self.opening || self.pane.is_some()
    }

    /// The number whose events count.
    #[cfg(test)]
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Closes the pane, whose events do not count any more, and returns the
    /// number of the next one, for `tab`.
    pub fn restart(&mut self, tab: WebPage) -> u64 {
        self.close();
        self.tab = Some(tab);
        self.opening = true;
        self.number
    }

    /// Closes the pane and forgets its page.
    pub fn close(&mut self) {
        *self = Web {
            number: self.number + 1,
            ..Web::default()
        };
    }

    /// Goes elsewhere in the pane there is.
    pub fn navigate(&mut self, tab: WebPage, url: &str) {
        self.tab = Some(tab);
        self.failure = None;
        self.menu = None;
        match &self.pane {
            Some(pane) => {
                self.heading = Some(url.to_owned());
                // What was there before must not show beside another game.
                self.drawn &= !matches!(tab, WebPage::Game(_));
                if let Err(error) = pane.navigate(url) {
                    self.failure = Some(error.to_string());
                }
            }
            None => self.next = Some(url.to_owned()),
        }
    }

    pub fn show(&mut self) {
        if self.hidden.take().is_some()
            && let Some(pane) = &self.pane
        {
            pane.set_visible(true);
        }
    }

    pub fn hide(&mut self, now: u64) {
        if self.is_open() && self.hidden.is_none() {
            self.hidden = Some(now);
            self.choose(None);
            if let Some(pane) = &self.pane {
                pane.set_visible(false);
            }
        }
    }

    /// Whether it has been out of sight for so long that it should go.
    pub fn is_stale(&self, now: u64) -> bool {
        self.hidden.is_some_and(|since| now < since || now - since >= KEEP_HIDDEN)
    }

    /// Answers the page's drop-down list, if one is open.
    pub fn choose(&mut self, index: Option<usize>) {
        if self.menu.take().is_some()
            && let Some(pane) = &self.pane
        {
            pane.choose(index);
        }
    }

    /// The page showing, for the browser.
    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    pub fn event(&mut self, number: u64, event: WebEvent) -> Then {
        if number != self.number {
            // A pane that opened too late closes as it is dropped here.
            return Then::Nothing;
        }
        let event = match event {
            WebEvent::Opened(pane) => {
                self.opening = false;
                if self.hidden.is_some() {
                    pane.set_visible(false);
                }
                self.pane = Some(pane);
                if let (Some(url), Some(tab)) = (self.next.take(), self.tab) {
                    self.navigate(tab, &url);
                }
                return Then::Nothing;
            }
            WebEvent::Refused(reason) => {
                self.opening = false;
                self.failure = Some(reason);
                return Then::Failed;
            }
            WebEvent::Pane(event) => event,
        };
        self.hints.update(&event);
        match event {
            Event::Frame => self.drawn |= self.heading.is_none(),
            Event::Title(title) => self.title = title,
            Event::Url(url) => {
                self.address = Some(url.clone());
                // One that was on its way when the tab changed does not count.
                let host = |url: &str| url.split('/').nth(2).map(str::to_owned);
                let is_there = |to: &str| match to.contains(EMBEDDED) {
                    true => url.contains(EMBEDDED),
                    false => host(to) == host(&url),
                };
                if self.heading.as_deref().is_some_and(|to| !is_there(to)) {
                    return Then::Nothing;
                }
                self.heading = None;
                return Then::Arrived(url);
            }
            Event::Loading(loading) => {
                if loading {
                    self.failure = None;
                    self.menu = None;
                }
            }
            Event::History { back, forward } => (self.back, self.forward) = (back, forward),
            Event::Menu(menu) => self.menu = Some(menu),
            Event::MenuClosed => self.menu = None,
            Event::Failed(reason) => {
                self.menu = None;
                self.failure = Some(reason);
                return Then::Failed;
            }
            Event::Closed => {
                let reason = self.failure.take();
                let (tab, address) = (self.tab, self.address.take());
                self.close();
                self.tab = tab;
                self.address = address;
                self.failure = reason.or_else(|| Some("the page has closed".to_owned()));
                return Then::Failed;
            }
            Event::External(url) => return Then::OpenInBrowser(url),
            Event::Copied(text) => return Then::Copy(text),
            Event::Wish(wish) => return Then::Fulfil(wish),
            Event::Cursor(_) | Event::TextInput(_) => {}
        }
        Then::Nothing
    }
}

/// Opens a pane on a thread of its own, signed in with the session of
/// `account` if there is one, and passes on what it reports.
pub fn open(url: String, account: Option<Account>) -> mpsc::UnboundedReceiver<WebEvent> {
    let (sender, receiver) = mpsc::unbounded();
    let thread = std::thread::Builder::new().name("openbnet-web".to_owned());
    let spawned = thread.spawn({
        let sender = sender.clone();
        move || {
            // The widget sets the real size the first time it is drawn.
            let mut options = Options::new(url, (1020, 685));
            options.cookies = account.map(cookies).unwrap_or_default();
            #[cfg(debug_assertions)]
            for_testing(&mut options);
            let events = match Pane::open(options) {
                Ok((pane, events)) => {
                    let _ = sender.unbounded_send(WebEvent::Opened(Arc::new(pane)));
                    events
                }
                Err(error) => {
                    let _ = sender.unbounded_send(WebEvent::Refused(error.to_string()));
                    return;
                }
            };
            for event in events {
                if sender.unbounded_send(WebEvent::Pane(event)).is_err() {
                    break;
                }
            }
        }
    });
    if let Err(error) = spawned {
        let _ = sender.unbounded_send(WebEvent::Refused(error.to_string()));
    }
    receiver
}

fn cookies(account: Account) -> Vec<Cookie> {
    account
        .web_cookies()
        .into_iter()
        .map(|cookie| Cookie {
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie.expires,
        })
        .collect()
}

/// Debug builds show a page of this machine instead, if one is named: the
/// way to try the pane without the publisher's site and a real session.
#[cfg(debug_assertions)]
fn for_testing(options: &mut Options) {
    if let Ok(url) = std::env::var("OPENBNET_TEST_PAGE") {
        options.url = url;
        options.allow_loopback = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openbnet_pane::{MenuItem, Rect};

    fn opened() -> (Web, u64) {
        let mut web = Web::default();
        let number = web.restart(WebPage::Shop);
        (web, number)
    }

    #[test]
    fn events_of_earlier_panes_do_not_count() {
        let (mut web, first) = opened();
        let title = |title: &str| WebEvent::Pane(Event::Title(title.to_owned()));
        web.event(first, title("one"));
        assert_eq!(web.title, "one");
        let second = web.restart(WebPage::Promotion(crate::events::anniversary()));
        web.event(first, title("late"));
        web.event(first, WebEvent::Pane(Event::Closed));
        assert_eq!((web.title.as_str(), web.is_open()), ("", true));
        web.event(second, title("two"));
        assert_eq!(web.title, "two");
        let external = Event::External("https://example.com/".to_owned());
        assert!(web.event(first, WebEvent::Pane(external.clone())) == Then::Nothing);
        assert!(web.event(second, WebEvent::Pane(external)) != Then::Nothing);
    }

    #[test]
    fn a_page_out_of_sight_is_kept_for_a_while() {
        let (mut web, _) = opened();
        assert!(!web.is_stale(1000));
        web.hide(1000);
        web.hide(1200);
        assert!(!web.is_stale(1000 + KEEP_HIDDEN - 1));
        assert!(web.is_stale(1000 + KEEP_HIDDEN));
        assert!(web.is_stale(10), "clock set back");
        web.show();
        assert!(!web.is_stale(9000));
        web.close();
        web.hide(1000);
        assert!(!web.is_stale(9000), "nothing to close");
    }

    #[test]
    fn failures_stay_until_the_page_loads_again() {
        let (mut web, number) = opened();
        let mut send = |event| web.event(number, WebEvent::Pane(event));
        send(Event::Url("https://shop.battle.net/x?token=1".to_owned()));
        send(Event::Failed("no network".to_owned()));
        assert_eq!(web.failure.as_deref(), Some("no network"));
        web.event(number, WebEvent::Pane(Event::Loading(true)));
        assert_eq!(web.failure, None);
        // The helper ends: the reason stays, and so does the address.
        web.event(number, WebEvent::Pane(Event::Failed("crashed".to_owned())));
        web.event(number, WebEvent::Pane(Event::Closed));
        assert_eq!(web.failure.as_deref(), Some("crashed"));
        assert!(!web.is_open() && web.address().is_some());
        assert_eq!(web.tab, Some(WebPage::Shop));
    }

    #[test]
    fn lists_close_with_their_page() {
        let (mut web, number) = opened();
        let list = Event::Menu(Menu {
            area: Rect { x: 0, y: 0, width: 10, height: 10 },
            items: vec![MenuItem {
                label: "Example".to_owned(),
                enabled: true,
                selected: false,
                heading: false,
            }],
        });
        for end in [Event::MenuClosed, Event::Loading(true)] {
            web.event(number, WebEvent::Pane(list.clone()));
            assert!(web.menu.is_some());
            web.event(number, WebEvent::Pane(end));
            assert!(web.menu.is_none());
        }
        web.event(number, WebEvent::Pane(list));
        web.hide(1);
        assert!(web.menu.is_none());
    }
}
