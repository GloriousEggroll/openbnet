// SPDX-License-Identifier: GPL-3.0-or-later
//! How Diablo II keeps a CD key and its owner's name in its archives: each
//! encrypted, in a file that is named like a sound or an animation.
//!
//! The scheme is the one that the D2Vita project (GPL-3.0) worked out and
//! describes in `tools/cdkey`. Its example, which the game itself produced
//! from a made-up key, is the test below.

/// Bytes of the longest text, which fills a block together with its end.
pub const LONGEST: usize = 63;

const BLOCK: usize = 64;

/// The C library's random numbers, which the scheme draws its constants from.
struct Random(u32);

impl Random {
    fn next(&mut self) -> u8 {
        self.0 = self.0.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
        (self.0 >> 16) as u8
    }
}

type State = [u32; 5];

const START: State = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];

/// SHA-0 of one block, with little-endian words, and with rotations that
/// take the sign along.
fn digest(state: State, block: &[u8; BLOCK]) -> State {
    let rotate = |word: u32, by: u32| (word << by) | ((word as i32) >> (32 - by)) as u32;
    let mut words = [0u32; 80];
    for (word, bytes) in words.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    for t in 16..80 {
        words[t] = words[t - 3] ^ words[t - 8] ^ words[t - 14] ^ words[t - 16];
    }
    let [mut a, mut b, mut c, mut d, mut e] = state;
    for (t, word) in words.iter().enumerate() {
        let (mixed, constant) = match t / 20 {
            0 => ((b & c) | (!b & d), 0x5a82_7999),
            1 => (b ^ c ^ d, 0x6ed9_eba1),
            2 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
            _ => (b ^ c ^ d, 0xca62_c1d6u32),
        };
        let sum = [mixed, *word, e, constant].into_iter().fold(rotate(a, 5), u32::wrapping_add);
        (a, b, c, d, e) = (sum, a, rotate(b, 30), c, d);
    }
    let after = [a, b, c, d, e];
    std::array::from_fn(|at| state[at].wrapping_add(after[at]))
}

fn bytes(state: State) -> [u8; 20] {
    std::array::from_fn(|at| state[at / 4].to_le_bytes()[at % 4])
}

/// The IDEA cipher's 52 subkeys: the key, turned by 25 bits each time that
/// its eight words are used up.
fn subkeys(key: &[u8]) -> [u16; 52] {
    let word = |pair: &[u8]| u128::from(u16::from_le_bytes([pair[0], pair[1]]));
    let mut whole = key.chunks_exact(2).fold(0, |whole, pair| (whole << 16) | word(pair));
    std::array::from_fn(|at| {
        if at > 0 && at % 8 == 0 {
            whole = whole.rotate_left(25);
        }
        (whole >> (112 - 16 * (at % 8))) as u16
    })
}

/// IDEA's multiplication: modulo 65537, where 0 stands for 65536.
fn times(a: u16, b: u16) -> u16 {
    let whole = |x: u16| if x == 0 { 0x1_0000 } else { u64::from(x) };
    (whole(a) * whole(b) % 0x1_0001) as u16
}

fn idea(keys: &[u16; 52], block: &mut [u8]) {
    let mut x: [u16; 4] = std::array::from_fn(|at| u16::from_le_bytes([block[2 * at], block[2 * at + 1]]));
    let (rounds, last) = keys.split_at(48);
    for key in rounds.chunks_exact(6) {
        x = [times(x[0], key[0]), x[1].wrapping_add(key[1]), x[2].wrapping_add(key[2]), times(x[3], key[3])];
        let first = times(x[0] ^ x[2], key[4]);
        let second = times((x[1] ^ x[3]).wrapping_add(first), key[5]);
        let first = first.wrapping_add(second);
        x = [x[0] ^ second, x[2] ^ second, x[1] ^ first, x[3] ^ first];
    }
    x = [times(x[0], last[0]), x[2].wrapping_add(last[1]), x[1].wrapping_add(last[2]), times(x[3], last[3])];
    for (pair, word) in block.chunks_exact_mut(2).zip(x) {
        pair.copy_from_slice(&word.to_le_bytes());
    }
}

/// `text` as the game's file has it. `None` if it is not plain or too long.
pub fn encrypted(text: &str) -> Option<[u8; BLOCK + 8]> {
    if text.is_empty() || text.len() > LONGEST || !text.bytes().all(|c| (b' '..=b'~').contains(&c)) {
        return None;
    }
    let mut random = Random(0x150b);
    let mut password = [0u8; 20];
    for byte in &mut password[..19] {
        *byte = std::iter::repeat_with(|| random.next()).find(|byte| *byte != 0)?;
    }
    let mask = bytes(digest(START, &std::array::from_fn(|at| password[at % 19])));
    let mut random = Random(0x4fa7);
    let material: [u8; 112] = std::array::from_fn(|at| random.next() ^ mask[at % 20]);
    let keys = subkeys(&material[..16]);
    let state = digest(START, material[48..].first_chunk()?);

    let mut plain = [0u8; BLOCK];
    plain[..text.len()].copy_from_slice(text.as_bytes());
    let stream = bytes(state);
    let mut out = [0u8; BLOCK + 8];
    for (at, byte) in plain.iter().enumerate() {
        out[at] = byte.wrapping_add(stream[(BLOCK - 1 - at) % 20]);
    }
    for part in out[..BLOCK].chunks_exact_mut(8) {
        idea(&keys, part);
    }
    // What the game checks it by, and the length with the end.
    out[BLOCK..BLOCK + 4].copy_from_slice(&bytes(digest(state, &plain))[..4]);
    out[BLOCK + 5] = text.len() as u8 + 1;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_what_the_game_makes_of_it() {
        let expected = "a32f90f7de182a1625b60e758f1a1243677fffb0db59d80b14066f2e41e243f5\
                        527fb680e100c08468d562384ce8c5396f8397026095151acab9d764b3751877\
                        13a1d16b001b0000";
        let made = encrypted("FAUSSECLEFAUSSECLEFAUSSECL").unwrap();
        assert_eq!(made.map(|byte| format!("{byte:02x}")).concat(), expected);
        assert!(encrypted("").is_none());
        assert!(encrypted("Zoë").is_none());
        assert!(encrypted(&"x".repeat(LONGEST)).is_some());
        assert!(encrypted(&"x".repeat(LONGEST + 1)).is_none());
    }
}
