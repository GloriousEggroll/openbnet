// SPDX-License-Identifier: GPL-3.0-or-later
//! The avatar each account has chosen, as the official client shows it:
//! round, beside the account's name.
//!
//! An account's status names its avatar by number. Blizzard's public
//! manifest says which picture each number is, by the picture's hash; both
//! come from its CDN, without signing in, and are kept in the cache. Nothing
//! of them ships with openbnet: an account without an avatar gets openbnet's
//! own drawing.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use iced::Task;
use iced::widget::image::Handle;
use image::imageops::FilterType;
use openbnet_core::transport::Transport;
use serde::Deserialize;

use crate::web_transport::WebTransport;
use crate::app::Message;
use crate::backend;

/// Where the pictures are.
const ORIGIN: &str = "https://blzprofile.akamaized.net";
/// Which picture each avatar is.
pub const MANIFEST_URL: &str =
    "https://blzprofile.akamaized.net/static/avatar/account/manifest.json";
/// In the manifest's address of a picture: where its hash goes.
const HASH_PLACE: &str = "{avatarId}";

/// Larger is no manifest: it is some fifty kilobytes.
const MANIFEST_LIMIT: u64 = 4 << 20;
/// Larger is no avatar: they are small pictures of 256 by 256.
const PICTURE_LIMIT: u64 = 2 << 20;
/// How long a manifest kept in the cache is used before it is fetched
/// again: new avatars come now and then.
const MANIFEST_FRESH: Duration = Duration::from_secs(24 * 60 * 60);
/// Nothing is used or kept for longer than this after it was downloaded, as
/// Blizzard's API terms ask: it is then fetched again.
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Size the pictures are kept in, in pixels along each side: enough for the
/// largest place they show, on a high-density display.
pub const SIZE: u32 = 96;
/// How long something that failed is left alone, in seconds.
const PAUSE: u64 = 5 * 60;
/// The default avatar, which stands for none chosen.
pub const DEFAULT: u32 = openbnet_social::presence::DEFAULT_AVATAR as u32;
/// The manifest's collection of the default avatar alone.
pub const DEFAULT_COLLECTION: &str = "app";
/// The manifest's collection of Battle.net's own avatars.
pub const BATTLE_NET: &str = "bnet";
/// How many pictures load at the same time.
const PARALLEL: usize = 4;

/// Which picture each avatar is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The address of a picture on [`ORIGIN`], with [`HASH_PLACE`] in it.
    template: String,
    /// By the avatar's number: 32 hexadecimal digits.
    hashes: HashMap<u32, String>,
    /// The avatars of each game, by the game's product code, in the
    /// manifest's order; only those with a picture.
    collections: BTreeMap<String, Vec<u32>>,
    /// What each avatar is called, in English: the manifest has no other.
    names: HashMap<u32, String>,
}

#[derive(Deserialize)]
struct RawManifest {
    #[serde(rename = "avatarUrl")]
    url: String,
    #[serde(rename = "avatarHashes")]
    hashes: HashMap<String, String>,
    #[serde(rename = "avatarCollection", default)]
    collections: BTreeMap<String, Vec<String>>,
    #[serde(rename = "avatarMetaData", default)]
    metadata: HashMap<String, RawMetadata>,
}

#[derive(Deserialize)]
struct RawMetadata {
    #[serde(default)]
    name: String,
}

