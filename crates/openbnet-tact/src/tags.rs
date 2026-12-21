// SPDX-License-Identifier: GPL-3.0-or-later
//! Which entries of a manifest an installation has.
//!
//! An installation is described by words such as
//!
//! ```text
//! Windows x86_64 US? enUS speech?:Windows x86_64 US? enUS text?
//! ```
//!
//! Groups are separated by `:`, and an entry is wanted if any group wants
//! it. In a group, words that are tags of the same kind are alternatives,
//! and the entry needs one of each kind. A word with `?` need not be a tag
//! of the manifest. No words at all want everything.
//!
//! Tags of the kind [`EXTRA`] are different: they mark what is left out
//! unless asked for, such as high resolution textures, and asking for them
//! does not limit the rest.
//!
//! Diablo IV does the same in another way: everything is marked [`FULL`], and
//! [`REDUCED`] is what an installation without those textures has.
//!
//! So does The Outer Worlds 2 for its DLC: everything is marked with the tag
//! of the DLC (`ARX1`), and [`BASE`] of the same kind is the game without
//! it, which an installation has unless it asks for the DLC. The official
//! client took out the DLC files of an installation without that tag, and
//! with them in, the game would not start.

use std::collections::BTreeMap;
use std::fmt;

use crate::install::Tag;

/// The kind of tags for optional extras. That the official client leaves
/// them out was seen in an installation of World of Warcraft.
pub const EXTRA: u16 = 0x4000;

pub const FULL: &str = "hires";
/// Stands for [`FULL`] in an installation that does not name either.
pub const REDUCED: &str = "lowres";
/// The files of a game without its optional parts, in a kind of tags that
/// the installation does not ask for.
pub const BASE: &str = "_reserved_";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagQuery {
    groups: Vec<Vec<Word>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    name: String,
    optional: bool,
}

/// The entries a query wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    bits: Vec<u8>,
    /// Words without `?` the manifest does not have. They do not limit.
    pub unknown: Vec<String>,
}

impl Wanted {
    pub fn contains(&self, index: usize) -> bool {
        let byte = self.bits.get(index / 8).copied().unwrap_or_default();
        byte & (0x80 >> (index % 8)) != 0
    }
}

impl TagQuery {
    pub fn parse(text: &str) -> TagQuery {
        let word = |text: &str| Word {
            name: text.trim_end_matches('?').to_owned(),
            optional: text.ends_with('?'),
        };
        let groups = text.split(':').map(|group| group.split_whitespace().map(word).collect());
        TagQuery { groups: groups.filter(|group: &Vec<Word>| !group.is_empty()).collect() }
    }

    /// Applies the query to a manifest with `tags` and `entries` entries.
    pub fn select(&self, tags: &[Tag], entries: usize) -> Wanted {
        let length = entries.div_ceil(8);
        let mut unknown = Vec::new();
        let mut bits = vec![if self.groups.is_empty() { 0xff } else { 0 }; length];
        for group in &self.groups {
            let mut kinds: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
            for word in group {
                let mut found = false;
                for tag in tags.iter().filter(|tag| tag.name == word.name) {
                    found = true;
                    let kind = kinds.entry(tag.kind).or_insert_with(|| vec![0; length]);
                    combine(kind, tag.bits(), |a, b| a | b);
                }
                if !found && !word.optional && !unknown.contains(&word.name) {
                    unknown.push(word.name.clone());
                }
            }
            // Every entry with an extra that nobody asked for is out.
            let mut marked = vec![0; length];
            for tag in tags.iter().filter(|tag| tag.kind == EXTRA) {
                combine(&mut marked, tag.bits(), |a, b| a | b);
            }
            let extras = kinds.entry(EXTRA).or_insert_with(|| vec![0; length]);
            combine(extras, &marked, |a, b| a | !b);

            if let Some(full) = tags.iter().find(|tag| tag.name == FULL)
                && let Some(reduced) = tags.iter().find(|tag| tag.name == REDUCED)
                && full.kind == reduced.kind
            {
                kinds.entry(full.kind).or_insert_with(|| reduced.bits().to_vec());
            }
            for base in tags.iter().filter(|tag| tag.name == BASE) {
                kinds.entry(base.kind).or_insert_with(|| base.bits().to_vec());
            }

            let mut all = vec![0xff; length];
            for kind in kinds.values() {
                combine(&mut all, kind, |a, b| a & b);
            }
            combine(&mut bits, &all, |a, b| a | b);
        }
        Wanted { bits, unknown }
    }
}

