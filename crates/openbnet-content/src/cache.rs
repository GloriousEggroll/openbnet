// SPDX-License-Identifier: GPL-3.0-or-later
//! Files kept between runs.
//!
//! - `objects/<md5>`: catalog files, named by their content
//! - `web/<sha256 of the URL>`: images from the publisher's web hosts
//! - `pages/<content id>.json`: game pages as last served
//! - `catalog.json`: which catalog was current
//!
//! Nothing is used or kept for longer than 30 days after it was downloaded,
//! as Blizzard's API terms ask: it is then fetched again. A file's
//! modification time is when it was downloaded.
//!
//! Losing any of it only costs a download, so writing never reports errors
//! and reading treats everything unusable as absent.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use md5::Md5;
use sha2::{Digest, Sha256};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Files downloaded longer ago than this are not used and deleted.
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);

const OBJECTS: &str = "objects";
const WEB: &str = "web";
const PAGES: &str = "pages";
const INDEX: &str = "catalog.json";

#[derive(Debug, Clone)]
pub(crate) struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub(crate) fn new(dir: &Path) -> Cache {
        Cache {
            dir: dir.to_path_buf(),
        }
    }

    /// A catalog file, if the stored copy is intact. `hash` must be valid
    /// ([`is_hash`]).
    pub(crate) fn object(&self, hash: &str, limit: u64) -> Option<Vec<u8>> {
        let bytes = read(&self.dir.join(OBJECTS).join(hash), limit)?;
        (md5_hex(&bytes) == hash).then_some(bytes)
    }

    pub(crate) fn store_object(&self, hash: &str, bytes: &[u8]) {
        write(&self.dir.join(OBJECTS), hash, bytes);
    }

    pub(crate) fn web(&self, url: &str, limit: u64) -> Option<Vec<u8>> {
        read(&self.dir.join(WEB).join(sha256_hex(url)), limit)
    }

    pub(crate) fn store_web(&self, url: &str, bytes: &[u8]) {
        write(&self.dir.join(WEB), &sha256_hex(url), bytes);
    }

    /// `id` must be a valid content ID, which cannot name another directory.
    pub(crate) fn page(&self, id: &str, limit: u64) -> Option<Vec<u8>> {
        read(&self.dir.join(PAGES).join(format!("{id}.json")), limit)
    }

    pub(crate) fn store_page(&self, id: &str, bytes: &[u8]) {
        write(&self.dir.join(PAGES), &format!("{id}.json"), bytes);
    }

    pub(crate) fn index(&self) -> Option<Vec<u8>> {
        read(&self.dir.join(INDEX), 64 * 1024)
    }

    pub(crate) fn store_index(&self, bytes: &[u8]) {
        write(&self.dir, INDEX, bytes);
    }

    /// Deletes what was downloaded too long ago, however lately it was used,
    /// and temporary files of interrupted writes.
    pub(crate) fn prune(&self) {
        let now = SystemTime::now();
        let index = self.dir.join(INDEX);
        if fs::metadata(&index).is_ok_and(|metadata| expired(&metadata, now)) {
            let _ = fs::remove_file(index);
        }
        for name in [OBJECTS, WEB, PAGES] {
            let Ok(entries) = fs::read_dir(self.dir.join(name)) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                if metadata.is_file() && expired(&metadata, now) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
}

/// Whether `text` is an MD5 in lowercase hex, and so safe in paths and URLs.
pub(crate) fn is_hash(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn md5_hex(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

fn sha256_hex(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// Whether a file was downloaded too long ago. One from the future (the
/// clock was wrong) is too: it would otherwise stay for too long. A day's
/// difference is let pass, as files are written while others are looked at.
fn expired(metadata: &fs::Metadata, now: SystemTime) -> bool {
    match metadata.modified().map(|modified| now.duration_since(modified)) {
        Ok(Ok(age)) => age > KEEP,
        Ok(Err(ahead)) => ahead.duration() > DAY,
        Err(_) => true,
    }
}

fn read(path: &Path, limit: u64) -> Option<Vec<u8>> {
    // Checked before opening: opening a FIFO would block.
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit || expired(&metadata, SystemTime::now()) {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Replaces the file in one step, so that concurrent readers and writers
/// (other threads, or another running launcher) only ever see whole files.
fn write(dir: &Path, name: &str, bytes: &[u8]) {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = dir.join(format!(".{name}.{}.{unique}.tmp", std::process::id()));
    let written = File::create(&temporary)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| fs::rename(&temporary, dir.join(name)));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{FileTimes, OpenOptions};

    fn backdate(path: &Path, days: u32) {
        let time = SystemTime::now() - DAY * days;
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_times(FileTimes::new().set_modified(time)).unwrap();
    }

    #[test]
    fn damaged_objects_count_as_absent() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        let hash = md5_hex(b"content");
        assert_eq!(cache.object(&hash, 100), None);
        cache.store_object(&hash, b"content");
        assert_eq!(cache.object(&hash, 100).as_deref(), Some(&b"content"[..]));
        assert_eq!(cache.object(&hash, 3), None);

        fs::write(dir.path().join("objects").join(&hash), b"c0ntent").unwrap();
        assert_eq!(cache.object(&hash, 100), None);
    }

    #[test]
    fn nothing_is_used_or_kept_over_30_days_after_its_download() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        for url in ["old", "used", "new"] {
            cache.store_web(url, b"x");
        }
        cache.store_index(b"{}");
        let path = |url: &str| dir.path().join("web").join(sha256_hex(url));
        let downloaded = |url: &str| fs::metadata(path(url)).unwrap().modified().unwrap();
        backdate(&path("old"), 31);
        backdate(&path("used"), 29);
        backdate(&dir.path().join(INDEX), 31);

        // Reading a file does not make it any younger.
        let before = downloaded("used");
        assert!(cache.web("used", 10).is_some());
        assert_eq!(downloaded("used"), before);
        // Too old is not used, even before it is deleted.
        assert!(cache.web("old", 10).is_none());
        assert!(cache.index().is_none());

        cache.prune();
        assert!(!path("old").exists() && !dir.path().join(INDEX).exists());
        assert!(path("used").exists() && path("new").exists());
        backdate(&path("used"), 31);
        cache.prune();
        assert!(!path("used").exists() && path("new").exists());

        // Downloaded again, it is new.
        cache.store_web("old", b"x");
        assert!(cache.web("old", 10).is_some());
    }

    #[test]
    fn a_file_from_the_future_does_not_stay() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        cache.store_web("x", b"x");
        let path = dir.path().join("web").join(sha256_hex("x"));
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_times(FileTimes::new().set_modified(SystemTime::now() + DAY * 400)).unwrap();
        assert!(cache.web("x", 10).is_none());
        cache.prune();
        assert!(!path.exists());
    }

    #[test]
    fn concurrent_writers_leave_one_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        std::thread::scope(|scope| {
            for byte in 0..8u8 {
                let cache = &cache;
                scope.spawn(move || {
                    for _ in 0..20 {
                        cache.store_web("same", &vec![byte; 50_000]);
                        let seen = cache.web("same", 100_000).unwrap();
                        assert_eq!(seen.len(), 50_000);
                        assert!(seen.iter().all(|b| *b == seen[0]));
                    }
                });
            }
        });
        // No temporary files are left behind.
        assert_eq!(fs::read_dir(dir.path().join("web")).unwrap().count(), 1);
    }

    #[test]
    fn hashes_are_strict() {
        assert!(is_hash("d41d8cd98f00b204e9800998ecf8427e"));
        assert!(!is_hash("D41D8CD98F00B204E9800998ECF8427E"));
        assert!(!is_hash("../../../../../../../../etc/pass"));
        assert!(!is_hash(""));
    }
}
