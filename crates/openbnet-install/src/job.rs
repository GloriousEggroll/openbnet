// SPDX-License-Identifier: GPL-3.0-or-later
//! Brings a folder to the current build of a product.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use openbnet_core::cdn::fetch_product_config;
use openbnet_core::install::{Install, unfinished, with_packs};
use openbnet_core::product_config::{Pack, ProductConfig};
use openbnet_core::ribbit::{Region, Ribbit};
use openbnet_core::transport::Transport;
use openbnet_tact::Key;
use openbnet_tact::blte::{self, ChunkInfo};
use openbnet_tact::config::{BuildConfig, CdnConfig};
use openbnet_tact::fetch::Cdn;
use openbnet_tact::store::{self, Begun, Store};
use openbnet_tact::tags::TagQuery;
use serde::{Deserialize, Serialize};

use crate::plan::{self, Contents, Group, Place, PlainFile};
use crate::progress::{Counters, State};
use crate::{Error, Order, build_info, disk, pool};

/// The most that one request asks for, and one thread holds in memory.
#[cfg(not(test))]
const REQUEST: u64 = 16 << 20;
#[cfg(test)]
const REQUEST: u64 = 4 << 10;
/// The most a file's header may have where the chunks are objects of their
/// own: one of 68 GB has 2.5 MB.
const HEADER_LIMIT: u64 = 64 << 20;
/// Unneeded bytes that are downloaded rather than starting a new request.
const GAP: u64 = 256 << 10;
/// Downloaded objects that may be lost if the computer is switched off.
const FLUSH: u64 = 512 << 20;
/// Kept free beyond what the game needs.
const RESERVE: u64 = 1 << 30;
const ATTEMPTS: u32 = 4;
/// Says in the folder that an install is not finished.
const NOTE: &str = ".openbnet-install.json";

/// Remembers the size of the whole, so that progress continues after a
/// pause where it was.
#[derive(Default, Serialize, Deserialize)]
struct Note {
    build: String,
    download: u64,
    write: u64,
    /// Big objects that are not complete, and where in the storage their
    /// parts are.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    begun: BTreeMap<String, (u16, u32)>,
}

