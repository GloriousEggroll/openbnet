// SPDX-License-Identifier: GPL-3.0-or-later
//! BLTE, the container every data object on the CDN is stored in.
//!
//! Layout (all integers big-endian):
//!
//! ```text
//! "BLTE"  u32 header_size
//! if header_size > 0:
//!     u8 table_format (0x0F, or 0x10 with a decoded MD5 per chunk)
//!     u24 chunk_count
//!     chunk_count × { u32 encoded_size, u32 decoded_size, [16] md5(encoded chunk),
//!                     [16] md5(decoded chunk) if table_format == 0x10 }
//! chunks: each is one mode byte followed by encoded_size - 1 bytes
//! ```
//!
//! `header_size` counts everything before the first chunk, magic included.
//! With `header_size == 0` the rest of the object is a single chunk with no
//! size or checksum. The object's encoding key is the MD5 of the header
//! bytes, or of the whole object when it has no header (see
//! [`encoding_key`]).

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::key::Key;
use crate::reader::Reader;
use crate::{Error, Result};

const MAGIC: &[u8; 4] = b"BLTE";
const WHAT: &str = "BLTE";

/// How deep `F` (nested BLTE) chunks may recurse. The format marks them as
/// deprecated; real data nests at most once.
const MAX_NESTING: u32 = 4;

/// One entry of the chunk table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkInfo {
    /// Where it is in the table, from 0: encrypted chunks need it.
    pub index: u32,
    /// Size of the chunk as stored, mode byte included.
    pub encoded_size: u32,
    pub decoded_size: u32,
    /// MD5 of the stored chunk, mode byte included.
    pub checksum: Key,
    /// MD5 of the decoded chunk (table format 0x10 only).
    pub decoded_checksum: Option<Key>,
}

/// The parsed header of a BLTE object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Bytes before the first chunk; 0 for the headerless single-chunk form.
    pub header_size: u32,
    /// `None` for the headerless form.
    pub chunks: Option<Vec<ChunkInfo>>,
}

impl Header {
    /// Sum of the declared decoded sizes, when the object has a chunk table.
    pub fn decoded_size(&self) -> Option<u64> {
        self.chunks
            .as_ref()
            .map(|chunks| chunks.iter().map(|c| u64::from(c.decoded_size)).sum())
    }
}

/// Parses and validates the header: the chunk table must exactly cover the
/// rest of `data`.
pub fn parse_header(data: &[u8]) -> Result<Header> {
    let (header, encoded_total) = parse_table(data)?;
    let body = data.len() as u64 - u64::from(header.header_size);
    if header.chunks.is_some() && encoded_total != body {
        return Err(Error::format(
            WHAT,
            format!("chunk table declares {encoded_total} bytes of chunks, object has {body}"),
        ));
    }
    Ok(header)
}

/// How long the header of the object that starts with `start` is; 0 for the
/// headerless form.
pub fn header_size(start: &[u8]) -> Result<u32> {
    let mut reader = Reader::new(start, WHAT);
    if reader.take(4)? != MAGIC {
        return Err(Error::format(WHAT, "bad magic"));
    }
    reader.u32()
}

/// The chunks of an object of which only the header, `header`, is there.
pub fn chunk_table(header: &[u8]) -> Result<Vec<ChunkInfo>> {
    let (parsed, _) = parse_table(header)?;
    parsed.chunks.ok_or_else(|| Error::format(WHAT, "no chunk table"))
}

/// Verifies and decodes one chunk of a [`chunk_table`].
pub fn decode_one(info: &ChunkInfo, encoded: &[u8]) -> Result<Vec<u8>> {
    info.checksum.verify("BLTE chunk", encoded)?;
    let mut out = Vec::new();
    let size = info.decoded_size;
    decode_chunk(encoded, Some(size), u64::from(size), 0, info.index, &mut out)?;
    if let Some(expected) = info.decoded_checksum {
        expected.verify("decoded BLTE chunk", &out)?;
    }
    Ok(out)
}

/// Fails unless `data` is the complete, undamaged object stored under
/// `expected`. Nothing is decoded, so this works for encrypted objects too.
pub fn verify(data: &[u8], expected: &Key) -> Result<()> {
    verify_encoding_key(data, expected)?;
    let header = parse_header(data)?;
    let mut rest = &data[header.header_size as usize..];
    for (index, chunk) in header.chunks.iter().flatten().enumerate() {
        // parse_header proved that the chunks tile the rest of the object.
        let (encoded, after) = rest.split_at(chunk.encoded_size as usize);
        chunk.checksum.verify(format!("BLTE chunk {index}"), encoded)?;
        rest = after;
    }
    Ok(())
}

