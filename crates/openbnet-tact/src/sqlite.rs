// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads the rows of a table of an SQLite database held in memory, as the
//! public description of SQLite's file format (sqlite.org/fileformat.html)
//! has it: enough for the small file lists of some builds, nothing more. Only
//! ordinary tables with rowids; no indexes, no WAL, no writing.

use crate::error::{Error, Result};

const WHAT: &str = "SQLite database";
/// Deeper trees would be bigger than any file list.
const MAX_DEPTH: usize = 16;

/// A value of a column.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    pub fn as_integer(&self) -> Option<i64> {
        match self {
            Value::Integer(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_blob(&self) -> Option<&[u8]> {
        match self {
            Value::Blob(blob) => Some(blob),
            _ => None,
        }
    }
}

/// The rows of a table: its column names and, for each row, its rowid and
/// values. A column that is the table's `INTEGER PRIMARY KEY` holds the rowid.
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

impl Table {
    /// The number of the column `name`, ignoring case.
    pub fn column(&self, name: &str) -> Result<usize> {
        let found = self.columns.iter().position(|column| column.eq_ignore_ascii_case(name));
        found.ok_or_else(|| Error::format(WHAT, format!("no column `{name}`")))
    }
}

struct Db<'a> {
    data: &'a [u8],
    page_size: usize,
    usable: usize,
}

/// The rows of the table `name` of the database `data`.
pub fn table(data: &[u8], name: &str) -> Result<Table> {
    if data.len() < 100 || &data[..16] != b"SQLite format 3\0" {
        return Err(Error::format(WHAT, "bad magic"));
    }
    let page_size = match u16::from_be_bytes([data[16], data[17]]) {
        1 => 65536,
        size if size >= 512 && size.is_power_of_two() => usize::from(size),
        size => return Err(Error::format(WHAT, format!("page size {size}"))),
    };
    let usable = page_size - usize::from(data[20]);
    let db = Db { data, page_size, usable };

    // The schema is the table on page 1: type, name, tbl_name, rootpage, sql.
    let mut schema = Vec::new();
    db.rows(1, 0, &mut schema)?;
    let entry = schema.iter().find(|(_, row)| {
        row.first().and_then(Value::as_text) == Some("table")
            && row.get(1).and_then(Value::as_text).is_some_and(|found| found.eq_ignore_ascii_case(name))
    });
    let (_, entry) = entry.ok_or_else(|| Error::format(WHAT, format!("no table `{name}`")))?;
    let root = entry.get(3).and_then(Value::as_integer).unwrap_or(0);
    let sql = entry.get(4).and_then(Value::as_text).unwrap_or_default();
    let (columns, key) = columns(sql)?;
    let root = usize::try_from(root).ok().filter(|&root| root >= 1);
    let root = root.ok_or_else(|| Error::format(WHAT, "bad root page"))?;

    let mut found = Vec::new();
    db.rows(root, 0, &mut found)?;
    let rows = found
        .into_iter()
        .map(|(rowid, mut row)| {
            row.resize(columns.len(), Value::Null);
            if let Some(key) = key {
                row[key] = Value::Integer(rowid);
            }
            row
        })
        .collect();
    Ok(Table { columns, rows })
}

/// The column names of a `CREATE TABLE` statement, and which one, if any, is
/// the `INTEGER PRIMARY KEY` that holds the rowid.
fn columns(sql: &str) -> Result<(Vec<String>, Option<usize>)> {
    let (Some(open), Some(close)) = (sql.find('('), sql.rfind(')')) else {
        return Err(Error::format(WHAT, "unreadable table definition"));
    };
    let mut columns = Vec::new();
    let mut key = None;
    for part in sql[open + 1..close].split(',') {
        let words: Vec<String> = part.split_whitespace().map(str::to_ascii_uppercase).collect();
        let Some(first) = part.split_whitespace().next() else { continue };
        // Table constraints, not columns.
        if ["PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "CONSTRAINT"].contains(&words[0].as_str()) {
            continue;
        }
        let is_key = words.get(1).map(String::as_str) == Some("INTEGER")
            && words.windows(2).any(|pair| pair[0] == "PRIMARY" && pair[1] == "KEY");
        if is_key {
            key = Some(columns.len());
        }
        columns.push(first.trim_matches(|c| matches!(c, '"' | '`' | '[' | ']')).to_owned());
    }
    Ok((columns, key))
}

