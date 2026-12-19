// SPDX-License-Identifier: GPL-3.0-or-later
//! Archive indexes: where in the CDN's archives each object is.
//!
//! Layout, checked against indexes the official client had downloaded:
//!
//! ```text
//! pages × { records, zeros up to 4096 bytes }
//! pages × last key of the page
//! pages × first 8 bytes of the page's MD5
//! footer (28 bytes):
//!   first 8 bytes of the MD5 of the two tables above
//!   u8 version(1) u8 0 u8 0 u8 page KiB(4)
//!   u8 offset width  u8 size width(4)  u8 key width(16)  u8 hash width(8)
//!   u32 record count, little-endian
//!   first 8 bytes of the MD5 of the 12 bytes above followed by 8 zeros
//! ```
//!
//! An index is named by the MD5 of its footer. A record is a key, its size
//! and its offset, big-endian, sorted by key; a record is never split over
//! two pages. The offset is
//!
//! - of 4 or 5 bytes in the index of one archive,
//! - missing in the index of the loose files,
//! - of 6 bytes in an archive group, the index of all archives in one: the
//!   number of the archive in the CDN config (2 bytes), and the offset in it.

use crate::key::Key;
use crate::{Error, Result};

const WHAT: &str = "archive index";
const PAGE: usize = 4096;
const FOOTER: usize = 28;
const KEY: usize = 16;
const HASH: usize = 8;
const SIZE: usize = 4;
/// Width of the offset in an archive group.
const GROUP_OFFSET: usize = 6;

/// Where one encoded object is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    /// Encoding key.
    pub key: Key,
    /// Encoded size in bytes.
    pub size: u32,
    /// Position in the archive; 0 for a loose file.
    pub offset: u64,
    /// Number of the archive in the CDN config; only in an archive group.
    pub archive: Option<u16>,
}

/// A checked index. Keeps the bytes as they were, so that it can be stored
/// under its name.
#[derive(Clone, PartialEq, Eq)]
pub struct ArchiveIndex {
    bytes: Vec<u8>,
    count: usize,
    offset_width: usize,
}

impl ArchiveIndex {
    /// Checks every hash in `bytes` against each other and `name`.
    pub fn parse(bytes: Vec<u8>, name: &Key) -> Result<ArchiveIndex> {
        let bad = |detail: &str| Error::format(WHAT, detail);
        let start = bytes.len().checked_sub(FOOTER).ok_or_else(|| bad("too short"))?;
        let (body, footer) = bytes.split_at(start);
        name.verify(format!("footer of index {name}"), footer)?;
        if footer[20..] != footer_hash(&footer[8..20]) {
            return Err(bad("wrong footer hash"));
        }
        let offset_width = usize::from(footer[12]);
        let widths = (footer[11], footer[13], footer[14], footer[15]);
        if footer[8] != 1
            || widths != (4, SIZE as u8, KEY as u8, HASH as u8)
            || !matches!(offset_width, 0 | 4 | 5 | GROUP_OFFSET)
        {
            let detail = format!("footer {}", hex::encode(&footer[8..16]));
            return Err(Error::unsupported(WHAT, detail));
        }
        let count = u32::from_le_bytes([footer[16], footer[17], footer[18], footer[19]]) as usize;
        let pages = count.div_ceil(records_in_page(offset_width));
        // Counted in 64 bits: the footer may state any number.
        if pages as u64 * (PAGE + KEY + HASH) as u64 != body.len() as u64 {
            return Err(bad("its size does not fit the number of records"));
        }
        let (data, tables) = body.split_at(pages * PAGE);
        if footer[..HASH] != short_hash(tables) {
            return Err(bad("wrong hash of the tables"));
        }
        let hashes = &tables[pages * KEY..];
        let mut sound = data.chunks(PAGE).zip(hashes.chunks(HASH));
        if !sound.all(|(page, hash)| short_hash(page) == hash) {
            return Err(bad("wrong hash of a page"));
        }
        Ok(ArchiveIndex { bytes, count, offset_width })
    }