/// The header, and the encoded size of all its chunks.
fn parse_table(data: &[u8]) -> Result<(Header, u64)> {
    let mut reader = Reader::new(data, WHAT);
    if reader.take(4)? != MAGIC {
        return Err(Error::format(WHAT, "bad magic"));
    }
    let header_size = reader.u32()?;
    if header_size == 0 {
        if reader.remaining() == 0 {
            return Err(Error::format(WHAT, "no chunk"));
        }
        return Ok((Header { header_size, chunks: None }, 0));
    }

    let table_format = reader.u8()?;
    let entry_size: u64 = match table_format {
        0x0F => 24,
        0x10 => 40,
        other => {
            return Err(Error::unsupported(
                "BLTE chunk table format",
                format!("0x{other:02x}"),
            ));
        }
    };
    let count = reader.be::<3>()?;
    if count == 0 {
        return Err(Error::format(WHAT, "chunk table is empty"));
    }
    // Both sides fit in u64 without overflow: count < 2^24, entry_size <= 40.
    let expected_header = 12 + count * entry_size;
    if expected_header != u64::from(header_size) {
        return Err(Error::format(
            WHAT,
            format!("header size {header_size} does not match {count} chunk entries"),
        ));
    }
    if u64::from(header_size) > data.len() as u64 {
        return Err(Error::format(WHAT, "truncated chunk table"));
    }

    let mut chunks = Vec::with_capacity(count as usize);
    let mut encoded_total: u64 = 0;
    for _ in 0..count {
        let encoded_size = reader.u32()?;
        let decoded_size = reader.u32()?;
        let checksum = reader.key()?;
        let decoded_checksum = if table_format == 0x10 {
            Some(reader.key()?)
        } else {
            None
        };
        if encoded_size == 0 {
            return Err(Error::format(WHAT, "chunk without a mode byte"));
        }
        encoded_total += u64::from(encoded_size);
        chunks.push(ChunkInfo {
            index: chunks.len() as u32,
            encoded_size,
            decoded_size,
            checksum,
            decoded_checksum,
        });
    }

    Ok((Header { header_size, chunks: Some(chunks) }, encoded_total))
}

/// The encoding key `data` is stored under: the MD5 of its header, or of the
/// whole object when it is headerless. Checking it lets a download be
/// rejected before any decompression.
pub fn encoding_key(data: &[u8]) -> Result<Key> {
    let header = parse_header(data)?;
    Ok(match header.header_size {
        0 => Key::md5(data),
        // parse_header checked header_size <= data.len().
        size => Key::md5(&data[..size as usize]),
    })
}

/// Fails with [`Error::Integrity`] unless `data` is stored under `expected`.
pub fn verify_encoding_key(data: &[u8], expected: &Key) -> Result<()> {
    let actual = encoding_key(data)?;
    if actual == *expected {
        Ok(())
    } else {
        Err(Error::Integrity {
            what: "BLTE header".to_owned(),
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        })
    }
}

/// Whether an object of a build with `no-frame-encoding` is a BLTE object
/// all the same. No chunk starts as one does: `B` is no mode.
fn is_framed(data: &[u8]) -> bool {
    data.starts_with(MAGIC)
}

/// The key that an object of a build with `no-frame-encoding` is stored
/// under: the MD5 of the whole of a bare chunk, and of the header of a BLTE
/// object, which some of these builds have too.
/// That object may be the header of a file alone, without its chunks.
pub fn stored_key(data: &[u8]) -> Result<Key> {
    if !is_framed(data) {
        return Ok(Key::md5(data));
    }
    match header_size(data)? as usize {
        0 => Ok(Key::md5(data)),
        size if size <= data.len() => Ok(Key::md5(&data[..size])),
        _ => Err(Error::format(WHAT, "header longer than the object")),
    }
}

/// Fails with [`Error::Integrity`] unless the object `data` of a build with
/// `no-frame-encoding` is stored under `expected`.
pub fn verify_stored(data: &[u8], expected: &Key) -> Result<()> {
    let actual = stored_key(data)?;
    if actual == *expected {
        Ok(())
    } else {
        Err(Error::Integrity {
            what: "object".to_owned(),
            expected: expected.to_hex(),
            actual: actual.to_hex(),
        })
    }
}

