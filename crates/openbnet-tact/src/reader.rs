// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounds-checked big-endian cursor. Every read of remote binary data goes
//! through here, so a short or lying input becomes an `Err`, never a panic.

use crate::key::Key;
use crate::{Error, Result};

pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], what: &'static str) -> Self {
        Self { data, pos: 0, what }
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|&end| end <= self.data.len())
            .ok_or_else(|| {
                Error::format(
                    self.what,
                    format!(
                        "truncated: needs {len} bytes at offset {}, {} left",
                        self.pos,
                        self.remaining()
                    ),
                )
            })?;
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// Unsigned big-endian integer of `N` bytes (N <= 8).
    pub fn be<const N: usize>(&mut self) -> Result<u64> {
        Ok(self
            .take(N)?
            .iter()
            .fold(0u64, |acc, &b| (acc << 8) | u64::from(b)))
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(self.be::<2>()? as u16)
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(self.be::<4>()? as u32)
    }

    pub fn key(&mut self) -> Result<Key> {
        Ok(Key::from_slice(self.take(16)?))
    }

    /// NUL-terminated string; the terminator is consumed, not returned.
    pub fn c_str(&mut self) -> Result<&'a [u8]> {
        let rest = &self.data[self.pos..];
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| Error::format(self.what, "unterminated string"))?;
        let bytes = self.take(len)?;
        self.pos += 1;
        Ok(bytes)
    }
}
