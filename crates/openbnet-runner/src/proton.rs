// SPDX-License-Identifier: GPL-3.0-or-later
//! Which Proton versions are installed, and which one a launch should use.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// `PROTONPATH` value that makes umu download and use the latest GE-Proton;
/// also the name of that family of builds.
pub const LATEST_GE: &str = "GE-Proton";

/// The processor that builds of GE-Proton name, such as `x86_64` in
/// `GE-Proton11-19-x86_64`: this computer's.
pub fn host_arch() -> &'static str {
    std::env::consts::ARCH
}

/// The processor in the name of a build, if it has one.
fn arch_of(name: &str) -> Option<&str> {
    ["x86_64", "aarch64"].into_iter().find(|arch| name.ends_with(&format!("-{arch}")))
}

/// Whether the build called `name` runs on this computer, as far as its
/// name says.
fn suits(name: &str) -> bool {
    arch_of(name).is_none_or(|arch| arch == host_arch())
}

/// Whether `release`, such as `GE-Proton11-19`, is installed for this
/// computer's processor.
pub fn is_installed(installed: &[Proton], release: &str) -> bool {
    find(installed, release).is_some()
}

/// The installed build of `release`, see [`is_installed`].
pub fn find<'a>(installed: &'a [Proton], release: &str) -> Option<&'a Proton> {
    let wanted = split_name(release);
    installed.iter().find(|proton| suits(&proton.name) && split_name(&proton.name) == wanted)
}

/// Where a Proton that openbnet downloads goes: among Steam's own, where
/// Steam is, else among umu's.
pub fn install_folder(home: &Path) -> PathBuf {
    let steam = [home.join(".local/share/Steam"), home.join(".steam/root")];
    match steam.into_iter().find(|steam| steam.is_dir()) {
        Some(steam) => steam.join("compatibilitytools.d"),
        None => home.join(".local/share/umu/compatibilitytools"),
    }
}

/// An installed Proton.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proton {
    /// Name of its folder, such as `GE-Proton11-19-x86_64`.
    pub name: String,
    pub path: PathBuf,
}

/// Every Proton installed for Steam or umu: GE-Proton first, newest version
/// first within each family.
pub fn installed() -> Vec<Proton> {
    match std::env::var_os("HOME") {
        Some(home) => installed_in(&folders(Path::new(&home))),
        None => Vec::new(),
    }
}

/// Folders that hold one Proton per subfolder.
fn folders(home: &Path) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for steam in [
        home.join(".local/share/Steam"),
        home.join(".steam/root"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ] {
        folders.push(steam.join("compatibilitytools.d"));
        folders.push(steam.join("steamapps/common"));
    }
    folders.push(home.join(".local/share/umu/compatibilitytools"));
    folders.push(PathBuf::from("/usr/share/steam/compatibilitytools.d"));
    folders
}

/// [`installed`] in `folders` alone.
pub fn installed_in_folders(folders: &[PathBuf]) -> Vec<Proton> {
    installed_in(folders)
}

fn installed_in(folders: &[PathBuf]) -> Vec<Proton> {
    // Steam's folder is usually reachable under several names.
    let mut seen = HashSet::new();
    let mut found: Vec<Proton> = folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name().into_string().ok()?;
            let usable = path.join("proton").is_file() && path.join("toolmanifest.vdf").is_file();
            (usable && seen.insert(fs::canonicalize(&path).ok()?)).then_some(Proton { name, path })
        })
        .collect();
    found.sort_by_key(|proton| {
        let (family, version) = split_name(&proton.name);
        (family != LATEST_GE, family.to_owned(), Reverse(version))
    });
    found
}

/// `GE-Proton11-19-x86_64` is family `GE-Proton`, version 11, 19.
fn split_name(name: &str) -> (&str, Vec<u32>) {
    let plain = name
        .trim_end_matches("-x86_64")
        .trim_end_matches("-aarch64");
    let start = plain
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(plain.len());
    let version = plain[start..]
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect();
    (plain[..start].trim_end_matches([' ', '-']), version)
}

/// The Proton for a saved `choice` (a [`Proton::name`]). Without a choice,
/// or when it is no longer installed: the `latest` release of GE-Proton
/// that is known, such as `GE-Proton11-19`, else the newest GE-Proton
/// installed, for this computer's processor, else the first one installed.
/// `None` when there is none.
pub fn choose<'a>(
    installed: &'a [Proton],
    choice: Option<&str>,
    latest: Option<&str>,
) -> Option<&'a Proton> {
    let is_ge = |proton: &&Proton| split_name(&proton.name).0 == LATEST_GE;
    choice
        .and_then(|choice| installed.iter().find(|proton| proton.name == choice))
        .or_else(|| latest.and_then(|latest| find(installed, latest)))
        .or_else(|| installed.iter().filter(is_ge).find(|proton| suits(&proton.name)))
        .or_else(|| installed.iter().find(|proton| suits(&proton.name)))
        .or_else(|| installed.first())
}

