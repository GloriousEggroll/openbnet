// SPDX-License-Identifier: GPL-3.0-or-later

use std::io;
use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Version service, transport or other core-layer failure.
    #[error(transparent)]
    Core(#[from] openbnet_core::Error),

    #[error("malformed {what}: {detail}")]
    Format { what: &'static str, detail: String },

    #[error("integrity check failed for {what}: expected {expected}, got {actual}")]
    Integrity {
        what: String,
        expected: String,
        actual: String,
    },

    /// The data is valid but uses a feature this crate does not implement.
    #[error("unsupported {what}: {detail}")]
    Unsupported { what: &'static str, detail: String },

    /// A BLTE chunk is encrypted. Decryption needs the named key, which is
    /// not public for most content and is not implemented here.
    #[error("BLTE chunk is encrypted with key {key_name} ({cipher})")]
    Encrypted {
        /// Key name as 16 upper-case hex digits (the 8 name bytes read as a
        /// little-endian integer, the way key lists conventionally print it).
        key_name: String,
        /// `Salsa20`, `ARC4` or the raw type byte.
        cipher: String,
    },

    #[error("{what} is {size} bytes, more than the {limit} byte limit")]
    TooLarge { what: &'static str, size: u64, limit: u64 },

    #[error("config has no `{0}` entry")]
    MissingConfigKey(String),

    #[error("unsafe path in remote data: {0:?}")]
    UnsafePath(String),

    #[error("the encoding table has no entry for content key {0}")]
    NotInEncoding(String),

    /// Reading or writing a file of the local storage failed.
    #[error("{path}: {source}")]
    Storage { path: PathBuf, source: io::Error },

    /// An index file of the local storage cannot be used. The storage opens
    /// without the file, and then lacks the objects it named.
    #[error("{path}, {what}: {detail}")]
    DamagedIndex { path: PathBuf, what: &'static str, detail: &'static str },

    #[error("another program is changing the storage in {0}")]
    StorageBusy(PathBuf),

    #[error("the local storage is full")]
    StorageFull,

    #[error("the local storage has no object {0}")]
    NotStored(String),
}

impl Error {
    pub(crate) fn format(what: &'static str, detail: impl Into<String>) -> Self {
        Error::Format {
            what,
            detail: detail.into(),
        }
    }

    pub(crate) fn unsupported(what: &'static str, detail: impl Into<String>) -> Self {
        Error::Unsupported {
            what,
            detail: detail.into(),
        }
    }
}
