// SPDX-License-Identifier: GPL-3.0-or-later
//! HTTP access for the account site and the shop, behind a trait so the
//! session and library logic can be tested offline.
//!
//! What is asked with a session goes through [`Web`]: a WebKit view without
//! a window, from the program that also shows the sign-in page. Its requests
//! are WebKit's own in every respect. Only without that program does openbnet
//! ask by itself, with [`Plain`], and then under its own name: its requests
//! are not a browser's, so they do not say they are.

use std::cell::RefCell;
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use openbnet_weblogin::{Cookie, Requests};
use ureq::ResponseExt;
use ureq::http::Uri;

use crate::Error;
use crate::cookies;

/// Sent with every request of [`Plain`], so the site can tell what is calling
/// it.
pub const USER_AGENT: &str = concat!("openbattlenet/", env!("CARGO_PKG_VERSION"));

/// One request, including any redirects, may take this long in total.
const TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The sign-in redirect chain passes through a handful of hosts.
const MAX_REDIRECTS: u32 = 10;

/// The sites' JSON APIs, which their pages ask; everything else is a page.
const APIS: &[&str] =
    &["https://account.battle.net/api/", "https://us.shop.battle.net/api/user"];

fn is_api(url: &str) -> bool {
    APIS.iter().any(|api| url.starts_with(api))
}

/// What came back from a GET.
pub(crate) struct Reply {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// The body may hold personal data, so only its size is shown.
impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reply")
            .field("status", &self.status)
            .field("content_type", &self.content_type)
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl Reply {
    /// Whether the server said the body is JSON. An HTML error page is never
    /// read as JSON, even if it happens to parse.
    pub fn is_json(&self) -> bool {
        self.content_type
            .as_deref()
            .is_some_and(|content_type| content_type.to_ascii_lowercase().contains("json"))
    }
}

/// Asks for a URL with a session's cookies.
pub(crate) trait Http {
    /// Fetches `url`, or posts `json` to it, following redirects, sending `cookies` and updating
    /// them with whatever the server set along the way (also when the
    /// request fails part-way). Any status is a reply, not an error. Fails
    /// when the body exceeds `limit` bytes.
    fn send(
        &self,
        url: &str,
        json: Option<&str>,
        cookies: &mut Vec<Cookie>,
        limit: u64,
    ) -> Result<Reply, Error>;

    fn get(&self, url: &str, cookies: &mut Vec<Cookie>, limit: u64) -> Result<Reply, Error> {
        self.send(url, None, cookies, limit)
    }
}

/// Notes which addresses were asked for and how that ended, for finding out
/// why a session was refused: no parameters, nothing of what was said, and of
/// the cookies only how many there were.
pub(crate) struct Noted<'a> {
    http: &'a dyn Http,
    notes: RefCell<Vec<String>>,
}

impl<'a> Noted<'a> {
    pub fn new(http: &'a dyn Http) -> Noted<'a> {
        Noted { http, notes: RefCell::default() }
    }

    pub fn notes(&self) -> String {
        self.notes.borrow().join("; ")
    }
}

impl Http for Noted<'_> {
    fn send(
        &self,
        url: &str,
        json: Option<&str>,
        cookies: &mut Vec<Cookie>,
        limit: u64,
    ) -> Result<Reply, Error> {
        let lasting = |cookies: &[Cookie]| cookies.iter().filter(|c| c.expires.is_some()).count();
        let before = (cookies.len(), lasting(cookies));
        if self.notes.borrow().is_empty() {
            let line = lasting_cookies(cookies, unix_now());
            self.notes.borrow_mut().push(line);
        }
        let result = self.http.send(url, json, cookies, limit);
        let answer = match &result {
            Ok(reply) => format!("HTTP {}", reply.status),
            Err(_) => "no answer".to_owned(),
        };
        let page = url.split(['?', '#']).next().unwrap_or_default();
        self.notes.borrow_mut().push(format!(
            "{page}: {answer}, cookies {} ({} lasting) -> {} ({})",
            before.0,
            before.1,
            cookies.len(),
            lasting(cookies),
        ));
        result
    }
}

