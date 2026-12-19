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
//! as a bearer token as well.
//!
//! Credentials are sent only to the content host, over HTTPS, and only when
//! they are actually scoped to it, as a browser would send them.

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
/// once, without touching the account store.
pub fn run_if_asked(data_dir: &Path) {
    let Some(content_id) = std::env::var(ENV_ID).ok().filter(|id| !id.is_empty()) else {
        return;
    };
    let Some((page, offers)) = openbnet_content::api_urls(&content_id) else {
        eprintln!("content-probe: {content_id:?} is not a content id");
        return;
    };
    let account = Account::new(data_dir);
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
    ureq::Agent::config_builder()
        .user_agent(openbnet_account::USER_AGENT)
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
}
