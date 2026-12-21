// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversations with the account site: checking and renewing the session,
//! and fetching what the library and profile are built from.

use std::path::Path;

use openbnet_weblogin::Cookie;
use serde_json::Value;

use openbnet_core::classic::{CdKey, Classic};

use crate::http::{Http, Reply};
use crate::parse::{self, ApiState};
use crate::store::{self, Session};
use crate::{Error, LOGIN_URL, Profile, library};

pub(crate) const API_URL: &str = "https://account.battle.net/api/";
const OVERVIEW_URL: &str = "https://account.battle.net/api/overview";
const GAMES_URL: &str = "https://account.battle.net/api/games-and-subs";
const CLASSIC_URL: &str = "https://account.battle.net/api/classic-games";
/// Region ids the account page asks for transactions with.
const TRANSACTION_REGIONS: &[u8] = &[1, 2, 3];

/// JSON answers are small; anything larger is not what we asked for.
const JSON_LIMIT: u64 = 4 * 1024 * 1024;
/// The sign-in page reached during renewal is HTML and only discarded.
const PAGE_LIMIT: u64 = 8 * 1024 * 1024;

/// Asks `/api/` whether `cookies` are a signed-in session.
pub(crate) fn check(http: &dyn Http, cookies: &mut Vec<Cookie>) -> Result<ApiState, Error> {
    let reply = http.get(API_URL, cookies, JSON_LIMIT)?;
    parse::api_state(&reply)
}

/// Checks the session and, if the site no longer accepts it, lets the
/// sign-in redirect chain issue a fresh one from a still-valid long-lived
/// sign-in cookie. [`Error::SessionExpired`] if that does not work either.
pub(crate) fn ensure_session(
    http: &dyn Http,
    cookies: &mut Vec<Cookie>,
) -> Result<ApiState, Error> {
    let state = check(http, cookies)?;
    if state.authenticated {
        return Ok(state);
    }
    let page = http.get(LOGIN_URL, cookies, PAGE_LIMIT)?;
    let state = check(http, cookies)?;
    if state.authenticated {
        Ok(state)
    } else if page.status != 200 {
        // Those it does not know are shown the sign-in page. Anything else
        // is trouble on the site, and says nothing about the session.
        Err(Error::Http {
            url: LOGIN_URL.to_owned(),
            message: format!("HTTP status {}", page.status),
        })
    } else {
        Err(Error::SessionExpired)
    }
}

/// GETs a JSON endpoint of a session already known to be good. Only a JSON
/// 200 is a success; a 401 or 403 means the session was dropped meanwhile.
fn fetch_json(
    http: &dyn Http,
    cookies: &mut Vec<Cookie>,
    url: &str,
    what: &'static str,
    dump: Option<&Path>,
) -> Result<Value, Error> {
    let reply = http.get(url, cookies, JSON_LIMIT)?;
    if let Some(dir) = dump {
        dump_body(dir, what, &reply);
    }
    match reply.status {
        200 => parse::json(what, &reply),
        401 | 403 => Err(Error::SessionExpired),
        status => Err(Error::Http {
            url: url.to_owned(),
            message: format!("HTTP status {status}"),
        }),
    }
}

/// The BattleTag from the account overview. Best effort: the profile is
/// still worth saving without it.
pub(crate) fn battle_tag(
    http: &dyn Http,
    cookies: &mut Vec<Cookie>,
    dump: Option<&Path>,
) -> Option<String> {
    fetch_json(http, cookies, OVERVIEW_URL, "overview", dump)
        .ok()
        .as_ref()
        .and_then(parse::battle_tag)
}

/// Builds the profile for a freshly signed-in session.
pub(crate) fn profile(
    http: &dyn Http,
    cookies: &mut Vec<Cookie>,
    state: ApiState,
    dump: Option<&Path>,
) -> Profile {
    Profile {
        account_id: state.account_id,
        battle_tag: battle_tag(http, cookies, dump),
    }
}

/// Fetches and builds the library entries.
///
/// Game accounts are required: any failure there fails the whole fetch, so
/// a broken session or a changed format is never mistaken for an empty
/// library. Classic games and each transactions region are extras: one
/// that fails is left out and the rest is still returned, because the
/// game accounts are what ownership mostly rests on. What was left out
/// and why is returned next to the entries, and with a dump directory it
/// is also written to `failures.txt` there.
/// What one read of the account's games found.
#[derive(Debug)]
pub(crate) struct Fetched {
    pub entries: Vec<crate::Owned>,
    pub licenses: Vec<crate::License>,
    /// What could not be read, each as `what: why`.
    pub skipped: Vec<String>,
}

