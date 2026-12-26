// SPDX-License-Identifier: GPL-3.0-or-later
//! Which cookies are kept, and how they travel between the stored session
//! and ureq's cookie jar.
//!
//! ureq's jar only exposes a cookie's name, value and its `Set-Cookie`
//! text, not the domain and path it is filed under, so reading the jar back
//! means parsing the attributes and, for host-only cookies, finding the
//! host by looking the cookie up under each host the exchange touched.

use openbnet_weblogin::Cookie;

/// Sites whose cookies make up the session. Anything else a redirect chain
/// or a browser profile picked up is dropped, so the session file holds no
/// more credentials than it needs.
const ACCOUNT_DOMAINS: &[&str] = &["battle.net", "blizzard.com"];

/// Whether a cookie for `domain` belongs to the account session.
pub(crate) fn is_account_domain(domain: &str) -> bool {
    let domain = domain.trim_start_matches('.').to_ascii_lowercase();
    ACCOUNT_DOMAINS.iter().any(|site| {
        domain == *site
            || domain
                .strip_suffix(site)
                .is_some_and(|rest| rest.ends_with('.') && rest.len() > 1)
    })
}

/// Whether `cookie` belongs to the sign-in flow (`bnet.pam`, `bnet.extra`,
/// `web.id`, `deviceTrackingId`, `/login`, or regional login hosts like
/// `us.account.battle.net`). Kept across `open_site` renewals and seeded into
/// checkpoint windows.
pub(crate) fn is_login_cookie(cookie: &Cookie) -> bool {
    if !is_account_domain(&cookie.domain) {
        return false;
    }
    let host = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
    cookie.path == "/login"
        || cookie.path.starts_with("/login/")
        || host.ends_with(".account.battle.net")
        || matches!(cookie.name.as_str(), "web.id" | "deviceTrackingId")
}

/// Merges non-expired login cookies from `source` into `cookies`, replacing
/// matching `(name, domain, path)` entries.
pub(crate) fn keep_login_cookies(cookies: &mut Vec<Cookie>, source: &[Cookie], now: i64) {
    let mut merged = std::mem::take(cookies);
    merged.extend(source.iter().filter(|c| is_login_cookie(c)).cloned());
    *cookies = keep(merged, now);
}

/// Appends non-expired login cookies from `source` that are not already in
/// `cookies` (matching `(name, domain, path)`).
pub(crate) fn add_missing_login_cookies(cookies: &mut Vec<Cookie>, source: &[Cookie], now: i64) {
    for cookie in source {
        if !is_login_cookie(cookie) || cookie.expires.is_some_and(|at| at <= now) {
            continue;
        }
        let exists = cookies.iter().any(|other| {
            other.name == cookie.name
                && other.domain.eq_ignore_ascii_case(&cookie.domain)
                && other.path == cookie.path
        });
        if !exists {
            cookies.push(cookie.clone());
        }
    }
}

/// The cookies worth keeping: account domains only, not yet expired.
pub(crate) fn keep(cookies: Vec<Cookie>, now: i64) -> Vec<Cookie> {
    let mut kept: Vec<Cookie> = Vec::new();
    for cookie in cookies {
        if !is_account_domain(&cookie.domain) || cookie.expires.is_some_and(|at| at <= now) {
            continue;
        }
        // A later copy (e.g. the rotated one) replaces an earlier one.
        kept.retain(|other| {
            !(other.name == cookie.name
                && other.domain.eq_ignore_ascii_case(&cookie.domain)
                && other.path == cookie.path)
        });
        kept.push(cookie);
    }
    kept
}

/// `Set-Cookie` text that recreates `cookie` in a jar, and the URL to file
/// it under. `None` for an expired cookie.
pub(crate) fn to_set_cookie(cookie: &Cookie, now: i64) -> Option<(String, String)> {
    let host = cookie.domain.trim_start_matches('.');
    if host.is_empty() {
        return None;
    }
    let path = if cookie.path.starts_with('/') {
        cookie.path.as_str()
    } else {
        "/"
    };
    let mut text = format!("{}={}; Path={path}", cookie.name, cookie.value);
    if cookie.domain.starts_with('.') {
        text.push_str(&format!("; Domain={host}"));
    }
    if cookie.secure {
        text.push_str("; Secure");
    }
    if cookie.http_only {
        text.push_str("; HttpOnly");
    }
    if let Some(expires) = cookie.expires {
        let left = expires - now;
        if left <= 0 {
            return None;
        }
        text.push_str(&format!("; Max-Age={left}"));
    }
    Some((text, format!("https://{host}{path}")))
}

