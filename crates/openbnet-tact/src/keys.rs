// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys of encrypted BLTE chunks, from the key rings that a version names
//! on the public CDN. Kept for the program's run; never logged or shown.

use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

static KEYS: RwLock<BTreeMap<u64, [u8; 16]>> = RwLock::new(BTreeMap::new());

/// Learns the keys of a key ring, lines of `key-<name> = <key>` in hex.
/// Returns how many there were; lines of another form are passed over.
pub fn add_key_ring(text: &str) -> usize {
    let mut keys = KEYS.write().unwrap_or_else(PoisonError::into_inner);
    let mut added = 0;
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        let Some(name) = name.trim().strip_prefix("key-") else { continue };
        let Ok(name) = u64::from_str_radix(name, 16) else { continue };
        let Ok(value) = hex::decode(value.trim()) else { continue };
        let Ok(value) = <[u8; 16]>::try_from(value) else { continue };
        keys.insert(name, value);
        added += 1;
    }
    added
}

/// The key that the chunk names with the eight bytes `name`.
pub(crate) fn find(name: [u8; 8]) -> Option<[u8; 16]> {
    let keys = KEYS.read().unwrap_or_else(PoisonError::into_inner);
    // Key rings write the name as the number the bytes make, low byte first.
    keys.get(&u64::from_le_bytes(name)).or_else(|| keys.get(&u64::from_be_bytes(name))).copied()
}

#[cfg(test)]
pub(crate) fn clear() {
    KEYS.write().unwrap_or_else(PoisonError::into_inner).clear();
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_key_ring_is_read() {
        let ring = "key-0102030405060708 = 00112233445566778899aabbccddeeff\n\
                    # a comment\nkey-zz = 00\nkey-0a = 0011\n";
        assert_eq!(super::add_key_ring(ring), 1);
        let name = 0x0102_0304_0506_0708u64.to_le_bytes();
        assert_eq!(super::find(name).unwrap()[15], 0xff);
        assert!(super::find([9; 8]).is_none());
    }
}
