// SPDX-License-Identifier: GPL-3.0-or-later
//! The client's own words in the language chosen for it.
//!
//! The code says everything in English; `lang/<code>.json` has the same
//! text in another language, under the English one. `t!` looks a text up and
//! fills it in, `tn!` does so for a text with a number, and `mark!` is for
//! one in a table, which `text` looks up when it is shown. What a file lacks
//! is shown in English; a test finds it.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;

/// A text in the chosen language: `t!("Play")`, or with values for its
/// `{name}`s: `t!("Install {game}", game = name)`.
macro_rules! t {
    ($text:literal) => { $crate::tr::text($text) };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::tr::fill(
            $crate::tr::text($text),
            &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+],
        )
    };
}

/// A text with a number, which is `{count}` in it: `tn!(n, "1 member",
/// "{count} members")`.
macro_rules! tn {
    ($count:expr, $one:literal, $many:literal $(, $name:ident = $value:expr)* $(,)?) => {{
        let count = $count as u64;
        $crate::tr::fill(
            $crate::tr::plural(count, $one, $many),
            &[("count", &count as &dyn std::fmt::Display)
                $(, (stringify!($name), &$value as &dyn std::fmt::Display))*],
        )
    }};
}

/// Says that a text in a table is to be translated; `tr::text` does it.
macro_rules! mark {
    ($text:literal) => {
        $text
    };
}

const FILES: [(&str, &str); 13] = [
    ("deDE", include_str!("../lang/deDE.json")),
    ("esES", include_str!("../lang/esES.json")),
    ("esMX", include_str!("../lang/esMX.json")),
    ("frFR", include_str!("../lang/frFR.json")),
    ("itIT", include_str!("../lang/itIT.json")),
    ("jaJP", include_str!("../lang/jaJP.json")),
    ("koKR", include_str!("../lang/koKR.json")),
    ("plPL", include_str!("../lang/plPL.json")),
    ("ptBR", include_str!("../lang/ptBR.json")),
    ("ruRU", include_str!("../lang/ruRU.json")),
    ("thTH", include_str!("../lang/thTH.json")),
    ("zhCN", include_str!("../lang/zhCN.json")),
    ("zhTW", include_str!("../lang/zhTW.json")),
];

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Entry {
    Text(String),
    /// One for each of the language's `forms`, in their order.
    Forms(Vec<String>),
}

type Words = HashMap<String, Entry>;

fn read(file: &str) -> Words {
    serde_json::from_str(file).unwrap_or_default()
}

fn words(locale: &str) -> Option<&'static Words> {
    static READ: [OnceLock<Words>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    let at = FILES.iter().position(|(code, _)| *code == locale)?;
    Some(READ[at].get_or_init(|| read(FILES[at].1)))
}

/// Which of a language's forms goes with a number.
fn form(locale: &str, count: u64) -> usize {
    let (ten, hundred) = (count % 10, count % 100);
    match locale {
        "jaJP" | "koKR" | "thTH" | "zhCN" | "zhTW" => 0,
        "frFR" | "ptBR" => usize::from(count > 1),
        "plPL" if count == 1 => 0,
        "ruRU" if ten == 1 && hundred != 11 => 0,
        "plPL" | "ruRU" if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) => 1,
        "plPL" | "ruRU" => 2,
        _ => usize::from(count != 1),
    }
}

fn locale() -> &'static str {
    openbnet_core::locale::current().code
}

/// An English text in the chosen language. What follows a `|` in it is not
/// shown: it tells apart what other languages have two words for.
pub fn text(english: &'static str) -> &'static str {
    known(english).unwrap_or_else(|| english.split('|').next().unwrap_or(english))
}

/// The same for a text from elsewhere, such as a refusal's, if it is one
/// that has a translation.
pub fn known(english: &str) -> Option<&'static str> {
    match words(locale())?.get(english)? {
        Entry::Text(text) => Some(text),
        Entry::Forms(_) => None,
    }
}

/// `known`, or what was given.
pub fn or_as_is(english: String) -> String {
    known(&english).map_or(english, str::to_owned)
}

pub fn plural(count: u64, one: &'static str, many: &'static str) -> &'static str {
    let locale = locale();
    match words(locale).and_then(|words| words.get(many)) {
        Some(Entry::Forms(forms)) => {
            forms.get(form(locale, count)).map_or(many, String::as_str)
        }
        _ if count == 1 => one,
        _ => many,
    }
}

/// Puts the values where their names stand. What a value says is not looked
/// at again.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut filled = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}').map(|end| start + end) else { break };
        filled.push_str(&rest[..start]);
        match values.iter().find(|(name, _)| *name == &rest[start + 1..end]) {
            Some((_, value)) => filled.push_str(&value.to_string()),
            None => filled.push_str(&rest[start..=end]),
        }
        rest = &rest[end + 1..];
    }
    filled.push_str(rest);
    filled
}

