// SPDX-License-Identifier: GPL-3.0-or-later
//! The publisher's page with the patch notes of a game, which the official
//! client shows in a window of its own.

use openbnet_core::ribbit::Region;

const START: &str = "https://us.battle.net/playscreen/html/us/";
const PAGE: &str = "/patchnotes.html?";

/// The page for the catalog's `cms_id` and `cms_type`: the last five
/// versions.
pub(crate) fn page(cms_id: &str, cms_type: &str, region: Region) -> Option<String> {
    let safe = |word: &str| {
        let letter = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        !word.is_empty() && word.bytes().all(letter)
    };
    let language = openbnet_core::locale::current();
    (safe(cms_id) && safe(cms_type)).then(|| {
        format!(
            "{START}{}{PAGE}program={cms_id}&region={}&locale={}&type={cms_type}\
             &page=1&pageSize=5&orderBy=buildNumber&buildNumberMin=0",
            language.dashed,
            region.code(),
            language.code
        )
    })
}

/// Whether a link leads to such a page.
pub fn is_page(url: &str) -> bool {
    url.strip_prefix(START).and_then(|rest| rest.split_once(PAGE)).is_some_and(|(language, _)| {
        openbnet_core::locale::ALL.iter().any(|known| known.dashed == language)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_for_one_game_and_version() {
        let url = page("d4", "retail", Region::Eu).unwrap();
        assert!(is_page(&url));
        assert!(url.contains("program=d4&region=eu&") && url.contains("&type=retail&"));
        assert_eq!(page("d4&x=y", "retail", Region::Us), None);
        assert_eq!(page("", "retail", Region::Us), None);
    }
}