/// Attributes of a cookie as the jar prints it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Attributes {
    /// From a `Domain` attribute, without the leading dot.
    pub domain: Option<String>,
    pub path: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    pub expires: Option<i64>,
}

/// Parses the attribute part (everything after `name=value`) of a
/// `Set-Cookie` text.
pub(crate) fn parse_attributes(text: &str, now: i64) -> Attributes {
    let mut attributes = Attributes::default();
    let mut max_age = None;
    let mut expires = None;
    for part in text.split(';') {
        let part = part.trim();
        let (key, value) = match part.split_once('=') {
            Some((key, value)) => (key.trim(), value.trim()),
            None => (part, ""),
        };
        match key.to_ascii_lowercase().as_str() {
            "domain" if !value.is_empty() => {
                attributes.domain = Some(value.trim_start_matches('.').to_ascii_lowercase());
            }
            "path" if value.starts_with('/') => attributes.path = Some(value.to_owned()),
            "secure" => attributes.secure = true,
            "httponly" => attributes.http_only = true,
            "max-age" => max_age = value.parse::<i64>().ok(),
            "expires" => expires = parse_http_date(value),
            _ => {}
        }
    }
    // Max-Age wins over Expires (RFC 6265 5.3).
    attributes.expires = match max_age {
        Some(seconds) => Some(now.saturating_add(seconds)),
        None => expires,
    };
    attributes
}