impl Manifest {
    /// Reads a manifest. What does not look as it should is left out: a
    /// hash is used in a file name.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
        let raw: RawManifest = serde_json::from_slice(bytes)
            .map_err(|error| format!("the avatar manifest is not as expected: {error}"))?;
        let plain = |c: char| c.is_ascii_alphanumeric() || "/._-{}".contains(c);
        if !raw.url.starts_with('/')
            || raw.url.contains("..")
            || !raw.url.chars().all(plain)
            || raw.url.matches(HASH_PLACE).count() != 1
        {
            return Err("the avatar manifest has no usable address for pictures".to_owned());
        }
        let hash = |hash: &String| {
            hash.len() == 32 && hash.chars().all(|c| c.is_ascii_hexdigit())
        };
        let hashes = raw
            .hashes
            .into_iter()
            .filter(|(_, value)| hash(value))
            .filter_map(|(id, value)| Some((id.parse().ok()?, value.to_ascii_lowercase())))
            .collect::<HashMap<u32, String>>();
        let collections = raw
            .collections
            .into_iter()
            .map(|(game, ids)| {
                let ids = ids.iter().filter_map(|id| id.parse().ok());
                let mut listed: Vec<u32> = Vec::new();
                for id in ids.filter(|id| hashes.contains_key(id)) {
                    if !listed.contains(&id) {
                        listed.push(id);
                    }
                }
                (game, listed)
            })
            .filter(|(game, ids)| {
                let plain = game.len() <= 16 && game.chars().all(|c| c.is_ascii_alphanumeric());
                plain && !ids.is_empty()
            })
            .collect();
        let names = raw
            .metadata
            .into_iter()
            .filter_map(|(id, data)| {
                let name = data.name.trim().chars().take(80).collect::<String>();
                Some((id.parse().ok()?, name)).filter(|(_, name)| !name.is_empty())
            })
            .collect();
        Ok(Manifest { template: raw.url, hashes, collections, names })
    }

    /// The avatars of each game, by the game's product code.
    pub fn collections(&self) -> &BTreeMap<String, Vec<u32>> {
        &self.collections
    }

    /// What avatar `id` is called, in English.
    pub fn name(&self, id: u32) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }

    /// The hash of avatar `id`'s picture.
    pub fn hash(&self, id: u32) -> Option<&str> {
        self.hashes.get(&id).map(String::as_str)
    }

    /// The address of avatar `id`'s picture.
    pub fn picture_url(&self, id: u32) -> Option<String> {
        let path = self.template.replace(HASH_PLACE, self.hash(id)?);
        Some(format!("{ORIGIN}{path}"))
    }
}

/// Where avatars are kept, in openbnet's cache.
pub fn cache_dir(cache: &Path) -> PathBuf {
    cache.join("avatars")
}

/// Writes a file whole or not at all.
fn keep(path: &Path, bytes: &[u8]) {
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
        let part = path.with_extension("part");
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, path)
    });
    if let Err(error) = written {
        eprintln!("openbnet: an avatar could not be kept in the cache: {error}");
    }
}

/// Whether a file of the cache was downloaded, at `modified`, too long ago.
/// One from the future (the clock was wrong) is too, but for a day.
fn expired(modified: SystemTime, now: SystemTime) -> bool {
    match now.duration_since(modified) {
        Ok(age) => age > KEEP,
        Err(ahead) => ahead.duration() > MANIFEST_FRESH,
    }
}

/// A file of the cache, unless it was downloaded too long ago.
fn kept_file(path: &Path, now: SystemTime) -> Option<Vec<u8>> {
    let modified = std::fs::metadata(path).and_then(|found| found.modified()).ok()?;
    (!expired(modified, now)).then(|| std::fs::read(path).ok()).flatten()
}

/// Deletes what was downloaded too long ago.
fn prune(dir: &Path, now: SystemTime) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry.metadata().is_ok_and(|found| {
            found.is_file() && found.modified().is_ok_and(|modified| expired(modified, now))
        });
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The manifest: the one in the cache while it is fresh, else fetched. One
/// that is not fresh still does when the CDN cannot be reached. Slow: not
/// for the UI thread.
pub fn load_manifest(
    dir: &Path,
    transport: &dyn Transport,
    now: SystemTime,
) -> Result<Manifest, String> {
    prune(dir, now);
    let path = dir.join("manifest.json");
    let kept = std::fs::metadata(&path).and_then(|found| found.modified()).ok();
    let fresh = kept.is_some_and(|modified| {
        now.duration_since(modified).is_ok_and(|age| age < MANIFEST_FRESH)
    });
    let cached = || kept_file(&path, now).and_then(|bytes| Manifest::parse(&bytes).ok());
    if fresh && let Some(manifest) = cached() {
        return Ok(manifest);
    }
    let fetched = transport
        .get(MANIFEST_URL, MANIFEST_LIMIT)
        .map_err(|error| error.to_string())
        .and_then(|bytes| Ok((Manifest::parse(&bytes)?, bytes)));
    match fetched {
        Ok((manifest, bytes)) => {
            keep(&path, &bytes);
            Ok(manifest)
        }
        Err(error) => cached().ok_or(error),
    }
}

