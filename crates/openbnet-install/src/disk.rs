// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing files so that no half of one stays, and the space left for them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Writes under another name first, and then puts the file in its place.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary(path);
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    fs::rename(&temporary, path)
}

const TEMPORARY: &str = ".openbnet";

pub fn temporary(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(TEMPORARY);
    name.into()
}

pub fn is_temporary(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(TEMPORARY))
}

/// Bytes free for this user where `path` is or will be.
pub fn free_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|folder| folder.exists())?;
    let stats = rustix::fs::statvfs(existing).ok()?;
    stats.f_bavail.checked_mul(stats.f_frsize)
}

/// `relative` below `root`. Windows does not tell upper and lower case
/// apart, so a folder or file that differs only in that is the same one.
pub fn place(root: &Path, relative: &Path) -> PathBuf {
    let mut path = root.to_owned();
    for part in relative.components() {
        let exact = path.join(part);
        let wanted = part.as_os_str().to_string_lossy();
        let same = (!exact.exists())
            .then(|| fs::read_dir(&path).ok())
            .flatten()
            .into_iter()
            .flat_map(|entries| entries.flatten())
            .find(|entry| entry.file_name().to_string_lossy().eq_ignore_ascii_case(&wanted));
        path = same.map_or(exact, |entry| entry.path());
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_whatever_their_case() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("Utils/Tool.dll"), b"old").unwrap();
        let path = place(dir.path(), Path::new("UTILS/tool.DLL"));
        assert_eq!(path, dir.path().join("Utils/Tool.dll"));
        assert_eq!(place(dir.path(), Path::new("new/x")), dir.path().join("new/x"));
        write(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read_dir(dir.path().join("Utils")).unwrap().count(), 1);
        assert!(free_space(&dir.path().join("not/there")).unwrap() > 0);
    }
}
