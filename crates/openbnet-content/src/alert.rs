// SPDX-License-Identifier: GPL-3.0-or-later
//! What the publisher has to say about trouble with a game: maintenance,
//! outages, attacks. One short text per game, empty most of the time.

use openbnet_core::ribbit::Region;
use openbnet_core::transport::Transport;

use crate::{Error, web};

const SERVICE: &str = "https://breaking-news.support.blizzard.com/service";
const MAX: u64 = 64 * 1024;

/// Where the text is for the catalog's `nydus://client/<game>/alert`, or
/// `…/<game>/<branch>/alert` for test realms.
pub(crate) fn address(link: &str, region: Region) -> Option<String> {
    let path = link.strip_prefix("nydus://client/")?.strip_suffix("/alert")?;
    let (game, branch) = path.split_once('/').unwrap_or((path, "live"));
    let safe = |word: &str| {
        let letter = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        !word.is_empty() && word.bytes().all(letter)
    };
    // Other languages have no text, or not always.
    let locale = match region {
        Region::Us => "en-us",
        Region::Eu => "en-gb",
        Region::Kr => "ko-kr",
        Region::Tw => "zh-tw",
    };
    (safe(game) && safe(branch))
        .then(|| format!("{SERVICE}/{game}/{branch}/{}/{locale}", region.code()))
}

/// `None` if there is nothing to say.
pub(crate) fn fetch(transport: &dyn Transport, address: &str) -> Result<Option<String>, Error> {
    let body = transport.get(address, MAX)?;
    let text = web::clean_text(&without_tags(&String::from_utf8_lossy(&body)));
    Ok((!text.is_empty()).then_some(text))
}

/// The service calls its texts HTML.
pub(crate) fn without_tags(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let is_tag = rest[start + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        let end = rest[start..].find('>').filter(|_| is_tag);
        text.push_str(&rest[..start]);
        let next = match end {
            Some(end) => {
                text.push(' ');
                start + end + 1
            }
            None => {
                text.push('<');
                start + 1
            }
        };
        rest = &rest[next..];
    }
    text.push_str(rest);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use openbnet_core::transport::MemoryTransport;

    #[test]
    fn games_and_test_realms_have_an_address() {
        let at = |link| address(link, Region::Us);
        assert_eq!(
            at("nydus://client/saga/alert").unwrap(),
            format!("{SERVICE}/saga/live/us/en-us")
        );
        assert_eq!(
            address("nydus://client/saga/ptr/alert", Region::Eu).unwrap(),
            format!("{SERVICE}/saga/ptr/eu/en-gb")
        );
        for wrong in [
            "nydus://client//alert",
            "nydus://client/a/b/c/alert",
            "nydus://client/../alert",
            "nydus://client/a?b/alert",
            "https://saga.example/alert",
            "nydus://client/saga",
        ] {
            assert_eq!(at(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn texts_lose_their_markup() {
        let server = MemoryTransport::new()
            .with("x:some", "<p>Down &amp; out<br/>until 5 < 6</p>\n")
            .with("x:none", " \n");
        let text = fetch(&server, "x:some").unwrap();
        assert_eq!(text.as_deref(), Some("Down & out until 5 < 6"));
        assert_eq!(fetch(&server, "x:none").unwrap(), None);
        assert!(fetch(&server, "x:gone").is_err());
    }
}