/// Which cookies last beyond the session and how long each has left, the
/// first to go first: names and hosts only, as their values are credentials.
fn lasting_cookies(cookies: &[Cookie], now: i64) -> String {
    let mut lasting: Vec<(i64, String)> = cookies
        .iter()
        .filter_map(|cookie| {
            let left = cookie.expires? - now;
            let host = cookie.domain.trim_start_matches('.');
            Some((left, format!("{}@{host} {}", cookie.name, duration(left))))
        })
        .collect();
    lasting.sort();
    let named: Vec<String> = lasting.into_iter().map(|(_, named)| named).collect();
    format!("lasting cookies: {}", if named.is_empty() { "none".to_owned() } else { named.join(", ") })
}

/// A span of seconds as the hours or days it is, roughly.
pub(crate) fn duration(seconds: i64) -> String {
    match seconds {
        ..0 => "gone".to_owned(),
        0..7_200 => format!("{}m", seconds / 60),
        7_200..172_800 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// The real thing. Starts the web view with the first request and keeps it,
/// with its cookies, until this is dropped.
#[derive(Default)]
pub(crate) struct Web(RefCell<Engine>);

#[derive(Default)]
enum Engine {
    #[default]
    NotStarted,
    View {
        view: Box<Requests>,
        /// The cookies as they were returned last: the view has them, and
        /// those of other sites that only it keeps.
        held: Vec<Cookie>,
    },
    Plain,
}

impl Engine {
    fn start() -> Engine {
        match Requests::start() {
            Ok(view) => Engine::View { view: Box::new(view), held: Vec::new() },
            Err(error) => {
                eprintln!("openbnet: asking the account's sites without WebKit: {error}");
                Engine::Plain
            }
        }
    }
}

impl Http for Web {
    fn send(
        &self,
        url: &str,
        json: Option<&str>,
        cookies: &mut Vec<Cookie>,
        limit: u64,
    ) -> Result<Reply, Error> {
        let mut engine = self.0.borrow_mut();
        if let Engine::NotStarted = *engine {
            *engine = Engine::start();
        }
        let (view, held) = match &mut *engine {
            Engine::View { view, held } => (view, held),
            Engine::Plain => return Plain.send(url, json, cookies, limit),
            Engine::NotStarted => unreachable!("just started"),
        };
        let failed = |error: openbnet_weblogin::Error| Error::Http {
            url: url.to_owned(),
            message: match error {
                openbnet_weblogin::Error::Protocol(message) => message,
                error => error.to_string(),
            },
        };
        if cookies != held {
            view.fill(cookies).map_err(failed)?;
        }
        let answer = if is_api(url) {
            view.fetch(url, json, limit)
        } else {
            view.visit(url, limit)
        };
        // Also after a failure: the site may have changed them before it.
        let now = view.cookies().map(|now| cookies::keep(now, unix_now()));
        if let Ok(now) = now {
            held.clone_from(&now);
            *cookies = now;
        }
        answer.map_err(failed).map(|answer| Reply {
            status: answer.status,
            content_type: answer.content_type,
            body: answer.body.into_bytes(),
        })
    }
}

/// openbnet's own requests, over ureq.
pub(crate) struct Plain;

impl Http for Plain {
    fn send(
        &self,
        url: &str,
        json: Option<&str>,
        cookies: &mut Vec<Cookie>,
        limit: u64,
    ) -> Result<Reply, Error> {
        // A fresh agent, so its jar holds exactly the session it was given.
        let agent = agent();
        fill_jar(&agent, cookies, unix_now());

        let failed = |message: String| Error::Http {
            url: url.to_owned(),
            message,
        };
        let accept = if is_api(url) { "application/json" } else { "*/*" };
        let result = match json {
            None => agent.get(url).header("Accept", accept).call(),
            Some(json) => agent
                .post(url)
                .header("Accept", accept)
                .header("Content-Type", "application/json")
                .send(json),
        };

        let mut visited: Vec<Uri> = url.parse::<Uri>().into_iter().collect();
        let reply = match result {
            Ok(mut response) => {
                if let Some(history) = response.get_redirect_history() {
                    visited.extend(history.iter().cloned());
                }
                visited.push(response.get_uri().clone());
                let status = response.status().as_u16();
                let content_type = response
                    .headers()
                    .get("content-type")
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                response
                    .body_mut()
                    .with_config()
                    .limit(limit)
                    .read_to_vec()
                    .map(|body| Reply {
                        status,
                        content_type,
                        body,
                    })
                    .map_err(|error| failed(error.to_string()))
            }
            Err(error) => Err(failed(error.to_string())),
        };

        *cookies = read_jar(&agent, cookies, &visited, unix_now());
        reply
    }
}

/// With a jar of its own, still empty.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .max_redirects(MAX_REDIRECTS)
        .save_redirect_history(true)
        .https_only(true)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

fn fill_jar(agent: &ureq::Agent, cookies: &[Cookie], now: i64) {
    let mut jar = agent.cookie_jar_lock();
    for cookie in cookies {
        let Some((text, origin)) = cookies::to_set_cookie(cookie, now) else {
            continue;
        };
        let Ok(origin) = origin.parse::<Uri>() else {
            continue;
        };
        if let Ok(parsed) = ureq::Cookie::parse(text, &origin) {
            let _ = jar.insert(parsed, &origin);
        }
    }
}

/// The jar's cookies as session cookies, filtered to the account sites.
fn read_jar(agent: &ureq::Agent, before: &[Cookie], visited: &[Uri], now: i64) -> Vec<Cookie> {
    let jar = agent.cookie_jar_lock();

    let mut hosts: Vec<String> = Vec::new();
    let mut paths: Vec<String> = vec!["/".to_owned()];
    let add = |list: &mut Vec<String>, item: String| {
        if !list.contains(&item) {
            list.push(item);
        }
    };
    for uri in visited {
        if let Some(host) = uri.host() {
            add(&mut hosts, host.to_ascii_lowercase());
        }
        add(&mut paths, cookies::default_path(uri.path()));
    }
    for cookie in before {
        add(
            &mut hosts,
            cookie.domain.trim_start_matches('.').to_ascii_lowercase(),
        );
        add(&mut paths, cookie.path.clone());
    }

    let mut out = Vec::new();
    for cookie in jar.iter() {
        let name = cookie.name().to_owned();
        let value = cookie.value().to_owned();
        let text = cookie.to_string();
        let attributes_text = text
            .get(name.len() + 1 + value.len()..)
            .unwrap_or_default();
        let attributes = cookies::parse_attributes(attributes_text, now);

        let candidate_hosts: Vec<String> = match &attributes.domain {
            Some(domain) => vec![domain.clone()],
            None => hosts.clone(),
        };
        let candidate_paths: Vec<String> = match &attributes.path {
            Some(path) => vec![path.clone()],
            None => paths.clone(),
        };
        let filed = candidate_hosts.iter().find_map(|host| {
            candidate_paths.iter().find_map(|path| {
                jar.get(host, path, &name)
                    .filter(|found| found.value() == value)
                    .map(|_| (host.clone(), path.clone()))
            })
        });
        // A cookie that cannot be placed cannot be sent back correctly.
        let Some((host, path)) = filed else { continue };
        let domain = if attributes.domain.is_some() {
            format!(".{host}")
        } else {
            host
        };
        // ureq files cookies from responses without their Secure and
        // HttpOnly flags. Everything here travels over HTTPS only (the agent
        // refuses plain HTTP), so Secure is set; HttpOnly is carried over
        // from the cookie this one replaces, if any.
        let http_only = attributes.http_only
            || before.iter().any(|old| {
                old.http_only
                    && old.name == name
                    && old.domain.eq_ignore_ascii_case(&domain)
                    && old.path == path
            });
        out.push(Cookie {
            name,
            value,
            domain,
            path,
            secure: true,
            http_only,
            expires: attributes.expires,
            same_site: None,
        });
    }
    cookies::keep(out, now)
}

/// Seconds since the Unix epoch.
pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, domain: &str, path: &str) -> Cookie {
        Cookie {
            name: name.to_owned(),
            value: format!("value-of-{name}"),
            domain: domain.to_owned(),
            path: path.to_owned(),
            secure: true,
            http_only: false,
            expires: Some(unix_now() + 3_600),
            same_site: None,
        }
    }

    #[test]
    fn the_lasting_cookies_are_named_without_their_values() {
        let now = unix_now();
        let mut long = cookie("long", ".example.org", "/");
        long.expires = Some(now + 20 * 86_400);
        let mut brief = cookie("brief", "example.org", "/");
        brief.expires = None;
        let soon = cookie("soon", "example.org", "/");
        let line = lasting_cookies(&[long, brief, soon], now);
        assert_eq!(line, "lasting cookies: soon@example.org 60m, long@example.org 20d");
        assert!(!line.contains("value-of"));
        assert_eq!(lasting_cookies(&[], now), "lasting cookies: none");
    }

    /// Loads cookies into a real ureq jar the way `Plain` does and
    /// reads them back, without any request.
    #[test]
    fn jar_round_trip_preserves_scope_and_filters_foreign_cookies() {
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        let input = vec![
            cookie("SESSIONID", "account.battle.net", "/"),
            cookie("web", ".battle.net", "/"),
            cookie("scoped", "account.battle.net", "/api"),
            cookie("other", ".example.com", "/"),
        ];
        let now = unix_now();
        {
            let mut jar = agent.cookie_jar_lock();
            for c in &input {
                let (text, origin) = cookies::to_set_cookie(c, now).unwrap();
                let origin: Uri = origin.parse().unwrap();
                jar.insert(ureq::Cookie::parse(text, &origin).unwrap(), &origin)
                    .unwrap();
            }
        }
        let back = read_jar(&agent, &input, &[], now);
        let mut summary: Vec<_> = back
            .iter()
            .map(|c| (c.name.as_str(), c.domain.as_str(), c.path.as_str()))
            .collect();
        summary.sort();
        assert_eq!(
            summary,
            [
                ("SESSIONID", "account.battle.net", "/"),
                ("scoped", "account.battle.net", "/api"),
                ("web", ".battle.net", "/"),
            ]
        );
        for c in &back {
            assert_eq!(c.value, format!("value-of-{}", c.name));
            assert!(c.secure);
            let expires = c.expires.unwrap();
            assert!((expires - (now + 3_600)).abs() <= 2);
        }
    }

    #[test]
    fn reply_debug_hides_the_body() {
        let reply = Reply {
            status: 200,
            content_type: Some("application/json".to_owned()),
            body: b"{\"battleTag\":\"Someone#1234\"}".to_vec(),
        };
        let shown = format!("{reply:?}");
        assert!(!shown.contains("Someone"));
        assert!(shown.contains("body_len"));
    }

    #[test]
    fn only_json_content_types_count_as_json() {
        let reply = |content_type: Option<&str>| Reply {
            status: 401,
            content_type: content_type.map(str::to_owned),
            body: b"{}".to_vec(),
        };
        assert!(reply(Some("application/json;charset=UTF-8")).is_json());
        assert!(reply(Some("application/problem+json")).is_json());
        assert!(!reply(Some("text/html")).is_json());
        assert!(!reply(None).is_json());
    }

    #[test]
    fn user_agent_names_the_crate_version() {
        assert_eq!(USER_AGENT, format!("openbattlenet/{}", env!("CARGO_PKG_VERSION")));
    }

    /// Needs the network and a display, and the `openbnet-webview` program.
    /// Nobody is signed in.
    #[test]
    #[ignore = "needs network"]
    fn the_sites_answer_the_web_view_as_they_answer_openbnet() {
        let (web, mut cookies) = (Web::default(), Vec::new());
        let start = std::time::Instant::now();
        let api = web.get(APIS[0], &mut cookies, 1 << 20).unwrap();
        println!("the first answer after {:?}", start.elapsed());
        assert!(matches!(*web.0.borrow(), Engine::View { .. }), "not by WebKit");
        let plain = Plain.get(APIS[0], &mut Vec::new(), 1 << 20).unwrap();
        assert_eq!((api.status, api.is_json()), (plain.status, plain.is_json()));
        let page = web.get(crate::LOGIN_URL, &mut cookies, 8 << 20).unwrap();
        println!("the sign-in page: {}, {} cookies", page.status, cookies.len());
        assert!(page.status == 200 && !cookies.is_empty() && !page.body.is_empty());
        println!("all of it after {:?}", start.elapsed());
    }
}
