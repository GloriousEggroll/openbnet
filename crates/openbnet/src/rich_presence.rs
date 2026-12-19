// SPDX-License-Identifier: GPL-3.0-or-later
//! What friends do in their games, in words: "Character Select" under a
//! friend's name, as the official client shows it.
//!
//! A game account's status names a text by its program, a file of that
//! program and a number in the file. The login server says where the file
//! is: on Blizzard's download server, named by its SHA-256, the same for
//! everyone and fetched without signing in. Each is a short list of numbered
//! texts in one language. They are kept in the cache; nothing of them ships
//! with openbnet.
//!
//! The file is XML, `<e id="12">Main Menu</e>` for each text, as it is or
//! behind sixteen bytes that begin with `ZpmC` and are followed by the same
//! compressed with zlib. That was read from the files themselves.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use iced::Task;
use openbnet_core::transport::{HttpTransport, Transport};
use openbnet_social::presence::{RichPresence, program_code};
use openbnet_social::resources::ContentHandle;
use sha2::{Digest, Sha256};

use crate::app::Message;
use crate::backend;

/// Where the files are when the server does not say: its own answer, when
/// this was written.
const ADDRESS: &str = "https://prod.depot.battle.net/${hash}.${usage}";
/// In the address: where the file's hash and its kind go.
const HASH_PLACE: &str = "${hash}";
const USAGE_PLACE: &str = "${usage}";
/// The hosts a file is fetched from: Blizzard's, and no other.
const HOSTS: [&str; 2] = [".battle.net", ".battlenet.com.cn"];

/// Larger is no list of texts: they are a few hundred bytes.
const FILE_LIMIT: u64 = 1 << 20;
/// What a file may unpack to.
const TEXT_LIMIT: u64 = 4 << 20;
/// What a compressed file begins with, before its sixteen bytes end.
const PACKED: &[u8] = b"ZpmC";
const PACKED_HEAD: usize = 16;
/// A file is deleted from the cache this long after it was downloaded.
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// How long a file that failed is left alone, in seconds.
const PAUSE: u64 = 5 * 60;

/// The texts of one file, by their number.
pub type Table = HashMap<u32, String>;

/// A program's file of texts: which one it is, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub program: u32,
    pub stream: u32,
    /// The SHA-256 of the file: 64 hexadecimal digits.
    hash: String,
    /// What kind of file it is: the end of its name.
    usage: String,
    url: String,
}

impl File {
    /// The file the server named for `stream` of `program`. Fails where
    /// what it said cannot be a file of Blizzard's: the hash goes into a
    /// file name, and the address is fetched.
    pub fn new(program: u32, stream: u32, handle: &ContentHandle) -> Result<File, String> {
        if handle.hash.len() != 32 {
            return Err("its hash is not a SHA-256".to_owned());
        }
        let usage = program_code(handle.usage);
        if usage.is_empty() || !usage.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err("its kind is not letters".to_owned());
        }
        let hash = hex::encode(&handle.hash);
        let address = handle.url.as_deref().unwrap_or(ADDRESS);
        let url = address.replace(HASH_PLACE, &hash).replace(USAGE_PLACE, &usage);
        let plain = |c: char| c.is_ascii_alphanumeric() || "/._-:".contains(c);
        let host = url.strip_prefix("https://").and_then(|rest| rest.split('/').next());
        let ours = host.is_some_and(|host| HOSTS.iter().any(|end| host.ends_with(end)));
        if !ours || !url.chars().all(plain) || url.contains("..") || !url.contains(&hash) {
            return Err("its address is not one of Blizzard's download servers".to_owned());
        }
        Ok(File { program, stream, hash, usage, url })
    }

    fn name(&self) -> String {
        format!("{}.{}", self.hash, self.usage)
    }
}

/// Reads a file of texts. What is not a numbered text is left out.
pub fn parse(bytes: &[u8]) -> Result<Table, String> {
    let unpacked;
    let xml = if bytes.starts_with(PACKED) {
        let packed = bytes.get(PACKED_HEAD..).ok_or("the file of texts is cut short")?;
        let mut text = Vec::new();
        let mut reader = flate2::read::ZlibDecoder::new(packed).take(TEXT_LIMIT + 1);
        reader
            .read_to_end(&mut text)
            .map_err(|error| format!("the file of texts does not unpack: {error}"))?;
        if text.len() as u64 > TEXT_LIMIT {
            return Err("the file of texts unpacks to too much".to_owned());
        }
        unpacked = text;
        &unpacked[..]
    } else {
        bytes
    };
    let xml = std::str::from_utf8(xml).map_err(|_| "the file of texts is not text")?;
    let document = roxmltree::Document::parse(xml)
        .map_err(|error| format!("the file of texts is not as expected: {error}"))?;
    let entries = document.root_element().children().filter(|node| node.has_tag_name("e"));
    let table = entries.filter_map(|entry| {
        let id = entry.attribute("id")?.trim().parse().ok()?;
        let text = entry.text()?.trim();
        (!text.is_empty()).then(|| (id, text.to_owned()))
    });
    Ok(table.collect())
}

