// SPDX-License-Identifier: GPL-3.0-or-later
//! Decisions about URLs: where the view may go, what the title says about
//! the page, and how a URL is written to standard error.

use webkit6::glib::{self, Uri, UriFlags, UriHideFlags};

use crate::protocol::Cookie;

/// Whether the view may load `url`. HTTPS goes anywhere because sign-in
/// providers redirect through hosts of their own; plain HTTP only reaches
/// this machine, which is what the tests use. Everything else (files,
/// `data:`, custom schemes) could show something that is not the sign-in.
pub fn allowed(url: &str) -> bool {
    if url == "about:blank" || url == "about:srcdoc" {
        return true;
    }
    // A blob is content the page at that origin made itself (challenge
    // widgets load frames this way), so it goes by the origin's rule.
    if let Some(origin) = url.get(..5).filter(|s| s.eq_ignore_ascii_case("blob:")) {
        let inner = &url[origin.len()..];
        return !inner.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("blob:")) && allowed(inner);
    }
    let Ok(uri) = Uri::parse(url, UriFlags::NONE) else {
        return false;
    };
    match uri.scheme().to_ascii_lowercase().as_str() {
        "https" => uri.host().is_some_and(|h| !h.is_empty()),
        "http" => uri.host().is_some_and(|h| is_loopback(&h)),
        _ => false,
    }
}

/// Whether going to `url` is how the sign-in site hands a login token to
/// the program that asked for it: an `ST` parameter, on the site itself or on
/// this machine.
pub fn is_grant(url: &str) -> bool {
    let Ok(uri) = Uri::parse(url, UriFlags::NONE) else {
        return false;
    };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    let scheme = uri.scheme().to_ascii_lowercase();
    let ours = (scheme == "https" && is_publisher(&host))
        || (scheme == "http" && is_loopback(&host));
    ours && uri.query().is_some_and(|query| query.split('&').any(|pair| pair.starts_with("ST=")))
}

/// Whether `url` is where a login for a program ends: an address on this
/// machine that nothing can listen on.
pub fn is_dead_end(url: &str) -> bool {
    Uri::parse(url, UriFlags::NONE)
        .is_ok_and(|uri| uri.host().is_some_and(|host| is_loopback(&host)) && uri.port() == 0)
}

/// Whether `host` is the sign-in site or another one of Battle.net.
pub fn is_publisher(host: &str) -> bool {
    host == "battle.net" || host.ends_with(".battle.net")
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost" || host == "127.0.0.1" || host == "::1"
}

/// The window title for the page at `url`. There is no address bar, so the
/// title names the host, and says so plainly when the page is not HTTPS.
/// `base` is the `--title` text; its part before " — " is kept as the label
/// so that "Sign in — openbnet" becomes "Sign in — account.battle.net".
pub fn title(base: &str, url: Option<&str>) -> String {
    let parsed = url.and_then(|u| Uri::parse(u, UriFlags::NONE).ok());
    let Some(uri) = parsed else {
        return base.to_owned();
    };
    let Some(host) = uri.host().filter(|h| !h.is_empty()) else {
        return base.to_owned();
    };
    let label = base.split(" — ").next().unwrap_or(base);
    if uri.scheme().eq_ignore_ascii_case("https") {
        format!("{label} — {host}")
    } else {
        format!("{label} — NOT SECURE — {}://{host}", uri.scheme())
    }
}

/// `url` without user info, query or fragment, which can carry tokens.
pub fn redact(url: &str) -> String {
    match Uri::parse(url, UriFlags::NONE) {
        Ok(uri) => uri
            .to_string_partial(
                UriHideFlags::USERINFO
                    | UriHideFlags::PASSWORD
                    | UriHideFlags::AUTH_PARAMS
                    | UriHideFlags::QUERY
                    | UriHideFlags::FRAGMENT,
            )
            .to_string(),
        Err(_) => "<unparsable URL>".to_owned(),
    }
}

