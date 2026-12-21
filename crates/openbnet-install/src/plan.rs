// SPDX-License-Identifier: GPL-3.0-or-later
//! What a build consists of, and where on the servers it is.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use openbnet_core::install::with_packs;
use openbnet_core::product_config::{Pack, ProductConfig};
use openbnet_core::ribbit::Region;
use openbnet_core::transport::Transport;
use openbnet_tact::file_db::FileDb;
use openbnet_tact::{Key, blte};
use openbnet_tact::config::{BuildConfig, CdnConfig};
use openbnet_tact::download::DownloadManifest;
use openbnet_tact::encoding::EncodingTable;
use openbnet_tact::fetch::Cdn;
use openbnet_tact::index::ArchiveIndex;
use openbnet_tact::tags::TagQuery;

use crate::progress::Counters;
use crate::{Error, disk, pool};

/// Where an object is: in an archive or on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// Number in the CDN configuration.
    pub archive: Option<u32>,
    pub offset: u64,
    pub size: u64,
}

/// A file outside the storage.
#[derive(Debug, Clone)]
pub struct PlainFile {
    /// Below the installation's folder.
    pub path: PathBuf,
    pub size: u64,
    pub content: Key,
    /// Where the file is: the encoding key of the object, or for a build
    /// with `no-frame-encoding`, that of its BLTE header.
    pub encoding: Key,
    /// For a build with `no-frame-encoding`: the content key of the header,
    /// and the size of the file's chunks as stored.
    pub frameless: Option<(Key, u64)>,
}

/// How soon an object is needed: 0 to start the game, 1 to play it well, 2
/// for the rest.
pub type Group = u8;

pub struct Contents {
    pub files: Vec<PlainFile>,
    /// What the storage has to hold. Empty for a game without one.
    pub objects: Vec<(Key, Group)>,
    /// All objects of the build, also those that are not installed, but not
    /// those of packs that the user has just declined.
    pub known: HashSet<[u8; 9]>,
    /// For a build with `no-frame-encoding`, whose chunks are objects of
    /// their own: the encoding key of each, by the checksum its file's header
    /// gives it.
    pub chunks: Option<HashMap<Key, Key>>,
}

/// Whether the files of `build` are listed in a database of their own, with
/// each chunk an object of its own, rather than in the install manifest. Such
/// a game has no storage, whatever its product config says.
pub fn is_frameless(build: &BuildConfig) -> bool {
    build.get("build-file-db").is_some()
}

/// The tags of a new installation, in the form of `.build.info`.
pub fn tags(config: &ProductConfig, region: Region, locale: &str) -> String {
    let mut words = config.tags.clone();
    words.extend(config.default_tags().map(|tag| format!("{tag}?")));
    words.push(format!("{}?", region.code().to_ascii_uppercase()));
    words.push(locale.to_owned());
    let words = words.join(" ");
    format!("{words} speech?:{words} text?")
}

/// The locale to install: `wanted` if the game has it.
pub fn locale(config: &ProductConfig, wanted: &str) -> String {
    let offered = &config.supported_locales;
    if offered.is_empty() || offered.iter().any(|locale| locale == wanted) {
        return wanted.to_owned();
    }
    let english = offered.iter().find(|locale| *locale == "enUS");
    english.unwrap_or(&offered[0]).clone()
}

