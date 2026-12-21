// SPDX-License-Identifier: GPL-3.0-or-later
//! Deletes the files of an installed game: those that the publisher's product
//! config names for that, as the official client does. What else is in the
//! folder is the player's.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use openbnet_core::cdn::fetch_product_config;
use openbnet_core::classic::{self, Classic};
use openbnet_core::install::{BUILD_INFO, Install};
use openbnet_core::product_config::{Deletion, ProductConfig};
use openbnet_core::ribbit::{Region, Ribbit};
use openbnet_core::transport::Transport;
use openbnet_tact::store;

use crate::{Error, build_info, disk, job};

/// In the folder of every installation, beside what the config names.
const RECORDS: [&str; 8] = [
    ".product.db",
    ".product.db.new",
    ".product.db.old",
    ".agent.db",
    ".patch.result",
    ".build.db",
    "Launcher.db",
    ".flavor.info",
];

/// What the installers of Diablo II and its expansion, and the game's own
/// updater, put into their folder.
const CLASSIC: [&str; 31] = [
    "d2char.mpq", "d2data.mpq", "d2music.mpq", "d2sfx.mpq", "d2speech.mpq", "d2video.mpq",
    "d2exp.mpq", "d2xmusic.mpq", "d2xtalk.mpq", "d2xvideo.mpq", "patch_d2.mpq", "Game.exe",
    "Diablo II.exe", "D2.LNG", "binkw32.dll", "ijl11.dll", "SmackW32.dll", "BlizzardError.exe",
    "SystemSurvey.exe", "BNUpdate.exe", "BNUpdate.log", "BnetLog.txt", "Patch.txt", "default.key",
    "D2VidTst.exe", "License.txt", "ReadMe.txt", "Uninstall.exe", "Uninstall.xml", "bncache.dat",
    "D3D8.log",
];

/// Deletes the files of `product` in `root`. Returns whether something is
/// left in the folder.
pub fn remove(
    root: &Path,
    product: &str,
    region: Region,
    transport: &dyn Transport,
) -> Result<bool, Error> {
    if let Some(classic) = classic::find(product) {
        return remove_classic(root, classic);
    }
    let gone = || Error::write(root, io::Error::from(io::ErrorKind::NotFound));
    // So that no other folder is touched, whatever the settings say.
    let install = Install::detect(root)?.ok_or_else(gone)?;
    let build = install.build(product).ok_or_else(gone)?;
    let ribbit = Ribbit::new(transport, region);
    let version = ribbit.version(product)?;
    let config = fetch_product_config(&transport, &ribbit.cdn(product)?, &version.product_config)?;
    if config.deletions.is_empty() {
        return Err(Error::Incomplete);
    }
    let data = root.join(&config.data_dir);
    if !config.containerless && store::is_in_use(&data.join("data")) {
        return Err(Error::InUse("The game, or another program that uses its files,".into()));
    }
    job::tidy(root);
    let is_alone = install.builds.iter().all(|other| other.product == build.product);
    delete(root, &config, is_alone)?;
    let records = root.join(BUILD_INFO);
    if is_alone {
        // Last: until here the folder counts as the game's, so that this can
        // be repeated.
        delete_named(root, Path::new(BUILD_INFO), &[])?;
    } else {
        let text = fs::read_to_string(&records).map_err(|error| Error::write(&records, error))?;
        let text = build_info::without(&text, &build.product, &build.cdn_path);
        disk::write(&records, text.as_bytes()).map_err(|error| Error::write(&records, error))?;
    }
    // Goes only if it is empty.
    let _ = fs::remove_dir(root);
    Ok(is_alone && root.exists())
}

fn delete(root: &Path, config: &ProductConfig, is_alone: bool) -> Result<(), Error> {
    let game = match &config.shared_subfolder {
        Some(folder) => disk::place(root, folder),
        None => root.to_owned(),
    };
    for Deletion { of_game, path, kept } in &config.deletions {
        // Some name it, too.
        if game == root && path == Path::new(BUILD_INFO) {
            continue;
        }
        // What is beside the game's own folder belongs to the others too.
        if is_alone || (*of_game && game != root) {
            delete_named(if *of_game { &game } else { root }, path, kept)?;
        }
    }
    if is_alone || game != root {
        for name in RECORDS {
            delete_named(&game, Path::new(name), &[])?;
        }
    }
    if is_alone && game != root {
        for name in RECORDS {
            delete_named(root, Path::new(name), &[])?;
        }
    }
    if game != root {
        let _ = fs::remove_dir(&game);
    }
    Ok(())
}

/// Both games are one installation: what is left without the expansion is
/// not the game that was there before.
fn remove_classic(root: &Path, classic: &Classic) -> Result<bool, Error> {
    if classic.version_in(root).is_none() {
        return Err(Error::write(root, io::Error::from(io::ErrorKind::NotFound)));
    }
    let last = classic::PROGRAM;
    for name in CLASSIC.into_iter().filter(|name| *name != last).chain([classic::DOWNLOAD, classic::EXPANSION_DOWNLOAD, last]) {
        delete_named(root, Path::new(name), &[])?;
    }
    let _ = fs::remove_dir(root);
    Ok(root.exists())
}