/// The BLTE header of a file of a build with `no-frame-encoding`, from the
/// object that holds it: some builds store it as it is, others as a chunk.
pub fn frameless_header(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    let bare = is_framed(data) && header_size(data).is_ok_and(|size| size as usize == data.len());
    if bare { Ok(data.to_vec()) } else { decode_frameless(data, limit) }
}

/// Decodes an object of a build with `no-frame-encoding`: one chunk, mode
/// byte and all, without the BLTE header, or a BLTE object as any other.
/// An encrypted chunk decrypts to the object itself, not to another chunk.
pub fn decode_frameless(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    if is_framed(data) {
        return decode(data, limit);
    }
    if let Some((b'E', payload)) = data.split_first() {
        let plain = decrypt(payload, 0)?;
        if plain.len() as u64 > limit {
            return Err(oversize(None, limit));
        }
        return Ok(plain);
    }
    let mut out = Vec::new();
    decode_chunk(data, None, limit, 0, 0, &mut out)?;
    Ok(out)
}

/// Decodes a BLTE object, verifying every chunk checksum. Output larger
/// than `limit` bytes is refused before or during decompression, so a small
/// object cannot expand without bound.
pub fn decode(data: &[u8], limit: u64) -> Result<Vec<u8>> {
    decode_nested(data, limit, 0)
}

fn decode_nested(data: &[u8], limit: u64, depth: u32) -> Result<Vec<u8>> {
    let header = parse_header(data)?;
    let start = header.header_size as usize;
    let Some(chunks) = header.chunks else {
        let mut out = Vec::new();
        decode_chunk(&data[8..], None, limit, depth, 0, &mut out)?;
        return Ok(out);
    };

    let total: u64 = chunks.iter().map(|c| u64::from(c.decoded_size)).sum();
    if total > limit {
        return Err(Error::TooLarge {
            what: "decoded BLTE object",
            size: total,
            limit,
        });
    }
    // Capacity is a hint only; do not let a lying header reserve memory far
    // beyond what the input could plausibly produce up front.
    let mut out = Vec::with_capacity(total.min(64 << 20) as usize);
    let mut offset = start;
    for (index, chunk) in chunks.iter().enumerate() {
        // parse_header proved the chunks exactly tile data[start..].
        let end = offset + chunk.encoded_size as usize;
        let encoded = &data[offset..end];
        offset = end;
        chunk
            .checksum
            .verify(format!("BLTE chunk {index}"), encoded)?;
        let before = out.len();
        decode_chunk(encoded, Some(chunk.decoded_size), limit, depth, index as u32, &mut out)?;
        if let Some(expected) = chunk.decoded_checksum {
            expected.verify(format!("decoded BLTE chunk {index}"), &out[before..])?;
        }
    }
    Ok(out)
}

/// Decodes one chunk (mode byte + payload) onto `out`. `declared` is the
/// decoded size from the chunk table; the headerless form has none and is
/// bounded by `limit` alone.
fn decode_chunk(
    chunk: &[u8],
    declared: Option<u32>,
    limit: u64,
    depth: u32,
    index: u32,
    out: &mut Vec<u8>,
) -> Result<()> {
    let (&mode, payload) = chunk
        .split_first()
        .ok_or_else(|| Error::format(WHAT, "empty chunk"))?;
    let room = limit.saturating_sub(out.len() as u64);
    let bound = declared.map_or(room, |size| u64::from(size).min(room));
    if let Some(size) = declared.filter(|&size| u64::from(size) > room) {
        return Err(Error::TooLarge {
            what: "decoded BLTE object",
            size: out.len() as u64 + u64::from(size),
            limit,
        });
    }

    let before = out.len();
    match mode {
        b'N' => {
            if payload.len() as u64 > bound {
                return Err(oversize(declared, limit));
            }
            out.extend_from_slice(payload);
        }
        b'Z' => {
            // Read at most one byte past the bound: enough to tell "too big"
            // from "exactly right" without inflating the rest.
            let mut decoder = ZlibDecoder::new(payload).take(bound.saturating_add(1));
            decoder
                .read_to_end(out)
                .map_err(|error| Error::format(WHAT, format!("zlib chunk: {error}")))?;
            if (out.len() - before) as u64 > bound {
                return Err(oversize(declared, limit));
            }
        }
        b'F' => {
            if depth >= MAX_NESTING {
                return Err(Error::format(WHAT, "nested BLTE too deep"));
            }
            let inner = decode_nested(payload, bound, depth + 1)?;
            out.extend_from_slice(&inner);
        }
        b'E' => {
            if depth >= MAX_NESTING {
                return Err(Error::format(WHAT, "nested BLTE too deep"));
            }
            let inner = decrypt(payload, index)?;
            // What comes out is a chunk itself; a wrong key makes nonsense of it.
            if !inner.first().is_some_and(|mode| b"NZF4".contains(mode)) {
                return Err(Error::format(WHAT, "encrypted chunk did not decrypt to a chunk"));
            }
            decode_chunk(&inner, declared, limit, depth + 1, index, out)?;
        }
        b'4' => {
            // The public documentation gives the LZ4 chunk header but not
            // the framing of its sub-blocks, so this is not guessed at.
            return Err(Error::unsupported("BLTE chunk mode", "'4' (LZ4)"));
        }
        other => {
            return Err(Error::format(
                WHAT,
                format!("unknown chunk mode 0x{other:02x}"),
            ));
        }
    }

    if let Some(size) = declared {
        let produced = out.len() - before;
        if produced as u64 != u64::from(size) {
            return Err(Error::format(
                WHAT,
                format!("chunk decoded to {produced} bytes, table declares {size}"),
            ));
        }
    }
    Ok(())
}