/// What stands before and after a value that is drawn on its own, in
/// another color say: another language may have it elsewhere.
pub fn around(text: &'static str, name: &str) -> (&'static str, &'static str) {
    text.split_once(&format!("{{{name}}}")).unwrap_or((text, ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    /// The texts of `t!`, `tn!` and `mark!` in a source file, and whether
    /// each has forms.
    fn said_in(source: &str, said: &mut BTreeMap<String, bool>) {
        for (call, forms) in [("t!(", false), ("mark!(", false), ("tn!(", true)] {
            for (at, _) in source.match_indices(call) {
                let before = source[..at].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let mut rest = &source[at + call.len()..];
                if forms {
                    // After the number and the text for one.
                    let Some(one) = literal(&rest[rest.find('"').unwrap()..]) else { continue };
                    rest = one.1.trim_start().trim_start_matches(',');
                }
                if let Some((text, _)) = literal(rest.trim_start()) {
                    said.insert(text, forms);
                }
            }
        }
    }

    /// The string literal that `source` begins with, and what follows.
    fn literal(source: &str) -> Option<(String, &str)> {
        let inner = source.strip_prefix('"')?;
        let mut text = String::new();
        let mut chars = inner.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => return Some((text, &inner[at + 1..])),
                '\\' => match chars.next()?.1 {
                    'n' => text.push('\n'),
                    '\n' => {
                        let rest = chars.as_str().trim_start();
                        chars = inner.char_indices();
                        while chars.as_str().len() > rest.len() {
                            chars.next();
                        }
                    }
                    other => text.push(other),
                },
                c => text.push(c),
            }
        }
        None
    }

    fn sources(folder: &Path, said: &mut BTreeMap<String, bool>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, said);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tr.rs") {
                said_in(&std::fs::read_to_string(path).unwrap(), said);
            }
        }
    }

    /// Everything that is to be translated.
    fn said() -> BTreeMap<String, bool> {
        let mut said = BTreeMap::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut said);
        // What the other crates say to the user.
        for code in 0..12_000 {
            if let Some(words) = openbnet_social::club::refusal_words(code) {
                said.insert(words.to_owned(), false);
            }
        }
        for reason in openbnet_social::report::Reason::ALL {
            said.insert(reason.name().to_owned(), false);
        }
        for region in openbnet_core::ribbit::Region::ALL {
            said.insert(region.name().to_owned(), false);
        }
        said
    }

    fn names(text: &str) -> BTreeSet<&str> {
        text.split('{').skip(1).filter_map(|rest| Some(rest.split_once('}')?.0)).collect()
    }

    /// Writes the texts to the file that `OPENBNET_TEXTS` names, for whoever
    /// translates them.
    #[test]
    fn every_language_has_every_text() {
        let said = said();
        if let Some(path) = std::env::var_os("OPENBNET_TEXTS") {
            std::fs::write(path, serde_json::to_string_pretty(&said).unwrap()).unwrap();
        }
        let mut wrong = Vec::new();
        for (locale, file) in FILES {
            let words: Words = serde_json::from_str(file).unwrap_or_else(|e| panic!("{locale}: {e}"));
            let count = (0..200).map(|count| form(locale, count)).max().unwrap() + 1;
            for (text, forms) in &said {
                let fits = |translated: &String| {
                    let (mut had, has) = (names(text), names(translated));
                    // A clock may have 24 hours, and a form may leave its
                    // number out, such as the one for 1.
                    had.insert("whole");
                    let left_out = |name: &&str| matches!(*name, "count" | "half" | "hour" | "whole");
                    !translated.trim().is_empty()
                        && has.is_subset(&had)
                        && had.difference(&has).all(left_out)
                };
                let fine = match words.get(text) {
                    Some(Entry::Text(translated)) => !forms && fits(translated),
                    Some(Entry::Forms(all)) => *forms && all.len() == count && all.iter().all(fits),
                    None => false,
                };
                if !fine {
                    wrong.push(format!("{locale}: {text:?}"));
                }
            }
            wrong.extend(
                words.keys().filter(|key| !said.contains_key(*key)).map(|key| format!("{locale}: unused {key:?}")),
            );
        }
        assert!(wrong.is_empty(), "{} texts:\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
    }

    #[test]
    fn values_stand_where_their_names_are() {
        let values: [(&str, &dyn Display); 2] = [("a", &"{b}"), ("b", &2)];
        assert_eq!(fill("{b} of {a}, {c}", &values), "2 of {b}, {c}");
        assert_eq!(fill("open { end", &values), "open { end");
        assert_eq!(around("Friends of {name}!", "name"), ("Friends of ", "!"));
    }

    #[test]
    fn numbers_choose_their_form() {
        let forms = |locale, counts: &[u64]| -> Vec<usize> {
            counts.iter().map(|count| form(locale, *count)).collect()
        };
        assert_eq!(forms("deDE", &[0, 1, 2, 21]), [1, 0, 1, 1]);
        assert_eq!(forms("frFR", &[0, 1, 2]), [0, 0, 1]);
        assert_eq!(forms("plPL", &[1, 2, 5, 12, 21, 22]), [0, 1, 2, 2, 2, 1]);
        assert_eq!(forms("ruRU", &[1, 2, 5, 11, 12, 21, 22]), [0, 1, 2, 2, 2, 0, 1]);
        assert_eq!(forms("jaJP", &[0, 1, 2]), [0, 0, 0]);
    }
}
