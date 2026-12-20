// SPDX-License-Identifier: GPL-3.0-or-later
//! The local storage of an installed game: the folder `Data/data`.
//!
//! Objects are kept as they are on the CDN, in BLTE form, one after another
//! in files of up to 1 GiB, `data.000` to `data.1022`. Sixteen index files
//! say where each is. An index is named after its bucket and a version that
//! grows with every change, `0a00000003.idx`; the highest version counts.
//!
//! The layout was worked out from public documentation and by reading
//! storages the official client made.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::blte;
use crate::jenkins;
use crate::{Error, Key, Result};

/// The part of an encoding key the indexes keep.
pub type ShortKey = [u8; SHORT];

const SHORT: usize = 9;
const BUCKETS: usize = 16;
/// Short key, position (5 bytes, big-endian), size (4 bytes, little-endian).
const ENTRY: usize = 18;
/// What precedes every object in a data file.
const HEADER: usize = 30;
/// Every data file starts with one header without an object for each bucket.
/// The smallest piece worth giving back to the disk.
const HOLE: u64 = 1 << 20;
const PREFIX: u32 = (BUCKETS * HEADER) as u32;
/// Of a data file. Positions have 30 bits for the offset in one.
const ARCHIVE_SIZE: u32 = 1 << 30;
/// The highest count of data files, as the indexes declare it.
const ARCHIVES: u16 = 1023;

const INDEX_VERSION: u16 = 7;
const INDEX_HEADER: usize = 16;
/// Offset of the block with the entries: two guarded headers precede it.
const INDEX_ENTRIES: usize = 40;
/// Room for later additions, which has to be after the entries, from the next
/// page on, and the granularity of the file size. With less room, games and
/// the official client take the whole storage for damaged.
const INDEX_ROOM: usize = 0x7800;
const INDEX_PAGE: usize = 0x1000;
const INDEX_STEP: usize = 0x10000;

const SHMEM: &str = "shmem";
const INDEX: &str = "index of the local storage";

const HEADER_SEED: u32 = 0x3D6B_E971;
/// Masks the position in an entry header's second checksum.
const POSITION_MASKS: [u32; 16] = [
    0x0493_96B8, 0x72A8_2A9B, 0xEE62_6CCA, 0x9917_754F, 0x15DE_40B1, 0xF5A8_A9B6, 0x421E_AC7E,
    0xA9D5_5C9A, 0x317F_D40C, 0x04FA_F80D, 0x3D6B_E971, 0x5293_3CFD, 0x27F6_4B7D, 0xC6F5_C11B,
    0xD575_7E3A, 0x6C38_8745,
];

const VERIFY_THREADS: usize = 8;

/// An entry as the index files have it, so five million take 90 MB.
type Entry = [u8; ENTRY];

/// A piece of a data file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Extent {
    archive: u16,
    offset: u32,
    size: u32,
}

impl Extent {
    fn end(&self) -> u64 {
        u64::from(self.offset) + u64::from(self.size)
    }
}

fn entry(key: &ShortKey, at: Extent) -> Entry {
    let position = (u64::from(at.archive) << 30) | u64::from(at.offset);
    let mut entry = [0; ENTRY];
    entry[..SHORT].copy_from_slice(key);
    entry[SHORT..14].copy_from_slice(&position.to_be_bytes()[3..]);
    entry[14..].copy_from_slice(&at.size.to_le_bytes());
    entry
}

fn key_of(entry: &Entry) -> ShortKey {
    let mut key = [0; SHORT];
    key.copy_from_slice(&entry[..SHORT]);
    key
}

fn extent_of(entry: &Entry) -> Extent {
    let mut position = [0; 8];
    position[3..].copy_from_slice(&entry[SHORT..14]);
    let position = u64::from_be_bytes(position);
    Extent {
        archive: (position >> 30) as u16,
        offset: (position & u64::from(ARCHIVE_SIZE - 1)) as u32,
        size: u32::from_le_bytes([entry[14], entry[15], entry[16], entry[17]]),
    }
}

/// One of the headers without an object at the start of a data file.
fn is_prefix(at: Extent) -> bool {
    at.offset < PREFIX
}

fn short(key: &Key) -> ShortKey {
    let mut short = [0; SHORT];
    short.copy_from_slice(&key.0[..SHORT]);
    short
}

fn bucket_of(key: &ShortKey) -> usize {
    let folded = key.iter().fold(0, |all, byte| all ^ byte);
    usize::from((folded & 0xF) ^ (folded >> 4))
}

/// The key of a data file's header for `bucket`. These headers are listed in
/// the bucket after the one their key would belong to.
fn prefix_key(id: &[u8; 13], archive: u16, bucket: usize) -> Key {
    let mut key = [0; 16];
    let number = archive.to_le_bytes();
    key[1..3].copy_from_slice(&number);
    key[3..].copy_from_slice(id);
    for low in 0..16 {
        key[0] = low;
        if (bucket_of(&short(&Key(key))) + 1) % BUCKETS == bucket {
            break;
        }
    }
    Key(key)
}