/// Whether a text is whole as it is. One with a place for a value in it
/// (`{0}`, `%s`, `$1`) is not: where those values are is not known, so it
/// is not shown.
fn is_whole(text: &str) -> bool {
    let after_percent = text.split('%').skip(1).any(|rest| {
        rest.chars().next().is_some_and(|next| next.is_ascii_alphanumeric())
    });
    !(text.contains('{') || text.contains('$') || after_percent)
}

/// Where the files are kept, in openbnet's cache.
pub fn cache_dir(cache: &Path) -> PathBuf {
    cache.join("rich-presence")
}

fn matches(bytes: &[u8], hash: &str) -> bool {
    hex::encode(Sha256::digest(bytes)) == hash
}

/// Writes a file whole or not at all.
fn keep(path: &Path, bytes: &[u8]) {
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
        let part = path.with_extension("part");
        std::fs::write(&part, bytes)?;
        std::fs::rename(&part, path)
    });
    if let Err(error) = written {
        eprintln!("openbnet: a file of status texts could not be kept in the cache: {error}");
    }
}

/// Deletes what was downloaded too long ago.
fn prune(dir: &Path, now: SystemTime) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry.metadata().is_ok_and(|found| {
            let age = found.modified().ok().and_then(|modified| now.duration_since(modified).ok());
            found.is_file() && age.is_some_and(|age| age > KEEP)
        });
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The texts of `file`, from the cache or else fetched. Only a file that is
/// what its name says is used: its name is its hash. Slow: not for the UI
/// thread.
pub fn load(dir: &Path, transport: &dyn Transport, file: &File) -> Result<Table, String> {
    prune(dir, SystemTime::now());
    let path = dir.join(file.name());
    let kept = std::fs::read(&path).ok().filter(|bytes| matches(bytes, &file.hash));
    let bytes = match kept {
        Some(bytes) => bytes,
        None => {
            let bytes =
                transport.get(&file.url, FILE_LIMIT).map_err(|error| error.to_string())?;
            if !matches(&bytes, &file.hash) {
                return Err("the file of texts is not the one the server named".to_owned());
            }
            // Only what can be read is kept.
            parse(&bytes)?;
            keep(&path, &bytes);
            bytes
        }
    };
    parse(&bytes)
}

#[derive(Debug, Clone)]
enum Load {
    Idle,
    Loading,
    Ready(Arc<Table>),
    /// At this time, in seconds since the Unix epoch.
    Failed(u64),
}

/// The texts in memory, by program and file.
#[derive(Debug, Default)]
pub struct Texts {
    files: HashMap<(u32, u32), (File, Load)>,
}

impl Texts {
    /// Notes where the texts of a program's file are. One already known is
    /// kept as it is, unless the file is now another.
    pub fn found(&mut self, file: File) {
        let key = (file.program, file.stream);
        if self.files.get(&key).is_none_or(|(known, _)| *known != file) {
            self.files.insert(key, (file, Load::Idle));
        }
    }

    /// The files to load now.
    fn due(&mut self, now: u64) -> Vec<File> {
        let mut due = Vec::new();
        for (file, load) in self.files.values_mut() {
            let start = match load {
                Load::Idle => true,
                Load::Failed(at) => now < *at || now - *at >= PAUSE,
                Load::Loading | Load::Ready(_) => false,
            };
            if start {
                *load = Load::Loading;
                due.push(file.clone());
            }
        }
        due
    }

    /// Starts loading what is known and not loaded yet.
    pub fn load(&mut self, cache: &Path, transport: &HttpTransport) -> Task<Message> {
        let dir = cache_dir(cache);
        Task::batch(self.due(crate::app::unix_now()).into_iter().map(|file| {
            let (dir, transport, job) = (dir.clone(), transport.clone(), file.clone());
            Task::perform(
                backend::detached(move || load(&dir, &transport, &job).map(Arc::new)),
                move |result| Message::StatusTexts { file: file.clone(), result },
            )
        }))
    }

