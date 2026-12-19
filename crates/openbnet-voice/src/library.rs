// SPDX-License-Identifier: GPL-3.0-or-later
//! Vivox's library for Linux: getting it from Unity, and knowing it again.
//!
//! Unity gives it out inside a package for its game engine, 610 MB for
//! every system there is, of which Linux's library is 20 MB at the end. A
//! gzip file can only be unpacked from its start, but for one thing: where
//! a block of it starts on a whole byte, the rest unpacks from there, save
//! for references to the 32 KB before it. Such a place is known
//! ([`FROM`]), far enough ahead of the library that nothing in the library
//! refers back behind it. So 13 MB are downloaded, and the SHA-256 of what
//! comes out says whether it is the library.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use openbnet_core::transport::Transport;
use sha2::{Digest, Sha256};

/// Unity's package `com.unity.services.vivox` 16.13.0.
pub const PACKAGE: &str = "https://download.packages.unity.com/com.unity.services.vivox/-/\
                           com.unity.services.vivox-16.13.0.tgz";
/// Where in it a block starts on a whole byte.
const FROM: u64 = 597_610_177;
/// Where its packed data ends.
const TO: u64 = 610_484_738;
/// How much comes out between there and the library.
const BEFORE: usize = 2_002_944;
const SIZE: usize = 20_225_496;
const SHA256: &str = "ff03c9e5f5641f8abb583e3d9e7e7600e17ea3ef216afb1beb215f997efd7a1b";
/// Downloaded in parts of this many bytes, for the progress.
const PART: u64 = 1 << 20;

/// How much is downloaded.
pub const DOWNLOAD: u64 = TO - FROM;

/// The library's file name here, with its version.
const FILE: &str = "libvivoxsdk-5.29.0.so";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Unity's server was not reached.
    Offline(String),
    /// What came is not the library.
    Wrong,
    /// It could not be saved.
    Disk(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Offline(why) => write!(f, "the download failed: {why}"),
            Error::Wrong => write!(f, "what was downloaded is not the library"),
            Error::Disk(why) => write!(f, "the library could not be saved: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Where the library is kept in openbnet's data folder.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("voice").join(FILE)
}

/// Whether it is there.
pub fn installed(data_dir: &Path) -> bool {
    fs::metadata(path(data_dir)).is_ok_and(|meta| meta.len() == SIZE as u64)
}

/// Whether a file is the very library that is known.
pub fn is_genuine(path: &Path) -> io::Result<bool> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 18];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&hash.finalize()) == SHA256),
            read => hash.update(&buffer[..read]),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Downloads the library into openbnet's data folder; `progress` is told
/// how many bytes of [`DOWNLOAD`] have come.
pub fn install(
    transport: &dyn Transport,
    data_dir: &Path,
    mut progress: impl FnMut(u64),
) -> Result<(), Error> {
    let mut packed = Vec::with_capacity(DOWNLOAD as usize);
    let mut at = FROM;
    while at < TO {
        let length = PART.min(TO - at);
        let part = transport.get_range(PACKAGE, at, length);
        packed.extend(part.map_err(|error| Error::Offline(error.to_string()))?);
        at += length;
        progress(at - FROM);
    }
    let library = unpack(&packed, BEFORE, SIZE).ok_or(Error::Wrong)?;
    if hex(&Sha256::digest(&library)) != SHA256 {
        return Err(Error::Wrong);
    }
    save(&path(data_dir), &library).map_err(|error| Error::Disk(error.to_string()))
}

/// Takes the library away again.
pub fn remove(data_dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(data_dir.join("voice")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn save(path: &Path, library: &[u8]) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    // Whole, or not there.
    let part = path.with_extension("part");
    let mut file = fs::File::create(&part)?;
    file.write_all(library)?;
    file.sync_all()?;
    fs::rename(part, path)
}

/// `size` bytes of what `packed` unpacks to, after `before` of it. The 32
/// KB that the first blocks may refer back to stand as zeros.
fn unpack(packed: &[u8], before: usize, size: usize) -> Option<Vec<u8>> {
    const WINDOW: usize = 32 << 10;
    // A block of zeros, not packed, ahead of the rest.
    let length = WINDOW as u16;
    let mut zeros = vec![0];
    zeros.extend(length.to_le_bytes());
    zeros.extend((!length).to_le_bytes());
    zeros.resize(5 + WINDOW, 0);
    let mut unpacked = flate2::read::DeflateDecoder::new(zeros.as_slice().chain(packed));
    let skip = (WINDOW + before) as u64;
    if io::copy(&mut (&mut unpacked).take(skip), &mut io::sink()).ok()? != skip {
        return None;
    }
    let mut found = Vec::with_capacity(size);
    unpacked.take(size as u64).read_to_end(&mut found).ok()?;
    (found.len() == size).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compress, Compression, FlushCompress};

    #[test]
    fn the_end_of_a_packed_file_unpacks_from_a_block_on_a_whole_byte() {
        let text: Vec<u8> = (0..400_000u32).flat_map(|n| (n % 977).to_le_bytes()).collect();
        let (first, rest) = text.split_at(700_000);
        let mut packer = Compress::new(Compression::default(), false);
        let mut packed = Vec::with_capacity(text.len() + 1000);
        packer.compress_vec(first, &mut packed, FlushCompress::Sync).unwrap();
        let from = packed.len();
        packer.compress_vec(rest, &mut packed, FlushCompress::Finish).unwrap();
        // What refers back to before the place is wrong, so what is wanted
        // has to be further on than that can reach.
        let found = unpack(&packed[from..], 0, rest.len()).unwrap();
        assert_eq!(found.len(), rest.len());
        assert_eq!(unpack(&packed[from..], 0, rest.len() + 1), None);
    }

    /// The real thing, 13 MB from Unity: `cargo test -p openbnet-voice --
    /// --ignored`, with `OPENBNET_VOICE_DIR` to keep it.
    #[test]
    #[ignore]
    fn the_library_comes_from_unity() {
        let dir = tempfile::tempdir().unwrap();
        let kept = std::env::var_os("OPENBNET_VOICE_DIR").map(PathBuf::from);
        let dir = kept.as_deref().unwrap_or(dir.path());
        let mut last = 0;
        let transport = openbnet_core::transport::HttpTransport::new();
        install(&transport, dir, |bytes| last = bytes).unwrap();
        assert_eq!(last, DOWNLOAD);
        assert!(installed(dir) && is_genuine(&path(dir)).unwrap());
    }

    #[test]
    fn only_the_known_library_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!installed(dir.path()));
        let nowhere = openbnet_core::transport::MemoryTransport::new();
        let failed = install(&nowhere, dir.path(), |_| {}).unwrap_err();
        assert!(matches!(failed, Error::Offline(_)));
        save(&path(dir.path()), b"something else").unwrap();
        assert!(!installed(dir.path()));
        assert!(!is_genuine(&path(dir.path())).unwrap());
        remove(dir.path()).unwrap();
        remove(dir.path()).unwrap();
        assert!(!path(dir.path()).exists());
    }
}