pub(crate) fn library_entries(
    http: &dyn Http,
    cookies: &mut Vec<Cookie>,
    dump: Option<&Path>,
) -> Result<Fetched, Error> {
    let games = fetch_json(http, cookies, GAMES_URL, "games-and-subs", dump)?;
    let accounts = parse::game_accounts(&games)?;
    parse::describe_subscriptions(&games);

    let mut failures: Vec<String> = Vec::new();
    let classics = match fetch_json(http, cookies, CLASSIC_URL, "classic-games", dump) {
        Ok(value) => parse::classic_games(&value),
        Err(error) => {
            failures.push(format!("{}: {error}", crate::CLASSIC_GAMES));
            Vec::new()
        }
    };
    let mut purchases = Vec::new();
    for region in TRANSACTION_REGIONS {
        let url = format!("https://account.battle.net/api/transactions?regionId={region}");
        let what = match region {
            1 => "transactions-1",
            2 => "transactions-2",
            _ => "transactions-3",
        };
        match fetch_json(http, cookies, &url, what, dump) {
            Ok(value) => purchases.extend(parse::purchases(&value)),
            Err(error) => {
                failures.push(format!("purchase history (region {region}): {error}"))
            }
        }
    }
    if let Some(dir) = dump {
        dump_lines(dir, "failures.txt", &failures);
    }
    Ok(Fetched {
        entries: library::entries(&accounts, &classics, &purchases),
        licenses: library::licenses(&accounts),
        skipped: failures,
    })
}

/// The account's CD key for `classic`. The answer is never written down.
pub(crate) fn cd_key(
    http: &dyn Http,
    cookies: &mut Vec<Cookie>,
    classic: &Classic,
) -> Result<Option<CdKey>, Error> {
    let games = fetch_json(http, cookies, CLASSIC_URL, "classic-games", None)?;
    Ok(parse::cd_key(&games, classic))
}

/// Writes a raw response body for diagnosing parsers. Failures to dump are
/// ignored: diagnostics must not break the real work.
fn dump_body(dir: &Path, what: &str, reply: &Reply) {
    let extension = if reply.is_json() { "json" } else { "txt" };
    dump_file(dir, &format!("{what}.{extension}"), &reply.body);
}

/// Writes diagnostic notes, one per line.
pub(crate) fn dump_lines(dir: &Path, name: &str, lines: &[String]) {
    let mut text = lines.join("\n");
    text.push('\n');
    dump_file(dir, name, text.as_bytes());
}

fn dump_file(dir: &Path, name: &str, bytes: &[u8]) {
    if store::ensure_private_dir(dir).is_ok() {
        let _ = store::write_private(dir, name, bytes);
    }
}

