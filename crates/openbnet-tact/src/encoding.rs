// SPDX-License-Identifier: GPL-3.0-or-later
//! The encoding table: content key → encoding key(s) and decoded size.
//!
//! Layout of the decoded file (integers big-endian):
//!
//! ```text
//! "EN" u8 version(1) u8 ckey_size u8 ekey_size
//! u16 ce_page_kib u16 spec_page_kib u32 ce_page_count u32 spec_page_count
//! u8 flags(0) u32 espec_block_size
//! espec block (NUL-terminated encoding-spec strings)
//! ce page index: ce_page_count × { first ckey, md5 of page }
//! ce pages: ce_page_count × ce_page_kib KiB, each a run of
//!     { u8 key_count, u40 decoded size, ckey, key_count × ekey }
//!     ended by a zero key_count or the end of the page
//! ekey-spec page index and pages (stepped over)
//! the encoding table's own espec string
//! ```
//!
//! Every page's MD5 is checked against the index, the first key of each
//! page against its index entry, and keys must be ascending so lookups can
//! binary-search.

use crate::key::Key;
use crate::reader::Reader;
use crate::{Error, Result};

const WHAT: &str = "encoding table";

#[derive(Debug, Clone, Copy)]
struct Record {
    content_key: Key,
    size: u64,
    first_ekey: usize,
    ekey_count: u8,
}

#[derive(Debug, Clone)]
pub struct EncodingTable {
    records: Vec<Record>,
    ekeys: Vec<Key>,
}

/// One content key and what it is stored as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodingEntry<'a> {
    pub content_key: Key,
    /// Decoded size of the file.
    pub size: u64,
    /// Encoding keys the file is available under; never empty.
    pub encoding_keys: &'a [Key],
}

impl EncodingTable {
    pub fn parse(data: &[u8]) -> Result<EncodingTable> {
        let mut reader = Reader::new(data, WHAT);
        if reader.take(2)? != b"EN" {
            return Err(Error::format(WHAT, "bad magic"));
        }
        let version = reader.u8()?;
        if version != 1 {
            return Err(Error::unsupported("encoding table version", version.to_string()));
        }
        let ckey_size = reader.u8()?;
        let ekey_size = reader.u8()?;
        if ckey_size != 16 || ekey_size != 16 {
            return Err(Error::unsupported(
                "encoding table key size",
                format!("content {ckey_size}, encoding {ekey_size} (only 16 is supported)"),
            ));
        }
        let ce_page_size = usize::from(reader.u16()?) * 1024;
        let spec_page_size = usize::from(reader.u16()?) * 1024;
        let ce_page_count = reader.u32()? as usize;
        let spec_page_count = reader.u32()? as usize;
        let flags = reader.u8()?;
        if flags != 0 {
            return Err(Error::unsupported("encoding table flags", format!("0x{flags:02x}")));
        }
        let espec_size = reader.u32()? as usize;
        if ce_page_size == 0 && ce_page_count > 0 {
            return Err(Error::format(WHAT, "zero page size"));
        }

        reader.take(espec_size)?;

        // Taking the whole index first proves it is present before anything
        // is allocated from the page count.
        let index_len = ce_page_count
            .checked_mul(32)
            .ok_or_else(|| Error::format(WHAT, "page count overflows"))?;
        let mut index = Reader::new(reader.take(index_len)?, WHAT);
        let pages_len = ce_page_count
            .checked_mul(ce_page_size)
            .ok_or_else(|| Error::format(WHAT, "page table size overflows"))?;
        if pages_len > reader.remaining() {
            return Err(Error::format(WHAT, "truncated content-key pages"));
        }

        let mut records: Vec<Record> = Vec::new();
        let mut ekeys: Vec<Key> = Vec::new();
        for page_number in 0..ce_page_count {
            let first_key = index.key()?;
            let checksum = index.key()?;
            let page = reader.take(ce_page_size)?;
            checksum.verify(format!("encoding table page {page_number}"), page)?;

            let mut entries = Reader::new(page, WHAT);
            let mut first_in_page = true;
            while entries.remaining() > 0 {
                let key_count = entries.u8()?;
                if key_count == 0 {
                    break; // Padding to the end of the page.
                }
                let size = entries.be::<5>()?;
                let content_key = entries.key()?;
                if first_in_page && content_key != first_key {
                    return Err(Error::format(
                        WHAT,
                        format!("page {page_number} starts with {content_key}, index says {first_key}"),
                    ));
                }
                first_in_page = false;
                if records
                    .last()
                    .is_some_and(|last| last.content_key >= content_key)
                {
                    return Err(Error::format(WHAT, "content keys are not in ascending order"));
                }
                let first_ekey = ekeys.len();
                for _ in 0..key_count {
                    ekeys.push(entries.key()?);
                }
                records.push(Record {
                    content_key,
                    size,
                    first_ekey,
                    ekey_count: key_count,
                });
            }
        }

        // Step over the encoding-key → spec table, proving it is complete.
        let spec_len = spec_page_count
            .checked_mul(32)
            .and_then(|index| {
                spec_page_count
                    .checked_mul(spec_page_size)
                    .and_then(|pages| pages.checked_add(index))
            })
            .ok_or_else(|| Error::format(WHAT, "spec table size overflows"))?;
        reader.take(spec_len)?;
        // What remains is the table's own encoding spec, not needed here.

        Ok(EncodingTable { records, ekeys })
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn lookup(&self, content_key: &Key) -> Option<EncodingEntry<'_>> {
        let index = self
            .records
            .binary_search_by(|record| record.content_key.cmp(content_key))
            .ok()?;
        Some(self.entry(&self.records[index]))
    }