impl Db<'_> {
    fn page(&self, number: usize) -> Result<&[u8]> {
        let start = (number - 1) * self.page_size;
        self.data
            .get(start..start + self.page_size)
            .ok_or_else(|| Error::format(WHAT, format!("page {number} is past the end")))
    }

    /// Adds the rows of the table B-tree at page `number` to `out`.
    fn rows(&self, number: usize, depth: usize, out: &mut Vec<(i64, Vec<Value>)>) -> Result<()> {
        if depth > MAX_DEPTH || number == 0 {
            return Err(Error::format(WHAT, "table tree too deep"));
        }
        let page = self.page(number)?;
        // Page 1 begins with the 100-byte database header.
        let at = if number == 1 { 100 } else { 0 };
        let kind = page[at];
        let cells = usize::from(u16::from_be_bytes([page[at + 3], page[at + 4]]));
        let header = if kind == 0x05 { 12 } else { 8 };
        let pointer = |index: usize| -> Result<usize> {
            let spot = at + header + index * 2;
            let bytes = page.get(spot..spot + 2).ok_or_else(|| Error::format(WHAT, "cell pointer"))?;
            Ok(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
        };
        match kind {
            0x05 => {
                for index in 0..cells {
                    let cell = pointer(index)?;
                    let child = page.get(cell..cell + 4).ok_or_else(|| Error::format(WHAT, "cell"))?;
                    let child = u32::from_be_bytes([child[0], child[1], child[2], child[3]]);
                    self.rows(child as usize, depth + 1, out)?;
                }
                let right = &page[at + 8..at + 12];
                let right = u32::from_be_bytes([right[0], right[1], right[2], right[3]]);
                self.rows(right as usize, depth + 1, out)
            }
            0x0d => {
                for index in 0..cells {
                    out.push(self.leaf_cell(page, pointer(index)?)?);
                }
                Ok(())
            }
            other => Err(Error::format(WHAT, format!("page type 0x{other:02x} in a table"))),
        }
    }

    fn leaf_cell(&self, page: &[u8], cell: usize) -> Result<(i64, Vec<Value>)> {
        let rest = page.get(cell..).ok_or_else(|| Error::format(WHAT, "cell past the page"))?;
        let (size, used) = varint(rest)?;
        let (rowid, more) = varint(&rest[used..])?;
        let start = used + more;
        let size = usize::try_from(size).map_err(|_| Error::format(WHAT, "cell size"))?;
        let payload = self.payload(&rest[start..], size)?;
        Ok((rowid as i64, record(&payload)?))
    }

    /// The `size` bytes of a cell's payload that begins with `local`, with
    /// what overflows onto other pages.
    fn payload(&self, local: &[u8], size: usize) -> Result<Vec<u8>> {
        let usable = self.usable;
        let most = usable - 35;
        if size <= most {
            return local.get(..size).map(<[u8]>::to_vec).ok_or_else(|| Error::format(WHAT, "payload"));
        }
        let least = (usable - 12) * 32 / 255 - 23;
        let kept = least + (size - least) % (usable - 4);
        let kept = if kept <= most { kept } else { least };
        let here = local.get(..kept + 4).ok_or_else(|| Error::format(WHAT, "payload"))?;
        let mut out = here[..kept].to_vec();
        let mut next = u32::from_be_bytes([here[kept], here[kept + 1], here[kept + 2], here[kept + 3]]);
        let mut pages = 0;
        while out.len() < size {
            pages += 1;
            if next == 0 || pages > self.data.len() / self.page_size {
                return Err(Error::format(WHAT, "overflow chain ends early"));
            }
            let page = self.page(next as usize)?;
            next = u32::from_be_bytes([page[0], page[1], page[2], page[3]]);
            let take = (size - out.len()).min(usable - 4);
            out.extend_from_slice(&page[4..4 + take]);
        }
        Ok(out)
    }
}

/// A big-endian variable-length integer: its value and its length in bytes.
fn varint(bytes: &[u8]) -> Result<(u64, usize)> {
    let mut value = 0u64;
    for (index, &byte) in bytes.iter().enumerate().take(9) {
        if index == 8 {
            return Ok(((value << 8) | u64::from(byte), 9));
        }
        value = (value << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok((value, index + 1));
        }
    }
    Err(Error::format(WHAT, "varint past the end"))
}

/// The values of a record: a header of serial types, then the values.
fn record(payload: &[u8]) -> Result<Vec<Value>> {
    let (header_size, mut at) = varint(payload)?;
    let header_size = header_size as usize;
    let mut body = header_size;
    let mut values = Vec::new();
    while at < header_size {
        let (kind, used) = varint(payload.get(at..header_size).unwrap_or_default())?;
        at += used;
        let size = match kind {
            0 | 8 | 9 => 0,
            1..=4 => kind as usize,
            5 => 6,
            6 | 7 => 8,
            kind if kind >= 12 => ((kind - 12) / 2) as usize,
            kind => return Err(Error::format(WHAT, format!("serial type {kind}"))),
        };
        let bytes = payload.get(body..body + size).ok_or_else(|| Error::format(WHAT, "record"))?;
        body += size;
        let integer = || {
            let mut value = if bytes.first().is_some_and(|byte| byte & 0x80 != 0) { -1i64 } else { 0 };
            for &byte in bytes {
                value = (value << 8) | i64::from(byte);
            }
            value
        };
        values.push(match kind {
            0 => Value::Null,
            1..=6 => Value::Integer(integer()),
            7 => Value::Real(f64::from_bits(integer() as u64)),
            8 => Value::Integer(0),
            9 => Value::Integer(1),
            kind if kind % 2 == 0 => Value::Blob(bytes.to_vec()),
            _ => Value::Text(String::from_utf8_lossy(bytes).into_owned()),
        });
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_and_records_are_read() {
        assert_eq!(varint(&[0x05]).unwrap(), (5, 1));
        assert_eq!(varint(&[0x81, 0x00]).unwrap(), (128, 2));
        // Header of 4 bytes: an integer of 1 byte, a text of 2, a blob of 1.
        let payload = [4, 1, 17, 14, 0xfe, b'h', b'i', 0xaa];
        let values = record(&payload).unwrap();
        assert_eq!(values, [Value::Integer(-2), Value::Text("hi".into()), Value::Blob(vec![0xaa])]);
    }

    #[test]
    fn the_columns_of_a_table_are_read() {
        let sql = "CREATE TABLE files(ordinal INTEGER PRIMARY KEY NOT NULL,cKey BLOB NOT NULL,\
                   path TEXT NOT NULL)";
        let (columns, key) = columns(sql).unwrap();
        assert_eq!(columns, ["ordinal", "cKey", "path"]);
        assert_eq!(key, Some(0));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(table(b"not a database", "files").is_err());
    }
}