/// Avatar `id`'s picture, round, from the cache or else fetched. Slow: not
/// for the UI thread.
pub fn load_picture(
    dir: &Path,
    transport: &dyn Transport,
    manifest: &Manifest,
    id: u32,
) -> Result<Handle, String> {
    let (Some(hash), Some(url)) = (manifest.hash(id), manifest.picture_url(id)) else {
        return Err(format!("avatar {id} {NOT_LISTED}"));
    };
    let path = dir.join(format!("{hash}.jpg"));
    let bytes = match kept_file(&path, SystemTime::now()) {
        Some(bytes) => bytes,
        None => {
            let bytes = transport.get(&url, PICTURE_LIMIT).map_err(|error| error.to_string())?;
            // Only what can be read is kept.
            round(&bytes, SIZE)?;
            keep(&path, &bytes);
            bytes
        }
    };
    let pixels = round(&bytes, SIZE)?;
    Ok(Handle::from_rgba(SIZE, SIZE, pixels))
}

/// A picture as `size` by `size` RGBA pixels, cut to a circle: the corners
/// are clear, the edge smooth. A picture that is not square loses the
/// edges of its longer side.
pub fn round(bytes: &[u8], size: u32) -> Result<Vec<u8>, String> {
    let decoded = crate::media::decode_raster(bytes).map_err(|error| error.to_string())?;
    let side = decoded.width().min(decoded.height()).max(1);
    let (left, top) = ((decoded.width() - side) / 2, (decoded.height() - side) / 2);
    let square = decoded.crop_imm(left, top, side, side);
    let mut pixels = square.resize_exact(size, size, FilterType::CatmullRom).into_rgba8();
    let radius = size as f32 / 2.0;
    for (x, y, pixel) in pixels.enumerate_pixels_mut() {
        let (dx, dy) = (x as f32 + 0.5 - radius, y as f32 + 0.5 - radius);
        let inside = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        pixel.0[3] = (f32::from(pixel.0[3]) * inside).round() as u8;
    }
    Ok(pixels.into_raw())
}

#[derive(Debug, Clone, Default)]
enum Load<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    /// At this time, in seconds since the Unix epoch.
    Failed(u64),
}

/// The end of the error of an avatar the manifest does not list.
const NOT_LISTED: &str = "is not in the manifest";

impl<T> Load<T> {
    /// Whether to start loading it now.
    fn due(&self, now: u64) -> bool {
        match self {
            Load::Idle => true,
            Load::Failed(at) => now < *at || now - at >= PAUSE,
            Load::Loading | Load::Ready(_) => false,
        }
    }

    fn finish(&mut self, result: Result<T, String>, now: u64) {
        *self = match result {
            Ok(ready) => Load::Ready(ready),
            Err(error) => {
                // Numbers Blizzard no longer lists get the default picture.
                if !error.ends_with(NOT_LISTED) {
                    eprintln!("openbnet: an avatar could not be loaded: {error}");
                }
                Load::Failed(now)
            }
        };
    }
}

/// The avatars in memory, and whose they are.
#[derive(Debug, Default)]
pub struct Avatars {
    /// By account.
    accounts: BTreeMap<u64, u32>,
    manifest: Load<Arc<Manifest>>,
    /// By avatar.
    pictures: HashMap<u32, Load<Handle>>,
    /// Avatars shown though no account has them: those to choose from.
    wanted: Vec<u32>,
}