impl Note {
    fn save(&self, root: &Path) -> Result<(), Error> {
        put(&root.join(NOTE), &serde_json::to_vec(self).unwrap_or_default())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn run(order: &Order, transport: &dyn Transport, counters: &Counters) -> Result<(), Error> {
    let root = &order.root;
    let ribbit = Ribbit::new(transport, order.region);
    let version = if order.ahead {
        match ribbit.background(&order.product)? {
            Some(version) => version,
            // Released or taken back meanwhile.
            None => return Ok(()),
        }
    } else {
        ribbit.version(&order.product)?
    };
    let record = ribbit.cdn(&order.product)?;
    let config = fetch_product_config(&transport, &record, &version.product_config)?;
    let cdn = Cdn::new(transport, record)?;
    let build_key = Key::parse(&version.build_config, "BuildConfig")?;
    let cdn_key = Key::parse(&version.cdn_config, "CDNConfig")?;
    let (build_bytes, cdn_bytes) = (cdn.config_bytes(&build_key)?, cdn.config_bytes(&cdn_key)?);
    let build = BuildConfig::parse(&build_bytes)?;
    let cdn_config = CdnConfig::parse(&cdn_bytes)?;
    add_key_ring(&cdn, version.key_ring.as_deref())?;

    let installed = Install::detect(root)?;
    let old = installed.as_ref().and_then(|install| install.build(&order.product));
    if order.ahead && old.is_none_or(|old| old.build_key == version.build_config) {
        return Ok(());
    }
    let tags = match old.filter(|old| !old.tags.is_empty()) {
        Some(old) => old.tags.clone(),
        None => plan::tags(&config, order.region, &plan::locale(&config, &order.locale)),
    };
    let tags = match &order.languages {
        Some(wanted) => wanted.applied_to(&tags),
        None => tags,
    };
    let chosen = order.packs.as_ref();
    let tags = chosen.map_or(tags.clone(), |packs| with_packs(&tags, packs));
    let query = TagQuery::parse(&tags);
    let declined = chosen.filter(|packs| packs.values().any(|wanted| !wanted)).map(|packs| {
        let all = packs.keys().map(|tag| (tag.clone(), true)).collect();
        TagQuery::parse(&with_packs(&tags, &all))
    });
    // A build whose files are listed in a database of their own has them all
    // in the folder, and no storage.
    let containerless = config.containerless || plan::is_frameless(&build);
    let data = root.join(&config.data_dir);
    let objects_dir = data.join("data");
    if !containerless && store::is_in_use(&objects_dir) {
        return Err(Error::InUse("The game, or another program that uses its files,".into()));
    }

    check(counters)?;
    let encoding = cdn.encoding_table(&build)?;
    let declined_query = declined.as_ref();
    let contents = plan::contents(
        &cdn, &cdn_config, &build, &encoding, &config, &query, declined_query, counters,
    )?;
    drop(encoding);
    check(counters)?;

    let store = (!containerless).then(|| open_store(&objects_dir, counters)).transpose()?;
    let missing = Missing::find(root, &contents, store.as_ref(), counters)?;
    let wanted = missing.objects.iter().map(|(key, _)| *key);
    let mut wanted: HashSet<Key> =
        wanted.chain(missing.files.iter().map(|f| f.encoding)).collect();
    // The chunks of files to download, which only their headers name.
    if let Some(chunks) = contents.chunks.as_ref().filter(|_| !missing.files.is_empty()) {
        wanted.extend(chunks.values().copied());
    }
    let keep = data.join("indices");
    let keep = (!containerless).then_some(keep.as_path());
    let places = plan::places(&cdn, &cdn_config, &wanted, keep, counters)?;
    let place = |key: &Key| places.get(key).copied();

    // What is not in any index is an object of its own; its size shows later.
    let size = |key: &Key| place(key).map_or(0, |place| place.size);
    let object_bytes: u64 = missing.objects.iter().map(|(key, _)| size(key)).sum();
    let file_bytes: u64 = missing.files.iter().map(|file| file.size).sum();
    let chunks_of = |file: &PlainFile| file.frameless.map_or(0, |(_, stored)| stored);
    let download = object_bytes
        + missing.files.iter().map(|f| size(&f.encoding) + chunks_of(f)).sum::<u64>();
    let write = object_bytes + file_bytes;
    if let Some(free) = disk::free_space(root)
        && free < write.saturating_add(RESERVE)
    {
        let needed = bytes(write.saturating_add(RESERVE));
        return Err(Error::Space { needed, free: bytes(free) });
    }
    let note = begin(root, order, &version.build_config, download, write, counters)?;

    counters.set(State::Downloading);
    let loader = Loader {
        root,
        cdn: &cdn,
        chunks: contents.chunks.as_ref(),
        places: &places,
        archives: cdn_config.archives()?,
        store: store.as_ref(),
        unsaved: AtomicU64::new(0),
        note: Mutex::new(note),
        counters,
    };
    let of_group = |group| {
        let objects = missing.objects.iter().filter(move |object| object.1 == group);
        objects.map(|(key, _)| (*key, place(key))).collect()
    };
    loader.load(
        [0, 1, 2].map(of_group),
        missing.files.iter().map(|file| (place(&file.encoding), file.clone())).collect(),
    )?;
    if order.ahead {
        // The note and the files under their temporary names stay for the
        // update, which goes on from here.
        return Ok(());
    }

    counters.set(State::Finishing);
    // Until here the version before is untouched and can be played.
    for file in &missing.changed {
        let path = disk::place(root, &file.path);
        let staged = disk::temporary(&path);
        fs::rename(&staged, &path).map_err(|error| Error::write(&path, error))?;
    }
    if store.is_some() {
        for (key, content) in [(&build_key, &build_bytes), (&cdn_key, &cdn_bytes)] {
            let name = key.to_hex();
            let path = data.join("config").join(&name[..2]).join(&name[2..4]).join(&name);
            put(&path, content)?;
        }
    }
    if let Some(folder) = &config.shared_subfolder {
        let text = format!("Product Flavor!STRING:0\n{}\n", order.product);
        put(&root.join(folder).join(".flavor.info"), text.as_bytes())?;
    }
    let row = build_info::Row {
        product: &order.product,
        version: &version,
        cdn: cdn.record(),
        tags: &tags,
    };
    let old_build = old.map(|old| old.build_key.clone());
    build_info::write(root, &row).map_err(|error| Error::write(root, error))?;

    // The game is complete from here on: what follows only tidies up.
    crate::record::write(root, &order.product);
    if let Some(old) = old_build.filter(|old| *old != version.build_config) {
        let _ = remove_old_files(root, &cdn, &cdn_config, &old, &config, &query, &contents.files);
    }
    if let Some(all) = &declined {
        let build_key = &version.build_config;
        let _ = remove_old_files(root, &cdn, &cdn_config, build_key, &config, all, &contents.files);
    }
    if let Some(store) = &store {
        // Other products in the folder may need objects this one does not.
        let alone = installed.is_none_or(|install| install.builds.len() <= 1);
        if alone && store.retain(&|key| contents.known.contains(key)) > 0 {
            store.flush()?;
        }
    }
    let note = root.join(NOTE);
    fs::remove_file(&note).map_err(|error| Error::write(&note, error))
}

/// How many bytes each of `packs` takes, the optional parts of the product
/// that is, or is to be, in `root`.
pub fn pack_sizes(
    root: Option<&Path>,
    product: &str,
    packs: &[Pack],
    region: Region,
    transport: &dyn Transport,
) -> Result<Vec<u64>, Error> {
    let ribbit = Ribbit::new(transport, region);
    let (version, record) = (ribbit.version(product)?, ribbit.cdn(product)?);
    let config = fetch_product_config(&transport, &record, &version.product_config)?;
    let cdn = Cdn::new(transport, record)?;
    let build = cdn.build_config(&Key::parse(&version.build_config, "BuildConfig")?)?;
    let installed = root.map(Install::detect).transpose()?.flatten();
    let tags = installed
        .as_ref()
        .and_then(|install| install.build(product))
        .filter(|build| !build.tags.is_empty())
        .map(|build| build.tags.clone())
        .unwrap_or_else(|| plan::tags(&config, region, &plan::locale(&config, "enUS")));
    let download = cdn.download_manifest(&build, &cdn.encoding_table(&build)?)?;
    Ok(plan::pack_sizes(&download, &tags, packs))
}

/// Some games keep part of their files encrypted, under keys the version's key
/// ring on the CDN gives.
fn add_key_ring<T: Transport>(cdn: &Cdn<T>, ring: Option<&str>) -> Result<(), Error> {
    if let Some(ring) = ring.filter(|ring| !ring.is_empty()) {
        let text = cdn.config_bytes(&Key::parse(ring, "KeyRing")?)?;
        openbnet_tact::keys::add_key_ring(&String::from_utf8_lossy(&text));
    }
    Ok(())
}

/// How many bytes a new installation of `product` in `locale` takes, counted
/// from the files of its current build: some product configs ask for far less
/// room than their games take.
pub fn game_size(
    product: &str,
    region: Region,
    locale: &str,
    transport: &dyn Transport,
) -> Result<u64, Error> {
    let ribbit = Ribbit::new(transport, region);
    let (version, record) = (ribbit.version(product)?, ribbit.cdn(product)?);
    let config = fetch_product_config(&transport, &record, &version.product_config)?;
    let cdn = Cdn::new(transport, record)?;
    let build = cdn.build_config(&Key::parse(&version.build_config, "BuildConfig")?)?;
    let cdn_bytes = cdn.config_bytes(&Key::parse(&version.cdn_config, "CDNConfig")?)?;
    let cdn_config = CdnConfig::parse(&cdn_bytes)?;
    add_key_ring(&cdn, version.key_ring.as_deref())?;
    let tags = plan::tags(&config, region, &plan::locale(&config, locale));
    let query = TagQuery::parse(&tags);
    let encoding = cdn.encoding_table(&build)?;
    if config.containerless || plan::is_frameless(&build) {
        let counters = Counters::new();
        let files =
            plan::plain_files(&cdn, &cdn_config, &build, &encoding, &config, &query, &counters)?;
        return Ok(files.iter().map(|file| file.size).sum());
    }
    let download = cdn.download_manifest(&build, &encoding)?;
    Ok(download.wanted(&query).map(|entry| entry.size).sum())
}

pub(crate) fn check(counters: &Counters) -> Result<(), Error> {
    if counters.is_stopped() { Err(Error::Stopped) } else { Ok(()) }
}

fn put(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    disk::write(path, bytes).map_err(|error| Error::write(path, error))
}

/// Opens the storage. What a damaged index names is downloaded again.
fn open_store(dir: &Path, counters: &Counters) -> Result<Store, Error> {
    // A cancelled job may still be ending.
    let give_up = Instant::now() + Duration::from_secs(60);
    loop {
        match Store::open(dir) {
            Err(openbnet_tact::Error::DamagedIndex { path, .. }) => {
                fs::remove_file(&path).map_err(|error| Error::write(&path, error))?;
            }
            Err(openbnet_tact::Error::StorageBusy(_)) if Instant::now() < give_up => {
                check(counters)?;
                thread::sleep(Duration::from_millis(200));
            }
            Err(openbnet_tact::Error::StorageBusy(_)) => {
                return Err(Error::InUse("Another installation into this folder".into()));
            }
            other => return Ok(other?),
        }
    }
}

/// Puts right the index files in which openbnet once left too little room, for
/// the game in `root` before it starts. Returns whether there were any.
pub fn mend(root: &Path, config: &ProductConfig) -> Result<bool, Error> {
    let objects = root.join(&config.data_dir).join("data");
    if config.containerless || !objects.is_dir() {
        return Ok(false);
    }
    Ok(store::mend(&objects)?)
}

/// Removes what an unfinished job left in the folder of a game that the
/// official client has finished since.
pub fn tidy(root: &Path) {
    let note = root.join(NOTE);
    if !note.exists() {
        return;
    }
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for file in fs::read_dir(&folder).into_iter().flatten().flatten() {
            match file.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(file.path()),
                Ok(kind) if kind.is_file() && disk::is_temporary(&file.path()) => {
                    let _ = fs::remove_file(file.path());
                }
                _ => {}
            }
        }
    }
    let _ = fs::remove_file(note);
}