    /// All entries, in ascending content-key order.
    pub fn entries(&self) -> impl Iterator<Item = EncodingEntry<'_>> {
        self.records.iter().map(|record| self.entry(record))
    }

    fn entry(&self, record: &Record) -> EncodingEntry<'_> {
        let end = record.first_ekey + usize::from(record.ekey_count);
        EncodingEntry {
            content_key: record.content_key,
            size: record.size,
            encoding_keys: &self.ekeys[record.first_ekey..end],
        }
    }
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures {
    use crate::key::Key;

    /// An encoding table with 1 KiB pages holding `entries` (sorted here),
    /// given as (content key, decoded size, encoding keys), and one empty
    /// spec page.
    pub fn table(entries: &[(Key, u64, Vec<Key>)]) -> Vec<u8> {
        const PAGE: usize = 1024;
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|(key, _, _)| *key);

        let mut pages: Vec<(Key, Vec<u8>)> = Vec::new();
        for (ckey, size, ekeys) in &sorted {
            let mut entry = vec![ekeys.len() as u8];
            entry.extend_from_slice(&size.to_be_bytes()[3..]);
            entry.extend_from_slice(&ckey.0);
            for ekey in ekeys {
                entry.extend_from_slice(&ekey.0);
            }
            match pages.last_mut() {
                Some((_, page)) if page.len() + entry.len() <= PAGE => page.extend(entry),
                _ => pages.push((*ckey, entry)),
            }
        }

        let espec = b"z\0n\0";
        let mut out = b"EN".to_vec();
        out.extend_from_slice(&[1, 16, 16]);
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&(pages.len() as u32).to_be_bytes());
        out.extend_from_slice(&1u32.to_be_bytes());
        out.push(0);
        out.extend_from_slice(&(espec.len() as u32).to_be_bytes());
        out.extend_from_slice(espec);
        for page in &mut pages {
            page.1.resize(PAGE, 0);
        }
        for (first, page) in &pages {
            out.extend_from_slice(&first.0);
            out.extend_from_slice(&Key::md5(page).0);
        }
        for (_, page) in &pages {
            out.extend_from_slice(page);
        }
        // Spec index entry and its (empty) page.
        out.extend_from_slice(&[0; 32]);
        out.extend_from_slice(&[0; PAGE]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::table;
    use super::*;

    fn key(n: u32) -> Key {
        Key::md5(&n.to_be_bytes())
    }

    /// 40 entries: more than fit in one 1 KiB page.
    fn entries() -> Vec<(Key, u64, Vec<Key>)> {
        (0..40u32)
            .map(|n| {
                let ekeys = if n == 7 { vec![key(1000 + n), key(2000 + n)] } else { vec![key(1000 + n)] };
                (key(n), u64::from(n) * 1_000_000_007, ekeys)
            })
            .collect()
    }

    #[test]
    fn parses_pages_and_looks_up() {
        let data = table(&entries());
        assert_eq!(u32::from_be_bytes(data[9..13].try_into().unwrap()), 2, "two pages");
        let table = EncodingTable::parse(&data).unwrap();
        assert_eq!(table.len(), 40);
        for (ckey, size, ekeys) in entries() {
            let entry = table.lookup(&ckey).unwrap();
            assert_eq!(entry.size, size);
            assert_eq!(entry.encoding_keys, ekeys.as_slice());
        }
        // 40-bit sizes survive.
        assert_eq!(table.lookup(&key(39)).unwrap().size, 39_000_000_273);
        assert!(table.lookup(&key(99)).is_none());
        assert!(table.entries().zip(table.entries().skip(1)).all(|(a, b)| a.content_key < b.content_key));
    }

    #[test]
    fn rejects_bad_magic_and_version() {
        let mut data = table(&entries());
        data[0] = b'X';
        assert!(matches!(EncodingTable::parse(&data), Err(Error::Format { .. })));
        let mut data = table(&entries());
        data[2] = 2;
        assert!(matches!(EncodingTable::parse(&data), Err(Error::Unsupported { .. })));
    }

    #[test]
    fn every_strict_prefix_is_an_error() {
        let data = table(&entries());
        for len in 0..data.len() {
            assert!(EncodingTable::parse(&data[..len]).is_err(), "prefix of {len} bytes");
        }
    }

    #[test]
    fn rejects_page_checksum_mismatch() {
        let mut data = table(&entries());
        // Header 22 + espec 4 + index 64, then the first page.
        data[22 + 4 + 64 + 10] ^= 1;
        let error = EncodingTable::parse(&data).unwrap_err();
        assert!(matches!(error, Error::Integrity { .. }), "{error}");
    }

    #[test]
    fn rejects_counts_that_overflow_or_exceed_the_data() {
        let mut data = table(&entries());
        data[9..13].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(EncodingTable::parse(&data).is_err());

        let mut data = table(&entries());
        data[13..17].copy_from_slice(&u32::MAX.to_be_bytes());
        data[7..9].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(EncodingTable::parse(&data).is_err());

        let mut data = table(&entries());
        data[18..22].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(EncodingTable::parse(&data).is_err());
    }

    #[test]
    fn rejects_entry_crossing_the_page_end() {
        // One page whose single entry claims 255 encoding keys.
        let mut page = vec![255u8, 0, 0, 0, 0, 1];
        page.extend_from_slice(&key(1).0);
        page.resize(1024, 0xAA);
        let mut data = b"EN\x01\x10\x10\x00\x01\x00\x01\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00".to_vec();
        data.extend_from_slice(&key(1).0);
        data.extend_from_slice(&Key::md5(&page).0);
        data.extend_from_slice(&page);
        assert!(matches!(EncodingTable::parse(&data), Err(Error::Format { .. })));
    }
}
