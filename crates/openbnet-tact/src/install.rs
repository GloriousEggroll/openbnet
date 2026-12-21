// SPDX-License-Identifier: GPL-3.0-or-later
//! The install manifest: the files an installer places on disk, with tags
//! saying which platforms, architectures, locales and regions need each.
//!
//! Layout of the decoded file (integers big-endian):
//!
//! ```text
//! "IN" u8 version(1) u8 hash_size(16) u16 tag_count u32 entry_count
//! tag_count × { NUL-terminated name, u16 type, ceil(entry_count / 8) bytes of bits }
//! entry_count × { NUL-terminated path, content key, u32 size }
//! ```
//!
//! Bit `i` of a tag (byte `i / 8`, most significant bit first) is set when
//! entry `i` carries the tag.
//!
//! # Selection rule
//!
//! Tags are grouped by their numeric type (what the types mean is
//! product-specific; in practice there is one type each for platform,
//! architecture, locale, region and so on). Given a set of requested tag
//! names, an entry is selected when, **for every type that has at least one
//! requested tag, the entry carries at least one of the requested tags of
//! that type**. Types with no requested tag do not constrain the selection.
//! Requested names the manifest does not offer constrain nothing and are
//! reported in [`Selection::unknown`], so a caller can tell "this product
//! has no `x86_64` tag" from "nothing matched".

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::key::Key;
use crate::reader::Reader;
use crate::tags::TagQuery;
use crate::{Error, Result};

const WHAT: &str = "install manifest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    /// Product-specific tag type; tags of the same type are alternatives.
    pub kind: u16,
    bits: Vec<u8>,
}

impl Tag {
    /// A bit for each entry, see the [module documentation](self).
    pub(crate) fn bits(&self) -> &[u8] {
        &self.bits
    }

    /// Whether entry `index` carries this tag.
    pub fn contains(&self, index: usize) -> bool {
        self.bits
            .get(index / 8)
            .is_some_and(|byte| byte & (0x80 >> (index % 8)) != 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallEntry {
    path: String,
    pub content_key: Key,
    /// Decoded size in bytes.
    pub size: u32,
}

impl InstallEntry {
    /// The path exactly as the manifest states it. Remote data: use
    /// [`InstallEntry::relative_path`] before touching the file system.
    pub fn raw_path(&self) -> &str {
        &self.path
    }

    /// The path as a validated relative path. Either slash direction
    /// separates components; absolute paths, `..`, `.`-only or empty
    /// components, drive letters and other colons, and NULs are rejected.
    pub fn relative_path(&self) -> Result<PathBuf> {
        safe_relative_path(&self.path)
    }
}

/// Validates an untrusted path from remote data, see
/// [`InstallEntry::relative_path`].
pub fn safe_relative_path(raw: &str) -> Result<PathBuf> {
    let unsafe_path = || Error::UnsafePath(raw.to_owned());
    if raw.is_empty() || raw.contains(['\0', ':']) || raw.starts_with(['/', '\\']) {
        return Err(unsafe_path());
    }
    let mut path = PathBuf::new();
    for part in raw.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return Err(unsafe_path());
        }
        path.push(part);
    }
    // Defence in depth: the result must consist of plain components only.
    if !Path::new(&path)
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(unsafe_path());
    }
    Ok(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallManifest {
    tags: Vec<Tag>,
    entries: Vec<InstallEntry>,
}

/// The result of [`InstallManifest::select`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection<'a> {
    pub entries: Vec<&'a InstallEntry>,
    /// Requested tag names the manifest does not offer.
    pub unknown: Vec<String>,
}

impl Selection<'_> {
    pub fn total_size(&self) -> u64 {
        self.entries.iter().map(|entry| u64::from(entry.size)).sum()
    }
}

