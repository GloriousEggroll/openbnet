// SPDX-License-Identifier: GPL-3.0-or-later
//! A diagnostic for whether a signed-in user gets their own version of a
//! game's page from the content service.
//!
//! The game pages openbnet draws come from the content-api on
//! `api.blizzard.com`, which openbnet fetches anonymously, so everyone is
//! served the same, general page. The official client fetches them with the
//! user signed in, and the service may then answer with the account's own
//! version (its owned games marked, its own recommendations). This probe
//! fetches a page both ways and reports how the answers differ, in structure
//! only: a status, a length, a count, a yes/no. It never prints a cookie, a
//! token, a name or any other value, so the line is safe to paste back.
//!
//! It runs only when `OPENBNET_CONTENT_PROBE` holds a content id (the kind a
//! game's page is built from, such as `osi`). It reuses the saved sign-in and
//! never signs in. When `OPENBNET_CONTENT_PROBE_PROGRAM` also holds a program
//! code (`Fen`, `WoW`…) it mints a one-time game token for it and tries that
//! as a bearer token as well: only if the user has Battle.net's services
//! switched on, since that asks the login server.
//!
//! It also fetches the signed-in Home web page (`content-ui.battle.net`, which
//! is under `.battle.net`, so the session cookie reaches it) anonymously and
//! with the cookie, to see whether that web surface personalizes server-side —
//! the one route to account-specific content that does not need the official
//! client's identity.
//!
//! Credentials are sent only to Blizzard hosts, over HTTPS, and only when they
//! are actually scoped to the host, as a browser would send them.

use std::path::Path;

use openbnet_account::Account;
use serde_json::Value;

const ENV_ID: &str = "OPENBNET_CONTENT_PROBE";
const ENV_PROGRAM: &str = "OPENBNET_CONTENT_PROBE_PROGRAM";
/// The one host a user's credentials may be sent to here.
const API_HOST: &str = "api.blizzard.com";
const LIMIT: u64 = 8 * 1024 * 1024;

/// Keys that, when present anywhere in the answer, suggest it is tied to an
/// account rather than general. Compared in lower case.
const MARKERS: &[&str] = &[
    "owned", "isowned", "owns", "entitled", "entitlement", "entitlements",
    "purchased", "playable", "hasgame", "wishlist", "userstate", "personalized",
];

/// Runs the probe when `OPENBNET_CONTENT_PROBE` is set; otherwise returns at
/// once, without touching the account store. `services` is the user's choice
/// about the login server.
pub fn run_if_asked(data_dir: &Path, services: bool) {
    let Some(content_id) = std::env::var(ENV_ID).ok().filter(|id| !id.is_empty()) else {
        return;
    };
    let Some((page, offers)) = openbnet_content::api_urls(&content_id) else {
        eprintln!("content-probe: {content_id:?} is not a content id");
        return;
    };
    let account = Account::new(data_dir);
    account.use_services(services);
    let agent = agent();

    // Gathered once; the values themselves are never printed.
    let scoped: Vec<String> = account
        .web_cookies()
        .iter()
        .filter(|cookie| host_matches(&cookie.domain, API_HOST))
        .map(|cookie| format!("{}={}", cookie.name, cookie.value))
        .collect();
    let cookie = (!scoped.is_empty()).then(|| scoped.join("; "));
    let bearer = std::env::var(ENV_PROGRAM)
        .ok()
        .filter(|program| !program.is_empty())
        .and_then(|program| match account.game_token(&program) {
            Ok(Some(token)) => Some(token.secret().to_owned()),
            Ok(None) => {
                eprintln!("content-probe: not signed in for program {program:?}");
                None
            }
            Err(error) => {
                eprintln!("content-probe: no token for {program:?}: {error}");
                None
            }
        });

    eprintln!(
        "content-probe: id={content_id} creds: cookies-scoped-to-api={} bearer={}",
        cookie.is_some(),
        bearer.is_some(),
    );
    for (what, url) in [("page", &page), ("offers", &offers)] {
        let anon = probe(&agent, url, None, None);
        let with_cookie = cookie.as_deref().map(|c| probe(&agent, url, None, Some(c)));
        let with_bearer = bearer.as_deref().map(|b| probe(&agent, url, Some(b), None));
        eprintln!(
            "content-probe: {what}: anon{anon}{}{}",
            with_cookie.map(|f| format!(" cookie{f}")).unwrap_or_default(),
            with_bearer.map(|f| format!(" bearer{f}")).unwrap_or_default(),
        );
    }

    // The web Home: the one phoenix page the official client shows (there are
    // no per-game phoenix pages — they 404). It is under .battle.net, so the
    // session cookie reaches it, unlike the content-api. If the signed-in
    // answer differs, the web surface personalizes server-side on the cookie.
    let web_cookie = {
        let scoped: Vec<String> = account
            .web_cookies()
            .iter()
            .filter(|cookie| host_matches(&cookie.domain, WEB_HOST))
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();
        (!scoped.is_empty()).then(|| scoped.join("; "))
    };
    let anon = web_probe(&agent, None);
    let signed = web_cookie.as_deref().map(|c| web_probe(&agent, Some(c)));
    eprintln!(
        "content-probe: web-home (cookies={}): anon{anon}{}",
        web_cookie.is_some(),
        signed.map(|mark| format!(" cookie{mark}")).unwrap_or_default(),
    );
}

