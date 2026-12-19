// SPDX-License-Identifier: GPL-3.0-or-later
//! The download manifest: every encoded object of a build, with its size,
//! how soon it is needed, and tags like those of the install manifest.
//!
//! Layout of the decoded file (integers big-endian):
//!
//! ```text
//! "DL" u8 version u8 key_size(16) u8 has_checksum u32 entry_count u16 tag_count
//!   version 2 and later: u8 flag_size
//!   version 3 and later: i8 base_priority, 3 unused bytes
//! entry_count × { encoding key, u40 size, i8 priority,
//!                 u32 checksum if has_checksum, flag_size bytes of flags }
//! tag_count × { as in the install manifest }
//! ```

use crate::install::{self, Tag};
use crate::key::Key;
use crate::reader::Reader;
use crate::tags::TagQuery;
use crate::{Error, Result};

const WHAT: &str = "download manifest";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadEntry {
    /// Encoding key.
    pub key: Key,
    /// Encoded size in bytes.
    pub size: u64,
    /// The lowest is needed first.
    pub priority: i8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadManifest {
    tags: Vec<Tag>,
    entries: Vec<DownloadEntry>,
}

impl DownloadManifest {
    pub fn parse(data: &[u8]) -> Result<DownloadManifest> {
        let mut reader = Reader::new(data, WHAT);
        if reader.take(2)? != b"DL" {
            return Err(Error::format(WHAT, "bad magic"));
        }
        let version = reader.u8()?;
        if !(1..=3).contains(&version) {
            return Err(Error::unsupported("download manifest version", version.to_string()));
        }
        let key_size = reader.u8()?;
        if key_size != 16 {
            return Err(Error::unsupported("download manifest key size", key_size.to_string()));
        }
        let checksum = if reader.u8()? != 0 { 4 } else { 0 };
        let entry_count = reader.u32()? as usize;
        let tag_count = reader.u16()?;
        let flags = if version >= 2 { usize::from(reader.u8()?) } else { 0 };
        let mut base = 0;
        if version >= 3 {
            base = reader.u8()? as i8;
            reader.take(3)?;
        }

        // Bounded by the input, not by the count it states.
        let mut entries = Vec::with_capacity(entry_count.min(reader.remaining() / 22));
        for _ in 0..entry_count {
            let key = reader.key()?;
            let size = reader.be::<5>()?;
            let priority = (reader.u8()? as i8).saturating_sub(base);
            reader.take(checksum + flags)?;
            entries.push(DownloadEntry { key, size, priority });
        }
        let tags = install::read_tags(&mut reader, tag_count, entry_count, WHAT)?;
        if reader.remaining() != 0 {
            return Err(Error::format(WHAT, format!("{} trailing bytes", reader.remaining())));
        }
        Ok(DownloadManifest { tags, entries })
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn entries(&self) -> &[DownloadEntry] {
        &self.entries
    }

    /// The objects an installation described by `query` has.
    pub fn wanted<'a>(&'a self, query: &TagQuery) -> impl Iterator<Item = &'a DownloadEntry> {
        let wanted = query.select(&self.tags, self.entries.len());
        let entries = self.entries.iter().enumerate();
        entries.filter(move |(index, _)| wanted.contains(*index)).map(|(_, entry)| entry)
    }
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures {
    use super::*;

    /// A manifest of entries (key, size, priority) with one tag of kind 1,
    /// `Windows`, on the entries listed.
    pub fn manifest(version: u8, entries: &[(Key, u64, i8)], windows: &[usize]) -> Vec<u8> {
        tagged(version, entries, &[("Windows", 1, windows)])
    }

    /// The same with tags of any name and kind.
    pub fn tagged(
        version: u8,
        entries: &[(Key, u64, i8)],
        tags: &[(&str, u16, &[usize])],
    ) -> Vec<u8> {
        // Version 1 with checksums, 2 and 3 with flags.
        let mut out = vec![b'D', b'L', version, 16, u8::from(version == 1)];
        out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
        if version >= 2 {
            out.push(1);
        }
        if version >= 3 {
            out.extend_from_slice(&[0xff, 0, 0, 0]);
        }
        for (key, size, priority) in entries {
            out.extend_from_slice(&key.0);
            out.extend_from_slice(&size.to_be_bytes()[3..]);
            out.push(*priority as u8);
            out.extend_from_slice(if version == 1 { &[1, 2, 3, 4] } else { &[0] });
        }
        for (name, kind, tagged) in tags {
            out.extend_from_slice(name.as_bytes());
            out.push(0);
            out.extend_from_slice(&kind.to_be_bytes());
            let mut bits = vec![0; entries.len().div_ceil(8)];
            for index in *tagged {
                bits[index / 8] |= 0x80 >> (index % 8);
            }
            out.extend(bits);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(version: u8) -> Vec<u8> {
        let key = |name: &str| Key::md5(name.as_bytes());
        let entries = [(key("a"), 5_000_000_000, 0), (key("b"), 2, 2), (key("c"), 3, -1)];
        fixtures::manifest(version, &entries, &[0, 2])
    }

    #[test]
    fn every_version_is_read() {
        for version in 1..=3 {
            let manifest = DownloadManifest::parse(&sample(version)).unwrap();
            let read: Vec<_> = manifest.entries().iter().map(|e| (e.size, e.priority)).collect();
            // The sample's version 3 counts priorities from -1.
            let base = i8::from(version == 3);
            assert_eq!(read, [(5_000_000_000, base), (2, 2 + base), (3, base - 1)]);
            let windows = TagQuery::parse("Windows enUS?");
            let wanted: Vec<u64> = manifest.wanted(&windows).map(|entry| entry.size).collect();
            assert_eq!(wanted, [5_000_000_000, 3]);
        }
    }

    #[test]
    fn cut_or_foreign_data_is_refused() {
        let whole = sample(3);
        for length in 0..whole.len() {
            assert!(DownloadManifest::parse(&whole[..length]).is_err());
        }
        let mut later = whole;
        later[2] = 4;
        assert!(matches!(DownloadManifest::parse(&later), Err(Error::Unsupported { .. })));
    }
}