/// What to load now.
#[derive(Debug, Default, PartialEq)]
struct Due {
    manifest: bool,
    pictures: Vec<u32>,
}

impl Avatars {
    /// The avatar of each account, as the server last told it.
    pub fn set_accounts(&mut self, accounts: BTreeMap<u64, u32>) {
        self.accounts = accounts;
    }

    /// Avatar `avatar` is now `account`'s, as the server took it; the
    /// default one is none.
    pub fn set_account(&mut self, account: u64, avatar: u32) {
        if u64::from(avatar) == openbnet_social::presence::DEFAULT_AVATAR {
            self.accounts.remove(&account);
        } else {
            self.accounts.insert(account, avatar);
        }
    }

    /// The avatar of `account`: `None` for the default one.
    pub fn of(&self, account: u64) -> Option<u32> {
        self.accounts.get(&account).copied()
    }

    /// The round picture of `account`'s avatar, once it is loaded.
    pub fn picture(&self, account: u64) -> Option<&Handle> {
        self.picture_of(*self.accounts.get(&account)?)
    }

    /// The round picture of avatar `id`, once it is loaded.
    pub fn picture_of(&self, id: u32) -> Option<&Handle> {
        match self.pictures.get(&id)? {
            Load::Ready(handle) => Some(handle),
            _ => None,
        }
    }

    /// The manifest, once it is loaded.
    pub fn manifest(&self) -> Option<&Manifest> {
        match &self.manifest {
            Load::Ready(manifest) => Some(manifest),
            _ => None,
        }
    }

    /// Loads these avatars too, in this order, though no account has them;
    /// and the manifest, should no account have one either.
    pub fn want(&mut self, avatars: Vec<u32>) {
        self.wanted = avatars;
    }

    /// Notes what starts loading now.
    fn due(&mut self, now: u64) -> Due {
        if self.accounts.is_empty() && self.wanted.is_empty() {
            return Due::default();
        }
        let manifest = match &self.manifest {
            Load::Ready(_) => false,
            other => other.due(now),
        };
        if manifest {
            self.manifest = Load::Loading;
            return Due { manifest, pictures: Vec::new() };
        }
        if !matches!(self.manifest, Load::Ready(_)) {
            return Due::default();
        }
        let loading = self.pictures.values().filter(|load| matches!(load, Load::Loading));
        let mut free = PARALLEL.saturating_sub(loading.count());
        let mut pictures: Vec<u32> = Vec::new();
        for id in self.accounts.values().chain(&self.wanted) {
            let load = self.pictures.entry(*id).or_default();
            if free > 0 && load.due(now) {
                *load = Load::Loading;
                pictures.push(*id);
                free -= 1;
            }
        }
        Due { manifest: false, pictures }
    }

    /// Starts loading what is wanted and not loaded yet. Call it again
    /// whenever something has finished.
    pub fn load(&mut self, cache: &Path, transport: &WebTransport) -> Task<Message> {
        let due = self.due(crate::app::unix_now());
        let dir = cache_dir(cache);
        if due.manifest {
            let transport = transport.clone();
            return Task::perform(
                backend::detached(move || {
                    load_manifest(&dir, &transport, SystemTime::now()).map(Arc::new)
                }),
                Message::AvatarManifest,
            );
        }
        let Load::Ready(manifest) = &self.manifest else {
            return Task::none();
        };
        Task::batch(due.pictures.into_iter().map(|id| {
            let (dir, transport, manifest) = (dir.clone(), transport.clone(), manifest.clone());
            Task::perform(
                backend::detached(move || load_picture(&dir, &transport, &manifest, id)),
                move |result| Message::AvatarLoaded { id, result },
            )
        }))
    }

    pub fn manifest_loaded(&mut self, result: Result<Arc<Manifest>, String>) {
        self.manifest.finish(result, crate::app::unix_now());
    }

