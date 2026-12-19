// SPDX-License-Identifier: GPL-3.0-or-later
//! Decisions about URLs and cookies, shared by the launcher's side and the
//! helper so that both apply the same rules.

use url::{Host, Url};

use crate::Cookie;

/// The sites whose pages the pane shows; sub-domains are included.
const SITES: [&str; 2] = ["battle.net", "blizzard.com"];

/// What to do with a page that wants to fill the pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopLevel {
    /// Show it.
    Stay,
    /// Show this address instead: the same page over HTTPS.
    Upgrade(String),
    /// Not a page of ours: offer this HTTPS address to the user's browser.
    External(String),
    /// Neither; nothing happens.
    Refuse,
}

/// The rule for pages that fill the pane. `loopback` also lets plain HTTP
/// to this machine in, for tests.
pub fn top_level(url: &str, loopback: bool) -> TopLevel {
    if url == "about:blank" {
        return TopLevel::Stay;
    }
    let Ok(mut parsed) = Url::parse(url) else {
        return TopLevel::Refuse;
    };
    if loopback && is_loopback(&parsed) {
        return TopLevel::Stay;
    }
    let plain = match parsed.scheme() {
        "https" => false,
        "http" => true,
        // Files, scripts, `data:`, `battlenet:` and the rest could show
        // something that only looks like a page of ours.
        _ => return TopLevel::Refuse,
    };
    // A user name in an address is only ever there to mislead.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return TopLevel::Refuse;
    }
    if plain && (parsed.port().is_some() || parsed.set_scheme("https").is_err()) {
        return TopLevel::Refuse;
    }
    let Some(domain) = parsed.domain() else {
        return TopLevel::Refuse;
    };
    match (is_ours(domain), plain) {
        (true, false) => TopLevel::Stay,
        (true, true) => TopLevel::Upgrade(parsed.into()),
        // Bare addresses and one-word names are machines near the user,
        // which no web page has any business opening.
        (false, _) if !domain.trim_end_matches('.').contains('.') => TopLevel::Refuse,
        (false, _) => TopLevel::External(parsed.into()),
    }
}

/// The rule for frames inside a page: payment and captcha providers live
/// on hosts of their own, so any HTTPS one will do.
pub fn frame(url: &str, loopback: bool) -> bool {
    if url == "about:blank" || url == "about:srcdoc" {
        return true;
    }
    // A blob is content the page at that origin made itself (challenge
    // widgets load frames this way), so it goes by the origin's rule.
    let inner = match url.get(..5) {
        Some(scheme) if scheme.eq_ignore_ascii_case("blob:") => &url[5..],
        _ => url,
    };
    Url::parse(inner).is_ok_and(|url| {
        url.scheme() == "https" && url.host().is_some() || loopback && is_loopback(&url)
    })
}

/// Whether the pane may hold this cookie: only the two sites' own.
pub fn cookie(cookie: &Cookie, loopback: bool) -> bool {
    let domain = cookie.domain.strip_prefix('.').unwrap_or(&cookie.domain);
    !cookie.name.is_empty() && (is_ours(domain) || loopback && domain == "127.0.0.1")
}