/// Sets the totals, and leaves the note in the folder.
fn begin(
    root: &Path,
    order: &Order,
    build: &str,
    download: u64,
    write: u64,
    counters: &Counters,
) -> Result<Note, Error> {
    let path = root.join(NOTE);
    let before = fs::read(&path).ok().and_then(|text| serde_json::from_slice::<Note>(&text).ok());
    // Those of another build too: an object is the same in all of them.
    let begun = before.as_ref().map(|note| note.begun.clone()).unwrap_or_default();
    let before = before.filter(|note| note.build == build);
    // Where the official client was the last to work on it, its sizes count.
    let changed = fs::metadata(&path).and_then(|note| note.modified()).ok();
    let taken_over = unfinished(root, &order.product).filter(|left| Some(left.at) > changed);
    let before = match taken_over {
        Some(left) => Some((left.total, left.total)),
        None => before.map(|note| (note.download, note.write)),
    };
    let (before_download, before_write) = before.unwrap_or_default();
    let all = Note {
        build: build.to_owned(),
        download: before_download.max(download),
        write: before_write.max(write),
        begun,
    };
    counters.download_total.store(all.download, Ordering::Relaxed);
    counters.write_total.store(all.write, Ordering::Relaxed);
    counters.downloaded.store(all.download - download, Ordering::Relaxed);
    counters.written.store(all.write - write, Ordering::Relaxed);
    all.save(root)?;
    Ok(all)
}