fn oversize(declared: Option<u32>, limit: u64) -> Error {
    match declared {
        Some(size) => Error::format(WHAT, format!("chunk decodes past its declared {size} bytes")),
        None => Error::TooLarge {
            what: "decoded BLTE object",
            size: limit.saturating_add(1),
            limit,
        },
    }
}

/// What the `E` chunk `payload`, number `index` of its object, holds
/// encrypted: with the key it names, if a key ring had it.
fn decrypt(payload: &[u8], index: u32) -> Result<Vec<u8>> {
    let mut reader = Reader::new(payload, "encrypted BLTE chunk");
    let name_len = reader.u8()? as usize;
    let name = reader.take(name_len)?;
    let iv_len = reader.u8()? as usize;
    let iv = reader.take(iv_len)?;
    let cipher = reader.u8()?;
    let rest = &payload[payload.len() - reader.remaining()..];
    let (Ok(name), b'S', true) = (<[u8; 8]>::try_from(name), cipher, iv.len() <= 8) else {
        return Err(encrypted(payload));
    };
    let Some(key) = crate::keys::find(name) else { return Err(encrypted(payload)) };
    // The IV, with the chunk's number mixed into its first four bytes.
    let mut nonce = [0u8; 8];
    nonce[..iv.len()].copy_from_slice(iv);
    for (shift, byte) in nonce.iter_mut().take(4).enumerate() {
        *byte ^= (index >> (shift * 8)) as u8;
    }
    let mut inner = rest.to_vec();
    crate::salsa20::apply(&key, &nonce, &mut inner);
    Ok(inner)
}

/// Builds the error for an `E` chunk from its key name and cipher.
fn encrypted(payload: &[u8]) -> Error {
    let parse = || -> Result<Error> {
        let mut reader = Reader::new(payload, "encrypted BLTE chunk");
        let name_len = reader.u8()? as usize;
        let name = reader.take(name_len)?;
        let iv_len = reader.u8()? as usize;
        reader.take(iv_len)?;
        let cipher = match reader.u8()? {
            b'S' => "Salsa20".to_owned(),
            b'A' => "ARC4".to_owned(),
            other => format!("type 0x{other:02x}"),
        };
        let key_name = match <[u8; 8]>::try_from(name) {
            Ok(bytes) => format!("{:016X}", u64::from_le_bytes(bytes)),
            Err(_) => hex::encode_upper(name),
        };
        Ok(Error::Encrypted { key_name, cipher })
    };
    parse().unwrap_or_else(|error| error)
}