#[allow(clippy::too_many_arguments)]
pub fn contents<T: Transport>(
    cdn: &Cdn<T>,
    cdn_config: &CdnConfig,
    build: &BuildConfig,
    encoding: &EncodingTable,
    config: &ProductConfig,
    query: &TagQuery,
    declined: Option<&TagQuery>,
    counters: &Counters,
) -> Result<Contents, Error> {
    let files = plain_files(cdn, cdn_config, build, encoding, config, query, counters)?;
    let mut contents =
        Contents { files, objects: Vec::new(), known: HashSet::new(), chunks: None };
    if is_frameless(build) {
        let keys = encoding.entries().map(|entry| (entry.content_key, entry.encoding_keys[0]));
        contents.chunks = Some(keys.collect());
        return Ok(contents);
    }
    if config.containerless {
        return Ok(contents);
    }
    let download = cdn.download_manifest(build, encoding)?;
    // These are in their own places, not in the storage.
    let mut chosen: HashSet<Key> = contents.files.iter().map(|file| file.encoding).collect();
    let mut add = |key: Key, group: Group| {
        if chosen.insert(key) {
            contents.objects.push((key, group));
        }
    };
    // The tables the game finds everything else with.
    build_tables(build).for_each(|key| add(key, 0));
    let group = |priority: i8| priority.clamp(0, 2) as Group;
    download.wanted(query).for_each(|entry| add(entry.key, group(entry.priority)));
    contents.known = download.entries().iter().map(|entry| short(&entry.key)).collect();
    for entry in declined.into_iter().flat_map(|query| download.wanted(query)) {
        contents.known.remove(&short(&entry.key));
    }
    contents.known.extend(contents.objects.iter().map(|(key, _)| short(key)));
    Ok(contents)
}

/// How many bytes each of `packs` adds to the installation `tags` describes.
pub fn pack_sizes(
    download: &DownloadManifest,
    tags: &str,
    packs: &[Pack],
) -> Vec<u64> {
    let size = |all: bool, pack: &Pack| {
        let chosen = pack.tags.iter().map(|tag| (tag.clone(), all)).collect();
        let query = TagQuery::parse(&with_packs(tags, &chosen));
        download.wanted(&query).map(|entry| entry.size).sum::<u64>()
    };
    packs.iter().map(|pack| size(true, pack).saturating_sub(size(false, pack))).collect()
}

/// The files of `build` that `query` selects, with their places.
pub fn plain_files<T: Transport>(
    cdn: &Cdn<T>,
    cdn_config: &CdnConfig,
    build: &BuildConfig,
    encoding: &EncodingTable,
    config: &ProductConfig,
    query: &TagQuery,
    counters: &Counters,
) -> Result<Vec<PlainFile>, Error> {
    let below = config.shared_subfolder.clone().unwrap_or_default();
    let mut files: HashMap<PathBuf, PlainFile> = HashMap::new();
    if is_frameless(build) {
        let keys = build.get("build-file-db").unwrap_or_default();
        let content = Key::parse(keys.first().ok_or(Error::Incomplete)?, "build-file-db")?;
        let found = encoding.lookup(&content).ok_or(Error::Incomplete)?;
        let stored = frameless_object(cdn, cdn_config, &found.encoding_keys[0], counters)?;
        let bytes = blte::decode_frameless(&stored, found.size)?;
        content.verify("build-file-db", &bytes)?;
        let db = FileDb::parse(&bytes)?;
        for entry in db.wanted(query) {
            let path = below.join(entry.relative_path()?);
            let header = encoding.lookup(&entry.header_key).ok_or(Error::Incomplete)?;
            let file = PlainFile {
                size: entry.size,
                content: entry.content_key,
                encoding: header.encoding_keys[0],
                frameless: Some((entry.header_key, entry.encoded_size)),
                path: path.clone(),
            };
            files.insert(path, file);
        }
        let mut files: Vec<PlainFile> = files.into_values().collect();
        files.sort_by(|one, other| one.path.cmp(&other.path));
        return Ok(files);
    }
    let manifest = cdn.install_manifest(build, encoding)?;
    for entry in manifest.wanted(query) {
        let path = below.join(entry.relative_path()?);
        let found = encoding.lookup(&entry.content_key).ok_or(Error::Incomplete)?;
        let file = PlainFile {
            size: u64::from(entry.size),
            content: entry.content_key,
            encoding: *found.encoding_keys.first().ok_or(Error::Incomplete)?,
            frameless: None,
            path: path.clone(),
        };
        files.insert(path, file);
    }
    let mut files: Vec<PlainFile> = files.into_values().collect();
    files.sort_by(|one, other| one.path.cmp(&other.path));
    Ok(files)
}