impl InstallManifest {
    pub fn parse(data: &[u8]) -> Result<InstallManifest> {
        let mut reader = Reader::new(data, WHAT);
        if reader.take(2)? != b"IN" {
            return Err(Error::format(WHAT, "bad magic"));
        }
        let version = reader.u8()?;
        if version != 1 {
            return Err(Error::unsupported("install manifest version", version.to_string()));
        }
        let hash_size = reader.u8()?;
        if hash_size != 16 {
            return Err(Error::unsupported("install manifest hash size", hash_size.to_string()));
        }
        let tag_count = reader.u16()?;
        let entry_count = reader.u32()? as usize;
        let tags = read_tags(&mut reader, tag_count, entry_count, WHAT)?;

        // Each entry takes at least 21 bytes, which bounds the allocation by
        // the input size rather than by the declared count.
        let mut entries = Vec::with_capacity(entry_count.min(reader.remaining() / 21));
        for _ in 0..entry_count {
            let path = text(reader.c_str()?, WHAT, "entry path")?;
            let content_key = reader.key()?;
            let size = reader.u32()?;
            entries.push(InstallEntry {
                path,
                content_key,
                size,
            });
        }
        if reader.remaining() != 0 {
            return Err(Error::format(
                WHAT,
                format!("{} trailing bytes", reader.remaining()),
            ));
        }
        Ok(InstallManifest { tags, entries })
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn entries(&self) -> &[InstallEntry] {
        &self.entries
    }

    /// Tag names grouped by type, in manifest order within each type: what
    /// a user can choose from.
    pub fn tags_by_kind(&self) -> BTreeMap<u16, Vec<&str>> {
        let mut groups: BTreeMap<u16, Vec<&str>> = BTreeMap::new();
        for tag in &self.tags {
            groups.entry(tag.kind).or_default().push(&tag.name);
        }
        groups
    }

    /// Tags carried by entry `index`.
    pub fn tags_of(&self, index: usize) -> impl Iterator<Item = &Tag> {
        self.tags.iter().filter(move |tag| tag.contains(index))
    }

    /// The files an installation described by `query` has.
    pub fn wanted<'a>(&'a self, query: &TagQuery) -> impl Iterator<Item = &'a InstallEntry> {
        let wanted = query.select(&self.tags, self.entries.len());
        let entries = self.entries.iter().enumerate();
        entries.filter(move |(index, _)| wanted.contains(*index)).map(|(_, entry)| entry)
    }

    /// Entries selected by the requested tag names, per the rule in the
    /// [module documentation](self). Names match exactly (case-sensitive).
    pub fn select(&self, requested: &[&str]) -> Selection<'_> {
        let mut by_kind: BTreeMap<u16, Vec<&Tag>> = BTreeMap::new();
        let mut unknown = Vec::new();
        for name in requested {
            let matching: Vec<&Tag> = self.tags.iter().filter(|tag| tag.name == *name).collect();
            if matching.is_empty() {
                unknown.push((*name).to_owned());
            }
            for tag in matching {
                by_kind.entry(tag.kind).or_default().push(tag);
            }
        }
        let entries = self
            .entries
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                by_kind
                    .values()
                    .all(|alternatives| alternatives.iter().any(|tag| tag.contains(*index)))
            })
            .map(|(_, entry)| entry)
            .collect();
        Selection { entries, unknown }
    }
}

/// The tags of a manifest, `what`, of `entries` entries.
/// The tags of `data`, which holds `count` of them for `entries` entries and
/// nothing else.
pub(crate) fn read_tag_list(
    data: &[u8],
    count: u16,
    entries: usize,
    what: &'static str,
) -> Result<Vec<Tag>> {
    let mut reader = Reader::new(data, what);
    let tags = read_tags(&mut reader, count, entries, what)?;
    if reader.remaining() != 0 {
        return Err(Error::format(what, format!("{} bytes after the tags", reader.remaining())));
    }
    Ok(tags)
}