fn object_header(key: &Key, at: Extent, flags: u16) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    for (to, from) in header.iter_mut().zip(key.0.iter().rev()) {
        *to = *from;
    }
    header[16..20].copy_from_slice(&at.size.to_le_bytes());
    header[20..22].copy_from_slice(&flags.to_le_bytes());
    let first = jenkins::hash(&header[..22], HEADER_SEED);
    header[22..26].copy_from_slice(&first.to_le_bytes());
    let second = position_checksum(&header, at);
    header[26..].copy_from_slice(&second);
    header
}

/// Ties the first 26 bytes of a header to its place.
fn position_checksum(header: &[u8; HEADER], at: Extent) -> [u8; 4] {
    // Only the low 32 bits of the position count.
    let position = (u32::from(at.archive) << 30) | at.offset;
    let end = position.wrapping_add(HEADER as u32);
    let mask = (POSITION_MASKS[(end & 0xF) as usize] ^ end).to_le_bytes();
    let start = (position & 3) as usize;
    let mut folded = [0; 4];
    for (index, byte) in header[..26].iter().enumerate() {
        folded[(start + index) & 3] ^= byte;
    }
    std::array::from_fn(|index| {
        let slot = (start + 26 + index) & 3;
        folded[slot] ^ mask[slot]
    })
}

/// The key in an object's header, if the header is intact and the one of
/// `key` at this place. The official client often writes the short key only,
/// with zeros for the rest.
fn check_header(header: &[u8; HEADER], key: &ShortKey, at: Extent) -> Option<Key> {
    let mut full = [0; 16];
    for (to, from) in full.iter_mut().zip(header[..16].iter().rev()) {
        *to = *from;
    }
    let first = jenkins::hash(&header[..22], HEADER_SEED).to_le_bytes();
    let intact = full[..SHORT] == key[..]
        && header[16..20] == at.size.to_le_bytes()
        && header[22..26] == first
        && header[26..] == position_checksum(header, at);
    intact.then_some(Key(full))
}

/// Checks the name and every chunk, without decoding.
fn check_object(blte: &[u8], key: &ShortKey) -> Result<()> {
    let actual = blte::encoding_key(blte)?;
    if short(&actual) != *key {
        return Err(Error::Integrity {
            what: "object in the local storage".to_owned(),
            expected: hex::encode(key),
            actual: actual.to_hex(),
        });
    }
    let header = blte::parse_header(blte)?;
    let mut rest = &blte[header.header_size as usize..];
    for (index, chunk) in header.chunks.iter().flatten().enumerate() {
        // parse_header proved that the chunks exactly tile the rest.
        let (bytes, next) = rest.split_at(chunk.encoded_size as usize);
        chunk.checksum.verify(format!("BLTE chunk {index}"), bytes)?;
        rest = next;
    }
    Ok(())
}

/// How big an index file is whose entries end at `end`.
fn index_size(end: usize) -> usize {
    (end.next_multiple_of(INDEX_PAGE) + INDEX_ROOM).next_multiple_of(INDEX_STEP)
}

/// The content of an index file.
fn index_bytes(bucket: usize, entries: &[Entry]) -> Vec<u8> {
    let end = INDEX_ENTRIES + entries.len() * ENTRY;
    let mut out = vec![0; index_size(end)];
    out[..4].copy_from_slice(&(INDEX_HEADER as u32).to_le_bytes());
    out[8..10].copy_from_slice(&INDEX_VERSION.to_le_bytes());
    out[10] = bucket as u8;
    // Widths of size, position and key, and the bits of an offset.
    out[12..16].copy_from_slice(&[4, 5, SHORT as u8, 30]);
    let capacity = u64::from(ARCHIVES) * u64::from(ARCHIVE_SIZE);
    out[16..24].copy_from_slice(&capacity.to_le_bytes());
    let guard = jenkins::hash(&out[8..8 + INDEX_HEADER], 0);
    out[4..8].copy_from_slice(&guard.to_le_bytes());

    out[32..36].copy_from_slice(&((entries.len() * ENTRY) as u32).to_le_bytes());
    out[36..40].copy_from_slice(&entries_hash(entries).to_le_bytes());
    for (to, from) in out[INDEX_ENTRIES..end].chunks_exact_mut(ENTRY).zip(entries) {
        to.copy_from_slice(from);
    }
    out
}

fn entries_hash(entries: &[Entry]) -> u32 {
    let next = |(a, b), entry: &Entry| jenkins::hash2(entry, a, b);
    entries.iter().fold((0, 0), next).0
}

/// The entries of an index file, or what is wrong with it.
fn parse_index(bytes: &[u8], bucket: usize) -> std::result::Result<Vec<Entry>, &'static str> {
    if bytes.len() < INDEX_ENTRIES {
        return Err("it is too short");
    }
    let word = |at: usize| {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let header = &bytes[8..8 + INDEX_HEADER];
    if word(0) != INDEX_HEADER as u32 || word(4) != jenkins::hash(header, 0) {
        return Err("its header is damaged");
    }
    let version = u16::from_le_bytes([header[0], header[1]]);
    if version != INDEX_VERSION || header[4..8] != [4, 5, SHORT as u8, 30] {
        return Err("it has another format");
    }
    if usize::from(header[2]) != bucket {
        return Err("it belongs to another bucket");
    }
    let size = word(32) as usize;
    let block = bytes[INDEX_ENTRIES..].get(..size).ok_or("it is cut off")?;
    let (entries, rest) = block.as_chunks::<ENTRY>();
    if !rest.is_empty() || word(36) != entries_hash(entries) {
        return Err("its entries are damaged");
    }
    let is_same = |a: &Entry, b: &Entry| a[..SHORT] == b[..SHORT];
    if !entries.is_sorted_by(|a, b| a[..SHORT] <= b[..SHORT]) {
        return Err("its entries are not in order");
    }
    // An object that the official client is still downloading is there twice:
    // with its size, and with how much of it has arrived.
    Ok(entries.chunk_by(is_same).filter(|same| same.len() == 1).flatten().copied().collect())
}