fn build_tables(build: &BuildConfig) -> impl Iterator<Item = Key> + '_ {
    let config = build.config();
    let names = config.keys().filter(|name| {
        matches!(*name, "encoding" | "install" | "download")
            || (name.starts_with("vfs-") && !name.ends_with("-size") && !name.ends_with("-espec"))
    });
    names.filter_map(|name| Some(config.key_pair(name).ok()?.encoding?))
}

pub fn short(key: &Key) -> [u8; 9] {
    let mut short = [0; 9];
    short.copy_from_slice(&key.0[..9]);
    short
}

/// Finds `wanted` in the archives. `keep` is the folder for the indexes, of
/// which a game with a storage needs its own copy.
pub fn places<T: Transport>(
    cdn: &Cdn<T>,
    config: &CdnConfig,
    wanted: &HashSet<Key>,
    keep: Option<&Path>,
    counters: &Counters,
) -> Result<HashMap<Key, Place>, Error> {
    let archives = config.archives()?;
    let numbered: Vec<(u32, Key)> = (0..).zip(archives).collect();
    let found = pool::map(&numbered, pool::SMALL, counters, |(number, archive)| {
        let index = index(cdn, archive, keep)?;
        let places: Vec<(Key, Place)> = index
            .entries()
            .filter(|entry| wanted.contains(&entry.key))
            .map(|entry| {
                let size = u64::from(entry.size);
                (entry.key, Place { archive: Some(*number), offset: entry.offset, size })
            })
            .collect();
        Ok((places, keep.is_some().then_some(index)))
    })?;
    let mut places = HashMap::with_capacity(wanted.len());
    let mut indexes = Vec::new();
    for (some, index) in found {
        places.extend(some);
        indexes.extend(index);
    }
    if let Some(loose) = config.file_index()? {
        let index = index(cdn, &loose, keep)?;
        for entry in index.entries().filter(|entry| wanted.contains(&entry.key)) {
            let place = Place { archive: None, offset: 0, size: u64::from(entry.size) };
            places.entry(entry.key).or_insert(place);
        }
    }
    // One index of all archives, which is not on the servers.
    if let (Some(folder), Some(group)) = (keep, config.archive_group()?) {
        let path = index_path(folder, &group);
        if !path.exists() && !indexes.is_empty() {
            let index = ArchiveIndex::group(&indexes)?;
            if index.name() == group {
                disk::write(&path, index.bytes()).map_err(|error| Error::write(&path, error))?;
            }
        }
    }
    Ok(places)
}

/// The object `key` of a build with `no-frame-encoding`, loose or in an
/// archive, as stored: its MD5 is the key.
pub fn frameless_object<T: Transport>(
    cdn: &Cdn<T>,
    config: &CdnConfig,
    key: &Key,
    counters: &Counters,
) -> Result<Vec<u8>, Error> {
    if let Ok(bytes) = cdn.frameless_object(key) {
        return Ok(bytes);
    }
    let wanted = HashSet::from([*key]);
    let place = places(cdn, config, &wanted, None, counters)?;
    let place = place.get(key).ok_or(Error::Incomplete)?;
    let archive = config.archives()?.get(place.archive.unwrap_or(u32::MAX) as usize).copied();
    let bytes = match archive {
        Some(archive) => cdn.archive_range(&archive, place.offset, place.size)?,
        None => cdn.frameless_object(key)?,
    };
    blte::verify_stored(&bytes, key)?;
    Ok(bytes)
}

fn index_path(folder: &Path, name: &Key) -> PathBuf {
    folder.join(format!("{}.index", name.to_hex()))
}

fn index<T: Transport>(
    cdn: &Cdn<T>,
    name: &Key,
    keep: Option<&Path>,
) -> Result<ArchiveIndex, Error> {
    let path = keep.map(|folder| index_path(folder, name));
    let kept = path.as_ref().and_then(|path| fs::read(path).ok());
    if let Some(index) = kept.and_then(|bytes| ArchiveIndex::parse(bytes, name).ok()) {
        return Ok(index);
    }
    let index = cdn.archive_index(name)?;
    if let Some(path) = path {
        disk::write(&path, index.bytes()).map_err(|error| Error::write(&path, error))?;
    }
    Ok(index)
}