/// Parses `Wed, 21 Oct 2015 07:28:00 GMT`, the form the jar prints.
pub(crate) fn parse_http_date(text: &str) -> Option<i64> {
    let mut fields = text.split_whitespace();
    let _weekday = fields.next()?;
    let day: i64 = fields.next()?.parse().ok()?;
    let month = match fields.next()?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = fields.next()?.parse().ok()?;
    let mut clock = fields.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's
/// algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// RFC 6265 default-path of a request path: up to, not including, the
/// last `/`.
pub(crate) fn default_path(request_path: &str) -> String {
    match request_path.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(end) => request_path[..end].to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, domain: &str) -> Cookie {
        Cookie {
            name: name.to_owned(),
            value: "secret-value".to_owned(),
            domain: domain.to_owned(),
            path: "/".to_owned(),
            secure: true,
            http_only: true,
            expires: None,
            same_site: None,
        }
    }

    #[test]
    fn account_domains_include_subdomains_only_of_the_sites() {
        for domain in [
            "battle.net",
            ".battle.net",
            "account.battle.net",
            ".oauth.battle.net",
            "BLIZZARD.com",
            "www.blizzard.com",
        ] {
            assert!(is_account_domain(domain), "{domain}");
        }
        for domain in [
            "notbattle.net",
            "battle.net.evil.example",
            "example.com",
            ".net",
            "",
            "xblizzard.com",
        ] {
            assert!(!is_account_domain(domain), "{domain}");
        }
    }

    #[test]
    fn keep_drops_foreign_and_expired_cookies_and_replaces_duplicates() {
        let mut expired = cookie("old", ".battle.net");
        expired.expires = Some(99);
        let mut first = cookie("SESSIONID", "account.battle.net");
        first.value = "first".to_owned();
        let second = cookie("SESSIONID", "account.battle.net");
        let kept = keep(
            vec![
                cookie("tracker", ".example.com"),
                expired,
                first,
                cookie("web", ".blizzard.com"),
                second,
            ],
            100,
        );
        let names: Vec<_> = kept.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["web", "SESSIONID"]);
        assert_eq!(kept[1].value, "secret-value");
    }

    #[test]
    fn login_cookies_match_login_state_only() {
        let with = |name: &str, domain: &str, path: &str| Cookie {
            path: path.to_owned(),
            ..cookie(name, domain)
        };
        assert!(is_login_cookie(&with("bnet.pam", ".battle.net", "/login")));
        assert!(is_login_cookie(&with("bnet.extra", ".battle.net", "/login/")));
        assert!(is_login_cookie(&with("web.id", ".battle.net", "/")));
        assert!(is_login_cookie(&with("deviceTrackingId", ".battle.net", "/")));
        assert!(is_login_cookie(&with("BA-tassadar", "us.account.battle.net", "/")));

        assert!(!is_login_cookie(&with("SESSIONID", "account.battle.net", "/")));
        assert!(!is_login_cookie(&with("shop", "us.shop.battle.net", "/")));
        assert!(!is_login_cookie(&with("bnet.pam", ".example.com", "/login")));

        let mut cookies = vec![
            with("SESSIONID", "account.battle.net", "/"),
            Cookie { value: "old".into(), ..with("bnet.pam", ".battle.net", "/login") },
        ];
        let source = vec![
            Cookie { value: "new".into(), ..with("bnet.pam", ".battle.net", "/login") },
            with("bnet.extra", ".battle.net", "/login"),
            with("ignored", "account.battle.net", "/"),
        ];
        add_missing_login_cookies(&mut cookies, &source, 100);
        assert_eq!(cookies.len(), 3);
        assert_eq!(cookies[1].value, "old", "existing entry is kept");
        assert_eq!(cookies[2].name, "bnet.extra");

        keep_login_cookies(&mut cookies, &source, 100);
        assert_eq!(cookies.len(), 3);
        assert_eq!(
            cookies.iter().find(|c| c.name == "bnet.pam").unwrap().value,
            "new"
        );
    }

    #[test]
    fn set_cookie_text_keeps_domain_scope_and_relative_expiry() {
        let mut domain_cookie = cookie("a", ".battle.net");
        domain_cookie.expires = Some(1_100);
        let (text, url) = to_set_cookie(&domain_cookie, 1_000).unwrap();
        assert_eq!(
            text,
            "a=secret-value; Path=/; Domain=battle.net; Secure; HttpOnly; Max-Age=100"
        );
        assert_eq!(url, "https://battle.net/");

        let (text, url) = to_set_cookie(&cookie("b", "account.battle.net"), 0).unwrap();
        assert!(!text.contains("Domain"));
        assert_eq!(url, "https://account.battle.net/");

        domain_cookie.expires = Some(1_000);
        assert!(to_set_cookie(&domain_cookie, 1_000).is_none());
    }

    #[test]
    fn attributes_parse_with_max_age_winning() {
        let parsed = parse_attributes(
            "; HttpOnly; Secure; Path=/api; Domain=.Battle.net; Max-Age=60; \
             Expires=Wed, 21 Oct 2015 07:28:00 GMT",
            1_000,
        );
        assert_eq!(
            parsed,
            Attributes {
                domain: Some("battle.net".to_owned()),
                path: Some("/api".to_owned()),
                secure: true,
                http_only: true,
                expires: Some(1_060),
            }
        );
        let parsed = parse_attributes("; Expires=Wed, 21 Oct 2015 07:28:00 GMT", 0);
        assert_eq!(parsed.expires, Some(1_445_412_480));
        assert_eq!(parse_attributes("", 0), Attributes::default());
    }

    #[test]
    fn http_dates_parse_and_reject_garbage() {
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(
            parse_http_date("Tue, 29 Feb 2028 12:00:00 GMT"),
            Some(1_835_438_400)
        );
        assert_eq!(parse_http_date("yesterday"), None);
        assert_eq!(parse_http_date("Thu, 01 Foo 1970 00:00:00 GMT"), None);
    }

    #[test]
    fn default_path_follows_rfc_6265() {
        assert_eq!(default_path(""), "/");
        assert_eq!(default_path("/"), "/");
        assert_eq!(default_path("/api"), "/");
        assert_eq!(default_path("/api/"), "/api");
        assert_eq!(default_path("/callback/oauth2/code"), "/callback/oauth2");
    }
}
