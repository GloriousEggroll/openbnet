// SPDX-License-Identifier: GPL-3.0-or-later
//! MPQ, the archives of the publisher's older games, as far as an installer
//! needs them: reading files that are stored or packed with zlib, and adding
//! files as they are. From the public description of the format ("The MoPaQ
//! File Format").

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

const MAGIC: &[u8; 4] = b"MPQ\x1a";
const HEADER: usize = 32;
/// What an archive may begin at a multiple of.
const STEP: u64 = 512;
const EXISTS: u32 = 0x8000_0000;
const SINGLE: u32 = 0x0100_0000;
const PACKED: u32 = 0x0000_0200;
/// Flags that are understood here. Among the others is encryption.
const KNOWN: u32 = EXISTS | SINGLE | PACKED;
const ZLIB: u8 = 2;
/// Of a hash entry that belongs to no file, now or ever.
const FREE: u32 = 0xffff_ffff;
const DELETED: u32 = 0xffff_fffe;
/// More entries than any of these games has.
const MOST: u32 = 1 << 20;
const CHUNK: usize = 1 << 20;

type Entry = [u32; 4];

fn broken(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("broken archive: {what}"))
}

/// The format's numbers: 256 for each of four hashes, and for encryption.
const fn numbers() -> [u32; 0x500] {
    let mut table = [0; 0x500];
    let mut seed = 0x0010_0001u32;
    let mut at = 0;
    while at < 0x100 {
        let mut kind = 0;
        while kind < 5 {
            seed = (seed * 125 + 3) % 0x2a_aaab;
            let high = (seed & 0xffff) << 16;
            seed = (seed * 125 + 3) % 0x2a_aaab;
            table[kind * 0x100 + at] = high | (seed & 0xffff);
            kind += 1;
        }
        at += 1;
    }
    table
}

static NUMBERS: [u32; 0x500] = numbers();

#[derive(Clone, Copy)]
enum Kind {
    Slot = 0,
    First = 1,
    Second = 2,
    Key = 3,
}

fn hash(name: &str, kind: Kind) -> u32 {
    let (mut one, mut two) = (0x7fed_7fedu32, 0xeeee_eeeeu32);
    for byte in name.bytes().map(|byte| byte.to_ascii_uppercase()) {
        let number = NUMBERS[kind as usize * 0x100 + usize::from(byte)];
        one = number ^ one.wrapping_add(two);
        two = u32::from(byte).wrapping_add(one).wrapping_add(two).wrapping_add(two << 5).wrapping_add(3);
    }
    one
}

/// Encrypts or decrypts the words of a table.
fn cipher(words: &mut [u32], mut key: u32, encrypt: bool) {
    let mut seed = 0xeeee_eeeeu32;
    for word in words {
        seed = seed.wrapping_add(NUMBERS[0x400 + (key & 0xff) as usize]);
        let next = *word ^ key.wrapping_add(seed);
        let plain = if encrypt { *word } else { next };
        *word = next;
        key = ((!key << 21).wrapping_add(0x1111_1111)) | (key >> 11);
        seed = plain.wrapping_add(seed).wrapping_add(seed << 5).wrapping_add(3);
    }
}

pub struct Archive {
    file: File,
    /// Where it begins in the file.
    start: u64,
    /// Of the header.
    version: u16,
    size: u64,
    sector: usize,
    hashes: Vec<Entry>,
    blocks: Vec<Entry>,
    /// Where the tables are, which end an archive.
    tables: u64,
}

impl Archive {
    pub fn open(path: &Path) -> io::Result<Archive> {
        Archive::read(File::open(path)?)
    }

    /// To add files to it.
    pub fn open_to_add(path: &Path) -> io::Result<Archive> {
        Archive::read(OpenOptions::new().read(true).write(true).open(path)?)
    }