/// Keeps the session's cookies current after an exchange that may have
/// rotated them.
pub(crate) fn update_cookies(session: &mut Session, cookies: Vec<Cookie>, now: i64) {
    session.cookies = crate::cookies::keep(cookies, now);
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    /// Serves queued replies per URL and records what was sent.
    #[derive(Default)]
    pub(crate) struct FakeHttp {
        pub replies: RefCell<Vec<(String, VecDeque<Result<Reply, String>>)>>,
        pub requests: RefCell<Vec<(String, Vec<String>)>>,
        /// Cookie set on every reply, to model rotation.
        pub set_cookie: Option<Cookie>,
    }

    impl FakeHttp {
        pub fn reply(&self, url: &str, status: u16, content_type: &str, body: &str) -> &Self {
            self.push(
                url,
                Ok(Reply {
                    status,
                    content_type: Some(content_type.to_owned()),
                    body: body.as_bytes().to_vec(),
                }),
            )
        }

        pub fn fail(&self, url: &str) -> &Self {
            self.push(url, Err("connection refused".to_owned()))
        }

        pub fn signed_in(&self) -> &Self {
            self.reply(API_URL, 200, "application/json", r#"{"authenticated":true,"accountId":77}"#)
        }

        pub fn signed_out(&self) -> &Self {
            self.reply(
                API_URL,
                401,
                "application/json;charset=UTF-8",
                r#"{"authenticated":false,"accountId":null,"userIp":"192.0.2.1"}"#,
            )
        }

        fn push(&self, url: &str, reply: Result<Reply, String>) -> &Self {
            let mut replies = self.replies.borrow_mut();
            match replies.iter_mut().find(|(known, _)| known == url) {
                Some((_, queue)) => queue.push_back(reply),
                None => replies.push((url.to_owned(), VecDeque::from([reply]))),
            }
            self
        }

        pub fn urls(&self) -> Vec<String> {
            self.requests.borrow().iter().map(|(url, _)| url.clone()).collect()
        }
    }

    impl Http for FakeHttp {
        fn send(
            &self,
            url: &str,
            _json: Option<&str>,
            cookies: &mut Vec<Cookie>,
            _limit: u64,
        ) -> Result<Reply, Error> {
            self.requests.borrow_mut().push((
                url.to_owned(),
                cookies.iter().map(|c| c.name.clone()).collect(),
            ));
            if let Some(cookie) = &self.set_cookie {
                cookies.retain(|c| c.name != cookie.name);
                cookies.push(cookie.clone());
            }
            let mut replies = self.replies.borrow_mut();
            let queue = replies
                .iter_mut()
                .find(|(known, _)| known == url)
                .map(|(_, queue)| queue);
            match queue.and_then(|queue| {
                if queue.len() > 1 {
                    queue.pop_front()
                } else {
                    queue.front().map(|reply| match reply {
                        Ok(reply) => Ok(Reply {
                            status: reply.status,
                            content_type: reply.content_type.clone(),
                            body: reply.body.clone(),
                        }),
                        Err(message) => Err(message.clone()),
                    })
                }
            }) {
                Some(Ok(reply)) => Ok(reply),
                Some(Err(message)) => Err(Error::Http {
                    url: url.to_owned(),
                    message,
                }),
                None => Ok(Reply {
                    status: 404,
                    content_type: Some("text/html".to_owned()),
                    body: b"<html>not found</html>".to_vec(),
                }),
            }
        }
    }

    pub(crate) fn cookie(name: &str) -> Cookie {
        Cookie {
            name: name.to_owned(),
            value: format!("secret-{name}-value"),
            domain: ".battle.net".to_owned(),
            path: "/".to_owned(),
            secure: true,
            http_only: true,
            expires: None,
        }
    }

    #[test]
    fn authenticated_session_needs_no_renewal() {
        let http = FakeHttp::default();
        http.signed_in();
        let mut cookies = vec![cookie("SESSIONID")];
        let state = ensure_session(&http, &mut cookies).unwrap();
        assert_eq!(state.account_id, Some(77));
        assert_eq!(http.urls(), [API_URL]);
        assert_eq!(http.requests.borrow()[0].1, ["SESSIONID"]);
    }

    /// What tells a site in trouble from one that does not know the session.
    #[test]
    #[ignore = "needs network"]
    fn visitors_are_shown_the_sign_in_page() {
        for http in [&crate::http::Web::default() as &dyn Http, &crate::http::Plain] {
            let mut cookies = Vec::new();
            assert!(!check(http, &mut cookies).unwrap().authenticated);
            let page = http.get(LOGIN_URL, &mut cookies, PAGE_LIMIT).unwrap();
            assert_eq!(page.status, 200);
            assert!(!check(http, &mut cookies).unwrap().authenticated);
        }
    }

    #[test]
    fn expired_session_is_renewed_through_the_login_url() {
        let http = FakeHttp {
            set_cookie: Some(cookie("FRESH")),
            ..FakeHttp::default()
        };
        http.signed_out().signed_in();
        http.reply(LOGIN_URL, 200, "text/html", "<html>account</html>");
        let mut cookies = vec![cookie("LONG_LIVED")];
        let state = ensure_session(&http, &mut cookies).unwrap();
        assert!(state.authenticated);
        assert_eq!(http.urls(), [API_URL, LOGIN_URL, API_URL]);
        // The cookie the redirect chain set is sent with the second check.
        assert_eq!(http.requests.borrow()[2].1, ["LONG_LIVED", "FRESH"]);
    }

    #[test]
    fn unrenewable_session_is_expired() {
        let http = FakeHttp::default();
        http.signed_out();
        http.reply(LOGIN_URL, 200, "text/html", "<html>sign in</html>");
        let mut cookies = vec![cookie("OLD")];
        assert!(matches!(
            ensure_session(&http, &mut cookies),
            Err(Error::SessionExpired)
        ));
        assert_eq!(http.urls(), [API_URL, LOGIN_URL, API_URL]);
    }

    #[test]
    fn a_site_in_trouble_does_not_end_the_session() {
        let http = FakeHttp::default();
        http.signed_out();
        http.reply(LOGIN_URL, 503, "text/html", "<html>busy</html>");
        let result = ensure_session(&http, &mut vec![cookie("OLD")]);
        assert!(matches!(result, Err(Error::Http { .. })));
    }

    #[test]
    fn html_401_from_the_session_check_is_a_format_error() {
        let http = FakeHttp::default();
        http.reply(API_URL, 401, "text/html", "<html>blocked</html>");
        assert!(matches!(
            ensure_session(&http, &mut Vec::new()),
            Err(Error::Format { what: "session check", .. })
        ));
    }

    #[test]
    fn transport_failure_is_reported_as_http() {
        let http = FakeHttp::default();
        http.fail(API_URL);
        assert!(matches!(
            check(&http, &mut Vec::new()),
            Err(Error::Http { .. })
        ));
    }

    fn library_http() -> FakeHttp {
        let http = FakeHttp::default();
        http.reply(
            GAMES_URL,
            200,
            "application/json",
            r#"{"gameAccounts":[{"titleId":5730135,"localizedGameName":"World of Warcraft","gameAccountStatus":"GOOD","gameAccountRegion":"US"}]}"#,
        );
        http.reply(
            CLASSIC_URL,
            200,
            "application/json",
            r#"{"classicGames":[{"localizedGameName":"Diablo"}]}"#,
        );
        http
    }

    #[test]
    fn library_combines_all_sources() {
        let http = library_http();
        for region in 1..=3 {
            http.reply(
                &format!("https://account.battle.net/api/transactions?regionId={region}"),
                200,
                "application/json",
                r#"{"purchases":[{"productTitle":"Diablo IV","status":"Completed"}]}"#,
            );
        }
        let Fetched {
            entries,
            licenses,
            skipped,
        } = library_entries(&http, &mut Vec::new(), None).unwrap();
        assert_eq!(licenses.len(), 1);
        assert_eq!(licenses[0].program, "WoW");
        assert_eq!(licenses[0].region, "US");
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["World of Warcraft", "Diablo", "Diablo IV"]);
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    #[test]
    fn failing_extras_keep_the_game_accounts() {
        let http = library_http();
        http.reply(
            "https://account.battle.net/api/transactions?regionId=1",
            500,
            "text/html",
            "<html>oops</html>",
        );
        http.fail("https://account.battle.net/api/transactions?regionId=2");
        http.reply(
            "https://account.battle.net/api/transactions?regionId=3",
            200,
            "text/html",
            "<html>not json</html>",
        );
        let dump = tempfile::tempdir().unwrap();
        let Fetched {
            entries, skipped, ..
        } = library_entries(&http, &mut Vec::new(), Some(dump.path())).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(skipped.len(), 3, "{skipped:?}");
        for (line, region) in skipped.iter().zip(1..) {
            assert!(
                line.starts_with(&format!("purchase history (region {region}): ")),
                "{line}"
            );
        }
        let failures = std::fs::read_to_string(dump.path().join("failures.txt")).unwrap();
        assert_eq!(failures.lines().collect::<Vec<_>>(), skipped);
    }

    #[test]
    fn games_and_subs_failures_fail_the_fetch() {
        let http = FakeHttp::default();
        http.reply(GAMES_URL, 200, "text/html", "<html></html>");
        assert!(matches!(
            library_entries(&http, &mut Vec::new(), None),
            Err(Error::Format { what: "games-and-subs", .. })
        ));

        let http = FakeHttp::default();
        http.reply(GAMES_URL, 200, "application/json", r#"{"subscriptions":[]}"#);
        assert!(matches!(
            library_entries(&http, &mut Vec::new(), None),
            Err(Error::Format { what: "games-and-subs", .. })
        ));

        let http = FakeHttp::default();
        http.reply(GAMES_URL, 401, "text/html", "<html></html>");
        assert!(matches!(
            library_entries(&http, &mut Vec::new(), None),
            Err(Error::SessionExpired)
        ));
    }

    #[test]
    fn dumps_are_private_and_skip_the_session_check() {
        let http = library_http();
        http.signed_in();
        let dump = tempfile::tempdir().unwrap();
        let dir = dump.path().join("dump");
        let mut cookies = Vec::new();
        ensure_session(&http, &mut cookies).unwrap();
        library_entries(&http, &mut cookies, Some(&dir)).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            names.push(entry.file_name().into_string().unwrap());
        }
        names.sort();
        assert!(names.contains(&"games-and-subs.json".to_owned()));
        assert!(names.contains(&"classic-games.json".to_owned()));
        assert!(!names.iter().any(|name| name.starts_with("api")));
    }

    #[test]
    fn profile_reads_battle_tag_and_tolerates_its_absence() {
        let state = ApiState {
            authenticated: true,
            account_id: Some(5),
        };
        let http = FakeHttp::default();
        http.reply(
            OVERVIEW_URL,
            200,
            "application/json",
            r#"{"account":{"battleTag":"Someone#1234"}}"#,
        );
        let profile = profile(&http, &mut Vec::new(), state, None);
        assert_eq!(profile.battle_tag.as_deref(), Some("Someone#1234"));
        assert_eq!(profile.account_id, Some(5));

        let http = FakeHttp::default();
        let profile = super::profile(&http, &mut Vec::new(), state, None);
        assert_eq!(profile.battle_tag, None);
    }
}
