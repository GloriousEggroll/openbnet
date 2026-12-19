// SPDX-License-Identifier: GPL-3.0-or-later
//! Checking the addresses and cleaning the text found in remote data.

const MAX_URL: usize = 2048;

/// Turns an address from remote data into an `https:` one, or `None` if it
/// is not a plain web address. Plain `http:` is upgraded: everything linked
/// is also served over HTTPS.
pub(crate) fn https_url(address: &str) -> Option<String> {
    let address = address.trim();
    let rest = strip_prefix_ignore_case(address, "https://")
        .or_else(|| strip_prefix_ignore_case(address, "http://"))
        .or_else(|| address.strip_prefix("//"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if !is_host(host) {
        return None;
    }

    let mut url = format!("https://{}", host.to_ascii_lowercase());
    for byte in path.bytes() {
        match byte {
            b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}' | b' ' | 0x80.. => {
                url.push_str(&format!("%{byte:02X}"));
            }
            b'!'..=b'~' => url.push(char::from(byte)),
            // A control character has no business in an address.
            _ => return None,
        }
    }
    (url.len() <= MAX_URL).then_some(url)
}

/// `2026-12-08T18:00:00Z` in seconds since the Unix epoch. Fractions of a
/// second are ignored; other time zones do not occur.
pub(crate) fn timestamp(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let number = |text: &str| text.parse::<u64>().ok().filter(|_| text.len() <= 4);
    let mut date = date.split('-').map(number);
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let mut time = time.split('.').next()?.split(':').map(number);
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let is_valid = (1970..10_000).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second <= 60;
    if !is_valid || date.next().is_some() || time.next().is_some() {
        return None;
    }
    // Years that begin in March have their leap day at the end.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400
        + (month * 153 + 2) / 5 + day - 1;
    Some((days - 719_468) * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Host of an address made by [`https_url`].
pub(crate) fn host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    rest.split(['/', '?', '#']).next()
}

/// A domain name: no port, credentials or IP literal.
fn is_host(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && host
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().any(|b| b.is_ascii_alphabetic()))
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Text as it should be shown: entities decoded, and line breaks, control
/// characters and runs of blanks reduced to single spaces.
pub(crate) fn clean_text(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        rest = &rest[start..];
        match entity(rest) {
            Some((character, length)) => {
                decoded.push(character);
                rest = &rest[length..];
            }
            None => {
                decoded.push('&');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);

    decoded
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The entity `text` starts with, and its length.
fn entity(text: &str) -> Option<(char, usize)> {
    // The longest supported one is `&#x10FFFF;`.
    let end = text.bytes().take(10).position(|b| b == b';')?;
    let name = &text[1..end];
    let character = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "reg" => '®',
        "trade" => '™',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(digits) => u32::from_str_radix(digits, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((character, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_web_addresses_pass() {
        let ok = |address: &str| https_url(address).unwrap();
        assert_eq!(ok("https://a.example/x?y=1#z"), "https://a.example/x?y=1#z");
        assert_eq!(ok("HTTP://A.example"), "https://a.example");
        assert_eq!(ok("//a.example/b c(1)é"), "https://a.example/b%20c(1)%C3%A9");
        for bad in [
            "",
            "https://",
            "a.example/x",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "nydus://client/shop",
            "https://user@a.example/",
            "https://a.example:8080/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost/",
            "https://a..example/",
            "https://a.example\\@b.example/",
            "https://a.example/\nx",
            "é",
        ] {
            assert_eq!(https_url(bad), None, "{bad:?}");
        }
        assert_eq!(https_url(&format!("https://a.example/{}", "x".repeat(3000))), None);
        assert_eq!(host("https://a.example?x"), Some("a.example"));
    }

    #[test]
    fn text_is_decoded_once_and_collapsed() {
        assert_eq!(clean_text("  a\u{a0}\n\tb &amp; c&#39;s &#x2014; "), "a b & c's —");
        assert_eq!(clean_text("&amp;lt; &bogus; & &#xD800; &é;"), "&lt; &bogus; & &#xD800; &é;");
        assert_eq!(clean_text(" \n "), "");
    }

    #[test]
    fn times() {
        assert_eq!(timestamp("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(timestamp("2000-02-29T12:30:05.250Z"), Some(951_827_405));
        assert_eq!(timestamp("2026-12-08T18:00:00Z"), Some(1_796_752_800));
        assert_eq!(timestamp("2027-01-06T18:00:00Z"), Some(1_799_258_400));
        for bad in [
            "", "Z", "2026-12-08", "2026-12-08T18:00:00", "2026-13-08T18:00:00Z",
            "2026-12-08T18:00Z", "1969-12-31T23:59:59Z", "2026-12-08T24:00:00Z", "a-b-cTd:e:fZ",
            "2026-12-08-1T18:00:00Z", "99999999999-01-01T00:00:00Z",
        ] {
            assert_eq!(timestamp(bad), None, "{bad}");
        }
    }
}
