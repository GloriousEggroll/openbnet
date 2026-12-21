// SPDX-License-Identifier: GPL-3.0-or-later
//! Installs the games in [`openbnet_core::classic`], as the publisher's
//! downloader and installer do.
//!
//! The publisher's page gives out a small Windows program for each language,
//! which downloads the installer. Behind its code that program has blocks of
//! data: a BitTorrent description of the installer's files, and a cookie
//! that lets one download them for some days. With `use pieces` in the
//! description, its pieces are files on a web server, named by their
//! numbers. So the program is only read here, and never run.
//!
//! Of the files, only the archive with the game is wanted. What goes where
//! is in the installer's own list, `InstallerFileList.xml` in that archive:
//! two of its folders are the game's, the files of a third go into one of the
//! game's archives, and so do the CD key and its owner.

mod key;
mod mpq;

use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use openbnet_core::classic::{self as games, Classic, OWNER_FILE, PROGRAM, TOME};
use openbnet_core::transport::Transport;
use sha1::{Digest, Sha1};

use crate::job::{bytes, check};
use crate::progress::{Counters, State};
use crate::{Error, Order, disk, pool};

const PAGE: &str = "https://downloader.battle.net/download/getLegacy";
/// The file `name` in the archive at `path`, of the kind that Blizzard's
/// older games and its launcher keep their files in.
pub fn file_in_archive(path: &std::path::Path, name: &str) -> std::io::Result<Vec<u8>> {
    let mut file = Vec::new();
    mpq::Archive::open(path)?.copy(name, &mut file)?;
    Ok(file)
}

/// The program is less than 3 MB.
const PROGRAM_LIMIT: u64 = 32 << 20;
/// They are 256 KB.
const PIECE_LIMIT: u64 = 16 << 20;
const HASH: usize = 20;
const ATTEMPTS: u32 = 4;
/// Kept free beyond what the download needs.
const RESERVE: u64 = 256 << 20;

/// Downloads the installer of `classic`, and that of its expansion if the
/// order asks for it (its tag is the expansion's product), each into its own
/// folder: one download, of all that is missing. That of a game that is in
/// the folder already is left out.
pub(crate) fn run(
    classic: &Classic,
    order: &Order,
    transport: &dyn Transport,
    counters: &Counters,
) -> Result<(), Error> {
    let expansion = games::expansion_of(classic.product).filter(|expansion| {
        order.packs.as_ref().is_some_and(|packs| packs.get(expansion.product) == Some(&true))
    });
    let is_there = classic.needs.is_none() && classic.version_in(&order.root).is_some();
    let wanted: Vec<&Classic> =
        [(!is_there).then_some(classic), expansion].into_iter().flatten().collect();
    let mut downloads = Vec::new();
    for game in wanted {
        let url = format!("{PAGE}?os=win&locale={}&product={}", order.locale, game.code);
        let program = transport.get_page(&url, PROGRAM_LIMIT)?;
        let installer = Installer::read(&program).ok_or(Error::Incomplete)?;
        drop(program);
        check(counters)?;
        let root = game.download_in(&order.root);
        let found = pool::map(&installer.pieces(), pool::LARGE, counters, |piece| {
            Ok(installer.is_there(&root, *piece))
        })?;
        let missing: Vec<usize> = installer
            .pieces()
            .into_iter()
            .zip(found)
            .filter(|(_, there)| !there)
            .map(|it| it.0)
            .collect();
        downloads.push((installer, root, missing));
    }
    let of = |installer: &Installer, pieces: &[usize]| -> u64 {
        pieces.iter().map(|piece| installer.piece_size(*piece)).sum()
    };
    let size: u64 = downloads.iter().map(|(it, _, _)| of(it, &it.pieces())).sum();
    let left: u64 = downloads.iter().map(|(it, _, missing)| of(it, missing)).sum();
    if let Some(free) = disk::free_space(&order.root)
        && free < left.saturating_add(RESERVE)
    {
        return Err(Error::Space { needed: bytes(left + RESERVE), free: bytes(free) });
    }
    for (total, done) in [
        (&counters.download_total, &counters.downloaded),
        (&counters.write_total, &counters.written),
    ] {
        total.store(size, Ordering::Relaxed);
        done.store(size - left, Ordering::Relaxed);
    }
    counters.set(State::Downloading);
    for (installer, root, missing) in downloads {
        download(&installer, &root, missing, transport, counters)?;
    }
    counters.set(State::Finishing);
    Ok(())
}