pub(crate) fn read_tags(
    reader: &mut Reader<'_>,
    count: u16,
    entries: usize,
    what: &'static str,
) -> Result<Vec<Tag>> {
    let mut tags = Vec::new();
    for _ in 0..count {
        let name = text(reader.c_str()?, what, "tag name")?;
        let kind = reader.u16()?;
        let bits = reader.take(entries.div_ceil(8))?.to_vec();
        tags.push(Tag { name, kind, bits });
    }
    Ok(tags)
}

fn text(bytes: &[u8], what: &'static str, part: &str) -> Result<String> {
    String::from_utf8(bytes.to_vec())
        .map_err(|_| Error::format(what, format!("{part} is not UTF-8")))
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures {
    use crate::key::Key;

    /// Builds a manifest from tags (name, type, indices of entries carrying
    /// it) and entries (path, content key, size).
    pub fn manifest(tags: &[(&str, u16, &[usize])], entries: &[(&str, Key, u32)]) -> Vec<u8> {
        let mask_len = entries.len().div_ceil(8);
        let mut out = b"IN\x01\x10".to_vec();
        out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
        out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for (name, kind, members) in tags {
            out.extend_from_slice(name.as_bytes());
            out.push(0);
            out.extend_from_slice(&kind.to_be_bytes());
            let mut bits = vec![0u8; mask_len];
            for &index in *members {
                bits[index / 8] |= 0x80 >> (index % 8);
            }
            out.extend(bits);
        }
        for (path, key, size) in entries {
            out.extend_from_slice(path.as_bytes());
            out.push(0);
            out.extend_from_slice(&key.0);
            out.extend_from_slice(&size.to_be_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::manifest;
    use super::*;

    const PLATFORM: u16 = 1;
    const ARCH: u16 = 2;
    const LOCALE: u16 = 3;

    /// Ten entries so the bit masks span two bytes.
    fn sample() -> Vec<u8> {
        let paths = [
            "Game.exe",            // 0 Windows x86_64
            "Game32.exe",          // 1 Windows x86_32
            "Game.app/Contents/MacOS/Game", // 2 OSX
            "Data/enUS/speech.dat",  // 3 enUS, all platforms
            "Data/deDE/speech.dat",  // 4 deDE
            "Data\\shared.dat",      // 5 untagged by locale
            "Launcher.exe",          // 6 Windows any arch
            "Data/enUS/text.dat",    // 7 enUS
            "Data/frFR/text.dat",    // 8 frFR
            "Readme.txt",            // 9
        ];
        let entries: Vec<(&str, Key, u32)> = paths
            .iter()
            .enumerate()
            .map(|(i, path)| (*path, Key::md5(path.as_bytes()), (i as u32 + 1) * 100))
            .collect();
        let all_files: &[usize] = &[3, 4, 5, 7, 8, 9];
        let windows: Vec<usize> = [0, 1, 6].iter().chain(all_files).copied().collect();
        let osx: Vec<usize> = [2].iter().chain(all_files).copied().collect();
        let x64: Vec<usize> = [0, 2, 6].iter().chain(all_files).copied().collect();
        let x86: Vec<usize> = [1, 6].iter().chain(all_files).copied().collect();
        let no_locale: &[usize] = &[0, 1, 2, 5, 6, 9];
        let en: Vec<usize> = [3, 7].iter().chain(no_locale).copied().collect();
        let de: Vec<usize> = [4].iter().chain(no_locale).copied().collect();
        let fr: Vec<usize> = [8].iter().chain(no_locale).copied().collect();
        manifest(
            &[
                ("Windows", PLATFORM, &windows),
                ("OSX", PLATFORM, &osx),
                ("x86_64", ARCH, &x64),
                ("x86_32", ARCH, &x86),
                ("enUS", LOCALE, &en),
                ("deDE", LOCALE, &de),
                ("frFR", LOCALE, &fr),
            ],
            &entries,
        )
    }

    fn paths(selection: &Selection<'_>) -> Vec<String> {
        selection
            .entries
            .iter()
            .map(|entry| entry.raw_path().to_owned())
            .collect()
    }

    #[test]
    fn parses_tags_and_entries() {
        let manifest = InstallManifest::parse(&sample()).unwrap();
        assert_eq!(manifest.entries().len(), 10);
        assert_eq!(manifest.entries()[9].size, 1000);
        assert_eq!(manifest.entries()[2].content_key, Key::md5(b"Game.app/Contents/MacOS/Game"));
        let groups = manifest.tags_by_kind();
        assert_eq!(groups[&PLATFORM], ["Windows", "OSX"]);
        assert_eq!(groups[&LOCALE], ["enUS", "deDE", "frFR"]);
        let tags: Vec<&str> = manifest.tags_of(0).map(|tag| tag.name.as_str()).collect();
        assert_eq!(tags, ["Windows", "x86_64", "enUS", "deDE", "frFR"]);
        // Bits are most significant first: entry 8 is the top bit of byte 1.
        assert!(manifest.tags()[6].contains(8));
        assert!(!manifest.tags()[6].contains(7));
        assert!(!manifest.tags()[6].contains(1000));
    }

    #[test]
    fn selects_per_tag_type() {
        let manifest = InstallManifest::parse(&sample()).unwrap();
        let selection = manifest.select(&["Windows", "x86_64", "enUS"]);
        assert_eq!(
            paths(&selection),
            ["Game.exe", "Data/enUS/speech.dat", "Data\\shared.dat", "Launcher.exe", "Data/enUS/text.dat", "Readme.txt"]
        );
        assert_eq!(selection.total_size(), 100 + 400 + 600 + 700 + 800 + 1000);
        assert!(selection.unknown.is_empty());

        // Two tags of one type are alternatives.
        let both = manifest.select(&["Windows", "x86_64", "enUS", "deDE"]);
        assert_eq!(both.entries.len(), 7);

        // An unconstrained type does not filter.
        assert_eq!(manifest.select(&["OSX"]).entries.len(), 7);
        assert_eq!(manifest.select(&[]).entries.len(), 10);
    }

    #[test]
    fn reports_unknown_tags() {
        let manifest = InstallManifest::parse(&sample()).unwrap();
        let selection = manifest.select(&["Windows", "arm64", "enUS"]);
        assert_eq!(selection.unknown, ["arm64"]);
        assert_eq!(selection.entries.len(), 7);
    }

    #[test]
    fn every_strict_prefix_is_an_error() {
        let data = sample();
        for len in 0..data.len() {
            assert!(InstallManifest::parse(&data[..len]).is_err(), "prefix of {len} bytes");
        }
        let mut data = sample();
        data.push(0);
        assert!(InstallManifest::parse(&data).is_err());
    }

    #[test]
    fn rejects_bad_magic_and_huge_counts() {
        let mut data = sample();
        data[1] = b'X';
        assert!(matches!(InstallManifest::parse(&data), Err(Error::Format { .. })));
        let mut data = sample();
        data[6..10].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(InstallManifest::parse(&data).is_err());
    }

    #[test]
    fn validates_paths() {
        let ok = |raw: &str| safe_relative_path(raw).unwrap();
        assert_eq!(ok("Data\\enUS/speech.dat"), Path::new("Data/enUS/speech.dat"));
        assert_eq!(ok("Game.exe"), Path::new("Game.exe"));
        for bad in [
            "",
            "/etc/passwd",
            "\\Windows\\system32",
            "../escape",
            "Data/../../escape",
            "Data\\..\\escape",
            "C:\\game.exe",
            "C:game.exe",
            "Data/file:stream",
            "Data/\0x",
            "Data//double",
            "./Game.exe",
            "Data/",
        ] {
            assert!(
                matches!(safe_relative_path(bad), Err(Error::UnsafePath(_))),
                "{bad:?}"
            );
        }
        let data = manifest(&[], &[("../evil.dll", Key::default(), 1)]);
        let manifest = InstallManifest::parse(&data).unwrap();
        assert!(manifest.entries()[0].relative_path().is_err());
        assert_eq!(manifest.entries()[0].raw_path(), "../evil.dll");
    }
}