    pub fn picture_loaded(&mut self, id: u32, result: Result<Handle, String>) {
        self.picture_finished(id, result, crate::app::unix_now());
    }

    fn picture_finished(&mut self, id: u32, result: Result<Handle, String>, now: u64) {
        self.pictures.entry(id).or_default().finish(result, now);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use openbnet_core::transport::MemoryTransport;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef";

    fn manifest_bytes() -> Vec<u8> {
        format!(
            r#"{{"avatarUrl":"/static/avatar/hashed/{{avatarId}}.jpg",
            "avatarHashes":{{"7":"{HASH}","8":"../../etc","x":"{HASH}"}},
            "avatarMetaData":{{"7":{{"name":"Made up"}}}},"avatarCollection":{{}}}}"#
        )
        .into_bytes()
    }

    /// A made-up picture: red, 40 by 30.
    fn picture() -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(40, 30, Rgb([200, 0, 0])))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn the_manifest_says_where_each_picture_is() {
        let manifest = Manifest::parse(&manifest_bytes()).unwrap();
        assert_eq!(
            manifest.picture_url(7).as_deref(),
            Some(&*format!("{ORIGIN}/static/avatar/hashed/{HASH}.jpg"))
        );
        // What does not look like a hash, or a number, is left out.
        assert_eq!(manifest.hashes.len(), 1);
        assert_eq!(manifest.picture_url(8), None);
        assert!(Manifest::parse(b"{}").is_err());
        let elsewhere = br#"{"avatarUrl":"//elsewhere/{avatarId}/../x","avatarHashes":{}}"#;
        assert!(Manifest::parse(elsewhere).is_err());
        let without = br#"{"avatarUrl":"/static/x.jpg","avatarHashes":{}}"#;
        assert!(Manifest::parse(without).is_err());
    }

    #[test]
    fn the_manifest_says_which_avatars_each_game_has() {
        let bytes = format!(
            r#"{{"avatarUrl":"/static/avatar/hashed/{{avatarId}}.jpg",
            "avatarHashes":{{"7":"{HASH}","9":"{HASH}"}},
            "avatarMetaData":{{"7":{{"name":" Made up "}},"9":{{"name":""}}}},
            "avatarCollection":{{"xyz":["9","7","8","9"],"none":["8"],"../a":["7"]}}}}"#
        );
        let manifest = Manifest::parse(bytes.as_bytes()).unwrap();
        // In the manifest's order; without those that have no picture, nor
        // twice, and without games of no plain code.
        let games: Vec<_> = manifest.collections().iter().collect();
        assert_eq!(games, [(&"xyz".to_owned(), &vec![9, 7])]);
        assert_eq!(manifest.name(7), Some("Made up"));
        assert_eq!(manifest.name(9), None);
    }

    #[test]
    fn avatars_to_choose_from_load_though_no_account_has_them() {
        let mut avatars = Avatars::default();
        assert_eq!(avatars.due(1_000), Due::default());
        avatars.want(vec![7, 8]);
        assert!(avatars.due(1_000).manifest);
        avatars.manifest_loaded(Ok(Arc::new(Manifest::parse(&manifest_bytes()).unwrap())));
        assert_eq!(avatars.due(1_000).pictures, [7, 8]);
        avatars.set_account(5, 7);
        assert_eq!(avatars.of(5), Some(7));
        avatars.set_account(5, 1);
        assert_eq!(avatars.of(5), None);
    }

    #[test]
    fn the_manifest_is_kept_and_used_while_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let online = MemoryTransport::new().with(MANIFEST_URL, manifest_bytes());
        let offline = MemoryTransport::new();
        let now = SystemTime::now();
        assert!(load_manifest(dir.path(), &offline, now).is_err());
        let fetched = load_manifest(dir.path(), &online, now).unwrap();
        assert_eq!(load_manifest(dir.path(), &offline, now).unwrap(), fetched);
        // Stale, but still better than nothing.
        let later = now + MANIFEST_FRESH * 2;
        assert_eq!(load_manifest(dir.path(), &offline, later).unwrap(), fetched);
        // But not for longer than 30 days.
        let late = now + KEEP + MANIFEST_FRESH;
        assert!(load_manifest(dir.path(), &offline, late).is_err());
        assert!(!dir.path().join("manifest.json").exists());
    }

    #[test]
    fn pictures_are_fetched_again_after_30_days() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = Manifest::parse(&manifest_bytes()).unwrap();
        let online = MemoryTransport::new().with(manifest.picture_url(7).unwrap(), picture());
        let offline = MemoryTransport::new();
        let path = dir.path().join(format!("{HASH}.jpg"));
        let backdate = |days: u32| {
            let time = SystemTime::now() - MANIFEST_FRESH * days;
            let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_times(std::fs::FileTimes::new().set_modified(time)).unwrap();
        };
        load_picture(dir.path(), &online, &manifest, 7).unwrap();
        backdate(29);
        load_picture(dir.path(), &offline, &manifest, 7).unwrap();
        backdate(31);
        assert!(load_picture(dir.path(), &offline, &manifest, 7).is_err());
        load_picture(dir.path(), &online, &manifest, 7).unwrap();
        load_picture(dir.path(), &offline, &manifest, 7).unwrap();
        backdate(31);
        prune(dir.path(), SystemTime::now());
        assert!(!path.exists());
    }

    #[test]
    fn pictures_are_kept_by_hash_and_come_round() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = Manifest::parse(&manifest_bytes()).unwrap();
        let url = manifest.picture_url(7).unwrap();
        let online = MemoryTransport::new().with(url, picture());
        assert!(load_picture(dir.path(), &online, &manifest, 8).is_err());
        load_picture(dir.path(), &online, &manifest, 7).unwrap();
        assert!(dir.path().join(format!("{HASH}.jpg")).is_file());
        load_picture(dir.path(), &MemoryTransport::new(), &manifest, 7).unwrap();

        let pixels = round(&picture(), 20).unwrap();
        let alpha = |x: usize, y: usize| pixels[(y * 20 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(19, 19)), (0, 0));
        assert_eq!(alpha(10, 10), 255);
        // The edge is smooth.
        assert!((1..255).contains(&alpha(0, 10)));
        assert!((190..=210).contains(&pixels[(10 * 20 + 10) * 4]));
        assert!(round(b"no picture", 20).is_err());
    }

    #[test]
    fn the_manifest_comes_first_then_a_few_pictures_at_a_time() {
        let mut avatars = Avatars::default();
        assert_eq!(avatars.due(0), Due::default());
        avatars.set_accounts((1..=6).map(|account| (account, account as u32 + 10)).collect());
        assert_eq!(avatars.due(0), Due { manifest: true, pictures: vec![] });
        assert_eq!(avatars.due(0), Due::default());
        avatars.manifest.finish(Ok(Arc::new(Manifest::parse(&manifest_bytes()).unwrap())), 0);
        assert_eq!(avatars.due(0).pictures, vec![11, 12, 13, 14]);
        assert!(avatars.due(0).pictures.is_empty());
        avatars.picture_finished(11, Ok(Handle::from_rgba(1, 1, vec![0; 4])), 0);
        avatars.picture_finished(12, Err("gone".to_owned()), 0);
        assert!(avatars.picture(1).is_some() && avatars.picture(2).is_none());
        assert_eq!(avatars.due(1).pictures, vec![15, 16]);
        // One that failed waits a while.
        for id in 13..=16 {
            avatars.picture_finished(id, Err("gone".to_owned()), 0);
        }
        avatars.set_accounts(BTreeMap::from([(2, 12)]));
        assert!(avatars.due(PAUSE - 1).pictures.is_empty());
        assert_eq!(avatars.due(PAUSE).pictures, vec![12]);
    }
}
