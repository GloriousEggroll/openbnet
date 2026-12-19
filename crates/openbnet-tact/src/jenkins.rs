// SPDX-License-Identifier: GPL-3.0-or-later
//! Bob Jenkins' public-domain `hashlittle2` (lookup3), which guards the local
//! storage's files.

/// Returns the primary and the secondary hash of `data`. The two seeds are
/// the results of an earlier call when a hash runs over several pieces.
pub fn hash2(data: &[u8], primary: u32, secondary: u32) -> (u32, u32) {
    let start = 0xDEAD_BEEF_u32.wrapping_add(data.len() as u32).wrapping_add(primary);
    let (mut a, mut b, mut c) = (start, start, start.wrapping_add(secondary));

    // The last block, full or not, is mixed differently.
    let mut rest = data;
    while rest.len() > 12 {
        let (block, next) = rest.split_at(12);
        add(block, &mut a, &mut b, &mut c);
        rest = next;

        (a, c) = (a.wrapping_sub(c) ^ c.rotate_left(4), c.wrapping_add(b));
        (b, a) = (b.wrapping_sub(a) ^ a.rotate_left(6), a.wrapping_add(c));
        (c, b) = (c.wrapping_sub(b) ^ b.rotate_left(8), b.wrapping_add(a));
        (a, c) = (a.wrapping_sub(c) ^ c.rotate_left(16), c.wrapping_add(b));
        (b, a) = (b.wrapping_sub(a) ^ a.rotate_left(19), a.wrapping_add(c));
        (c, b) = (c.wrapping_sub(b) ^ b.rotate_left(4), b.wrapping_add(a));
    }
    if rest.is_empty() {
        return (c, b);
    }
    let mut last = [0; 12];
    last[..rest.len()].copy_from_slice(rest);
    add(&last, &mut a, &mut b, &mut c);

    c = (c ^ b).wrapping_sub(b.rotate_left(14));
    a = (a ^ c).wrapping_sub(c.rotate_left(11));
    b = (b ^ a).wrapping_sub(a.rotate_left(25));
    c = (c ^ b).wrapping_sub(b.rotate_left(16));
    a = (a ^ c).wrapping_sub(c.rotate_left(4));
    b = (b ^ a).wrapping_sub(a.rotate_left(14));
    c = (c ^ b).wrapping_sub(b.rotate_left(24));
    (c, b)
}

/// The primary hash alone.
pub fn hash(data: &[u8], seed: u32) -> u32 {
    hash2(data, seed, 0).0
}

fn add(block: &[u8], a: &mut u32, b: &mut u32, c: &mut u32) {
    let word = |at: usize| {
        u32::from_le_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]])
    };
    *a = a.wrapping_add(word(0));
    *b = b.wrapping_add(word(4));
    *c = c.wrapping_add(word(8));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values the algorithm's author publishes with it.
    #[test]
    fn matches_the_published_values() {
        let text = b"Four score and seven years ago";
        assert_eq!(hash2(b"", 0, 0), (0xDEAD_BEEF, 0xDEAD_BEEF));
        assert_eq!(hash2(b"", 0, 0xDEAD_BEEF), (0xBD5B_7DDE, 0xDEAD_BEEF));
        assert_eq!(hash2(b"", 0xDEAD_BEEF, 0xDEAD_BEEF), (0x9C09_3CCD, 0xBD5B_7DDE));
        assert_eq!(hash2(text, 0, 0), (0x1777_0551, 0xCE72_26E6));
        assert_eq!(hash2(text, 1, 0), (0xCD62_8161, 0x6CBE_A4B3));
    }
}
