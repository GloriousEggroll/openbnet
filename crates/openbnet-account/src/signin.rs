// SPDX-License-Identifier: GPL-3.0-or-later
//! Waiting for the user to finish signing in in the browser.
//!
//! The browser's URLs say when the user has probably arrived back on the
//! account site; only the session check says they really have. The wait is
//! written against [`Pages`], [`Http`] and [`Clock`] so every path through
//! it is tested without a browser, network or real time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use openbnet_weblogin::{Cookie, Pages};

use crate::Error;
use crate::http::Http;
use crate::parse::ApiState;
use crate::{cookies, site};

/// How often the browser is asked where its pages are.
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// The session check hits the site; not more often than this.
pub(crate) const CHECK_INTERVAL: Duration = Duration::from_secs(2);
/// Long enough to type a password and an authenticator code, recover a
/// forgotten one, or solve a challenge.
pub(crate) const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

const ACCOUNT_HOST: &str = "account.battle.net";
/// Paths on the account host that are part of signing in, not its end.
const SIGN_IN_PATHS: &[&str] = &["/login", "/oauth2", "/callback"];

/// Time, injectable so tests do not sleep.
pub(crate) trait Clock {
    fn now(&self) -> Instant;
    fn sleep(&self, duration: Duration);
}

pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Polls until the browser holds a signed-in session and returns its
/// account-site cookies and what `/api/` said about them.
///
/// `trace` is told what the wait saw, for working out why a sign-in did not
/// finish: where the browser's pages were and what each session check
/// said. Lines never hold cookie values or query strings.
pub(crate) fn wait(
    pages: &mut dyn Pages,
    http: &dyn Http,
    clock: &dyn Clock,
    cancel: &AtomicBool,
    unix_now: i64,
    trace: &mut dyn FnMut(String),
) -> Result<(Vec<Cookie>, ApiState), Error> {
    let start = clock.now();
    let mut last_check: Option<Instant> = None;
    let mut shown = String::new();
    loop {
        let now = clock.now();
        let mut note = |text: String| {
            trace(format!("{:>4}s  {text}", now.duration_since(start).as_secs()));
        };
        if cancel.load(Ordering::Relaxed) {
            note("cancelled".to_owned());
            return Err(Error::Cancelled);
        }
        if now.duration_since(start) >= SIGN_IN_TIMEOUT {
            note("timed out".to_owned());
            return Err(Error::TimedOut);
        }

        let urls = match pages.urls() {
            Ok(urls) => urls,
            Err(error) => {
                note(format!("browser: {error}"));
                return Err(browser_error(error));
            }
        };
        let places = urls
            .iter()
            .map(|url| without_query(url))
            .collect::<Vec<_>>()
            .join(" | ");
        if places != shown {
            note(format!("pages: {places}"));
            shown = places;
        }

        let due = last_check.is_none_or(|at| now.duration_since(at) >= CHECK_INTERVAL);
        if due && urls.iter().any(|url| is_signed_in_page(url)) {
            last_check = Some(now);
            let mut jar = cookies::keep(pages.cookies().map_err(browser_error)?, unix_now);
            let sent = jar
                .iter()
                .map(|cookie| format!("{}@{}", cookie.name, cookie.domain))
                .collect::<Vec<_>>()
                .join(", ");
            // A failed check is retried at the next interval: the page may
            // have landed a moment before the session was complete, and a
            // network hiccup should not abort a sign-in the user finished.
            match site::check(http, &mut jar) {
                Ok(state) if state.authenticated => {
                    note("session check: signed in".to_owned());
                    return Ok((cookies::keep(jar, unix_now), state));
                }
                Ok(_) => note(format!(
                    "session check: the site says not signed in (cookies sent: {sent})"
                )),
                Err(error) => note(format!("session check failed: {error}")),
            }
        }
        clock.sleep(POLL_INTERVAL);
    }
}

/// A URL up to its query string or fragment. Those carry one-time sign-in
/// codes and are never written anywhere.
fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or_default()
}

pub(crate) fn browser_error(error: openbnet_weblogin::Error) -> Error {
    match error {
        openbnet_weblogin::Error::Closed => Error::BrowserClosed,
        error => Error::Browser(error),
    }
}