    /// The combined index of `archives`, in the order of the CDN config.
    /// Publishers give the name of it in the config, but not the file.
    pub fn group(archives: &[ArchiveIndex]) -> Result<ArchiveIndex> {
        if archives.len() > usize::from(u16::MAX) + 1 {
            return Err(Error::unsupported(WHAT, "more archives than a group can have"));
        }
        let total = archives.iter().map(|index| index.count).sum();
        let mut records = Vec::with_capacity(total);
        for (number, index) in archives.iter().enumerate() {
            for entry in index.entries() {
                let offset = u32::try_from(entry.offset)
                    .map_err(|_| Error::unsupported(WHAT, "an archive of more than 4 GiB"))?;
                records.push((entry.key, number as u16, entry.size, offset));
            }
        }
        records.sort_unstable();
        // In several archives, an object counts in the first.
        records.dedup_by_key(|record| record.0);
        let records = records.into_iter().map(|(key, archive, size, offset)| {
            let mut place = [0; GROUP_OFFSET];
            place[..2].copy_from_slice(&archive.to_be_bytes());
            place[2..].copy_from_slice(&offset.to_be_bytes());
            (key, size, place)
        });
        Ok(build(records))
    }

    /// Its name: the MD5 of the footer.
    pub fn name(&self) -> Key {
        Key::md5(&self.bytes[self.bytes.len() - FOOTER..])
    }

    /// The file, as downloaded or built.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// All objects, sorted by key.
    pub fn entries(&self) -> impl Iterator<Item = IndexEntry> + '_ {
        (0..self.count).map(|number| self.entry(number))
    }

    pub fn find(&self, key: &Key) -> Option<IndexEntry> {
        let (mut low, mut high) = (0, self.count);
        while low < high {
            let middle = low + (high - low) / 2;
            let entry = self.entry(middle);
            match entry.key.cmp(key) {
                std::cmp::Ordering::Equal => return Some(entry),
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
            }
        }
        None
    }

    /// `number` is below the count, which fits the size (see `parse`).
    fn entry(&self, number: usize) -> IndexEntry {
        let in_page = records_in_page(self.offset_width);
        let start = number / in_page * PAGE + number % in_page * (KEY + SIZE + self.offset_width);
        let record = &self.bytes[start..start + KEY + SIZE + self.offset_width];
        let (key, rest) = record.split_at(KEY);
        let (size, place) = rest.split_at(SIZE);
        let number = |bytes: &[u8]| bytes.iter().fold(0, |all, &b| all << 8 | u64::from(b));
        let (archive, offset) = match self.offset_width {
            GROUP_OFFSET => (Some(number(&place[..2]) as u16), &place[2..]),
            _ => (None, place),
        };
        IndexEntry {
            key: Key::from_slice(key),
            size: number(size) as u32,
            offset: number(offset),
            archive,
        }
    }
}

impl std::fmt::Debug for ArchiveIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ArchiveIndex({}, {} objects)", self.name(), self.count)
    }
}

fn records_in_page(offset_width: usize) -> usize {
    PAGE / (KEY + SIZE + offset_width)
}

fn short_hash(bytes: &[u8]) -> [u8; HASH] {
    let mut hash = [0; HASH];
    hash.copy_from_slice(&Key::md5(bytes).0[..HASH]);
    hash
}

fn footer_hash(fields: &[u8]) -> [u8; HASH] {
    let mut hashed = fields.to_vec();
    hashed.resize(fields.len() + HASH, 0);
    short_hash(&hashed)
}

