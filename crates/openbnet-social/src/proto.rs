// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol buffers, written and read by hand: the few kinds of field the
//! login server's messages use. Written for openbnet.

/// The number of a service: the FNV-1a hash of its full name, such as
/// `bnet.protocol.friends.FriendsService`.
pub const fn service(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0x811c_9dc5;
    let mut index = 0;
    while index < bytes.len() {
        hash = (hash ^ bytes[index] as u32).wrapping_mul(0x0100_0193);
        index += 1;
    }
    hash
}

/// A message being written.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Writer {
    pub bytes: Vec<u8>,
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    fn key(&mut self, field: u32, wire: u8) {
        varint(&mut self.bytes, u64::from(field) << 3 | u64::from(wire));
    }

    /// A varint field: integers, enums and booleans.
    pub fn number(mut self, field: u32, value: u64) -> Writer {
        self.key(field, 0);
        varint(&mut self.bytes, value);
        self
    }

    pub fn fixed32(mut self, field: u32, value: u32) -> Writer {
        self.key(field, 5);
        self.bytes.extend(value.to_le_bytes());
        self
    }

    pub fn fixed64(mut self, field: u32, value: u64) -> Writer {
        self.key(field, 1);
        self.bytes.extend(value.to_le_bytes());
        self
    }

    /// Bytes, a string or a message inside this one.
    pub fn bytes(mut self, field: u32, value: &[u8]) -> Writer {
        self.key(field, 2);
        varint(&mut self.bytes, value.len() as u64);
        self.bytes.extend(value);
        self
    }

    pub fn message(self, field: u32, message: Writer) -> Writer {
        self.bytes(field, &message.bytes)
    }

    /// Numbers of a repeated field that is packed: all of them in one.
    pub fn packed(self, field: u32, values: impl IntoIterator<Item = u64>) -> Writer {
        let mut packed = Vec::new();
        values.into_iter().for_each(|value| varint(&mut packed, value));
        self.bytes(field, &packed)
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// The value of a field read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value<'a> {
    /// Varint, fixed32 and fixed64 alike.
    Number(u64),
    Bytes(&'a [u8]),
}

fn take_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// The fields of a message, in order; repeated ones repeat. `None` if it is
/// not one.
pub fn fields(mut data: &[u8]) -> Option<Vec<(u32, Value<'_>)>> {
    let mut found = Vec::new();
    while !data.is_empty() {
        let key = take_varint(&mut data)?;
        let field = u32::try_from(key >> 3).ok()?;
        let value = match key & 7 {
            0 => Value::Number(take_varint(&mut data)?),
            1 => {
                let (bytes, rest) = data.split_first_chunk::<8>()?;
                data = rest;
                Value::Number(u64::from_le_bytes(*bytes))
            }
            2 => {
                let length = usize::try_from(take_varint(&mut data)?).ok()?;
                let (bytes, rest) = data.split_at_checked(length)?;
                data = rest;
                Value::Bytes(bytes)
            }
            5 => {
                let (bytes, rest) = data.split_first_chunk::<4>()?;
                data = rest;
                Value::Number(u64::from(u32::from_le_bytes(*bytes)))
            }
            _ => return None,
        };
        found.push((field, value));
    }
    Some(found)
}

/// The numbers of a repeated field that came packed, all of them in one.
pub fn unpack(mut packed: &[u8]) -> Vec<u64> {
    let mut found = Vec::new();
    while let Some(number) = take_varint(&mut packed) {
        found.push(number);
    }
    found
}

/// The first number in `field`.
pub fn number(message: &[u8], field: u32) -> Option<u64> {
    fields(message)?.into_iter().find_map(|(id, value)| match value {
        Value::Number(number) if id == field => Some(number),
        _ => None,
    })
}

/// The first bytes, string or message in `field`.
pub fn bytes(message: &[u8], field: u32) -> Option<&[u8]> {
    fields(message)?.into_iter().find_map(|(id, value)| match value {
        Value::Bytes(bytes) if id == field => Some(bytes),
        _ => None,
    })
}

/// Every bytes, string or message in `field`: a repeated one.
pub fn all_bytes(message: &[u8], field: u32) -> Vec<&[u8]> {
    let fields = fields(message).unwrap_or_default();
    fields
        .into_iter()
        .filter_map(|(id, value)| match value {
            Value::Bytes(bytes) if id == field => Some(bytes),
            _ => None,
        })
        .collect()
}

/// A string in `field`.
pub fn string(message: &[u8], field: u32) -> Option<&str> {
    bytes(message, field).and_then(|bytes| str::from_utf8(bytes).ok())
}

/// What the server names an account, a game account or a club by: two
/// numbers, the first of which says what kind of thing it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntityId {
    pub high: u64,
    pub low: u64,
}

impl EntityId {
    /// The first number of every Battle.net account's; the second is the
    /// account's own number.
    pub const ACCOUNT_HIGH: u64 = 0x0100_0000_0000_0000;

    pub fn account(number: u64) -> EntityId {
        EntityId { high: EntityId::ACCOUNT_HIGH, low: number }
    }

    /// Fields 1 and 2, both fixed64.
    pub fn write(self) -> Writer {
        Writer::new().fixed64(1, self.high).fixed64(2, self.low)
    }

    pub fn read(message: &[u8]) -> Option<EntityId> {
        Some(EntityId { high: number(message, 1)?, low: number(message, 2)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_numbered_as_the_server_numbers_them() {
        // Those openbnet already uses to sign in.
        assert_eq!(service("bnet.protocol.authentication.AuthenticationServer"), 0x0dec_fc01);
        assert_eq!(service("bnet.protocol.connection.ConnectionService"), 0x6544_6991);
    }

    #[test]
    fn what_is_written_reads_back() {
        let inner = Writer::new().number(1, 7).bytes(2, b"text");
        let message = Writer::new()
            .number(1, 300)
            .fixed32(2, 0xdead_beef)
            .fixed64(3, u64::MAX)
            .message(4, inner.clone())
            .message(4, inner)
            .finish();
        assert_eq!(number(&message, 1), Some(300));
        assert_eq!(number(&message, 2), Some(0xdead_beef));
        assert_eq!(number(&message, 3), Some(u64::MAX));
        let inner = all_bytes(&message, 4);
        assert_eq!(inner.len(), 2);
        assert_eq!((number(inner[0], 1), string(inner[0], 2)), (Some(7), Some("text")));
        assert_eq!(fields(&[0x08]), None, "cut short");
    }

    #[test]
    fn entity_ids_read_back() {
        let id = EntityId::account(1234);
        assert_eq!(EntityId::read(&id.write().finish()), Some(id));
        assert_eq!(EntityId::read(&Writer::new().fixed64(1, 1).finish()), None);
    }
}