struct Missing {
    objects: Vec<(Key, Group)>,
    /// To be downloaded.
    files: Vec<PlainFile>,
    /// To be put in their places at the end: `files`, and those that an
    /// earlier run downloaded.
    changed: Vec<PlainFile>,
}

impl Missing {
    fn find(
        root: &Path,
        contents: &Contents,
        store: Option<&Store>,
        counters: &Counters,
    ) -> Result<Missing, Error> {
        let stored = |key: &Key| store.is_some_and(|store| store.contains(key));
        let objects = contents.objects.iter().copied().filter(|(key, _)| !stored(key)).collect();
        let found = pool::map(&contents.files, pool::LARGE, counters, |file| {
            let path = disk::place(root, &file.path);
            let is_there = is_intact(&path, file, counters);
            let is_staged = || is_intact(&disk::temporary(&path), file, counters);
            Ok((is_there, is_there || is_staged()))
        })?;
        let mut missing = Missing { objects, files: Vec::new(), changed: Vec::new() };
        for (file, (is_there, is_loaded)) in contents.files.iter().zip(found) {
            if !is_there {
                missing.changed.push(file.clone());
            }
            if !is_loaded {
                missing.files.push(file.clone());
            }
        }
        Ok(missing)
    }
}

fn is_intact(path: &Path, file: &PlainFile, counters: &Counters) -> bool {
    let right_size = fs::metadata(path).is_ok_and(|found| found.len() == file.size);
    right_size
        && Key::md5_of(&mut Stoppable(File::open(path).ok(), counters))
            .is_ok_and(|content| content == file.content)
}

/// A file that ends early if the job is stopped.
struct Stoppable<'a>(Option<File>, &'a Counters);

impl Read for Stoppable<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            Some(file) if !self.1.is_stopped() => file.read(buffer),
            _ => Err(io::ErrorKind::Other.into()),
        }
    }
}

/// One thing for a thread to do.
enum Task {
    /// Objects near each other in one archive.
    Range { archive: usize, offset: u64, size: u64, objects: Vec<(Key, Place)> },
    /// An object of its own, or a big one wherever it is.
    Object(Key, Option<Place>),
    File(PlainFile, Option<Place>),
    Part(Arc<Big>, Vec<(ChunkInfo, u64, u64)>),
    /// A chunk of a file of a build with `no-frame-encoding`, which is an
    /// object of its own, and where in the file it goes.
    Chunk(Arc<Split>, ChunkInfo, u64),
}

/// A file of a build with `no-frame-encoding` that is being written.
struct Split {
    plain: PlainFile,
    staged: PathBuf,
    file: File,
    /// Chunks still to come.
    left: AtomicUsize,
}