    pub fn loaded(&mut self, file: &File, result: Result<Arc<Table>, String>) {
        self.finished(file, result, crate::app::unix_now());
    }

    fn finished(&mut self, file: &File, result: Result<Arc<Table>, String>, now: u64) {
        // One that was replaced meanwhile is of no use.
        let Some((known, load)) = self.files.get_mut(&(file.program, file.stream)) else {
            return;
        };
        if known != file {
            return;
        }
        *load = match result {
            Ok(table) => Load::Ready(table),
            Err(error) => {
                let program = program_code(file.program);
                eprintln!("openbnet: the status texts of {program} could not be loaded: {error}");
                Load::Failed(now)
            }
        };
    }

    /// What a rich presence says, once its file is loaded. `None` too for a
    /// text with a place for a value: see [`is_whole`].
    pub fn text(&self, key: RichPresence) -> Option<&str> {
        match &self.files.get(&(key.program, key.stream))?.1 {
            Load::Ready(table) => table.get(&key.id).map(String::as_str).filter(|text| is_whole(text)),
            _ => None,
        }
    }

    /// The texts of a file that are not whole: for finding out how they are
    /// filled. They are Blizzard's public texts, about nobody.
    pub fn with_places(table: &Table) -> Vec<(u32, &str)> {
        let mut found: Vec<(u32, &str)> = table
            .iter()
            .filter(|(_, text)| !is_whole(text))
            .map(|(id, text)| (*id, text.as_str()))
            .collect();
        found.sort_unstable();
        found
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use openbnet_core::transport::MemoryTransport;

    use super::*;

    const PLAIN: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Locale locale=\"enUS\" \
        xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
        xsi:noNamespaceSchemaLocation=\"l10n_output.xsd\">\n\t<e id=\"0\">In the Shop</e>\n\
        \t<e id=\"12\">Rock &amp; Roll</e>\n\t<e id=\"13\">Round {0} of {1}</e>\n\t<e>No number</e>\n\
        \t<e id=\"14\"></e>\n</Locale>\n";

    fn packed(xml: &str) -> Vec<u8> {
        let mut file = PACKED.to_vec();
        file.extend([0; 4]);
        file.extend((xml.len() as u64).to_le_bytes());
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
        encoder.write_all(xml.as_bytes()).unwrap();
        file.extend(encoder.finish().unwrap());
        file
    }

    fn handle(bytes: &[u8], url: Option<&str>) -> ContentHandle {
        ContentHandle {
            region: u32::from_be_bytes(*b"\0\0US"),
            usage: u32::from_be_bytes(*b"exam"),
            hash: Sha256::digest(bytes).to_vec(),
            url: url.map(str::to_owned),
        }
    }

    fn key(id: u32) -> RichPresence {
        RichPresence { program: 7, stream: 9, id }
    }

    #[test]
    fn a_file_of_texts_is_read_as_it_is_or_unpacked() {
        let plain = parse(PLAIN.as_bytes()).unwrap();
        assert_eq!(plain.len(), 3);
        assert_eq!(plain[&0], "In the Shop");
        assert_eq!(plain[&12], "Rock & Roll");
        assert_eq!(parse(&packed(PLAIN)).unwrap(), plain);
        // Not a file of texts.
        assert!(parse(b"ZpmC").is_err());
        assert!(parse(&[PACKED, &[0; 12], b"not zlib"].concat()).is_err());
        assert!(parse(b"<html>").is_err());
        assert!(parse(&[0xff, 0xfe]).is_err());
    }

    #[test]
    fn a_file_is_fetched_from_blizzard_s_servers_only() {
        let hash = hex::encode(Sha256::digest(PLAIN.as_bytes()));
        // Where the server names no address, the one it gave before.
        let file = File::new(7, 9, &handle(PLAIN.as_bytes(), None)).unwrap();
        assert_eq!(file.url, format!("https://prod.depot.battle.net/{hash}.exam"));
        let other = "https://eu.depot.battle.net/files/${hash}.${usage}";
        let file = File::new(7, 9, &handle(PLAIN.as_bytes(), Some(other))).unwrap();
        assert_eq!(file.url, format!("https://eu.depot.battle.net/files/{hash}.exam"));
        for address in [
            "http://prod.depot.battle.net/${hash}.${usage}",
            "https://example.com/${hash}.${usage}",
            "https://battle.net.example.com/${hash}.${usage}",
            "https://prod.depot.battle.net/../${hash}.${usage}",
            "https://prod.depot.battle.net/${hash}.${usage}?x=1",
            "https://prod.depot.battle.net/fixed.file",
            "https://user@prod.depot.battle.net/${hash}",
        ] {
            let refused = File::new(7, 9, &handle(PLAIN.as_bytes(), Some(address)));
            assert!(refused.is_err(), "{address}");
        }
        let mut short = handle(PLAIN.as_bytes(), None);
        short.hash.truncate(16);
        assert!(File::new(7, 9, &short).is_err());
        let mut odd = handle(PLAIN.as_bytes(), None);
        odd.usage = u32::from_be_bytes(*b"a/..");
        assert!(File::new(7, 9, &odd).is_err());
    }

    #[test]
    fn texts_are_loaded_once_checked_against_their_hash_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = packed(PLAIN);
        let file = File::new(7, 9, &handle(&bytes, None)).unwrap();
        let transport = MemoryTransport::new().with(file.url.clone(), bytes.clone());
        let table = load(dir.path(), &transport, &file).unwrap();
        assert_eq!(table[&0], "In the Shop");
        assert!(dir.path().join(file.name()).is_file());
        // The second time from the cache: nothing is there to fetch.
        assert_eq!(load(dir.path(), &MemoryTransport::new(), &file).unwrap(), table);

        // A file that is not what its name says is neither used nor kept.
        let wrong = File { hash: "0".repeat(64), ..file.clone() };
        let transport = MemoryTransport::new().with(wrong.url.clone(), bytes);
        assert!(load(dir.path(), &transport, &wrong).is_err());
        assert!(!dir.path().join(wrong.name()).exists());
        // One in the cache that was changed is fetched again.
        std::fs::write(dir.path().join(file.name()), b"changed").unwrap();
        assert!(load(dir.path(), &MemoryTransport::new(), &file).is_err());
    }