/// The signed-in Home web page: a Next.js page under `.battle.net`, so the
/// session cookie reaches it and it may render the account's own version.
const WEB_HOME: &str = "https://content-ui.battle.net/en-us/phoenix/homepage";
const WEB_HOST: &str = "content-ui.battle.net";

/// A structure-only summary of the Home page. Counts only, never content:
/// `products` is how many product references it carries, `account` how many
/// account-key names appear (a hint it rendered as signed in) — never a value.
struct WebMark {
    status: u16,
    bytes: usize,
    products: usize,
    account: usize,
}

impl std::fmt::Display for WebMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[status={} bytes={} products={} account={}]",
            self.status, self.bytes, self.products, self.account
        )
    }
}

fn web_probe(agent: &ureq::Agent, cookie: Option<&str>) -> WebMark {
    match fetch_web(agent, WEB_HOME, cookie) {
        Ok((status, body)) => {
            let text = String::from_utf8_lossy(&body);
            WebMark {
                status,
                bytes: body.len(),
                products: text.matches("cxpProduct").count(),
                account: text.matches("battleTag").count() + text.matches("accountId").count(),
            }
        }
        Err(_) => WebMark { status: 0, bytes: 0, products: 0, account: 0 },
    }
}

/// Fetches a page, following redirects by hand so the cookie is re-sent only
/// while the host is still the web host — and never carried off it.
fn fetch_web(agent: &ureq::Agent, url: &str, cookie: Option<&str>) -> Result<(u16, Vec<u8>), ureq::Error> {
    let mut at = url.to_owned();
    for _ in 0..5 {
        let on_web_host = host_of(&at).as_deref() == Some(WEB_HOST);
        let mut request = agent.get(&at).config().http_status_as_error(false).max_redirects(0).build();
        if let (Some(cookie), true) = (cookie, on_web_host) {
            request = request.header("Cookie", cookie);
        }
        let mut response = request.call()?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            if let Some(location) = response.headers().get("location").and_then(|l| l.to_str().ok()) {
                at = join(&at, location);
                continue;
            }
        }
        let body = response.body_mut().with_config().limit(LIMIT).read_to_vec()?;
        return Ok((status, body));
    }
    Ok((0, Vec::new()))
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    rest.split(['/', '?', '#']).next().map(str::to_ascii_lowercase)
}

/// `location` resolved against the `base` it was given at. Handles an absolute
/// URL, a root-relative path, and a plain relative one.
fn join(base: &str, location: &str) -> String {
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_owned();
    }
    let host_end = base
        .find("://")
        .map(|i| i + 3)
        .map(|i| base[i..].find('/').map_or(base.len(), |j| i + j))
        .unwrap_or(base.len());
    if let Some(path) = location.strip_prefix('/') {
        format!("{}/{path}", &base[..host_end])
    } else {
        let dir_end = base.rfind('/').filter(|&i| i >= host_end).unwrap_or(host_end);
        format!("{}/{location}", &base[..dir_end])
    }
}

/// A structure-only summary of one answer. Holds nothing from it verbatim.
struct Fingerprint {
    status: u16,
    bytes: usize,
    items: usize,
    personal: bool,
}

impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[status={} bytes={} items={} personal={}]",
            self.status, self.bytes, self.items, self.personal
        )
    }
}

