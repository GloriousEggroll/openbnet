// SPDX-License-Identifier: GPL-3.0-or-later
//! The file list of builds without a root, such as those of The Outer Worlds
//! 2: an SQLite database that the build config names as `build-file-db`, in
//! place of the entries of the install manifest, which then has none.
//!
//! Its table `files` has, for each file, its path, its content key (`cKey`),
//! its size (`cSize`), and the content key of its BLTE header (`eHeaderKey`),
//! which is an object of its own: with `no-frame-encoding`, the chunks the
//! header lists are objects of their own too, each under the checksum the
//! header gives it. The table `tags` has the tags in the layout of the install
//! manifest's, one bit for each file in the order of `ordinal`; `meta` says
//! how many tags and files there are.

use std::path::{Component, PathBuf};

use crate::error::{Error, Result};
use crate::install::{Tag, read_tag_list};
use crate::key::Key;
use crate::sqlite::{self, Value};
use crate::tags::TagQuery;

const WHAT: &str = "build file list";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub content_key: Key,
    pub size: u64,
    /// The content key of the file's BLTE header.
    pub header_key: Key,
    /// The size of the file's chunks as stored.
    pub encoded_size: u64,
}

impl FileEntry {
    /// The path below the installation's folder, which must stay below it.
    pub fn relative_path(&self) -> Result<PathBuf> {
        let path = PathBuf::from(self.path.replace('\\', "/"));
        let inside = path.components().all(|part| matches!(part, Component::Normal(_)));
        if !inside || path.as_os_str().is_empty() {
            return Err(Error::format(WHAT, format!("unsafe path {:?}", self.path)));
        }
        Ok(path)
    }
}

pub struct FileDb {
    tags: Vec<Tag>,
    entries: Vec<FileEntry>,
}

impl FileDb {
    pub fn parse(data: &[u8]) -> Result<FileDb> {
        let files = sqlite::table(data, "files")?;
        let column = |name| files.column(name);
        let (ordinal, path, content, size, header, encoded) = (
            column("ordinal")?,
            column("path")?,
            column("cKey")?,
            column("cSize")?,
            column("eHeaderKey")?,
            column("eSize")?,
        );
        let key = |value: &Value| -> Result<Key> {
            let bytes = value.as_blob().ok_or_else(|| Error::format(WHAT, "key is not a blob"))?;
            let bytes: [u8; 16] =
                bytes.try_into().map_err(|_| Error::format(WHAT, "key is not 16 bytes"))?;
            Ok(Key(bytes))
        };
        let number = |value: &Value| -> Result<u64> {
            let number = value.as_integer().ok_or_else(|| Error::format(WHAT, "not a number"))?;
            u64::try_from(number).map_err(|_| Error::format(WHAT, "negative number"))
        };
        let mut rows: Vec<(u64, FileEntry)> = Vec::with_capacity(files.rows.len());
        for row in &files.rows {
            let entry = FileEntry {
                path: row[path].as_text().ok_or_else(|| Error::format(WHAT, "path"))?.to_owned(),
                content_key: key(&row[content])?,
                size: number(&row[size])?,
                header_key: key(&row[header])?,
                encoded_size: number(&row[encoded])?,
            };
            rows.push((number(&row[ordinal])?, entry));
        }
        rows.sort_by_key(|(ordinal, _)| *ordinal);
        if rows.iter().enumerate().any(|(index, (ordinal, _))| index as u64 != *ordinal) {
            return Err(Error::format(WHAT, "ordinals are not 0, 1, 2…"));
        }
        let entries: Vec<FileEntry> = rows.into_iter().map(|(_, entry)| entry).collect();

        let tags = match sqlite::table(data, "tags") {
            Ok(table) => {
                let count = sqlite::table(data, "meta")
                    .ok()
                    .and_then(|meta| {
                        let column = meta.column("tagCount").ok()?;
                        meta.rows.first()?.get(column)?.as_integer()
                    })
                    .and_then(|count| u16::try_from(count).ok())
                    .ok_or_else(|| Error::format(WHAT, "no tag count"))?;
                let data_column = table.column("data")?;
                let blob: Vec<u8> = table
                    .rows
                    .iter()
                    .filter_map(|row| row.get(data_column)?.as_blob())
                    .flatten()
                    .copied()
                    .collect();
                read_tag_list(&blob, count, entries.len(), WHAT)?
            }
            Err(_) => Vec::new(),
        };
        Ok(FileDb { tags, entries })
    }

    pub fn entries(&self) -> &[FileEntry] {
        &self.entries
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// The files an installation described by `query` has.
    pub fn wanted<'a>(&'a self, query: &TagQuery) -> impl Iterator<Item = &'a FileEntry> {
        let wanted = query.select(&self.tags, self.entries.len());
        let entries = self.entries.iter().enumerate();
        entries.filter(move |(index, _)| wanted.contains(*index)).map(|(_, entry)| entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with Python's sqlite3: 300 files `Game/File000.dat`…, of which
    /// number 7 has a folder of 3000 letters in its path, which overflows its
    /// page; content keys are the MD5 of `c0`, `c1`…, sizes 1000, 1001…; the
    /// tag `Windows` (type 1) is on all, `enUS` (type 3) on the even ones.
    const FIXTURE: &[u8] = include_bytes!("testdata/file_db.sqlite");

    #[test]
    fn the_files_and_tags_are_read() {
        let db = FileDb::parse(FIXTURE).unwrap();
        let entries = db.entries();
        assert_eq!(entries.len(), 300);
        assert_eq!(entries[0].path, "Game/File000.dat");
        assert_eq!(entries[0].content_key, Key::md5_of(&mut &b"c0"[..]).unwrap());
        assert_eq!((entries[299].size, entries[299].encoded_size), (1299, 799));
        assert_eq!(entries[7].path.len(), "Game/".len() + 3001 + "File007.dat".len());
        assert_eq!(db.tags().len(), 2);
        let wanted = db.wanted(&TagQuery::parse("Windows enUS")).count();
        assert_eq!(wanted, 150);
        assert_eq!(db.wanted(&TagQuery::parse("Windows")).count(), 300);
    }

    #[test]
    fn paths_stay_inside() {
        let mut entry = FileDb::parse(FIXTURE).unwrap().entries()[0].clone();
        assert!(entry.relative_path().is_ok());
        entry.path = "../outside".to_owned();
        assert!(entry.relative_path().is_err());
    }
}
