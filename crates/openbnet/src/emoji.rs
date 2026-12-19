// SPDX-License-Identifier: GPL-3.0-or-later
//! The emoji of the chat window's picker, from Unicode's list of them
//! (`data/emoji.tsv`), in the groups the official client shows.

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use iced::widget::svg;

/// The picker's groups, in order, as the official client names them.
pub const GROUPS: [&str; 8] = [
    mark!("SMILEYS & PEOPLE"),
    mark!("ANIMALS & NATURE"),
    mark!("FOOD & DRINK"),
    mark!("TRAVEL & PLACES"),
    mark!("ACTIVITIES"),
    mark!("OBJECTS"),
    mark!("SYMBOLS"),
    mark!("FLAGS"),
];

/// One emoji: its group (an index into [`GROUPS`]), its characters, its
/// name, and whether a skin tone can be given to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Emoji {
    pub group: usize,
    pub text: &'static str,
    pub name: &'static str,
    pub toned: bool,
}

/// Every emoji, in Unicode's order.
pub fn all() -> &'static [Emoji] {
    static ALL: OnceLock<Vec<Emoji>> = OnceLock::new();
    ALL.get_or_init(|| {
        include_str!("../data/emoji.tsv")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let group = parts.next()?.parse().ok()?;
                let text = parts.next()?;
                let toned = parts.next()? == "1";
                let name = parts.next()?;
                Some(Emoji { group, text, name, toned })
            })
            .collect()
    })
}

/// The skin tones, light to dark: the modifiers that follow an emoji.
pub const TONES: [char; 5] = ['\u{1F3FB}', '\u{1F3FC}', '\u{1F3FD}', '\u{1F3FE}', '\u{1F3FF}'];

/// `emoji` with skin tone `tone` (1 to 5; 0 for none), when it takes one.
pub fn toned(emoji: &Emoji, tone: u8) -> String {
    let Some(&modifier) = TONES.get(usize::from(tone).wrapping_sub(1)) else {
        return emoji.text.to_owned();
    };
    if !emoji.toned {
        return emoji.text.to_owned();
    }
    // The modifier follows the first character, in place of a variation
    // selector if there is one.
    let mut chars = emoji.text.chars();
    let mut out = String::new();
    out.extend(chars.next());
    out.push(modifier);
    let rest: String = chars.collect();
    out.push_str(rest.strip_prefix('\u{FE0F}').unwrap_or(&rest));
    out
}

/// The emoji whose name has every word of `search`.
pub fn find(search: &str) -> Vec<&'static Emoji> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    all().iter().filter(|emoji| words.iter().all(|word| emoji.name.contains(word))).collect()
}

/// The pictures of emoji, Twemoji's (`data/twemoji.pack.gz`), by the
/// emoji's text with and without its variation selectors.
fn pictures() -> &'static Pictures {
    static PICTURES: OnceLock<Pictures> = OnceLock::new();
    PICTURES.get_or_init(Pictures::unpack)
}

struct Pictures {
    by_text: HashMap<String, svg::Handle>,
    /// The most characters an emoji has.
    longest: usize,
}

impl Pictures {
    fn unpack() -> Pictures {
        let packed: &[u8] = include_bytes!("../data/twemoji.pack.gz");
        let mut bytes = Vec::new();
        let _ = flate2::read::GzDecoder::new(packed).read_to_end(&mut bytes);
        let mut by_text = HashMap::new();
        let mut longest = 0;
        let mut rest = &bytes[..];
        // Each is `name<TAB>length<LF>` and the drawing; the name is the
        // emoji's characters in hexadecimal, joined by dashes.
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            let head = String::from_utf8_lossy(&rest[..end]).into_owned();
            let Some((name, length)) = head.split_once('\t') else { break };
            let Ok(length) = length.parse::<usize>() else { break };
            let Some(drawing) = rest.get(end + 1..end + 1 + length) else { break };
            rest = &rest[end + 1 + length..];
            let text: Option<String> = name
                .split('-')
                .map(|hex| u32::from_str_radix(hex, 16).ok().and_then(char::from_u32))
                .collect();
            let Some(text) = text else { continue };
            longest = longest.max(text.chars().count() + 2);
            by_text.insert(text, svg::Handle::from_memory(drawing.to_vec()));
        }
        Pictures { by_text, longest }
    }

    fn get(&self, text: &str) -> Option<&svg::Handle> {
        self.by_text.get(text).or_else(|| self.by_text.get(&text.replace('\u{FE0F}', "")))
    }
}