/// Deletes the files and folders below `folder` that `path` means, of which
/// the last part may have `*` for anything, but not those in `kept`.
fn delete_named(folder: &Path, path: &Path, kept: &[PathBuf]) -> Result<(), Error> {
    let Some(name) = path.file_name().map(|name| name.to_string_lossy().to_lowercase()) else {
        return Ok(());
    };
    let parent = path.parent().map_or(folder.to_owned(), |parent| disk::place(folder, parent));
    let kept: Vec<PathBuf> = kept.iter().map(|path| disk::place(folder, path)).collect();
    let entries = match fs::read_dir(&parent) {
        Ok(entries) => entries,
        Err(error) if is_absence(&error) => return Ok(()),
        Err(error) => return Err(Error::write(&parent, error)),
    };
    for entry in entries.flatten() {
        if matches(&name, &entry.file_name().to_string_lossy().to_lowercase()) {
            delete_tree(&entry.path(), &kept)?;
        }
    }
    // Such as `Mods`, of which only parts are named.
    if parent != folder {
        let _ = fs::remove_dir(&parent);
    }
    Ok(())
}

fn is_absence(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

/// A link is deleted, not what it leads to.
fn delete_tree(path: &Path, kept: &[PathBuf]) -> Result<(), Error> {
    if kept.iter().any(|kept| kept == path) {
        return Ok(());
    }
    let is_folder = fs::symlink_metadata(path).is_ok_and(|it| it.is_dir());
    let done = if !is_folder {
        fs::remove_file(path)
    } else if kept.iter().any(|kept| kept.starts_with(path)) {
        for entry in fs::read_dir(path).map_err(|error| Error::write(path, error))?.flatten() {
            delete_tree(&entry.path(), kept)?;
        }
        let _ = fs::remove_dir(path);
        Ok(())
    } else {
        fs::remove_dir_all(path)
    };
    match done {
        Err(error) if !is_absence(&error) => Err(Error::write(path, error)),
        _ => Ok(()),
    }
}

/// Whether `name` is like `pattern`, in which `*` is anything.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, rest)) => name.strip_prefix(start).is_some_and(|name| {
            name.char_indices()
                .map(|(at, _)| at)
                .chain([name.len()])
                .any(|at| matches(rest, &name[at..]))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(subfolder: Option<&str>) -> ProductConfig {
        let document = serde_json::json!({
            "all": {"config": {
                "product": "demo",
                "shared_container_default_subfolder": subfolder,
            }},
            "platform": {"win": {"config": {"uninstall": [
                {"delete_registry_key_list": {"root": "SOFTWARE", "subkeys": ["Demo"]}},
                {"delete_folder": {"root": "%titlepath%", "relative_paths": ["Data", "../x", ""]}},
                {"delete_folder": {"root": "%game%", "relative_paths": ["Maps", "Mods/Core.Mod"],
                    "exclusions": ["Maps/save"]}},
                {"delete_folder": {"root": "%programfilescommon%", "relative_paths": ["Other"]}},
                {"delete_file": {"root": "%game%", "relative_paths": [".build.info", "Demo*.exe"]}},
            ]}}},
        });
        ProductConfig::parse(document.to_string().as_bytes()).unwrap()
    }

    fn fill(folder: &Path, files: &[&str]) {
        for file in files {
            disk::write(&folder.join(file), b"x").unwrap();
        }
    }

    #[test]
    fn only_what_is_the_games_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (root, outside) = (dir.path().join("game"), dir.path().join("x"));
        fill(dir.path(), &["x/mine"]);
        fill(&root, &[
            "data/data/data.000", "Maps/a", "Maps/Save/mine", "mods/core.mod/a", "Mods.txt",
            "Demo.exe", "demo_x64.EXE", "Demo.txt", "Other/a", ".product.db", ".build.info",
        ]);
        std::os::unix::fs::symlink(&outside, root.join("data/link")).unwrap();
        delete(&root, &config(None), true).unwrap();
        let left = |path: &str| root.join(path).exists();
        for path in ["data", "Maps/a", "mods", "Demo.exe", "demo_x64.EXE", ".product.db"] {
            assert!(!left(path), "{path}");
        }
        for path in ["Maps/Save/mine", "Mods.txt", "Demo.txt", "Other/a", ".build.info"] {
            assert!(left(path), "{path}");
        }
        assert!(outside.join("mine").exists());
    }

    #[test]
    fn versions_in_one_folder_leave_each_other_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let config = config(Some("_demo_"));
        let files = ["Data/a", "_demo_/Demo.exe", "_demo_/.flavor.info", "_other_/Demo.exe"];
        fill(root, &files);
        delete(root, &config, false).unwrap();
        assert!(root.join("Data/a").exists() && root.join("_other_/Demo.exe").exists());
        assert!(!root.join("_demo_").exists());
        fill(root, &files);
        delete(root, &config, true).unwrap();
        assert!(!root.join("Data").exists() && root.join("_other_/Demo.exe").exists());
    }

    #[test]
    fn another_folder_is_never_touched() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path(), &["Data/mine", "d2data.mpq"]);
        let transport = openbnet_core::transport::MemoryTransport::new();
        for product in ["demo", "d2"] {
            assert!(remove(dir.path(), product, Region::Us, &transport).is_err());
        }
        assert!(dir.path().join("Data/mine").exists() && dir.path().join("d2data.mpq").exists());
    }

    #[test]
    fn names_with_anything_in_them() {
        for (pattern, name) in [("a*.exe", "a.exe"), ("a*.exe", "ab.exe"), ("*", "x"), ("a*", "a"), ("a*c*", "abcd")] {
            assert!(matches(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [("a*.exe", "b.exe"), ("a*.exe", "a.exe.bak"), ("a", "ab"), ("a*é", "aé1")] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
    }
}