fn combine(into: &mut [u8], with: &[u8], how: impl Fn(u8, u8) -> u8) {
    for (a, b) in into.iter_mut().zip(with) {
        *a = how(*a, *b);
    }
}

impl fmt::Display for TagQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (number, group) in self.groups.iter().enumerate() {
            f.write_str(if number == 0 { "" } else { ":" })?;
            for (number, word) in group.iter().enumerate() {
                f.write_str(if number == 0 { "" } else { " " })?;
                f.write_str(&word.name)?;
                f.write_str(if word.optional { "?" } else { "" })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::InstallManifest;
    use crate::install::fixtures::manifest;
    use crate::key::Key;

    fn wanted(query: &str) -> (Vec<usize>, Vec<String>) {
        let entries: Vec<(&str, Key, u32)> = (0..9).map(|_| ("f", Key::default(), 1)).collect();
        let tags: &[(&str, u16, &[usize])] = &[
            ("Windows", 1, &[0, 1, 2, 3, 8]),
            ("OSX", 1, &[4, 5, 8]),
            ("enUS", 2, &[0, 1, 4, 8]),
            ("deDE", 2, &[2, 3, 5, 8]),
            ("speech", 3, &[0, 2, 4, 5]),
            ("text", 3, &[1, 3, 8]),
            ("HighRes", EXTRA, &[6]),
            ("code", EXTRA, &[7]),
        ];
        let manifest = InstallManifest::parse(&manifest(tags, &entries)).unwrap();
        let wanted = TagQuery::parse(query).select(manifest.tags(), 9);
        ((0..9).filter(|&index| wanted.contains(index)).collect(), wanted.unknown)
    }

    #[test]
    fn words_limit_and_groups_add() {
        assert_eq!(wanted("Windows enUS").0, [0, 1, 8]);
        assert_eq!(wanted("Windows enUS speech?:Windows deDE text?").0, [0, 3, 8]);
    }

    #[test]
    fn extras_are_left_out_unless_asked_for() {
        assert_eq!(wanted("US?").0, [0, 1, 2, 3, 4, 5, 8]);
        assert_eq!(wanted("code").0, [0, 1, 2, 3, 4, 5, 7, 8]);
        assert_eq!(wanted("").0, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn tags_of_one_kind_are_alternatives() {
        assert_eq!(wanted("Windows OSX enUS").0, [0, 1, 4, 8]);
    }

    #[test]
    fn missing_tags_do_not_limit() {
        assert_eq!(wanted("Windows US? x86_64 enUS"), (vec![0, 1, 8], vec!["x86_64".to_owned()]));
    }

    #[test]
    fn without_its_tag_a_dlc_is_left_out() {
        let entries: Vec<(&str, Key, u32)> = (0..4).map(|_| ("f", Key::default(), 1)).collect();
        let tags: &[(&str, u16, &[usize])] =
            &[("Windows", 1, &[0, 1, 2, 3]), (BASE, 3, &[0, 1]), ("ARX1", 3, &[0, 1, 2, 3])];
        let manifest = InstallManifest::parse(&manifest(tags, &entries)).unwrap();
        let wanted = |query| {
            let wanted = TagQuery::parse(query).select(manifest.tags(), 4);
            (0..4).filter(|&index| wanted.contains(index)).collect::<Vec<_>>()
        };
        assert_eq!(wanted("Win64 US?"), [0, 1]);
        assert_eq!(wanted("Win64 ARX1? US?"), [0, 1, 2, 3]);
    }

    #[test]
    fn a_query_is_written_as_it_was_read() {
        let text = "Windows US? enUS speech?:Windows US? enUS text?";
        assert_eq!(TagQuery::parse(text).to_string(), text);
    }
}