    fn read(file: File) -> io::Result<Archive> {
        let length = file.metadata()?.len();
        let mut header = [0; HEADER];
        let mut start = 0;
        loop {
            if start > CHUNK as u64 || start + HEADER as u64 > length {
                return Err(broken("no header"));
            }
            file.read_exact_at(&mut header, start)?;
            if header.starts_with(MAGIC) {
                break;
            }
            start += STEP;
        }
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|byte| header[at + byte]));
        let (version, shift) = (word(12) as u16, word(12) >> 16);
        if version > 1 || shift > 12 {
            return Err(broken("unknown version"));
        }
        // The second version can be larger than 4 GB, which none of these is.
        if version == 1 {
            let mut large = [0; 12];
            file.read_exact_at(&mut large, start + HEADER as u64)?;
            if large != [0; 12] {
                return Err(broken("too large"));
            }
        }
        let table = |offset: u32, count: u32, name: &str| {
            if count > MOST {
                return Err(broken("too many files"));
            }
            let mut bytes = vec![0; count as usize * 16];
            file.read_exact_at(&mut bytes, start + u64::from(offset))?;
            let mut words: Vec<u32> = bytes
                .chunks_exact(4)
                .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
                .collect();
            cipher(&mut words, hash(name, Kind::Key), false);
            Ok(words.chunks_exact(4).map(|it| [it[0], it[1], it[2], it[3]]).collect::<Vec<Entry>>())
        };
        let hashes = table(word(16), word(24), HASHES)?;
        let blocks = table(word(20), word(28), BLOCKS)?;
        if !hashes.len().is_power_of_two() {
            return Err(broken("odd table"));
        }
        Ok(Archive {
            start,
            version,
            size: word(8).into(),
            sector: 512 << shift,
            hashes,
            blocks,
            tables: word(16).min(word(20)).into(),
            file,
        })
    }

    /// The places in the hash table where `name` may be, the likeliest first.
    fn slots(&self, name: &str) -> impl Iterator<Item = usize> + use<> {
        let mask = self.hashes.len() - 1;
        let first = hash(name, Kind::Slot) as usize;
        (0..=mask).map(move |step| (first + step) & mask)
    }

    fn find(&self, name: &str) -> Option<usize> {
        let wanted = [hash(name, Kind::First), hash(name, Kind::Second)];
        self.slots(name)
            .take_while(|slot| self.hashes[*slot][3] != FREE)
            .find(|slot| self.hashes[*slot][..2] == wanted && self.hashes[*slot][3] != DELETED)
    }

    /// The names that the archive lists.
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut list = Vec::new();
        self.copy("(listfile)", &mut list)?;
        let list = String::from_utf8_lossy(&list);
        Ok(list.split(['\r', '\n', ';']).filter(|name| !name.is_empty()).map(str::to_owned).collect())
    }

    /// Writes the file `name` to `out`, and returns its size.
    pub fn copy(&self, name: &str, out: &mut impl Write) -> io::Result<u64> {
        let missing = || io::Error::new(io::ErrorKind::NotFound, format!("{name} is not in the archive"));
        let slot = self.find(name).ok_or_else(missing)?;
        let block = self.blocks.get(self.hashes[slot][3] as usize).ok_or_else(|| broken("no block"))?;
        let [offset, packed, size, flags] = *block;
        if flags & EXISTS == 0 || flags & !KNOWN != 0 {
            return Err(broken("a file of another kind"));
        }
        let from = self.start + u64::from(offset);
        let size = size as usize;
        if flags & PACKED == 0 {
            let mut buffer = vec![0; CHUNK.min(size)];
            for at in (0..size).step_by(CHUNK) {
                let part = &mut buffer[..CHUNK.min(size - at)];
                self.file.read_exact_at(part, from + at as u64)?;
                out.write_all(part)?;
            }
            return Ok(size as u64);
        }
        if u64::from(packed) > self.size {
            return Err(broken("a file larger than it"));
        }
        let mut content = vec![0; packed as usize];
        self.file.read_exact_at(&mut content, from)?;
        if flags & SINGLE != 0 {
            unpack(&content, size, out)?;
            return Ok(size as u64);
        }
        // Where each sector begins comes first.
        let place = |index: usize| {
            let bytes = content.get(index * 4..index * 4 + 4).ok_or_else(|| broken("short table"))?;
            Ok::<_, io::Error>(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
        };
        for (index, at) in (0..size).step_by(self.sector).enumerate() {
            let part = content.get(place(index)?..place(index + 1)?).ok_or_else(|| broken("short file"))?;
            unpack(part, self.sector.min(size - at), out)?;
        }
        Ok(size as u64)
    }

    /// Adds files as they are, or puts them in the place of those of the
    /// same name.
    pub fn add<'a>(&mut self, files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> io::Result<()> {
        if self.version != 0 {
            return Err(broken("not one to add to"));
        }
        // Over the old tables, if nothing is behind them.
        let last = self.blocks.iter().filter(|block| block[3] & EXISTS != 0);
        let last = last.map(|block| u64::from(block[0]) + u64::from(block[1])).max().unwrap_or(0);
        let mut end = if last <= self.tables { self.tables } else { self.size };
        let offset = |at: u64| u32::try_from(at).map_err(|_| broken("too large"));
        for (name, content) in files {
            self.file.write_all_at(content, self.start + end)?;
            let size = offset(content.len() as u64)?;
            let block = [offset(end)?, size, size, EXISTS];
            end += u64::from(size);
            if let Some(slot) = self.find(name) {
                let index = self.hashes[slot][3] as usize;
                *self.blocks.get_mut(index).ok_or_else(|| broken("no block"))? = block;
                continue;
            }
            let free = self.slots(name).find(|slot| self.hashes[*slot][3] >= DELETED);
            let free = free.ok_or_else(|| broken("no room for another file"))?;
            self.hashes[free] =
                [hash(name, Kind::First), hash(name, Kind::Second), 0, self.blocks.len() as u32];
            self.blocks.push(block);
        }
        let mut header = [0; HEADER];
        self.file.read_exact_at(&mut header, self.start)?;
        let mut put = |at: usize, value: u32| header[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self.tables = end;
        for (table, name, at) in [(&self.hashes, HASHES, 16), (&self.blocks, BLOCKS, 20)] {
            let mut words: Vec<u32> = table.iter().flatten().copied().collect();
            cipher(&mut words, hash(name, Kind::Key), true);
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
            self.file.write_all_at(&bytes, self.start + end)?;
            put(at, offset(end)?);
            put(at + 8, table.len() as u32);
            end += bytes.len() as u64;
        }
        put(8, offset(end)?);
        self.size = end;
        self.file.write_all_at(&header, self.start)?;
        self.file.set_len(self.start + end)?;
        self.file.sync_data()
    }
}