/// libsoup's getters take `&mut`, hence the mutable borrow.
pub fn cookie(c: &mut webkit6::soup::Cookie) -> Cookie {
    use webkit6::soup::SameSitePolicy;
    let text = |s: Option<glib::GString>| s.map(String::from).unwrap_or_default();
    let same_site = match c.same_site_policy() {
        SameSitePolicy::None => Some("none".to_owned()),
        SameSitePolicy::Lax => Some("lax".to_owned()),
        SameSitePolicy::Strict => Some("strict".to_owned()),
        _ => None,
    };
    Cookie {
        name: text(c.name()),
        value: text(c.value()),
        domain: text(c.domain()),
        path: text(c.path()),
        secure: c.is_secure(),
        http_only: c.is_http_only(),
        expires: c.expires().map(|t| t.to_unix()),
        same_site,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants() {
        for url in [
            "https://account.battle.net/?ST=US-1&flowTrackingId=2",
            "http://localhost:0/?ST=US-1",
        ] {
            assert!(is_grant(url), "{url}");
        }
        for url in [
            "https://account.battle.net/?LAST=1",
            "https://account.battle.net/#ST=1",
            "https://battle.net.example.com/?ST=US-1",
            "http://account.battle.net/?ST=US-1",
        ] {
            assert!(!is_grant(url), "{url}");
        }
    }

    #[test]
    fn navigation_policy() {
        for url in [
            "https://account.battle.net/login?x=1",
            "HTTPS://example.com",
            "http://127.0.0.1:8080/start",
            "http://localhost/",
            "http://[::1]:99/",
            "about:blank",
            "about:srcdoc",
            "blob:https://example.com/0b5c1f0e-7d0a-4f3a-9d57-000000000000",
            "blob:http://127.0.0.1:8080/0b5c1f0e-7d0a-4f3a-9d57-000000000000",
        ] {
            assert!(allowed(url), "{url}");
        }
        for url in [
            "http://example.com/",
            "http://10.0.0.1/",
            "http://127.0.0.1.example.com/",
            "file:///etc/hostname",
            "data:text/html,hi",
            "javascript:alert(1)",
            "blob:http://example.com/0b5c1f0e-7d0a-4f3a-9d57-000000000000",
            "blob:file:///etc/hostname",
            "blob:blob:https://example.com/x",
            "blob:",
            "battlenet://x",
            "about:config",
            "https:///nohost",
            "not a url",
            "",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }

    #[test]
    fn titles() {
        let base = crate::protocol::DEFAULT_TITLE;
        assert_eq!(title(base, None), base);
        assert_eq!(title(base, Some("about:blank")), base);
        assert_eq!(
            title(base, Some("https://account.battle.net/login?a=b")),
            "Sign in — account.battle.net"
        );
        assert_eq!(
            title(base, Some("http://127.0.0.1:5/x")),
            "Sign in — NOT SECURE — http://127.0.0.1"
        );
        assert_eq!(title("Log in", Some("https://a.example/")), "Log in — a.example");
    }

    #[test]
    fn dead_ends() {
        assert!(is_dead_end("http://localhost:0/?ST=US-1"));
        assert!(!is_dead_end("http://localhost:80/") && !is_dead_end("http://localhost/"));
        assert!(!is_dead_end("https://a.example:0/"));
    }

    #[test]
    fn redaction() {
        assert_eq!(
            redact("https://user:pw@a.example:8443/p/q?ticket=SECRET#frag"),
            "https://a.example:8443/p/q"
        );
        assert_eq!(redact("::"), "<unparsable URL>");
    }

    #[test]
    fn cookie_mapping() {
        let mut session = webkit6::soup::Cookie::new("s", "v1", "127.0.0.1", "/", -1);
        let c = cookie(&mut session);
        assert_eq!((c.name.as_str(), c.value.as_str()), ("s", "v1"));
        assert_eq!((c.domain.as_str(), c.path.as_str()), ("127.0.0.1", "/"));
        assert_eq!((c.secure, c.http_only, c.expires), (false, false, None));

        let mut lasting = webkit6::soup::Cookie::new("p", "v2", ".a.example", "/x", 3600);
        lasting.set_http_only(true);
        lasting.set_secure(true);
        lasting.set_same_site_policy(webkit6::soup::SameSitePolicy::None);
        let c = cookie(&mut lasting);
        let now = glib::DateTime::now_utc().unwrap().to_unix();
        assert!((c.expires.unwrap() - (now + 3600)).abs() <= 5);
        assert!(c.http_only && c.secure);
        assert_eq!(c.same_site.as_deref(), Some("none"));
    }
}