fn is_ours(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    SITES.iter().any(|site| {
        host.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

fn is_loopback(url: &Url) -> bool {
    url.scheme() == "http"
        && match url.host() {
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            Some(Host::Domain(name)) => name == "localhost",
            None => false,
        }
}

/// How large pages are drawn on a display of this scale. The official client
/// does not enlarge them with the desktop, so on a scaled display they are
/// small next to the rest of it, and lay themselves out for a wide window.
pub fn zoom(scale: f64) -> f64 {
    if scale > 1.1 { 2.0 / 3.0 } else { 1.0 }
}

/// `url` without user info, query or fragment, which can carry tokens.
pub fn redact(url: &str) -> String {
    let Ok(mut url) = Url::parse(url) else {
        return "<unparsable URL>".to_owned();
    };
    if url.cannot_be_a_base() {
        // `data:`, `javascript:` and the like: all content.
        return format!("{}:", url.scheme());
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_smaller_on_scaled_displays() {
        assert_eq!(zoom(1.0), 1.0);
        assert_eq!(zoom(1.25), zoom(2.0));
        assert!(zoom(1.5) < 1.0);
    }

    #[test]
    fn our_pages_stay() {
        for url in [
            "https://shop.battle.net/",
            "https://SHOP.Battle.Net/family/x?y=1#z",
            "https://battle.net/",
            "https://blizzard.com",
            "https://us.account.battle.net/login?ref=https://evil.example/",
            "https://oauth.battle.net./authorize",
            "https://shop.battle.net:443/",
            "about:blank",
        ] {
            assert_eq!(top_level(url, false), TopLevel::Stay, "{url}");
        }
    }

    #[test]
    fn other_pages_go_to_the_browser() {
        for url in [
            "https://example.com/",
            "https://battle.net.example.com/",
            "https://notbattle.net/",
            "https://evilblizzard.com/x",
            "https://b\u{430}ttle.net/",
        ] {
            assert!(matches!(top_level(url, true), TopLevel::External(_)), "{url}");
        }
        let external = |url: &str| TopLevel::External(url.to_owned());
        assert_eq!(top_level("http://example.com/a", false), external("https://example.com/a"));
    }

    #[test]
    fn plain_http_is_upgraded() {
        let upgraded = TopLevel::Upgrade("https://shop.battle.net/x?y".to_owned());
        assert_eq!(top_level("http://shop.battle.net/x?y", false), upgraded);
    }

    #[test]
    fn the_rest_is_refused() {
        for url in [
            "http://127.0.0.1:8080/",
            "http://localhost/",
            "https://localhost/",
            "https://192.168.1.1/",
            "https://router./",
            "http://shop.battle.net:8080/",
            "https://shop.battle.net@evil.example/",
            "https://user:pw@shop.battle.net/",
            "file:///etc/hostname",
            "data:text/html,hi",
            "javascript:alert(1)",
            "blob:https://shop.battle.net/0b5c1f0e",
            "battlenet://x",
            "about:config",
            "https://",
            "not a url",
            "",
        ] {
            assert_eq!(top_level(url, false), TopLevel::Refuse, "{url}");
        }
    }

    #[test]
    fn loopback_is_for_tests_only() {
        for url in ["http://127.0.0.1:99/a", "http://localhost/", "http://[::1]:99/"] {
            assert_eq!(top_level(url, true), TopLevel::Stay, "{url}");
            assert!(frame(url, true) && !frame(url, false), "{url}");
        }
        assert_ne!(top_level("http://127.0.0.1.example.com/", true), TopLevel::Stay);
    }

    #[test]
    fn frames() {
        for url in [
            "https://pay.example/form",
            "about:blank",
            "about:srcdoc",
            "blob:https://captcha.example/0b5c1f0e",
        ] {
            assert!(frame(url, false), "{url}");
        }
        for url in [
            "http://pay.example/",
            "data:text/html,x",
            "file:///etc/hostname",
            "blob:http://a.example/x",
            "blob:blob:https://a.example/x",
            "javascript:1",
            "",
        ] {
            assert!(!frame(url, false), "{url}");
        }
    }

    #[test]
    fn cookies_are_for_our_sites_only() {
        let with = |domain: &str| Cookie {
            name: "n".into(),
            value: "v".into(),
            domain: domain.into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            expires: None,
        };
        for domain in ["battle.net", ".battle.net", "shop.battle.net", ".Blizzard.com"] {
            assert!(cookie(&with(domain), false), "{domain}");
        }
        for domain in ["", ".", "net", ".net", "evilbattle.net", "battle.net.evil", "127.0.0.1"] {
            assert!(!cookie(&with(domain), false), "{domain}");
        }
        assert!(cookie(&with("127.0.0.1"), true));
        assert!(!cookie(&Cookie { name: String::new(), ..with("battle.net") }, false));
    }

    #[test]
    fn redaction() {
        assert_eq!(
            redact("https://user:pw@a.example:8443/p/q?ticket=SECRET#frag"),
            "https://a.example:8443/p/q"
        );
        assert_eq!(redact("data:text/html,SECRET"), "data:");
        assert_eq!(redact("::"), "<unparsable URL>");
    }
}