/// Something too big to hold in memory, written in parts.
struct Big {
    key: Key,
    place: Place,
    target: Target,
    /// Those still to come.
    parts: AtomicUsize,
}

enum Target {
    File { plain: PlainFile, staged: PathBuf, file: File },
    /// `again`: an earlier run has written some of it.
    Object { begun: Begun, again: bool },
}

struct Loader<'a> {
    root: &'a Path,
    cdn: &'a Cdn<&'a dyn Transport>,
    /// See [`Contents::chunks`](plan::Contents::chunks).
    chunks: Option<&'a HashMap<Key, Key>>,
    places: &'a HashMap<Key, Place>,
    archives: Vec<Key>,
    store: Option<&'a Store>,
    /// Bytes written since the storage was last saved.
    unsaved: AtomicU64,
    note: Mutex<Note>,
    counters: &'a Counters,
}

impl Loader<'_> {
    fn load(
        &self,
        groups: [Vec<(Key, Option<Place>)>; 3],
        files: Vec<(Option<Place>, PlainFile)>,
    ) -> Result<(), Error> {
        let mut tasks: VecDeque<Task> = files
            .into_iter()
            .map(|(place, file)| Task::File(file, place))
            .collect();
        // One group after the other, like the official client.
        tasks.extend(groups.into_iter().flat_map(ranges));
        let result = pool::run(tasks, pool::LARGE, self.counters, |task, queue| {
            self.work(task, queue)
        });
        // Also after a pause or a failure, so that the next run finds it.
        let saved = self.store.map_or(Ok(()), Store::flush);
        result?;
        Ok(saved?)
    }

    fn work(&self, task: Task, queue: &pool::Queue<Task>) -> Result<(), Error> {
        match task {
            Task::Range { archive, offset, size, objects } => {
                let objects = objects.iter().map(|(key, place)| (key, place.offset - offset, place));
                let objects: Vec<_> = objects.collect();
                let bytes = self.range(archive, offset, size, |bytes| {
                    objects.iter().try_for_each(|(key, start, place)| {
                        let part = &bytes[*start as usize..][..place.size as usize];
                        Ok(blte::verify(part, key)?)
                    })
                })?;
                for (key, start, place) in objects {
                    self.count_download(place.size);
                    self.store(key, &bytes[start as usize..][..place.size as usize])?;
                    self.count_write(place.size);
                }
            }
            Task::Object(key, Some(place)) if place.size > REQUEST => {
                self.split_object(key, place, queue)?;
            }
            Task::Object(key, place) => {
                let size = place.map_or(0, |place| place.size);
                let bytes = self.retry(|| {
                    let bytes = self.cdn.encoded_object(&key)?;
                    blte::verify(&bytes, &key)?;
                    Ok(bytes)
                })?;
                self.count_download(size);
                self.store(&key, &bytes)?;
                self.count_write(size);
            }
            Task::File(file, place) if file.frameless.is_some() => {
                self.frameless_file(file, place, queue)?;
            }
            Task::File(file, place) => match place {
                Some(place) if place.size > REQUEST => self.split(file, place, queue)?,
                _ => self.small_file(&file, place)?,
            },
            Task::Part(big, chunks) => self.part(&big, &chunks)?,
            Task::Chunk(split, chunk, at) => self.chunk(&split, &chunk, at)?,
        }
        Ok(())
    }

    fn store(&self, key: &Key, bytes: &[u8]) -> Result<(), Error> {
        let Some(store) = self.store else { return Ok(()) };
        store.write(key, bytes)?;
        self.flush_after(bytes.len() as u64)
    }

    /// Saves the storage now and then, after `size` more bytes.
    fn flush_after(&self, size: u64) -> Result<(), Error> {
        let Some(store) = self.store else { return Ok(()) };
        let unsaved = self.unsaved.fetch_add(size, Ordering::Relaxed) + size;
        if unsaved >= FLUSH && self.unsaved.swap(0, Ordering::Relaxed) >= FLUSH {
            store.flush()?;
        }
        Ok(())
    }

    fn small_file(&self, file: &PlainFile, place: Option<Place>) -> Result<(), Error> {
        let bytes = match place {
            Some(Place { archive: Some(archive), offset, size }) => {
                let check = |bytes: &[u8]| Ok(blte::verify(bytes, &file.encoding)?);
                self.range(archive as usize, offset, size, check)?
            }
            _ => self.retry(|| Ok(self.cdn.encoded_object(&file.encoding)?))?,
        };
        let content = blte::decode(&bytes, file.size)?;
        file.content.verify(file.path.to_string_lossy(), &content)?;
        self.count_download(place.map_or(0, |place| place.size));
        let staged = disk::temporary(&disk::place(self.root, &file.path));
        put(&staged, &content)?;
        make_executable(&file.path, &staged);
        self.count_write(file.size);
        Ok(())
    }

    /// An object of a build with `no-frame-encoding`, as stored.
    fn frameless_object(&self, key: &Key, place: Option<Place>) -> Result<Vec<u8>, Error> {
        match place {
            Some(Place { archive: Some(archive), offset, size }) => {
                let check = |bytes: &[u8]| Ok(blte::verify_stored(bytes, key)?);
                self.range(archive as usize, offset, size, check)
            }
            _ => self.retry(|| Ok(self.cdn.frameless_object(key)?)),
        }
    }

    /// Reads the header of a file of a build with `no-frame-encoding`, and
    /// makes a task of each of its chunks, which are objects of their own.
    fn frameless_file(
        &self,
        plain: PlainFile,
        place: Option<Place>,
        queue: &pool::Queue<Task>,
    ) -> Result<(), Error> {
        let Some((header_key, _)) = plain.frameless else { return Err(Error::Incomplete) };
        let stored = self.frameless_object(&plain.encoding, place)?;
        self.count_download(stored.len() as u64);
        let header = blte::frameless_header(&stored, HEADER_LIMIT)?;
        header_key.verify("BLTE header", &header)?;
        let chunks = blte::chunk_table(&header)?;
        if chunks.iter().map(|chunk| u64::from(chunk.decoded_size)).sum::<u64>() != plain.size {
            return Err(Error::Incomplete);
        }
        let staged = disk::temporary(&disk::place(self.root, &plain.path));
        let failed = |error| Error::write(&staged, error);
        if let Some(folder) = staged.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let file = File::create(&staged).map_err(failed)?;
        file.set_len(plain.size).map_err(failed)?;
        if chunks.is_empty() {
            make_executable(&plain.path, &staged);
            return Ok(());
        }
        let left = AtomicUsize::new(chunks.len());
        let split = Arc::new(Split { plain, staged, file, left });
        let mut at = 0;
        let mut tasks = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            tasks.push(Task::Chunk(split.clone(), chunk, at));
            at += u64::from(chunk.decoded_size);
        }
        queue.add(tasks.into_iter().rev());
        Ok(())
    }

    /// Downloads a chunk of a file of a build with `no-frame-encoding` and
    /// writes it in its place.
    fn chunk(&self, split: &Split, chunk: &ChunkInfo, at: u64) -> Result<(), Error> {
        // The checksum of the chunk as stored is the content key of the object.
        let key = self.chunks.and_then(|chunks| chunks.get(&chunk.checksum));
        let key = *key.ok_or(Error::Incomplete)?;
        let place = self.places.get(&key).copied();
        let stored = self.frameless_object(&key, place)?;
        self.count_download(stored.len() as u64);
        // Some builds store the chunk as the header gives it, others wrapped
        // in a chunk of its own.
        let encoded = if Key::md5(&stored) == chunk.checksum {
            stored
        } else {
            blte::decode_frameless(&stored, u64::from(chunk.encoded_size))?
        };
        let content = blte::decode_one(chunk, &encoded)?;
        let written = split.file.write_all_at(&content, at);
        written.map_err(|error| Error::write(&split.staged, error))?;
        self.count_write(content.len() as u64);
        if split.left.fetch_sub(1, Ordering::AcqRel) == 1 {
            split.file.sync_data().map_err(|error| Error::write(&split.staged, error))?;
            make_executable(&split.plain.path, &split.staged);
        }
        Ok(())
    }

    /// The header of the object `key`, and its chunks. `None` where it cannot
    /// be fetched in parts.
    fn chunks(&self, key: &Key, place: Place) -> Result<Option<(Vec<u8>, Vec<ChunkInfo>)>, Error> {
        let start = self.piece(key, place, 0, 8, |_| Ok(()))?;
        let size = u64::from(blte::header_size(&start)?);
        if size == 0 || size > REQUEST || size > place.size {
            return Ok(None);
        }
        let header = self.piece(key, place, 0, size, |bytes| Ok(key.verify("BLTE header", bytes)?))?;
        let chunks = blte::chunk_table(&header)?;
        let encoded: u64 = chunks.iter().map(|chunk| u64::from(chunk.encoded_size)).sum();
        if size + encoded != place.size {
            return Err(Error::Incomplete);
        }
        Ok(Some((header, chunks)))
    }

    /// Makes tasks of the chunks of something big.
    fn add_parts(
        &self,
        key: Key,
        place: Place,
        target: Target,
        header: &[u8],
        chunks: Vec<ChunkInfo>,
        queue: &pool::Queue<Task>,
    ) {
        self.count_download(header.len() as u64);
        let mut parts: Vec<Vec<(ChunkInfo, u64, u64)>> = Vec::new();
        let (mut from, mut to, mut room) = (header.len() as u64, 0, 0);
        for chunk in chunks {
            let size = u64::from(chunk.encoded_size);
            if size > room {
                parts.push(Vec::new());
                room = REQUEST;
            }
            room = room.saturating_sub(size);
            if let Some(part) = parts.last_mut() {
                part.push((chunk, from, to));
            }
            from += size;
            to += u64::from(chunk.decoded_size);
        }
        let big = Arc::new(Big { key, place, target, parts: AtomicUsize::new(parts.len()) });
        queue.add(parts.into_iter().rev().map(|part| Task::Part(big.clone(), part)));
    }

    /// Reads where the chunks of a big file are, and makes tasks of them.
    fn split(
        &self,
        plain: PlainFile,
        place: Place,
        queue: &pool::Queue<Task>,
    ) -> Result<(), Error> {
        let key = plain.encoding;
        let Some((header, chunks)) = self.chunks(&key, place)? else {
            return self.small_file(&plain, Some(place));
        };
        if chunks.iter().map(|chunk| u64::from(chunk.decoded_size)).sum::<u64>() != plain.size {
            return Err(Error::Incomplete);
        }
        let staged = disk::temporary(&disk::place(self.root, &plain.path));
        let failed = |error| Error::write(&staged, error);
        if let Some(folder) = staged.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let file = File::create(&staged).map_err(failed)?;
        file.set_len(plain.size).map_err(failed)?;
        let target = Target::File { plain, staged, file };
        self.add_parts(key, place, target, &header, chunks, queue);
        Ok(())
    }

    /// The same for a big object of the storage, which can have a gigabyte.
    fn split_object(&self, key: Key, place: Place, queue: &pool::Queue<Task>) -> Result<(), Error> {
        let Some(store) = self.store else { return Ok(()) };
        let Some((header, chunks)) = self.chunks(&key, place)? else {
            let check = |bytes: &[u8]| Ok(blte::verify(bytes, &key)?);
            let bytes = self.piece(&key, place, 0, place.size, check)?;
            self.count_download(place.size);
            self.store(&key, &bytes)?;
            self.count_write(place.size);
            return Ok(());
        };
        let name = key.to_hex();
        let earlier = lock(&self.note).begun.get(&name).copied();
        let (begun, again) = store.begin(&key, place.size, earlier)?;
        if !again {
            // At once: openbnet may end without another chance.
            let mut note = lock(&self.note);
            note.begun.insert(name, begun.spot());
            note.save(self.root)?;
        }
        begun.write(0, &header)?;
        self.count_write(header.len() as u64);
        self.add_parts(key, place, Target::Object { begun, again }, &header, chunks, queue);
        Ok(())
    }

    fn part(&self, big: &Big, chunks: &[(ChunkInfo, u64, u64)]) -> Result<(), Error> {
        let (Some(first), Some(last)) = (chunks.first(), chunks.last()) else { return Ok(()) };
        let start = first.1;
        let size = last.1 + u64::from(last.0.encoded_size) - start;
        let of = |chunk: &(ChunkInfo, u64, u64)| {
            let from = (chunk.1 - start) as usize;
            from..from + chunk.0.encoded_size as usize
        };
        let check = |bytes: &[u8]| {
            chunks.iter().try_for_each(|chunk| blte_chunk(chunk, &bytes[of(chunk)]))
        };
        match &big.target {
            Target::File { plain, staged, file } => {
                let bytes = self.piece(&big.key, big.place, start, size, check)?;
                self.count_download(size);
                for chunk in chunks {
                    let content = blte::decode_one(&chunk.0, &bytes[of(chunk)])?;
                    let written = file.write_all_at(&content, chunk.2);
                    written.map_err(|error| Error::write(staged, error))?;
                    self.count_write(content.len() as u64);
                }
                if big.parts.fetch_sub(1, Ordering::AcqRel) == 1 {
                    file.sync_data().map_err(|error| Error::write(staged, error))?;
                    make_executable(&plain.path, staged);
                }
            }
            Target::Object { begun, again } => {
                let is_there = || {
                    let bytes = begun.read(start, size as usize);
                    bytes.is_some_and(|bytes| check(&bytes).is_ok())
                };
                if !(*again && is_there()) {
                    let bytes = self.piece(&big.key, big.place, start, size, check)?;
                    begun.write(start, &bytes)?;
                }
                self.count_download(size);
                self.count_write(size);
                if big.parts.fetch_sub(1, Ordering::AcqRel) == 1
                    && let Some(store) = self.store
                {
                    store.finish(begun)?;
                    self.flush_after(big.place.size)?;
                }
            }
        }
        Ok(())
    }

    /// A part of the object `key`.
    fn piece(
        &self,
        key: &Key,
        place: Place,
        from: u64,
        size: u64,
        check: impl Fn(&[u8]) -> Result<(), Error>,
    ) -> Result<Vec<u8>, Error> {
        let object = match place.archive {
            Some(number) => *self.archives.get(number as usize).ok_or(Error::Incomplete)?,
            None => *key,
        };
        self.retry(|| {
            let bytes = self.cdn.archive_range(&object, place.offset + from, size)?;
            check(&bytes)?;
            Ok(bytes)
        })
    }

    fn range(
        &self,
        archive: usize,
        offset: u64,
        size: u64,
        check: impl Fn(&[u8]) -> Result<(), Error>,
    ) -> Result<Vec<u8>, Error> {
        let name = *self.archives.get(archive).ok_or(Error::Incomplete)?;
        let place = Place { archive: Some(archive as u32), offset, size };
        self.piece(&name, place, 0, size, check)
    }

    fn retry<O>(&self, work: impl Fn() -> Result<O, Error>) -> Result<O, Error> {
        let mut attempt = 1;
        loop {
            check(self.counters)?;
            match work() {
                Err(Error::Content(_)) if attempt < ATTEMPTS => {
                    thread::sleep(Duration::from_millis(400 << attempt));
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    fn count_download(&self, size: u64) {
        self.counters.downloaded.fetch_add(size, Ordering::Relaxed);
    }

    fn count_write(&self, size: u64) {
        self.counters.written.fetch_add(size, Ordering::Relaxed);
    }
}

fn blte_chunk(chunk: &(ChunkInfo, u64, u64), bytes: &[u8]) -> Result<(), Error> {
    Ok(chunk.0.checksum.verify("BLTE chunk", bytes)?)
}

/// Programs can be started by Wine without it, but the official client sets
/// it for some too.
fn make_executable(name: &Path, path: &Path) {
    if name.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe")) {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
    }
}

/// Puts objects near each other together into one request.
fn ranges(objects: Vec<(Key, Option<Place>)>) -> Vec<Task> {
    let mut alone = Vec::new();
    let mut placed = Vec::with_capacity(objects.len());
    for (key, place) in objects {
        match place {
            Some(Place { archive: Some(archive), size, .. }) if size <= REQUEST => {
                placed.push((archive, key, place));
            }
            _ => alone.push(Task::Object(key, place)),
        }
    }
    let mut placed: Vec<(u32, Place, Key)> = placed
        .into_iter()
        .filter_map(|(archive, key, place)| Some((archive, place?, key)))
        .collect();
    placed.sort_unstable();
    let mut tasks: Vec<Task> = Vec::new();
    for (number, place, key) in placed {
        if let Some(Task::Range { archive, offset, size, objects }) = tasks.last_mut()
            && *archive == number as usize
            && place.offset <= *offset + *size + GAP
            && place.offset + place.size - *offset <= REQUEST
        {
            *size = (*size).max(place.offset + place.size - *offset);
            objects.push((key, place));
            continue;
        }
        tasks.push(Task::Range {
            archive: number as usize,
            offset: place.offset,
            size: place.size,
            objects: vec![(key, place)],
        });
    }
    tasks.extend(alone);
    tasks
}

/// Deletes the files of the build before that the new one does not have,
/// unless something has changed them.
fn remove_old_files(
    root: &Path,
    cdn: &Cdn<&dyn Transport>,
    cdn_config: &CdnConfig,
    old: &str,
    config: &ProductConfig,
    query: &TagQuery,
    new: &[PlainFile],
) -> Result<(), Error> {
    let build = cdn.build_config(&Key::parse(old, "BuildConfig")?)?;
    let encoding = cdn.encoding_table(&build)?;
    let lower = |path: &Path| path.to_string_lossy().to_lowercase();
    let needed: HashSet<String> = new.iter().map(|file| lower(&file.path)).collect();
    let counters = Counters::new();
    for file in plan::plain_files(cdn, cdn_config, &build, &encoding, config, query, &counters)? {
        let path = disk::place(root, &file.path);
        if !needed.contains(&lower(&file.path)) && is_intact(&path, &file, &counters) {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

pub(crate) fn bytes(count: u64) -> String {
    format!("{:.1} GB", count as f64 / 1e9)
}

#[cfg(test)]
#[path = "job_tests.rs"]
mod tests;
