// SPDX-License-Identifier: GPL-3.0-or-later
//! 16-byte MD5 keys: content keys (MD5 of a file's bytes) and encoding keys
//! (name of the BLTE container that stores it).

use std::fmt;
use std::io::{self, Read};

use md5::{Digest, Md5};

use crate::{Error, Result};

/// A 16-byte key. Its `Display` form is 32 lower-case hex digits, the only
/// form ever spliced into URLs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Key(pub [u8; 16]);

impl Key {
    /// MD5 of `bytes`.
    pub fn md5(bytes: &[u8]) -> Key {
        let digest = Md5::digest(bytes);
        let mut key = [0; 16];
        key.copy_from_slice(&digest);
        Key(key)
    }

    /// MD5 of all there is to read, without holding it in memory.
    pub fn md5_of(reader: &mut impl Read) -> io::Result<Key> {
        let mut digest = Md5::new();
        let mut buffer = vec![0; 1 << 20];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => digest.update(&buffer[..count]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Key::from_slice(&digest.finalize()))
    }

    /// Parses exactly 32 hex digits (either case).
    pub fn from_hex(text: &str) -> Option<Key> {
        if text.len() != 32 {
            return None;
        }
        let mut key = [0; 16];
        hex::decode_to_slice(text, &mut key).ok()?;
        Some(Key(key))
    }

    /// Like [`Key::from_hex`], with an error naming what was being parsed.
    pub fn parse(text: &str, what: &'static str) -> Result<Key> {
        Key::from_hex(text)
            .ok_or_else(|| Error::format(what, format!("`{text}` is not a 32-digit hex hash")))
    }

    pub(crate) fn from_slice(bytes: &[u8]) -> Key {
        let mut key = [0; 16];
        key.copy_from_slice(bytes);
        Key(key)
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Fails with [`Error::Integrity`] unless `bytes` hash to this key.
    pub fn verify(&self, what: impl Into<String>, bytes: &[u8]) -> Result<()> {
        let actual = Key::md5(bytes);
        if actual == *self {
            Ok(())
        } else {
            Err(Error::Integrity {
                what: what.into(),
                expected: self.to_hex(),
                actual: actual.to_hex(),
            })
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_lower_cases() {
        let key = Key::from_hex("DD5E630E7A6AD6466075EB1C50E283AF").unwrap();
        assert_eq!(key.to_string(), "dd5e630e7a6ad6466075eb1c50e283af");
    }

    #[test]
    fn rejects_anything_but_32_hex_digits() {
        for bad in ["", "dd5e", "../../../../etc/passwd/xxxxxxxxxxx", "+d5e630e7a6ad6466075eb1c50e283af"] {
            assert!(Key::from_hex(bad).is_none(), "{bad:?}");
        }
        assert!(Key::from_hex("dd5e630e7a6ad6466075eb1c50e283afa").is_none());
    }

    #[test]
    fn md5_of_empty_input() {
        assert_eq!(Key::md5(b"").to_string(), "d41d8cd98f00b204e9800998ecf8427e");
    }
}