/// Test fixtures shared with the other modules' tests.
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use crate::key::Key;

    pub fn zlib(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    /// A stored chunk: mode byte, then payload.
    pub fn chunk(mode: u8, payload: &[u8]) -> Vec<u8> {
        let mut chunk = vec![mode];
        chunk.extend_from_slice(payload);
        chunk
    }

    /// A BLTE object with a 0x0F chunk table over `chunks`, each given as
    /// (stored chunk, declared decoded size).
    pub fn container(chunks: &[(Vec<u8>, u32)]) -> Vec<u8> {
        let header_size = 12 + 24 * chunks.len() as u32;
        let mut out = b"BLTE".to_vec();
        out.extend_from_slice(&header_size.to_be_bytes());
        out.push(0x0F);
        out.extend_from_slice(&(chunks.len() as u32).to_be_bytes()[1..]);
        for (chunk, decoded) in chunks {
            out.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
            out.extend_from_slice(&decoded.to_be_bytes());
            out.extend_from_slice(&Key::md5(chunk).0);
        }
        for (chunk, _) in chunks {
            out.extend_from_slice(chunk);
        }
        out
    }

    /// Encodes `plain` as a BLTE object: split into up to three chunks,
    /// alternating raw and zlib.
    pub fn encode(plain: &[u8]) -> Vec<u8> {
        let third = plain.len().div_ceil(3).max(1);
        let chunks: Vec<(Vec<u8>, u32)> = plain
            .chunks(third)
            .enumerate()
            .map(|(index, part)| {
                let stored = if index % 2 == 0 {
                    chunk(b'N', part)
                } else {
                    chunk(b'Z', &zlib(part))
                };
                (stored, part.len() as u32)
            })
            .collect();
        if chunks.is_empty() {
            return container(&[(chunk(b'N', b""), 0)]);
        }
        container(&chunks)
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    const LIMIT: u64 = 1 << 20;

    fn sample() -> Vec<u8> {
        container(&[
            (chunk(b'N', b"hello, "), 7),
            (chunk(b'Z', &zlib(b"compressed world")), 16),
        ])
    }

    #[test]
    fn decodes_raw_and_zlib_chunks() {
        assert_eq!(decode(&sample(), LIMIT).unwrap(), b"hello, compressed world");
        let header = parse_header(&sample()).unwrap();
        assert_eq!(header.header_size, 12 + 48);
        assert_eq!(header.decoded_size(), Some(23));
    }

    /// Avowed keeps its file database as a BLTE object, The Outer Worlds 2 as
    /// a bare chunk.
    #[test]
    fn a_frameless_build_has_bare_chunks_and_blte_objects() {
        let bare = chunk(b'Z', &zlib(b"compressed world"));
        verify_stored(&bare, &Key::md5(&bare)).unwrap();
        assert_eq!(decode_frameless(&bare, LIMIT).unwrap(), b"compressed world");
        let framed = sample();
        let header = Key::md5(&framed[..60]);
        verify_stored(&framed, &header).unwrap();
        assert!(verify_stored(&framed, &Key::md5(&framed)).is_err());
        assert_eq!(decode_frameless(&framed, LIMIT).unwrap(), b"hello, compressed world");
        // The header of a file, stored by itself.
        let alone = &framed[..60];
        verify_stored(alone, &header).unwrap();
        assert_eq!(frameless_header(alone, LIMIT).unwrap(), alone);
        assert_eq!(frameless_header(&chunk(b'N', alone), LIMIT).unwrap(), alone);
    }

    #[test]
    fn decodes_headerless_single_chunk() {
        let mut data = b"BLTE\0\0\0\0".to_vec();
        data.extend(chunk(b'Z', &zlib(b"single")));
        assert_eq!(decode(&data, LIMIT).unwrap(), b"single");
        // Headerless objects are named by the MD5 of the whole object.
        assert_eq!(encoding_key(&data).unwrap(), Key::md5(&data));
    }

    #[test]
    fn encoding_key_is_md5_of_header() {
        let data = sample();
        let key = Key::md5(&data[..60]);
        verify_encoding_key(&data, &key).unwrap();
        let error = verify_encoding_key(&data, &Key::md5(&data)).unwrap_err();
        assert!(matches!(error, Error::Integrity { .. }), "{error}");
    }

    #[test]
    fn decodes_extended_table_and_checks_decoded_md5() {
        let stored = chunk(b'Z', &zlib(b"abc"));
        let mut data = b"BLTE".to_vec();
        data.extend_from_slice(&52u32.to_be_bytes());
        data.extend_from_slice(&[0x10, 0, 0, 1]);
        data.extend_from_slice(&(stored.len() as u32).to_be_bytes());
        data.extend_from_slice(&3u32.to_be_bytes());
        data.extend_from_slice(&Key::md5(&stored).0);
        data.extend_from_slice(&Key::md5(b"abc").0);
        data.extend_from_slice(&stored);
        assert_eq!(decode(&data, LIMIT).unwrap(), b"abc");

        // Same table, wrong decoded checksum.
        data[36..52].copy_from_slice(&Key::md5(b"abd").0);
        assert!(matches!(decode(&data, LIMIT), Err(Error::Integrity { .. })));
    }

    #[test]
    fn decodes_nested_blte() {
        let inner = sample();
        let data = container(&[(chunk(b'F', &inner), 23)]);
        assert_eq!(decode(&data, LIMIT).unwrap(), b"hello, compressed world");
    }

    #[test]
    fn rejects_bad_magic() {
        let mut data = sample();
        data[0] = b'X';
        assert!(matches!(decode(&data, LIMIT), Err(Error::Format { .. })));
    }

    #[test]
    fn every_strict_prefix_is_an_error() {
        let data = sample();
        for len in 0..data.len() {
            assert!(decode(&data[..len], LIMIT).is_err(), "prefix of {len} bytes");
            assert!(encoding_key(&data[..len]).is_err(), "prefix of {len} bytes");
        }
    }

    #[test]
    fn trailing_bytes_are_an_error() {
        let mut data = sample();
        data.push(0);
        assert!(decode(&data, LIMIT).is_err());
    }

    #[test]
    fn rejects_chunk_checksum_mismatch() {
        let mut data = sample();
        let last = data.len() - 1;
        data[last] ^= 1;
        let error = decode(&data, LIMIT).unwrap_err();
        assert!(matches!(error, Error::Integrity { .. }), "{error}");
    }

    #[test]
    fn rejects_overflowing_and_oversized_declarations() {
        // Header size that does not match the entry count.
        let mut data = sample();
        data[4..8].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(decode(&data, LIMIT).is_err());

        // Encoded size larger than the data.
        let mut data = sample();
        data[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(decode(&data, LIMIT).is_err());

        // Declared decoded sizes beyond the caller's limit are refused before
        // decoding.
        let data = container(&[(chunk(b'N', b"x"), u32::MAX), (chunk(b'N', b"y"), u32::MAX)]);
        assert!(matches!(decode(&data, LIMIT), Err(Error::TooLarge { .. })));

        // Declared size disagrees with the payload.
        let data = container(&[(chunk(b'N', b"four"), 3)]);
        assert!(decode(&data, LIMIT).is_err());
    }

    #[test]
    fn zlib_bomb_is_bounded_by_the_declared_size() {
        let bomb = zlib(&vec![0u8; 4 << 20]);
        let data = container(&[(chunk(b'Z', &bomb), 16)]);
        assert!(matches!(decode(&data, LIMIT), Err(Error::Format { .. })));

        // Headerless: only the caller's limit bounds it.
        let mut data = b"BLTE\0\0\0\0".to_vec();
        data.extend(chunk(b'Z', &bomb));
        assert!(matches!(decode(&data, LIMIT), Err(Error::TooLarge { .. })));
        assert_eq!(decode(&data, 8 << 20).unwrap().len(), 4 << 20);
    }

    #[test]
    fn encrypted_chunk_names_its_key() {
        let mut payload = vec![8];
        payload.extend_from_slice(&0xFA50_5078_126A_CB3E_u64.to_le_bytes());
        payload.extend_from_slice(&[4, 1, 2, 3, 4, b'S']);
        payload.extend_from_slice(b"ciphertext");
        let data = container(&[(chunk(b'E', &payload), 10)]);
        match decode(&data, LIMIT).unwrap_err() {
            Error::Encrypted { key_name, cipher } => {
                assert_eq!(key_name, "FA505078126ACB3E");
                assert_eq!(cipher, "Salsa20");
            }
            other => panic!("unexpected {other}"),
        }
        // A truncated encryption header is a format error, not a panic.
        let data = container(&[(chunk(b'E', &[8, 1, 2]), 10)]);
        assert!(matches!(decode(&data, LIMIT), Err(Error::Format { .. })));
    }

    #[test]
    fn lz4_and_unknown_modes_are_errors() {
        let data = container(&[(chunk(b'4', b"\x01"), 1)]);
        assert!(matches!(decode(&data, LIMIT), Err(Error::Unsupported { .. })));
        let data = container(&[(chunk(b'Q', b"x"), 1)]);
        assert!(matches!(decode(&data, LIMIT), Err(Error::Format { .. })));
    }

    #[test]
    fn nesting_is_bounded() {
        let mut data = sample();
        for _ in 0..=MAX_NESTING {
            data = container(&[(chunk(b'F', &data), 23)]);
        }
        assert!(decode(&data, LIMIT).is_err());
    }

    #[test]
    fn fixture_round_trips() {
        let plain: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(decode(&encode(&plain), LIMIT).unwrap(), plain);
        assert_eq!(decode(&encode(b""), LIMIT).unwrap(), b"");
    }
}