/// The choice that counts for a game: its own, unless that Proton is no
/// longer installed, else the global one.
pub fn choice_for<'a>(
    installed: &[Proton],
    own: Option<&'a str>,
    global: Option<&'a str>,
) -> Option<&'a str> {
    own.filter(|own| installed.iter().any(|proton| proton.name == *own)).or(global)
}

/// `PROTONPATH` for a game, see [`choice_for`] and [`choose`]: the folder of
/// the Proton to use. `None` when none is installed.
pub fn proton_path(
    own: Option<&str>,
    global: Option<&str>,
    latest: Option<&str>,
) -> Option<String> {
    let installed = installed();
    let chosen = choose(&installed, choice_for(&installed, own, global), latest)?;
    Some(chosen.path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn install(folder: &Path, name: &str) {
        let dir = folder.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("proton"), "").unwrap();
        fs::write(dir.join("toolmanifest.vdf"), "").unwrap();
    }

    #[test]
    fn a_games_own_choice_goes_first_while_installed() {
        let installed = [Proton { name: "A".to_owned(), path: PathBuf::new() }];
        assert_eq!(choice_for(&installed, Some("A"), Some("B")), Some("A"));
        assert_eq!(choice_for(&installed, Some("gone"), Some("B")), Some("B"));
        assert_eq!(choice_for(&installed, None, None), None);
    }

    #[test]
    fn lists_each_proton_once_newest_ge_first() {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        for name in [
            "GE-Proton11-5",
            "GE-Proton11-19-x86_64",
            "GE-Proton9-27",
            "Proton 10.0",
            "Proton 11.0",
        ] {
            install(&tools, name);
        }
        fs::create_dir_all(tools.join("Some Game")).unwrap();
        let alias = dir.path().join("alias");
        symlink(&tools, &alias).unwrap();

        let found = installed_in(&[tools, alias, dir.path().join("missing")]);
        let names: Vec<_> = found.iter().map(|proton| proton.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "GE-Proton11-19-x86_64",
                "GE-Proton11-5",
                "GE-Proton9-27",
                "Proton 11.0",
                "Proton 10.0"
            ]
        );
    }

    #[test]
    fn chooses_the_saved_then_the_preferred_then_the_newest() {
        let list = |names: &[&str]| -> Vec<Proton> {
            names
                .iter()
                .map(|name| Proton {
                    name: (*name).to_owned(),
                    path: PathBuf::from("/p").join(name),
                })
                .collect()
        };
        let other = if host_arch() == "x86_64" { "aarch64" } else { "x86_64" };
        let foreign = format!("GE-Proton12-1-{other}");
        let own = format!("GE-Proton11-19-{}", host_arch());
        let all = list(&[&foreign, "GE-Proton11-20", &own, "Proton 11.0"]);
        let name = |choice, latest| choose(&all, choice, latest).unwrap().name.as_str();
        assert_eq!(name(Some("Proton 11.0"), None), "Proton 11.0");
        // The latest release, though one is built here that is newer.
        assert_eq!(name(None, Some("GE-Proton11-19")), own);
        assert_eq!(name(Some("Removed"), Some("GE-Proton11-19")), own);
        // Not known, or not installed: the newest for this processor.
        assert_eq!(name(None, None), "GE-Proton11-20");
        assert_eq!(name(None, Some("GE-Proton12-1")), "GE-Proton11-20");
        assert!(is_installed(&all, "GE-Proton11-19") && !is_installed(&all, "GE-Proton12-1"));
        let without = list(&["Proton 11.0", "GE-Proton11-1"]);
        assert_eq!(choose(&without, None, None).unwrap().name, "GE-Proton11-1");
        assert_eq!(choose(&[], None, None), None);
    }

    #[test]
    fn a_download_goes_where_steam_is() {
        let home = tempfile::tempdir().unwrap();
        let umu = home.path().join(".local/share/umu/compatibilitytools");
        assert_eq!(install_folder(home.path()), umu);
        fs::create_dir_all(home.path().join(".local/share/Steam")).unwrap();
        let steam = home.path().join(".local/share/Steam/compatibilitytools.d");
        assert_eq!(install_folder(home.path()), steam);
    }
}
