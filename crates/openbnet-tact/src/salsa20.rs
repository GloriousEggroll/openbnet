// SPDX-License-Identifier: GPL-3.0-or-later
//! Salsa20, as D. J. Bernstein's public specification describes it, with
//! the 16-byte keys that encrypted BLTE chunks use. Written for openbnet.

/// "expand 16-byte k", the constants for a 16-byte key.
const TAU: [u32; 4] = [0x6170_7865, 0x3120_646e, 0x7962_2d36, 0x6b20_6574];

fn quarter(y: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    y[b] ^= y[a].wrapping_add(y[d]).rotate_left(7);
    y[c] ^= y[b].wrapping_add(y[a]).rotate_left(9);
    y[d] ^= y[c].wrapping_add(y[b]).rotate_left(13);
    y[a] ^= y[d].wrapping_add(y[c]).rotate_left(18);
}

/// The Salsa20 hash of `input`: ten double rounds, then the input added.
fn hash(input: &[u32; 16]) -> [u32; 16] {
    let mut x = *input;
    for _ in 0..10 {
        // Columns.
        quarter(&mut x, 0, 4, 8, 12);
        quarter(&mut x, 5, 9, 13, 1);
        quarter(&mut x, 10, 14, 2, 6);
        quarter(&mut x, 15, 3, 7, 11);
        // Rows.
        quarter(&mut x, 0, 1, 2, 3);
        quarter(&mut x, 5, 6, 7, 4);
        quarter(&mut x, 10, 11, 8, 9);
        quarter(&mut x, 15, 12, 13, 14);
    }
    let mut out = [0; 16];
    for (i, word) in out.iter_mut().enumerate() {
        *word = x[i].wrapping_add(input[i]);
    }
    out
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// XORs `data` with the key stream of `key` and `nonce`, from block 0.
/// The same call encrypts and decrypts.
pub fn apply(key: &[u8; 16], nonce: &[u8; 8], data: &mut [u8]) {
    let mut state = [0u32; 16];
    state[0] = TAU[0];
    state[5] = TAU[1];
    state[10] = TAU[2];
    state[15] = TAU[3];
    for i in 0..4 {
        state[1 + i] = word(&key[i * 4..]);
        state[11 + i] = word(&key[i * 4..]);
    }
    state[6] = word(&nonce[0..]);
    state[7] = word(&nonce[4..]);
    for (block, chunk) in data.chunks_mut(64).enumerate() {
        let counter = block as u64;
        state[8] = counter as u32;
        state[9] = (counter >> 32) as u32;
        let stream = hash(&state);
        for (i, byte) in chunk.iter_mut().enumerate() {
            *byte ^= stream[i / 4].to_le_bytes()[i % 4];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quarter_round_is_the_specifications() {
        // The specification's example: quarterround(1, 0, 0, 0).
        let mut y = [0u32; 16];
        y[0] = 1;
        quarter(&mut y, 0, 1, 2, 3);
        assert_eq!(&y[..4], &[0x0800_8145, 0x0000_0080, 0x0001_0200, 0x2050_0000]);
        // And: the hash of nothing is nothing.
        assert_eq!(hash(&[0; 16]), [0; 16]);
    }

    #[test]
    fn the_key_stream_is_the_published_ones() {
        // eSTREAM's Salsa20 test vectors, 128-bit key, set 1, vector 0.
        let mut key = [0u8; 16];
        key[0] = 0x80;
        let mut stream = [0u8; 64];
        apply(&key, &[0; 8], &mut stream);
        let expected = "4dfa5e481da23ea09a31022050859936da52fcee218005164f267cb65f5cfd7f\
                        2b4f97e0ff16924a52df269515110a07f9e460bc65ef95da58f740b7d1dbb0aa";
        assert_eq!(hex::encode(stream), expected);
    }

    #[test]
    fn the_same_call_decrypts() {
        let (key, nonce) = ([7u8; 16], [3u8; 8]);
        let plain: Vec<u8> = (0..200u8).collect();
        let mut data = plain.clone();
        apply(&key, &nonce, &mut data);
        assert_ne!(data, plain);
        // Each block of 64 bytes has a key stream of its own.
        assert_ne!(data[..64].iter().zip(&plain).map(|(a, b)| a ^ b).collect::<Vec<_>>(),
                   data[64..128].iter().zip(&plain[64..]).map(|(a, b)| a ^ b).collect::<Vec<_>>());
        apply(&key, &nonce, &mut data);
        assert_eq!(data, plain);
    }
}