fn probe(agent: &ureq::Agent, url: &str, bearer: Option<&str>, cookie: Option<&str>) -> Fingerprint {
    match fetch(agent, url, bearer, cookie) {
        Ok((status, body)) => {
            let value = serde_json::from_slice::<Value>(&body).ok();
            Fingerprint {
                status,
                bytes: body.len(),
                items: value.as_ref().map_or(0, count_items),
                personal: value.as_ref().is_some_and(has_personal),
            }
        }
        Err(_) => Fingerprint { status: 0, bytes: 0, items: 0, personal: false },
    }
}

fn fetch(
    agent: &ureq::Agent,
    url: &str,
    bearer: Option<&str>,
    cookie: Option<&str>,
) -> Result<(u16, Vec<u8>), ureq::Error> {
    // A non-2xx status is an answer here, not an error: its code is the point.
    let mut request = agent.get(url).config().http_status_as_error(false).build();
    if let Some(bearer) = bearer {
        request = request.header("Authorization", &format!("Bearer {bearer}"));
    }
    if let Some(cookie) = cookie {
        request = request.header("Cookie", cookie);
    }
    let mut response = request.call()?;
    let status = response.status().as_u16();
    let body = response.body_mut().with_config().limit(LIMIT).read_to_vec()?;
    Ok((status, body))
}

fn agent() -> ureq::Agent {
    // Timeouts so a stalled fetch can never hang openbnet's startup.
    let t = std::time::Duration::from_secs(15);
    ureq::Agent::config_builder()
        .user_agent(openbnet_account::USER_AGENT)
        .timeout_connect(Some(t))
        .timeout_recv_response(Some(t))
        .timeout_recv_body(Some(t))
        .build()
        .into()
}

/// Whether a cookie for `domain` would be sent to `host`, as a browser sends
/// it: the host is the domain or, for a `.domain`, under it.
fn host_matches(domain: &str, host: &str) -> bool {
    let domain = domain.strip_prefix('.').unwrap_or(domain);
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// How many entries the answer carries under any `contentItems`.
fn count_items(value: &Value) -> usize {
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, child)| {
                let here = (key == "contentItems").then(|| child.as_array().map_or(0, Vec::len));
                here.unwrap_or(0) + count_items(child)
            })
            .sum(),
        Value::Array(items) => items.iter().map(count_items).sum(),
        _ => 0,
    }
}

/// Whether any [`MARKERS`] key appears anywhere in the answer.
fn has_personal(value: &Value) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(key, child)| MARKERS.contains(&key.to_ascii_lowercase().as_str()) || has_personal(child)),
        Value::Array(items) => items.iter().any(has_personal),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cookies_go_only_to_their_host() {
        assert!(host_matches(".blizzard.com", "api.blizzard.com"));
        assert!(host_matches("api.blizzard.com", "api.blizzard.com"));
        assert!(!host_matches(".battle.net", "api.blizzard.com"));
        assert!(!host_matches("evil-blizzard.com", "api.blizzard.com"));
        assert!(!host_matches("blizzard.com.evil.test", "api.blizzard.com"));
    }

    #[test]
    fn items_are_counted_wherever_they_sit() {
        let value = json!({
            "a": { "contentItems": [1, 2, 3] },
            "b": [{ "contentItems": [1] }, { "contentItems": [] }],
            "contentItems": "not an array",
        });
        assert_eq!(count_items(&value), 4);
    }

    #[test]
    fn personal_markers_are_found_case_folded() {
        assert!(has_personal(&json!({ "deep": [{ "isOwned": true }] })));
        assert!(has_personal(&json!({ "Entitlements": [] })));
        assert!(!has_personal(&json!({ "title": "a", "items": [1, 2] })));
    }

    #[test]
    fn a_host_is_read_from_a_url() {
        assert_eq!(host_of("https://content-ui.battle.net/v2/en-us/x?y#z").as_deref(), Some("content-ui.battle.net"));
        assert_eq!(host_of("https://CONTENT-UI.Battle.net/a").as_deref(), Some("content-ui.battle.net"));
        assert_eq!(host_of("ftp://x/").as_deref(), None);
    }

    #[test]
    fn a_redirect_target_is_resolved() {
        let base = "https://content-ui.battle.net/en-us/phoenix/homepage";
        assert_eq!(join(base, "https://content-ui.battle.net/v2/en-us/phoenix/homepage"), "https://content-ui.battle.net/v2/en-us/phoenix/homepage");
        assert_eq!(join(base, "/v2/en-us/phoenix/homepage"), "https://content-ui.battle.net/v2/en-us/phoenix/homepage");
        assert_eq!(join(base, "sibling"), "https://content-ui.battle.net/en-us/phoenix/sibling");
    }
}