/// Free pieces of the data files.
#[derive(Default)]
struct Space {
    /// Offset to size, so that neighbours can be joined.
    by_place: BTreeMap<(u16, u32), u32>,
    by_size: BTreeSet<(u32, u16, u32)>,
}

impl Space {
    fn add(&mut self, mut free: Extent) {
        if free.size == 0 {
            return;
        }
        let place = (free.archive, free.offset);
        if let Some((&(archive, offset), &size)) = self.by_place.range(..place).next_back()
            && archive == free.archive
            && offset + size == free.offset
        {
            self.remove(Extent { archive, offset, size });
            free = Extent { archive, offset, size: size + free.size };
        }
        let after = (free.archive, free.offset + free.size);
        if let Some(&size) = self.by_place.get(&after) {
            self.remove(Extent { archive: after.0, offset: after.1, size });
            free.size += size;
        }
        self.by_place.insert((free.archive, free.offset), free.size);
        self.by_size.insert((free.size, free.archive, free.offset));
    }

    fn remove(&mut self, free: Extent) {
        self.by_place.remove(&(free.archive, free.offset));
        self.by_size.remove(&(free.size, free.archive, free.offset));
    }

    /// The smallest piece that will do; the rest of it stays free.
    fn take(&mut self, size: u32) -> Option<Extent> {
        let &(found, archive, offset) = self.by_size.range((size, 0, 0)..).next()?;
        self.remove(Extent { archive, offset, size: found });
        self.add(Extent { archive, offset: offset + size, size: found - size });
        Some(Extent { archive, offset, size })
    }

    /// This very piece, if all of it is free.
    fn take_at(&mut self, at: Extent) -> bool {
        let found = self.by_place.range(..=(at.archive, at.offset)).next_back();
        let Some((&(archive, offset), &size)) = found else { return false };
        let free = Extent { archive, offset, size };
        if at.size == 0 || archive != at.archive || at.end() > free.end() {
            return false;
        }
        self.remove(free);
        let after = at.offset + at.size;
        self.add(Extent { archive, offset, size: at.offset - offset });
        self.add(Extent { archive, offset: after, size: offset + size - after });
        true
    }

    fn forget(&mut self, archive: u16) {
        let place = (archive, 0)..(archive + 1, 0);
        let pieces: Vec<_> = self.by_place.range(place).map(|(at, size)| (*at, *size)).collect();
        for ((archive, offset), size) in pieces {
            self.remove(Extent { archive, offset, size });
        }
    }
}

#[derive(Default)]
struct Bucket {
    /// Of the index file; 0 when there is none.
    version: u32,
    /// Sorted by key.
    entries: Arc<Vec<Entry>>,
    /// Added since `entries` was put together. These come first.
    fresh: BTreeMap<ShortKey, Extent>,
    /// The index file does not say the same.
    is_changed: bool,
}

impl Bucket {
    fn find(&self, key: &ShortKey) -> Option<Extent> {
        if let Some(at) = self.fresh.get(key) {
            return Some(*at);
        }
        let found = self.entries.binary_search_by(|entry| entry[..SHORT].cmp(&key[..]));
        found.ok().map(|index| extent_of(&self.entries[index]))
    }

    fn insert(&mut self, key: ShortKey, at: Extent) {
        self.fresh.insert(key, at);
        self.is_changed = true;
    }

    /// Moves `fresh` to `entries`.
    fn merge(&mut self) {
        if self.fresh.is_empty() {
            return;
        }
        let mut merged = Vec::with_capacity(self.entries.len() + self.fresh.len());
        let mut fresh = std::mem::take(&mut self.fresh).into_iter().peekable();
        for old in self.entries.iter() {
            while let Some((key, at)) = fresh.next_if(|(key, _)| key[..] < old[..SHORT]) {
                merged.push(entry(&key, at));
            }
            match fresh.next_if(|(key, _)| key[..] == old[..SHORT]) {
                Some((key, at)) => merged.push(entry(&key, at)),
                None => merged.push(*old),
            }
        }
        merged.extend(fresh.map(|(key, at)| entry(&key, at)));
        self.entries = Arc::new(merged);
    }
}

struct State {
    buckets: [Bucket; BUCKETS],
    archives: BTreeSet<u16>,
    space: Space,
    /// Space of entries that index files still name. Free after a flush.
    released: Vec<Extent>,
    /// Data files without objects, to be deleted by a flush.
    doomed: BTreeSet<u16>,
    /// Data files with writes the disk may not have.
    unsynced: BTreeSet<u16>,
    /// How many objects are being written to a data file.
    writing: BTreeMap<u16, usize>,
    /// The same part of all keys in the data files' prefixes.
    id: [u8; 13],
    used: u64,
}