/// Whether `url` is a page of the account site past the sign-in steps.
pub(crate) fn is_signed_in_page(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host.split_once(':') {
        Some((host, "443")) => host,
        Some(_) => return false,
        None => host,
    };
    if !host.eq_ignore_ascii_case(ACCOUNT_HOST) {
        return false;
    }
    let path = &rest[end..];
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = if path.is_empty() { "/" } else { path };
    !SIGN_IN_PATHS.iter().any(|prefix| {
        path == *prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use super::*;
    use crate::site::API_URL;
    use crate::site::tests::{FakeHttp, cookie};

    struct FakeClock {
        start: Instant,
        elapsed: Cell<Duration>,
        sleeps: Cell<u32>,
    }

    impl FakeClock {
        fn new() -> FakeClock {
            FakeClock {
                start: Instant::now(),
                elapsed: Cell::new(Duration::ZERO),
                sleeps: Cell::new(0),
            }
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            self.start + self.elapsed.get()
        }

        fn sleep(&self, duration: Duration) {
            self.elapsed.set(self.elapsed.get() + duration);
            self.sleeps.set(self.sleeps.get() + 1);
        }
    }

    /// Shows queued URL lists, repeating the last one.
    struct FakePages {
        urls: RefCell<VecDeque<Result<Vec<String>, openbnet_weblogin::Error>>>,
        cookies: Vec<Cookie>,
        cookie_reads: Cell<u32>,
    }

    impl FakePages {
        fn new(steps: Vec<Result<Vec<&str>, openbnet_weblogin::Error>>) -> FakePages {
            FakePages {
                urls: RefCell::new(
                    steps
                        .into_iter()
                        .map(|step| step.map(|urls| urls.into_iter().map(str::to_owned).collect()))
                        .collect(),
                ),
                cookies: vec![
                    cookie("SESSIONID"),
                    Cookie {
                        domain: ".tracker.example".to_owned(),
                        ..cookie("tracker")
                    },
                ],
                cookie_reads: Cell::new(0),
            }
        }
    }

    impl Pages for FakePages {
        fn urls(&mut self) -> Result<Vec<String>, openbnet_weblogin::Error> {
            let mut urls = self.urls.borrow_mut();
            if urls.len() > 1 {
                return urls.pop_front().unwrap();
            }
            match urls.front().unwrap() {
                Ok(list) => Ok(list.clone()),
                Err(openbnet_weblogin::Error::Closed) => Err(openbnet_weblogin::Error::Closed),
                Err(other) => Err(openbnet_weblogin::Error::Protocol(other.to_string())),
            }
        }

        fn cookies(&mut self) -> Result<Vec<Cookie>, openbnet_weblogin::Error> {
            self.cookie_reads.set(self.cookie_reads.get() + 1);
            Ok(self.cookies.clone())
        }
    }

    const SIGN_IN: &str = "https://account.battle.net/login/en/?ref=x";
    const DONE: &str = "https://account.battle.net/overview";

    fn run(
        pages: &mut FakePages,
        http: &FakeHttp,
        clock: &FakeClock,
        cancel: &AtomicBool,
    ) -> Result<(Vec<Cookie>, ApiState), Error> {
        wait(pages, http, clock, cancel, 0, &mut |_| {})
    }

    #[test]
    fn the_trace_shows_pages_and_checks_without_secrets() {
        let callback = "https://account.battle.net/callback/oauth2/code/account-settings?code=SECRET&state=S#frag";
        let mut pages = FakePages::new(vec![Ok(vec![SIGN_IN]), Ok(vec![callback]), Ok(vec![DONE])]);
        let http = FakeHttp::default();
        http.signed_out();
        http.fail(API_URL);
        http.signed_in();
        let clock = FakeClock::new();
        let mut lines = Vec::new();
        wait(&mut pages, &http, &clock, &AtomicBool::new(false), 0, &mut |line| {
            lines.push(line)
        })
        .unwrap();
        let text = lines.join("\n");
        assert_eq!(
            lines[..3],
            [
                "   0s  pages: https://account.battle.net/login/en/",
                "   0s  pages: https://account.battle.net/callback/oauth2/code/account-settings",
                "   1s  pages: https://account.battle.net/overview",
            ],
            "{text}"
        );
        assert_eq!(
            lines[3],
            "   1s  session check: the site says not signed in (cookies sent: SESSIONID@.battle.net)"
        );
        assert!(lines[4].starts_with("   3s  session check failed: "), "{text}");
        assert_eq!(lines[5], "   5s  session check: signed in");
        assert_eq!(lines.len(), 6, "{text}");
        for secret in ["SECRET", "state=", "frag", "ref=x", "tracker", "secret-"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }

    #[test]
    fn success_returns_filtered_cookies_and_state() {
        let mut pages = FakePages::new(vec![Ok(vec![SIGN_IN]), Ok(vec![SIGN_IN]), Ok(vec![DONE])]);
        let http = FakeHttp::default();
        http.signed_in();
        let clock = FakeClock::new();
        let (cookies, state) = run(&mut pages, &http, &clock, &AtomicBool::new(false)).unwrap();
        assert_eq!(state.account_id, Some(77));
        let names: Vec<_> = cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["SESSIONID"]);
        assert_eq!(http.requests.borrow()[0].1, ["SESSIONID"]);
        assert_eq!(clock.sleeps.get(), 2);
    }

    #[test]
    fn premature_match_keeps_waiting_and_checks_are_throttled() {
        let mut pages = FakePages::new(vec![Ok(vec![DONE])]);
        let http = FakeHttp::default();
        // Not yet signed in for the first three checks.
        http.signed_out().signed_out().signed_out().signed_in();
        let clock = FakeClock::new();
        run(&mut pages, &http, &clock, &AtomicBool::new(false)).unwrap();
        assert_eq!(http.urls(), [API_URL; 4]);
        assert_eq!(pages.cookie_reads.get(), 4);
        // Checks at 0 s, 2 s, 4 s and 6 s, with polls every 0.5 s between.
        assert_eq!(clock.elapsed.get(), Duration::from_secs(6));
        assert_eq!(clock.sleeps.get(), 12);
    }

    #[test]
    fn failed_checks_are_retried() {
        let mut pages = FakePages::new(vec![Ok(vec![DONE])]);
        let http = FakeHttp::default();
        http.fail(API_URL);
        http.reply(API_URL, 401, "text/html", "<html></html>");
        http.signed_in();
        let clock = FakeClock::new();
        assert!(run(&mut pages, &http, &clock, &AtomicBool::new(false)).is_ok());
        assert_eq!(http.urls().len(), 3);
    }

    #[test]
    fn closed_window_is_browser_closed() {
        let mut pages = FakePages::new(vec![Ok(vec![SIGN_IN]), Err(openbnet_weblogin::Error::Closed)]);
        let http = FakeHttp::default();
        let clock = FakeClock::new();
        assert!(matches!(
            run(&mut pages, &http, &clock, &AtomicBool::new(false)),
            Err(Error::BrowserClosed)
        ));
        assert!(http.urls().is_empty());
    }

    #[test]
    fn other_browser_errors_pass_through() {
        let mut pages = FakePages::new(vec![Err(openbnet_weblogin::Error::Protocol("bad".to_owned()))]);
        let http = FakeHttp::default();
        let clock = FakeClock::new();
        assert!(matches!(
            run(&mut pages, &http, &clock, &AtomicBool::new(false)),
            Err(Error::Browser(openbnet_weblogin::Error::Protocol(_)))
        ));
    }

    #[test]
    fn cancel_stops_the_wait() {
        let mut pages = FakePages::new(vec![Ok(vec![SIGN_IN])]);
        let http = FakeHttp::default();
        let clock = FakeClock::new();
        let cancel = AtomicBool::new(true);
        assert!(matches!(
            run(&mut pages, &http, &clock, &cancel),
            Err(Error::Cancelled)
        ));
        assert_eq!(clock.sleeps.get(), 0);
    }

    #[test]
    fn gives_up_after_the_timeout() {
        let mut pages = FakePages::new(vec![Ok(vec![SIGN_IN])]);
        let http = FakeHttp::default();
        let clock = FakeClock::new();
        assert!(matches!(
            run(&mut pages, &http, &clock, &AtomicBool::new(false)),
            Err(Error::TimedOut)
        ));
        assert_eq!(clock.elapsed.get(), SIGN_IN_TIMEOUT);
        assert!(http.urls().is_empty());
    }

    #[test]
    fn timeout_applies_while_never_authenticated() {
        let mut pages = FakePages::new(vec![Ok(vec![DONE])]);
        let http = FakeHttp::default();
        http.signed_out();
        let clock = FakeClock::new();
        assert!(matches!(
            run(&mut pages, &http, &clock, &AtomicBool::new(false)),
            Err(Error::TimedOut)
        ));
        // One check per 2 s over 15 minutes.
        assert_eq!(http.urls().len(), 450);
    }

    #[test]
    fn signed_in_pages_are_recognised() {
        for url in [
            "https://account.battle.net/overview",
            "https://account.battle.net/",
            "https://account.battle.net",
            "https://ACCOUNT.battle.net:443/details?x=1",
            "https://account.battle.net/loginx",
            "https://account.battle.net/games#top",
        ] {
            assert!(is_signed_in_page(url), "{url}");
        }
        for url in [
            "https://account.battle.net/login/en/",
            "https://account.battle.net/login",
            "https://account.battle.net/oauth2/authorization/account-settings",
            "https://account.battle.net/callback/oauth2/code/account-settings?code=x",
            "https://oauth.battle.net/authorize?redirect_uri=https://account.battle.net/overview",
            "http://account.battle.net/overview",
            "https://account.battle.net.evil.example/overview",
            "https://account.battle.net:8443/overview",
            "about:blank",
        ] {
            assert!(!is_signed_in_page(url), "{url}");
        }
    }
}
