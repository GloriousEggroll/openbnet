// SPDX-License-Identifier: GPL-3.0-or-later
//! "Scan for Games": looks for games of the publisher that are on this
//! computer already. It only reads folders, and the file in which each game
//! says what it is.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use openbnet_core::classic;
use openbnet_core::install::Install;

/// A folder with games: product codes, and the version of each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub root: PathBuf,
    pub games: Vec<(String, String)>,
}

/// A scan ends after this time with what it has.
const PATIENCE: Duration = Duration::from_secs(45);
/// Folders with thousands of entries hold files, not games.
const MOST_ENTRIES: usize = 4000;

/// Where to look, and how many folders deep.
pub fn places(home: &Path, known: &[PathBuf]) -> Vec<(PathBuf, usize)> {
    let mut places: Vec<(PathBuf, usize)> = Vec::new();
    // Beside the games that are known, which is likely and quick.
    places.extend(known.iter().map(|folder| (folder.clone(), 1)));
    for (place, depth) in [
        ("Games", 5),
        (".wine", 1),
        (".local/share/lutris", 3),
        (".local/share/bottles/bottles", 2),
        (".var/app/com.usebottles.bottles/data/bottles/bottles", 2),
        (".local/share/Steam/steamapps/compatdata", 3),
        (".steam/steam/steamapps/compatdata", 3),
        (".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/compatdata", 3),
        ("", 3),
    ] {
        places.push((home.join(place), depth));
    }
    // Other drives: /mnt/<drive>, /run/media/<user>/<drive>.
    places.extend([("/mnt", 5), ("/media", 5), ("/run/media", 6)].map(|(p, d)| (p.into(), d)));
    places
}

/// Looks through `places`. Each folder is looked at once.
pub fn scan(places: &[(PathBuf, usize)]) -> Vec<Found> {
    let mut walk = Walk {
        seen: HashSet::new(),
        found: Vec::new(),
        end: Instant::now() + PATIENCE,
    };
    for (place, depth) in places {
        walk.look(place, *depth);
    }
    walk.found
}

/// The games in `root` itself.
pub fn games_in(root: &Path) -> Option<Found> {
    let mut games = Vec::new();
    if let Ok(Some(install)) = Install::detect(root) {
        for build in install.builds {
            if !build.product.is_empty() && !games.iter().any(|(it, _)| *it == build.product) {
                games.push((build.product, build.version));
            }
        }
    }
    if classic::file_in(root, classic::PROGRAM).is_some() {
        games.extend(classic::ALL.iter().filter_map(|classic| {
            Some((classic.product.to_owned(), classic.version_in(root)?))
        }));
    }
    (!games.is_empty()).then(|| Found { root: root.to_owned(), games })
}

struct Walk {
    /// Folders by what they are rather than how they are called, with how
    /// deep they were looked into.
    seen: HashSet<(PathBuf, usize)>,
    found: Vec<Found>,
    end: Instant,
}

impl Walk {
    fn look(&mut self, folder: &Path, depth: usize) {
        if Instant::now() > self.end {
            return;
        }
        let Ok(real) = folder.canonicalize() else { return };
        // Nothing new is in one that was looked into as deep.
        if (depth..8).any(|depth| self.seen.contains(&(real.clone(), depth))) {
            return;
        }
        self.seen.insert((real.clone(), depth));
        if self.found.iter().any(|found| found.root == real) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&real) else { return };
        let mut folders = Vec::new();
        let mut is_game = false;
        for entry in entries.flatten().take(MOST_ENTRIES) {
            // Links are not followed: a Windows drive has one to everything.
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                folders.push((name.to_lowercase(), entry.path()));
            } else {
                is_game |= matches!(&*name, ".build.info" | ".product.db")
                    || name.eq_ignore_ascii_case(classic::PROGRAM);
            }
        }
        if is_game && let Some(found) = games_in(&real) {
            self.found.push(found);
            return;
        }
        folders.sort();
        // The drive of a Wine prefix, which is worth two more levels: the
        // games are in "Program Files (x86)".
        if let Some((_, drive)) = folders.iter().find(|(name, _)| name == "drive_c") {
            let drive = drive.clone();
            return self.look(&drive, 2);
        }
        if depth == 0 {
            return;
        }
        for (name, folder) in folders {
            const NEVER: [&str; 7] =
                ["windows", "users", "programdata", "dosdevices", "lost+found", "node_modules", "$recycle.bin"];
            if !name.starts_with('.') && !NEVER.contains(&name.as_str()) {
                self.look(&folder, depth - 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(root: &Path, product: &str) {
        std::fs::create_dir_all(root).unwrap();
        let info = format!(
            "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|Version!STRING:0|Product!STRING:0\n\
             us|1|{}|1.2.3|{product}\n",
            "0".repeat(32)
        );
        std::fs::write(root.join(".build.info"), info).unwrap();
    }

    #[test]
    fn games_are_found_where_people_have_them() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let in_games = home.join("Games/battlenet/drive_c/Program Files (x86)/Diablo IV");
        let in_steam =
            home.join(".local/share/Steam/steamapps/compatdata/123/pfx/drive_c/Program Files (x86)/Hearthstone");
        let in_wine = home.join(".wine/drive_c/Warcraft III");
        game(&in_games, "fenris");
        game(&in_steam, "hsb");
        game(&in_wine, "w3");
        // Not looked into, or too deep.
        game(&home.join(".cache/old/Game"), "wow");
        game(&home.join("a/b/c/d/e/Game"), "wow");
        std::os::unix::fs::symlink(&home, home.join("Games/battlenet/all")).unwrap();

        let places: Vec<_> =
            places(&home, &[]).into_iter().filter(|(place, _)| place.starts_with(&home)).collect();
        let mut found: Vec<_> = scan(&places)
            .into_iter()
            .map(|found| (found.games[0].0.clone(), found.games[0].1.clone(), found.root))
            .collect();
        found.sort();
        let version = || "1.2.3".to_owned();
        let expected = [
            ("fenris".to_owned(), version(), in_games),
            ("hsb".to_owned(), version(), in_steam),
            ("w3".to_owned(), version(), in_wine),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn an_empty_folder_has_no_games() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(games_in(dir.path()), None);
        assert!(scan(&[(dir.path().to_owned(), 3), ("/no/such/folder".into(), 3)]).is_empty());
    }

    /// This computer, of which only numbers and product codes are shown.
    #[test]
    #[ignore = "looks at the files of whoever runs it"]
    fn this_computer_is_looked_through() {
        let home = directories::BaseDirs::new().unwrap().home_dir().to_owned();
        let start = Instant::now();
        let found = scan(&places(&home, &[]));
        let codes: Vec<&str> =
            found.iter().flat_map(|found| found.games.iter().map(|(code, _)| code.as_str())).collect();
        println!("{} folders in {:?}: {codes:?}", found.len(), start.elapsed());
    }
}