    #[test]
    fn a_text_shows_once_its_file_is_loaded_and_only_when_it_is_whole() {
        let file = File::new(7, 9, &handle(PLAIN.as_bytes(), None)).unwrap();
        let mut texts = Texts::default();
        assert_eq!(texts.text(key(0)), None);
        texts.found(file.clone());
        assert_eq!(texts.due(100), vec![file.clone()]);
        // Loading: not started twice, and nothing to show yet.
        texts.found(file.clone());
        assert!(texts.due(100).is_empty());
        assert_eq!(texts.text(key(0)), None);
        let table = Arc::new(parse(PLAIN.as_bytes()).unwrap());
        texts.finished(&file, Ok(table.clone()), 100);
        assert_eq!(texts.text(key(0)), Some("In the Shop"));
        assert_eq!(texts.text(key(99)), None);
        // One with places for values is not shown: they are not known.
        assert_eq!(texts.text(key(13)), None);
        assert_eq!(Texts::with_places(&table), vec![(13, "Round {0} of {1}")]);
        assert_eq!(texts.text(RichPresence { stream: 8, ..key(0) }), None);
    }

    #[test]
    fn a_file_that_failed_is_tried_again_later_and_a_new_one_replaces_the_old() {
        let file = File::new(7, 9, &handle(PLAIN.as_bytes(), None)).unwrap();
        let mut texts = Texts::default();
        texts.found(file.clone());
        texts.due(100);
        texts.finished(&file, Err("expected by this test".to_owned()), 100);
        assert!(texts.due(100 + PAUSE - 1).is_empty());
        assert_eq!(texts.due(100 + PAUSE), vec![file.clone()]);
        // The program's file is another now: the answer for the old one,
        // which comes late, is dropped.
        let newer = File::new(7, 9, &handle(b"another", None)).unwrap();
        texts.found(newer.clone());
        texts.finished(&file, Ok(Arc::new(parse(PLAIN.as_bytes()).unwrap())), 200);
        assert_eq!(texts.text(key(0)), None);
        assert_eq!(texts.due(200), vec![newer]);
    }

    #[test]
    fn whole_texts_have_no_place_for_a_value() {
        for whole in ["Main Menu", "Forever", "100% done", "5 % left", "Rock & Roll"] {
            assert!(is_whole(whole), "{whole}");
        }
        for open in ["Round {0}", "Playing %s", "In $1", "%1$s wins"] {
            assert!(!is_whole(open), "{open}");
        }
    }
}