/// An index of `records` (key, size, offset), which are sorted by key.
fn build<const W: usize>(
    records: impl ExactSizeIterator<Item = (Key, u32, [u8; W])>,
) -> ArchiveIndex {
    let count = records.len();
    let in_page = records_in_page(W);
    let pages = count.div_ceil(in_page);
    let mut bytes = Vec::with_capacity(pages * (PAGE + KEY + HASH) + FOOTER);
    let (mut keys, mut hashes) = (Vec::new(), Vec::new());
    for (number, (key, size, offset)) in records.enumerate() {
        bytes.extend_from_slice(&key.0);
        bytes.extend_from_slice(&size.to_be_bytes());
        bytes.extend_from_slice(&offset);
        if (number + 1) % in_page == 0 || number + 1 == count {
            let page = number / in_page * PAGE;
            bytes.resize(page + PAGE, 0);
            keys.extend_from_slice(&key.0);
            hashes.extend_from_slice(&short_hash(&bytes[page..]));
        }
    }
    keys.extend(hashes);
    bytes.extend_from_slice(&keys);
    let mut fields = vec![1, 0, 0, 4, W as u8, SIZE as u8, KEY as u8, HASH as u8];
    // The format has no room for more; that would be 100 GiB of index.
    fields.extend_from_slice(&(count as u32).to_le_bytes());
    bytes.extend_from_slice(&short_hash(&keys));
    bytes.extend_from_slice(&fields);
    bytes.extend_from_slice(&footer_hash(&fields));
    ArchiveIndex { bytes, count, offset_width: W }
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures {
    use super::*;

    /// The index of an archive with these objects (key, size, offset).
    pub fn archive(objects: &[(Key, u32, u32)]) -> ArchiveIndex {
        let mut sorted = objects.to_vec();
        sorted.sort_unstable();
        build(sorted.into_iter().map(|(key, size, offset)| (key, size, offset.to_be_bytes())))
    }

    pub fn loose(objects: &[(Key, u32)]) -> ArchiveIndex {
        let mut sorted = objects.to_vec();
        sorted.sort_unstable();
        build(sorted.into_iter().map(|(key, size)| (key, size, [])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u32) -> Key {
        Key::md5(&number.to_be_bytes())
    }

    /// More than one page.
    fn objects() -> Vec<(Key, u32, u32)> {
        (0..400).map(|number| (key(number), number + 1, number * 1000)).collect()
    }

    #[test]
    fn an_index_is_read_and_searched() {
        let built = fixtures::archive(&objects());
        let index = ArchiveIndex::parse(built.bytes().to_vec(), &built.name()).unwrap();
        assert_eq!((index.len(), index.bytes().len()), (400, 3 * (4096 + 24) + 28));
        let keys: Vec<Key> = index.entries().map(|entry| entry.key).collect();
        assert!(keys.is_sorted());
        let found = index.find(&key(399)).unwrap();
        assert_eq!((found.size, found.offset, found.archive), (400, 399_000, None));
        assert!(index.find(&key(400)).is_none());
    }

    #[test]
    fn damage_is_noticed_everywhere() {
        let built = fixtures::archive(&objects());
        for position in (0..built.bytes().len()).step_by(97).chain([built.bytes().len() - 1]) {
            let mut bytes = built.bytes().to_vec();
            bytes[position] ^= 1;
            assert!(ArchiveIndex::parse(bytes, &built.name()).is_err(), "byte {position}");
        }
        assert!(ArchiveIndex::parse(Vec::new(), &built.name()).is_err());
        assert!(ArchiveIndex::parse(built.bytes()[4096..].to_vec(), &built.name()).is_err());
    }

    #[test]
    fn loose_files_have_no_offset() {
        let built = fixtures::loose(&[(key(1), 10), (key(2), 20)]);
        let index = ArchiveIndex::parse(built.bytes().to_vec(), &built.name()).unwrap();
        assert_eq!(index.find(&key(2)).map(|entry| (entry.size, entry.offset)), Some((20, 0)));
    }

    #[test]
    fn a_group_names_the_archive_of_each_object() {
        let first = fixtures::archive(&[(key(1), 10, 0), (key(2), 20, 10)]);
        let second = fixtures::archive(&[(key(3), 30, 5), (key(1), 10, 70)]);
        let built = ArchiveIndex::group(&[first, second]).unwrap();
        let group = ArchiveIndex::parse(built.bytes().to_vec(), &built.name()).unwrap();
        let place = |number| group.find(&key(number)).map(|e| (e.archive.unwrap(), e.offset));
        assert_eq!((place(1), place(2), place(3)), (Some((0, 0)), Some((0, 10)), Some((1, 5))));
        assert_eq!(group.len(), 3);
    }
}