impl State {
    /// One object less is being written there.
    fn written(&mut self, at: Extent) {
        if let Some(count) = self.writing.get_mut(&at.archive) {
            *count -= 1;
            if *count == 0 {
                self.writing.remove(&at.archive);
            }
        }
    }

    /// Enters the object at `at`, in place of an earlier copy.
    fn add(&mut self, key: &Key, at: Extent) {
        let key = short(key);
        let bucket = bucket_of(&key);
        if let Some(old) = self.buckets[bucket].find(&key) {
            self.used -= u64::from(old.size);
            self.released.push(old);
        }
        self.buckets[bucket].insert(key, at);
        self.used += u64::from(at.size);
        self.unsynced.insert(at.archive);
    }
}

/// An open storage. One program at a time may have it.
///
/// What [`Store::write`] adds is found at once, but is lost when the program
/// ends without a [`Store::flush`].
pub struct Store {
    dir: PathBuf,
    state: Mutex<State>,
    /// Held during a flush.
    flushing: Mutex<()>,
    /// The locked folder. Closing it ends the lock.
    _lock: File,
}

impl Store {
    /// Opens the storage in `dir`, or prepares a new one. Nothing that exists
    /// is changed before the first write.
    ///
    /// Fails with [`Error::DamagedIndex`] for an index file that cannot be
    /// used. Without that file the storage opens, and lacks its objects.
    pub fn open(dir: &Path) -> Result<Store> {
        let failed = |source| storage(dir, source);
        fs::create_dir_all(dir).map_err(failed)?;
        let lock = File::open(dir).map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Error::StorageBusy(dir.to_owned())),
            Err(TryLockError::Error(source)) => return Err(failed(source)),
        }

        let mut sizes = BTreeMap::new();
        let mut versions = [0; BUCKETS];
        for file in fs::read_dir(dir).map_err(failed)? {
            let file = file.map_err(failed)?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if let Some((bucket, version)) = index_name(&name) {
                versions[bucket] = version.max(versions[bucket]);
            } else if let Some(archive) = archive_name(&name) {
                sizes.insert(archive, file.metadata().map_err(failed)?.len());
            }
        }
        let mut state = load(dir, versions, &sizes)?;
        state.id = find_id(dir, &state).unwrap_or_else(|| new_id(dir));
        Ok(Store {
            dir: dir.to_owned(),
            state: Mutex::new(state),
            flushing: Mutex::default(),
            _lock: lock,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn contains(&self, key: &Key) -> bool {
        self.size_of(key).is_some()
    }

    /// The size of the stored object, in its BLTE form.
    pub fn size_of(&self, key: &Key) -> Option<u32> {
        let at = self.find(key)?;
        Some(at.size.saturating_sub(HEADER as u32))
    }

    fn find(&self, key: &Key) -> Option<Extent> {
        let key = short(key);
        let at = self.state().buckets[bucket_of(&key)].find(&key)?;
        (!is_prefix(at)).then_some(at)
    }

    /// Bytes the stored objects take.
    pub fn used_bytes(&self) -> u64 {
        self.state().used
    }

    /// The object in its BLTE form, checked.
    pub fn read(&self, key: &Key) -> Result<Vec<u8>> {
        let at = self.find(key).ok_or_else(|| Error::NotStored(key.to_hex()))?;
        let blte = read_object(&self.dir, &short(key), at)?;
        blte::verify_encoding_key(&blte, key)?;
        Ok(blte)
    }

    /// Stores an object, in place of an earlier copy.
    pub fn write(&self, key: &Key, blte: &[u8]) -> Result<()> {
        blte::verify_encoding_key(blte, key)?;
        let size = (blte.len() as u64) + HEADER as u64;
        let limit = u64::from(ARCHIVE_SIZE - PREFIX);
        if size > limit {
            return Err(Error::TooLarge { what: "object for the local storage", size, limit });
        }
        let at = self.reserve(size as u32)?;
        let mut bytes = Vec::with_capacity(size as usize);
        bytes.extend_from_slice(&object_header(key, at, 0));
        bytes.extend_from_slice(blte);
        let written = write_at(&self.dir, at, &bytes);

        let mut state = self.state();
        state.written(at);
        if let Err(error) = written {
            state.space.add(at);
            return Err(error);
        }
        state.add(key, at);
        Ok(())
    }

    /// Makes room for an object of `size` bytes in its BLTE form that is to be
    /// written in parts, which the caller checks. It is in the storage after
    /// [`Store::finish`]; without that its room is free again in the next run.
    ///
    /// `earlier` is the [`Begun::spot`] of a run that did not finish it. The
    /// answer says whether it is that again, with what was written then, if
    /// nothing else has used it since.
    pub fn begin(&self, key: &Key, size: u64, earlier: Option<(u16, u32)>) -> Result<(Begun, bool)> {
        let full = size.saturating_add(HEADER as u64);
        let limit = u64::from(ARCHIVE_SIZE - PREFIX);
        if full > limit {
            let what = "object for the local storage";
            return Err(Error::TooLarge { what, size: full, limit });
        }
        let full = full as u32;
        let again = earlier.map(|(archive, offset)| Extent { archive, offset, size: full }).filter(|at| {
            let mut state = self.state();
            let taken = state.space.take_at(*at);
            if taken {
                *state.writing.entry(at.archive).or_default() += 1;
            }
            taken
        });
        let at = match again {
            Some(at) => at,
            None => self.reserve(full)?,
        };
        let path = archive_path(&self.dir, at.archive);
        let file = OpenOptions::new().read(true).write(true).open(&path);
        let file = file.map_err(|source| storage(&path, source))?;
        Ok((Begun { key: *key, at, file, path }, again.is_some()))
    }

    /// Adds an object of which all parts are written.
    pub fn finish(&self, begun: &Begun) -> Result<()> {
        let header = object_header(&begun.key, begun.at, 0);
        let written = begun.file.write_all_at(&header, u64::from(begun.at.offset));
        written.map_err(|source| storage(&begun.path, source))?;
        let mut state = self.state();
        state.written(begun.at);
        state.add(&begun.key, begun.at);
        Ok(())
    }

    /// Space that no entry uses and no other write gets.
    fn reserve(&self, size: u32) -> Result<Extent> {
        let mut state = self.state();
        let at = match state.space.take(size) {
            Some(at) => at,
            None => {
                self.add_archive(&mut state)?;
                state.space.take(size).ok_or(Error::StorageFull)?
            }
        };
        *state.writing.entry(at.archive).or_default() += 1;
        Ok(at)
    }

    fn add_archive(&self, state: &mut State) -> Result<()> {
        let is_free = |n: &u16| !state.archives.contains(n) && !state.doomed.contains(n);
        let archive = (0..ARCHIVES).find(is_free).ok_or(Error::StorageFull)?;
        let mut prefix = Vec::with_capacity(PREFIX as usize);
        let mut entries = Vec::with_capacity(BUCKETS);
        for bucket in 0..BUCKETS {
            let offset = (bucket * HEADER) as u32;
            let at = Extent { archive, offset, size: HEADER as u32 };
            let key = prefix_key(&state.id, archive, bucket);
            prefix.extend_from_slice(&object_header(&key, at, 1));
            entries.push((short(&key), at));
        }
        let path = archive_path(&self.dir, archive);
        fs::write(&path, &prefix).map_err(|source| storage(&path, source))?;

        for (bucket, (key, at)) in state.buckets.iter_mut().zip(entries) {
            bucket.insert(key, at);
        }
        state.archives.insert(archive);
        state.unsynced.insert(archive);
        state.space.add(Extent { archive, offset: PREFIX, size: ARCHIVE_SIZE - PREFIX });
        Ok(())
    }

    /// Drops the objects that `keep` refuses, and returns how many bytes they
    /// took. The space is used again after the next [`Store::flush`], which
    /// also deletes data files left empty at the end of the list.
    pub fn retain(&self, keep: &dyn Fn(&ShortKey) -> bool) -> u64 {
        let mut guard = self.state();
        let state = &mut *guard;
        let mut dropped = 0;
        let mut occupied: BTreeSet<u16> = state.writing.keys().copied().collect();
        for bucket in &mut state.buckets {
            bucket.merge();
            let mut kept = Vec::with_capacity(bucket.entries.len());
            for entry in bucket.entries.iter() {
                let at = extent_of(entry);
                if is_prefix(at) {
                    kept.push(*entry);
                } else if keep(&key_of(entry)) {
                    occupied.insert(at.archive);
                    kept.push(*entry);
                } else {
                    dropped += u64::from(at.size);
                    state.released.push(at);
                }
            }
            if kept.len() != bucket.entries.len() {
                bucket.entries = Arc::new(kept);
                bucket.is_changed = true;
            }
        }
        state.used -= dropped;

        let mut empty = BTreeSet::new();
        while let Some(&last) = state.archives.last()
            && !occupied.contains(&last)
        {
            state.archives.remove(&last);
            state.space.forget(last);
            empty.insert(last);
        }
        if !empty.is_empty() {
            state.released.retain(|at| !empty.contains(&at.archive));
            for bucket in &mut state.buckets {
                let mut entries = bucket.entries.to_vec();
                entries.retain(|entry| !empty.contains(&extent_of(entry).archive));
                bucket.entries = Arc::new(entries);
                bucket.is_changed = true;
            }
            state.doomed.append(&mut empty);
        }
        dropped
    }

    /// Makes everything written so far permanent. Data reaches the disk
    /// before the index files that name it, and those are replaced whole, so
    /// an interruption at any point leaves a usable storage.
    ///
    /// Changed buckets are written completely, so this is not for after
    /// every object.
    pub fn flush(&self) -> Result<()> {
        let _turn = self.flushing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut work = Work::default();
        {
            let mut guard = self.state();
            let state = &mut *guard;
            // Also for buckets whose file is missing.
            let newest = state.buckets.iter().map(|b| b.version).max().unwrap_or_default();
            for (index, bucket) in state.buckets.iter_mut().enumerate() {
                if bucket.is_changed || bucket.version == 0 {
                    bucket.merge();
                    let from = if bucket.version == 0 { newest } else { bucket.version };
                    let version = from.checked_add(1).ok_or(Error::StorageFull)?;
                    work.indexes.push((index, version, Arc::clone(&bucket.entries)));
                    bucket.is_changed = false;
                }
            }
            work.unsynced = std::mem::take(&mut state.unsynced);
            work.released = std::mem::take(&mut state.released);
            work.doomed = state.doomed.clone();
        }
        let done = self.write_work(&work);
        if done.is_ok() {
            self.give_back(&work.released);
        }

        let mut state = self.state();
        match done {
            Ok(()) => {
                for (index, version, _) in work.indexes {
                    state.buckets[index].version = version;
                }
                for free in work.released {
                    // A `retain` in the meantime may have dropped the file.
                    if state.archives.contains(&free.archive) {
                        state.space.add(free);
                    }
                }
                for archive in work.doomed {
                    state.doomed.remove(&archive);
                }
                Ok(())
            }
            Err(error) => {
                for (index, ..) in work.indexes {
                    state.buckets[index].is_changed = true;
                }
                state.unsynced.extend(work.unsynced);
                state.released.extend(work.released);
                Err(error)
            }
        }
    }

    /// Lets the disk have the space that nothing names any more. It stays part
    /// of the data files, where new objects can go. Only larger pieces: many
    /// small holes would make the files slow. Not every disk can do this, and
    /// nothing depends on it.
    fn give_back(&self, released: &[Extent]) {
        use rustix::fs::{FallocateFlags, fallocate};
        let mut pieces: Vec<(u16, u64, u64)> = Vec::new();
        let mut sorted = released.to_vec();
        sorted.sort_unstable();
        for free in sorted {
            match pieces.last_mut() {
                Some((archive, _, end)) if *archive == free.archive && *end == u64::from(free.offset) => {
                    *end = free.end();
                }
                _ => pieces.push((free.archive, free.offset.into(), free.end())),
            }
        }
        for (archive, start, end) in pieces.into_iter().filter(|(_, start, end)| end - start >= HOLE) {
            let path = archive_path(&self.dir, archive);
            let Ok(file) = fs::OpenOptions::new().write(true).open(path) else { continue };
            let how = FallocateFlags::PUNCH_HOLE | FallocateFlags::KEEP_SIZE;
            if fallocate(&file, how, start, end - start).is_err() {
                return;
            }
        }
    }

    fn write_work(&self, work: &Work) -> Result<()> {
        for archive in work.unsynced.difference(&work.doomed) {
            let path = archive_path(&self.dir, *archive);
            let synced = File::open(&path).and_then(|file| file.sync_data());
            synced.map_err(|source| storage(&path, source))?;
        }
        if work.indexes.is_empty() {
            return Ok(());
        }
        for (bucket, version, entries) in &work.indexes {
            let path = self.dir.join(format!("{bucket:02x}{version:08x}.idx"));
            let temporary = path.with_extension("idx.tmp");
            let written = File::create(&temporary).and_then(|mut file| {
                io::Write::write_all(&mut file, &index_bytes(*bucket, entries))?;
                file.sync_all()?;
                fs::rename(&temporary, &path)
            });
            written.map_err(|source| storage(&path, source))?;
        }
        self.sync_dir()?;

        // It names the index files in use, which are the old ones.
        remove(&self.dir.join(SHMEM))?;
        let replaced = |name: &str| {
            let (bucket, version) = index_name(name)?;
            let is_old = |(index, new, _): &(usize, u32, _)| *index == bucket && version < *new;
            work.indexes.iter().any(is_old).then_some(())
        };
        for file in fs::read_dir(&self.dir).map_err(|source| storage(&self.dir, source))? {
            let file = file.map_err(|source| storage(&self.dir, source))?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if replaced(&name).is_some() || name.ends_with(".idx.tmp") {
                remove(&file.path())?;
            }
        }
        for archive in &work.doomed {
            remove(&archive_path(&self.dir, *archive))?;
        }
        self.sync_dir()
    }

    fn sync_dir(&self) -> Result<()> {
        let synced = File::open(&self.dir).and_then(|dir| dir.sync_all());
        synced.map_err(|source| storage(&self.dir, source))
    }

    /// Reads every object and returns the keys of the damaged ones; give
    /// them to [`Store::retain`] or write them again. `progress` gets the
    /// bytes checked and the bytes in all, and ends the check with `false`.
    pub fn verify(&self, progress: &mut dyn FnMut(u64, u64) -> bool) -> Vec<ShortKey> {
        let mut objects = Vec::new();
        for bucket in &mut self.state().buckets {
            bucket.merge();
            let listed = bucket.entries.iter().map(|entry| (extent_of(entry), key_of(entry)));
            objects.extend(listed.filter(|(at, _)| !is_prefix(*at)));
        }
        // In the order they have on the disk.
        objects.sort_unstable();
        let total = objects.iter().map(|(at, _)| u64::from(at.size)).sum();
        let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
        let threads = thread::available_parallelism().map_or(1, usize::from).min(VERIFY_THREADS);
        let mut damaged = Vec::new();
        thread::scope(|scope| {
            // Bounded, so that the workers stop soon after `progress` says so.
            let (send, results) = mpsc::sync_channel(64);
            for _ in 0..threads {
                let send = send.clone();
                let (objects, next, stop) = (&objects, &next, &stop);
                scope.spawn(move || {
                    while !stop.load(Ordering::Relaxed)
                        && let Some((at, key)) = objects.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        let is_intact = read_object(&self.dir, key, *at).is_ok();
                        if send.send((*key, at.size, is_intact)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(send);
            let mut done = 0;
            for (key, size, is_intact) in results {
                done += u64::from(size);
                if !is_intact {
                    damaged.push(key);
                }
                if !progress(done, total) {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
        damaged.sort_unstable();
        damaged
    }
}

/// What a flush has to bring to the disk.
#[derive(Default)]
struct Work {
    /// Bucket, new version and entries.
    indexes: Vec<(usize, u32, Arc<Vec<Entry>>)>,
    unsynced: BTreeSet<u16>,
    released: Vec<Extent>,
    doomed: BTreeSet<u16>,
}

/// Whether a running program has a file of this storage open, such as the
/// game. Sees the programs of the same user only, and cannot see one that
/// starts right after.
pub fn is_in_use(dir: &Path) -> bool {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    let ours: BTreeSet<(u64, u64)> = files
        .filter_map(|file| file.metadata().ok())
        .filter(|file| file.is_file())
        .map(|file| (file.dev(), file.ino()))
        .collect();
    let own = std::process::id().to_string();
    let mut processes = fs::read_dir("/proc").into_iter().flatten().flatten().filter(|process| {
        let name = process.file_name();
        let name = name.to_string_lossy();
        name.bytes().all(|b| b.is_ascii_digit()) && name != own
    });
    processes.any(|process| {
        let open = fs::read_dir(process.path().join("fd")).into_iter().flatten().flatten();
        // Through the link: programs in containers have other paths.
        open.filter_map(|fd| fs::metadata(fd.path()).ok())
            .any(|file| ours.contains(&(file.dev(), file.ino())))
    })
}

fn storage(path: &Path, source: io::Error) -> Error {
    Error::Storage { path: path.to_owned(), source }
}

/// `data.000`
fn archive_path(dir: &Path, archive: u16) -> PathBuf {
    dir.join(format!("data.{archive:03}"))
}

fn archive_name(name: &str) -> Option<u16> {
    let archive = name.strip_prefix("data.")?.parse().ok()?;
    (archive < ARCHIVES && name == format!("data.{archive:03}")).then_some(archive)
}

/// Bucket and version.
fn index_name(name: &str) -> Option<(usize, u32)> {
    let digits = name.strip_suffix(".idx")?;
    if digits.len() != 10 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bucket = usize::from_str_radix(&digits[..2], 16).ok()?;
    let version = u32::from_str_radix(&digits[2..], 16).ok()?;
    (bucket < BUCKETS).then_some((bucket, version))
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => Err(storage(path, source)),
        _ => Ok(()),
    }
}

fn write_at(dir: &Path, at: Extent, bytes: &[u8]) -> Result<()> {
    let path = archive_path(dir, at.archive);
    let file = OpenOptions::new().write(true).open(&path);
    let written = file.and_then(|file| file.write_all_at(bytes, u64::from(at.offset)));
    written.map_err(|source| storage(&path, source))
}

/// The object at `at` without its header, checked.
fn read_object(dir: &Path, key: &ShortKey, at: Extent) -> Result<Vec<u8>> {
    let path = archive_path(dir, at.archive);
    let mut header = [0; HEADER];
    let size = (at.size as usize).saturating_sub(HEADER);
    let mut blte = vec![0; size];
    let read = File::open(&path).and_then(|file| {
        file.read_exact_at(&mut header, u64::from(at.offset))?;
        file.read_exact_at(&mut blte, u64::from(at.offset) + HEADER as u64)
    });
    read.map_err(|source| storage(&path, source))?;
    if check_header(&header, key, at).is_none() {
        return Err(Error::format("object in the local storage", "its header is damaged"));
    }
    check_object(&blte, key)?;
    Ok(blte)
}

/// Where an object goes that arrives in parts: see [`Store::begin`].
pub struct Begun {
    key: Key,
    at: Extent,
    file: File,
    path: PathBuf,
}

impl Begun {
    /// Data file and position, for [`Store::begin`] of a later run.
    pub fn spot(&self) -> (u16, u32) {
        (self.at.archive, self.at.offset)
    }

    /// Writes `bytes` of the object's BLTE form, from its byte `from` on.
    pub fn write(&self, from: u64, bytes: &[u8]) -> Result<()> {
        let place = self.place(from, bytes.len())?;
        self.file.write_all_at(bytes, place).map_err(|source| storage(&self.path, source))
    }

    /// What is there, unchecked: an earlier run may have written it.
    pub fn read(&self, from: u64, size: usize) -> Option<Vec<u8>> {
        let place = self.place(from, size).ok()?;
        let mut bytes = vec![0; size];
        self.file.read_exact_at(&mut bytes, place).ok()?;
        Some(bytes)
    }

    fn place(&self, from: u64, size: usize) -> Result<u64> {
        let place = (u64::from(self.at.offset) + HEADER as u64).checked_add(from);
        place
            .filter(|place| place.checked_add(size as u64).is_some_and(|end| end <= self.at.end()))
            .ok_or_else(|| Error::format("object for the local storage", "a part is outside of it"))
    }
}

/// Where a game notes that its storage needs a repair.
const REPAIR_MARKER: &str = "RepairMarker.psv";

/// Writes the index files of the storage in `dir` again if openbnet left too
/// little room in one, which its game takes for damage. Returns whether one
/// had. Otherwise this only reads the start of each, and changes nothing.
pub fn mend(dir: &Path) -> Result<bool> {
    if !has_short_index(dir).map_err(|source| storage(dir, source))? {
        return Ok(false);
    }
    if is_in_use(dir) {
        return Err(Error::StorageBusy(dir.to_owned()));
    }
    Store::open(dir)?.flush()?;
    let marker = dir.join(REPAIR_MARKER);
    match fs::remove_file(&marker) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(storage(&marker, error)),
        _ => Ok(true),
    }
}

fn has_short_index(dir: &Path) -> io::Result<bool> {
    let mut newest = BTreeMap::new();
    for file in fs::read_dir(dir)? {
        let file = file?;
        if let Some((bucket, version)) = index_name(&file.file_name().to_string_lossy()) {
            let known = newest.entry(bucket).or_insert((version, file.path()));
            if version > known.0 {
                *known = (version, file.path());
            }
        }
    }
    for (_, path) in newest.values() {
        let file = File::open(path)?;
        let mut length = [0; 4];
        file.read_exact_at(&mut length, INDEX_ENTRIES as u64 - 8)?;
        let end = INDEX_ENTRIES + u32::from_le_bytes(length) as usize;
        if file.metadata()?.len() < index_size(end) as u64 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Reads the index files of these versions, and finds the free space.
/// Entries of data that is not there are left out.
fn load(dir: &Path, versions: [u32; BUCKETS], sizes: &BTreeMap<u16, u64>) -> Result<State> {
    let mut used = 0;
    let mut extents = Vec::new();
    let mut buckets: [Bucket; BUCKETS] = Default::default();
    for (index, (bucket, version)) in buckets.iter_mut().zip(versions).enumerate() {
        if version == 0 {
            continue;
        }
        let path = dir.join(format!("{index:02x}{version:08x}.idx"));
        let bytes = fs::read(&path).map_err(|source| storage(&path, source))?;
        let mut entries = parse_index(&bytes, index)
            .map_err(|detail| Error::DamagedIndex { path, what: INDEX, detail })?;
        let count = entries.len();
        entries.retain(|entry| {
            let at = extent_of(entry);
            let fits = at.size as usize >= HEADER && at.end() <= u64::from(ARCHIVE_SIZE);
            fits && sizes.get(&at.archive).is_some_and(|size| at.end() <= *size)
        });
        for entry in &entries {
            let at = extent_of(entry);
            extents.push(at);
            if !is_prefix(at) {
                used += u64::from(at.size);
            }
        }
        // openbnet once left too little room in some.
        let is_short = bytes.len() < index_size(INDEX_ENTRIES + count * ENTRY);
        let is_changed = entries.len() != count || is_short;
        *bucket = Bucket { version, entries: Arc::new(entries), is_changed, ..Bucket::default() };
    }

    // The official client refuses a storage whose indexes do not list all
    // headers at the start of the data files, as after the loss of one.
    let listed: BTreeSet<Extent> = extents.iter().copied().filter(|at| is_prefix(*at)).collect();
    for archive in sizes.keys().copied() {
        for (index, bucket) in buckets.iter_mut().enumerate() {
            let at = Extent { archive, offset: (index * HEADER) as u32, size: HEADER as u32 };
            if !listed.contains(&at)
                && let Some(key) = prefix_in(dir, at)
            {
                bucket.insert(short(&key), at);
                extents.push(at);
            }
        }
    }

    extents.sort_unstable();
    let mut space = Space::default();
    let mut extents = extents.into_iter().peekable();
    for archive in sizes.keys().copied() {
        let mut end = PREFIX;
        while let Some(at) = extents.next_if(|at| at.archive == archive) {
            if at.offset > end {
                space.add(Extent { archive, offset: end, size: at.offset - end });
            }
            end = end.max(at.offset + at.size);
        }
        space.add(Extent { archive, offset: end, size: ARCHIVE_SIZE - end });
    }
    Ok(State {
        buckets,
        archives: sizes.keys().copied().collect(),
        space,
        released: Vec::new(),
        doomed: BTreeSet::new(),
        unsynced: BTreeSet::new(),
        writing: BTreeMap::new(),
        id: [0; 13],
        used,
    })
}

/// The key of the header without an object at `at`, if it is intact.
fn prefix_in(dir: &Path, at: Extent) -> Option<Key> {
    let mut header = [0; HEADER];
    let file = File::open(archive_path(dir, at.archive)).ok()?;
    file.read_exact_at(&mut header, u64::from(at.offset)).ok()?;
    let mut key = [0; SHORT];
    for (to, from) in key.iter_mut().zip(header[..16].iter().rev()) {
        *to = *from;
    }
    check_header(&header, &key, at)
}

/// The id in the prefix of the first data file.
fn find_id(dir: &Path, state: &State) -> Option<[u8; 13]> {
    let archive = *state.archives.first()?;
    let full = prefix_in(dir, Extent { archive, offset: 0, size: HEADER as u32 })?;
    let mut id = [0; 13];
    id.copy_from_slice(&full.0[3..]);
    Some(id)
}

/// Any id will do that other storages are not likely to have.
fn new_id(dir: &Path) -> [u8; 13] {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let seed = Key::md5(format!("{now} {} {}", std::process::id(), dir.display()).as_bytes());
    let mut id = [0; 13];
    id.copy_from_slice(&seed.0[..13]);
    id
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