const HASHES: &str = "(hash table)";
const BLOCKS: &str = "(block table)";

/// What is not smaller packed is stored as it is.
fn unpack(content: &[u8], size: usize, out: &mut impl Write) -> io::Result<()> {
    if content.len() >= size {
        return out.write_all(&content[..size]);
    }
    let Some((&ZLIB, packed)) = content.split_first() else {
        return Err(broken("a file packed in another way"));
    };
    let mut plain = Vec::with_capacity(size);
    flate2::read::ZlibDecoder::new(packed).take(size as u64 + 1).read_to_end(&mut plain)?;
    if plain.len() != size {
        return Err(broken("a file of another size"));
    }
    out.write_all(&plain)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A new archive with `files`, and room for eight.
    pub fn make(path: &Path, files: &[(&str, &[u8])]) {
        let mut header = Vec::new();
        header.extend(MAGIC);
        for word in [32, 32, 3 << 16, 32, 32, 0, 0] {
            header.extend(u32::to_le_bytes(word));
        }
        std::fs::write(path, header).unwrap();
        let file = OpenOptions::new().read(true).write(true).open(path).unwrap();
        let mut archive = Archive {
            file,
            start: 0,
            version: 0,
            size: 32,
            sector: 4096,
            hashes: vec![[FREE; 4]; 8],
            blocks: Vec::new(),
            tables: 32,
        };
        let names: String = files.iter().map(|file| format!("{}\r\n", file.0)).collect();
        archive.add(files.iter().copied().chain([("(listfile)", names.as_bytes())])).unwrap();
    }

    fn get(archive: &Archive, name: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        archive.copy(name, &mut out).ok().map(|_| out)
    }

    #[test]
    fn the_hashes_are_the_formats() {
        // From the description of the format.
        assert_eq!(hash(HASHES, Kind::Key), 0xc3af_3770);
        assert_eq!(hash(BLOCKS, Kind::Key), 0xec83_b3a3);
        assert_eq!(hash("arr\\units.dat", Kind::Slot), 0xf4e6_c69d);
    }

    #[test]
    fn files_are_added_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mpq");
        make(&path, &[("Common\\a.mpq", b"first"), ("b", b"")]);
        let mut archive = Archive::open_to_add(&path).unwrap();
        assert_eq!(archive.names().unwrap(), ["Common\\a.mpq", "b"]);
        archive.add([("c", &b"third"[..]), ("COMMON\\A.MPQ", b"longer than before")]).unwrap();
        for archive in [archive, Archive::open(&path).unwrap()] {
            assert_eq!(get(&archive, "common\\a.mpq").unwrap(), b"longer than before");
            assert_eq!(get(&archive, "b").unwrap(), b"");
            assert_eq!(get(&archive, "c").unwrap(), b"third");
            assert_eq!(get(&archive, "d"), None);
        }
        let mut full = Archive::open_to_add(&path).unwrap();
        let more: Vec<String> = (0..5).map(|number| format!("more {number}")).collect();
        assert!(full.add(more.iter().map(|name| (name.as_str(), &b"x"[..]))).is_err());
    }

    #[test]
    fn packed_files_are_unpacked() {
        let content = b"again and again and again and again and again".repeat(200);
        let pack = |part: &[u8]| {
            let mut packer = flate2::write::ZlibEncoder::new(vec![ZLIB], flate2::Compression::best());
            packer.write_all(part).unwrap();
            packer.finish().unwrap()
        };
        let sectors: Vec<Vec<u8>> = content.chunks(4096).map(pack).collect();
        let mut at = 4 * (sectors.len() as u32 + 1);
        let mut parted = at.to_le_bytes().to_vec();
        for sector in &sectors {
            at += sector.len() as u32;
            parted.extend(at.to_le_bytes());
        }
        parted.extend(sectors.concat());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mpq");
        make(&path, &[("single", &pack(&content)), ("parted", &parted)]);
        let mut archive = Archive::open(&path).unwrap();
        for (block, flags) in [(0, PACKED | SINGLE), (1, PACKED)] {
            archive.blocks[block][2] = content.len() as u32;
            archive.blocks[block][3] |= flags;
        }
        assert_eq!(get(&archive, "single").unwrap(), content);
        assert_eq!(get(&archive, "parted").unwrap(), content);
        archive.blocks[0][2] += 1;
        assert_eq!(get(&archive, "single"), None);
        archive.blocks[1][3] |= 0x0001_0000;
        assert_eq!(get(&archive, "parted"), None, "encrypted");
    }

    #[test]
    fn what_is_not_an_archive_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mpq");
        make(&path, &[("a", b"content")]);
        let whole = std::fs::read(&path).unwrap();
        for end in 0..whole.len() {
            std::fs::write(&path, &whole[..end]).unwrap();
            assert!(Archive::open(&path).is_err());
        }
    }
}