/// The picture of an emoji.
pub fn picture(text: &str) -> Option<svg::Handle> {
    pictures().get(text).cloned()
}

/// A piece of a message: words, or an emoji drawn as a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Emoji(&'a str),
}

/// `text` cut into words and emoji, the longest emoji found at each place.
pub fn split(text: &str) -> Vec<Piece<'_>> {
    let pictures = pictures();
    let mut pieces = Vec::new();
    let mut words_from = 0;
    let mut at = 0;
    while at < text.len() {
        let ends: Vec<usize> = text[at..]
            .char_indices()
            .skip(1)
            .map(|(i, _)| at + i)
            .chain([text.len()])
            .take(pictures.longest)
            .collect();
        let found = ends.iter().rev().find(|&&end| pictures.get(&text[at..end]).is_some());
        match found {
            Some(&end) if !text[at..end].chars().all(|c| c.is_ascii()) => {
                if words_from < at {
                    pieces.push(Piece::Text(&text[words_from..at]));
                }
                pieces.push(Piece::Emoji(&text[at..end]));
                at = end;
                words_from = end;
            }
            _ => at = ends[0],
        }
    }
    if words_from < text.len() {
        pieces.push(Piece::Text(&text[words_from..]));
    }
    pieces
}

/// Whether a message is only a few emoji, which the official client shows
/// large.
pub fn only_emoji(text: &str) -> bool {
    let pieces = split(text.trim());
    let emoji = pieces.iter().filter(|piece| matches!(piece, Piece::Emoji(_))).count();
    let only = pieces.iter().all(|piece| match piece {
        Piece::Emoji(_) => true,
        Piece::Text(words) => words.trim().is_empty(),
    });
    only && (1..=3).contains(&emoji)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read_in_groups() {
        let all = all();
        assert!(all.len() > 1500);
        assert_eq!(all[0].text, "😀");
        assert_eq!(all[0].name, "grinning face");
        assert!(all.iter().all(|emoji| emoji.group < GROUPS.len()));
        assert!(all.iter().any(|emoji| emoji.group == 7));
    }

    #[test]
    fn a_skin_tone_follows_the_first_character() {
        let wave = all().iter().find(|emoji| emoji.name == "waving hand").unwrap();
        assert!(wave.toned);
        assert_eq!(toned(wave, 3), "👋\u{1F3FD}");
        assert_eq!(toned(wave, 0), "👋");
        let grin = &all()[0];
        assert_eq!(toned(grin, 3), "😀");
    }

    #[test]
    fn names_are_searched_by_words() {
        let found = find("grinning sweat");
        assert!(found.iter().any(|emoji| emoji.text == "😅"));
        assert!(found.iter().all(|emoji| emoji.name.contains("sweat")));
    }

    #[test]
    fn every_emoji_of_the_list_has_a_picture() {
        let missing: Vec<&str> =
            all().iter().filter(|e| picture(e.text).is_none()).map(|e| e.name).collect();
        assert!(missing.is_empty(), "{missing:?}");
        let wave = all().iter().find(|emoji| emoji.name == "waving hand").unwrap();
        assert!(picture(&toned(wave, 5)).is_some());
    }

    #[test]
    fn messages_are_cut_into_words_and_emoji() {
        assert_eq!(
            split("hi 😀 there"),
            vec![Piece::Text("hi "), Piece::Emoji("😀"), Piece::Text(" there")]
        );
        assert_eq!(split("👍\u{1F3FD}"), vec![Piece::Emoji("👍\u{1F3FD}")]);
        assert_eq!(split("a #1 b"), vec![Piece::Text("a #1 b")]);
    }

    #[test]
    fn messages_of_only_emoji_are_known() {
        assert!(only_emoji("😀"));
        assert!(only_emoji("😀 👍\u{1F3FD}"));
        assert!(!only_emoji("hi 😀"));
        assert!(!only_emoji("test"));
        assert!(!only_emoji("😀😀😀😀"));
    }
}