/// Downloads the pieces `missing` of the installer into `root`.
fn download(
    installer: &Installer,
    root: &Path,
    missing: Vec<usize>,
    transport: &dyn Transport,
    counters: &Counters,
) -> Result<(), Error> {
    let path = root.join(TOME);
    let open = || {
        fs::create_dir_all(root)?;
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
        file.set_len(installer.tome().size)?;
        Ok(file)
    };
    let file = open().map_err(|error| Error::write(&path, error))?;
    pool::run(missing.into(), pool::LARGE, counters, |piece, _| {
        let content = installer.load(piece, transport, counters)?;
        let size = content.len() as u64;
        counters.downloaded.fetch_add(size, Ordering::Relaxed);
        if let Some(part) = installer.part(piece) {
            file.write_all_at(&content[part.in_piece..][..part.size], part.in_file)
                .map_err(|error| Error::write(&path, error))?;
        }
        counters.written.fetch_add(size, Ordering::Relaxed);
        Ok(())
    })?;
    file.sync_data().map_err(|error| Error::write(&path, error))
}

/// Unpacks the downloaded game into `root`, where the one it adds to is
/// already, and writes `cd_key` and its `owner` into it. The download is gone
/// after that. If it fails, the folder is as before.
pub fn set_up(classic: &Classic, root: &Path, cd_key: &str, owner: &str) -> Result<(), Error> {
    let download = classic.download_in(root);
    let tome = download.join(TOME);
    let tome = mpq::Archive::open(&tome).map_err(|error| Error::write(&tome, error))?;
    let unpacked = download.join("unpacked");
    let failed = |error| Error::write(&unpacked, error);
    if unpacked.exists() {
        fs::remove_dir_all(&unpacked).map_err(failed)?;
    }
    fs::create_dir(&unpacked).map_err(failed)?;

    let names = tome.names().map_err(failed)?;
    let of = |folder: &str, name: &str| {
        let rest = name.strip_prefix(folder)?.strip_prefix('\\')?;
        is_name(rest).then(|| rest.to_owned())
    };
    let mut files = Vec::new();
    for name in &names {
        let Some(plain) = of("Common", name).or_else(|| of("PC", name)) else { continue };
        let path = unpacked.join(&plain);
        let write = || {
            let mut file = File::create(&path)?;
            tome.copy(name, &mut file)?;
            file.sync_data()
        };
        write().map_err(|error| Error::write(&path, error))?;
        files.push(plain);
    }
    let container = unpacked.join(classic.container);
    if !container.exists() {
        // One of the game that this adds to.
        let there = disk::place(root, Path::new(classic.container));
        fs::copy(&there, &container).map_err(|error| Error::write(&there, error))?;
        files.push(classic.container.to_owned());
    }
    let is_complete = [classic.file, classic.container, PROGRAM]
        .iter()
        .all(|wanted| files.iter().any(|file| file.eq_ignore_ascii_case(wanted)));
    let (Some(cd_key), Some(owner), true) = (key::encrypted(cd_key), key::encrypted(owner), is_complete)
    else {
        return Err(Error::Incomplete);
    };

    let mut parts = Vec::new();
    for name in &names {
        if let Some(plain) = of(classic.parts, name) {
            let mut content = Vec::new();
            tome.copy(name, &mut content).map_err(failed)?;
            parts.push((plain, content));
        }
    }
    let parts = parts.iter().map(|(name, content)| (name.as_str(), &content[..]));
    let secrets = [(classic.key_file, &cd_key[..]), (OWNER_FILE, &owner[..])];
    mpq::Archive::open_to_add(&container)
        .and_then(|mut archive| archive.add(parts.chain(secrets)))
        .map_err(|error| Error::write(&container, error))?;

    // The program last: with it, the game counts as installed.
    files.sort_by_key(|file| file.eq_ignore_ascii_case(PROGRAM));
    for file in &files {
        let place = disk::place(root, Path::new(file));
        fs::rename(unpacked.join(file), &place).map_err(|error| Error::write(&place, error))?;
    }
    if let Err(error) = fs::remove_dir_all(&download) {
        eprintln!("openbnet: {} could not be deleted: {error}", download.display());
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Described {
    path: PathBuf,
    size: u64,
    /// Where it begins in all of the files, one after the other.
    start: u64,
}

/// What the archive has of a piece.
struct Part {
    in_piece: usize,
    in_file: u64,
    size: usize,
}

/// What the program has to say about the installer.
#[derive(Debug, PartialEq, Eq)]
struct Installer {
    /// The folder of the pieces on the server.
    server: String,
    cookie: String,
    files: Vec<Described>,
    /// Which of them is the archive with the game.
    tome: usize,
    size: u64,
    piece: u64,
    hashes: Vec<u8>,
}

impl Installer {
    /// `None` if `program` is not as expected in any way.
    fn read(program: &[u8]) -> Option<Installer> {
        let torrent = block(program, b"PSER")?;
        let cookie = std::str::from_utf8(block(program, b"IKOC")?).ok()?;
        let plain = |c: char| c.is_ascii_graphic() && !matches!(c, ';' | ',' | '"' | '\\');
        if !cookie.contains('=') || !cookie.chars().all(plain) {
            return None;
        }
        let (torrent, _) = Value::read(torrent, 0)?;
        if torrent.get("use pieces")?.number()? != 1 {
            return None;
        }
        let server = torrent.get("direct download")?.text()?.trim_end_matches('/');
        if !is_publishers(server) {
            return None;
        }
        let info = torrent.get("info")?;
        let piece = info.get("piece length")?.number().filter(|size| (1..=PIECE_LIMIT).contains(size))?;
        let mut files = Vec::new();
        let mut size = 0u64;
        for file in info.get("files")?.list()? {
            let length = file.get("length")?.number()?;
            let mut path = PathBuf::new();
            for part in file.get("path")?.list()? {
                path.push(part.text().filter(|part| is_name(part))?);
            }
            if path.as_os_str().is_empty() {
                return None;
            }
            files.push(Described { path, size: length, start: size });
            size = size.checked_add(length)?;
        }
        let hashes = info.get("pieces")?.bytes()?.to_vec();
        let tome = files.iter().position(|file| file.path == Path::new(TOME))?;
        let fits = hashes.len() % HASH == 0
            && (hashes.len() / HASH) as u64 == size.div_ceil(piece);
        fits.then(|| Installer {
            server: server.to_owned(),
            cookie: cookie.to_owned(),
            tome,
            files,
            size,
            piece,
            hashes,
        })
    }

    fn tome(&self) -> &Described {
        &self.files[self.tome]
    }

    /// The pieces that the archive is in.
    fn pieces(&self) -> Vec<usize> {
        (0..self.hashes.len() / HASH).filter(|piece| self.part(*piece).is_some()).collect()
    }

    fn piece_size(&self, piece: usize) -> u64 {
        self.piece.min(self.size - piece as u64 * self.piece)
    }

    fn is_right(&self, piece: usize, content: &[u8]) -> bool {
        Sha1::digest(content)[..] == self.hashes[piece * HASH..][..HASH]
    }

    fn part(&self, piece: usize) -> Option<Part> {
        let (tome, start) = (self.tome(), piece as u64 * self.piece);
        let from = start.max(tome.start);
        let to = (start + self.piece_size(piece)).min(tome.start + tome.size);
        (from < to).then(|| Part {
            in_piece: (from - start) as usize,
            in_file: from - tome.start,
            size: (to - from) as usize,
        })
    }

    /// Whether an earlier run left a piece in `folder`. The first and the
    /// last are shared with other files, so they cannot be told.
    fn is_there(&self, folder: &Path, piece: usize) -> bool {
        let size = self.piece_size(piece) as usize;
        let Some(part) = self.part(piece).filter(|part| part.size == size) else {
            return false;
        };
        let mut content = vec![0; size];
        File::open(folder.join(TOME))
            .is_ok_and(|file| file.read_exact_at(&mut content, part.in_file).is_ok())
            && self.is_right(piece, &content)
    }

    fn load(
        &self,
        piece: usize,
        transport: &dyn Transport,
        counters: &Counters,
    ) -> Result<Vec<u8>, Error> {
        let url = format!("{}/{piece}", self.server);
        let mut attempt = 1;
        loop {
            check(counters)?;
            let error = match transport.get_with_cookie(&url, &self.cookie, self.piece) {
                Ok(content) if self.is_right(piece, &content) => return Ok(content),
                Ok(_) => Error::Incomplete,
                Err(error) => error.into(),
            };
            if attempt == ATTEMPTS {
                return Err(error);
            }
            thread::sleep(Duration::from_millis(400 << attempt));
            attempt += 1;
        }
    }
}

/// Whether the cookie may go to `url`. It is one of the publisher's servers,
/// which has no HTTPS of its own; the hashes say whether the content is
/// right, and came over HTTPS.
fn is_publishers(url: &str) -> bool {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"));
    let host = rest.and_then(|rest| rest.split('/').next()).unwrap_or_default();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    host.chars().all(is_plain)
        && [".blizzard.com", ".blizzard.com.edgesuite.net", ".battle.net"]
            .iter()
            .any(|end| host.ends_with(end))
}

/// Whether a file or folder may be called so.
fn is_name(name: &str) -> bool {
    !name.contains(['\\', '\0'])
        && matches!(
            Path::new(name).components().collect::<Vec<_>>()[..],
            [Component::Normal(only)] if only == name
        )
}

/// The block called `wanted` at the end of `program`. Each is followed by
/// its name and its length, which is negative.
fn block<'a>(program: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    let mut rest = program;
    loop {
        let (before, length) = rest.split_last_chunk::<4>()?;
        let (before, name) = before.split_last_chunk::<4>()?;
        let length = usize::try_from(i32::from_le_bytes(*length).checked_neg()?).ok()?;
        let start = before.len().checked_sub(length)?;
        if !name.iter().all(u8::is_ascii_uppercase) {
            return None;
        }
        if name == wanted {
            return Some(&before[start..]);
        }
        rest = &before[..start];
    }
}

/// How deep lists and dictionaries may be in each other.
const DEPTH: usize = 8;

/// A value as BitTorrent writes it.
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    List(Vec<Value<'a>>),
    Dictionary(Vec<(&'a [u8], Value<'a>)>),
}

impl<'a> Value<'a> {
    /// The value that `data` begins with, and what follows it.
    fn read(data: &'a [u8], depth: usize) -> Option<(Value<'a>, &'a [u8])> {
        if depth > DEPTH {
            return None;
        }
        let number = |data: &'a [u8], end: u8| {
            let at = data.iter().take(21).position(|byte| *byte == end)?;
            let digits = std::str::from_utf8(&data[..at]).ok()?;
            Some((digits.parse::<u64>().ok()?, &data[at + 1..]))
        };
        match data.split_first()? {
            (b'i', rest) => number(rest, b'e').map(|(value, rest)| (Value::Number(value), rest)),
            (kind @ (b'l' | b'd'), mut rest) => {
                let (mut list, mut pairs) = (Vec::new(), Vec::new());
                while *rest.first()? != b'e' {
                    let (value, after) = Value::read(rest, depth + 1)?;
                    rest = after;
                    if *kind == b'l' {
                        list.push(value);
                    } else {
                        let (of, after) = Value::read(rest, depth + 1)?;
                        rest = after;
                        pairs.push((value.bytes()?, of));
                    }
                }
                let value =
                    if *kind == b'l' { Value::List(list) } else { Value::Dictionary(pairs) };
                Some((value, &rest[1..]))
            }
            _ => {
                let (length, rest) = number(data, b':')?;
                let length = usize::try_from(length).ok().filter(|it| *it <= rest.len())?;
                let (bytes, rest) = rest.split_at(length);
                Some((Value::Bytes(bytes), rest))
            }
        }
    }

    fn get(&self, name: &str) -> Option<&Value<'a>> {
        let Value::Dictionary(pairs) = self else { return None };
        pairs.iter().find(|(key, _)| *key == name.as_bytes()).map(|(_, value)| value)
    }

    fn number(&self) -> Option<u64> {
        if let Value::Number(number) = self { Some(*number) } else { None }
    }

    fn bytes(&self) -> Option<&'a [u8]> {
        if let Value::Bytes(bytes) = self { Some(bytes) } else { None }
    }

    fn text(&self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    fn list(&self) -> Option<&[Value<'a>]> {
        if let Value::List(list) = self { Some(list) } else { None }
    }
}

#[cfg(test)]
#[path = "classic_tests.rs"]
mod tests;
