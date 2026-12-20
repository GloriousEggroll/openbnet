// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes `.product.db`, the official client's record of what is installed in
//! a folder. Without one, its "Locate this game" refuses the folder as a
//! wrong version of the game (error 2800).
//!
//! The fields are those that records of the official client have, of which
//! only what is known here is written.

use std::fs;
use std::path::Path;

use openbnet_core::install::{Install, InstalledBuild, Languages, PRODUCT_DB};

use crate::disk;

/// Writes the record for `product`, unless the official client keeps its own
/// there.
pub(crate) fn write(root: &Path, product: &str) {
    let path = root.join(PRODUCT_DB);
    let is_ours = match fs::read(&path) {
        Ok(bytes) => is_ours(&bytes),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    if !is_ours {
        return;
    }
    let install = Install::detect(root).ok().flatten();
    let Some(build) = install.as_ref().and_then(|install| install.build(product)) else { return };
    let record = encode(root, build, &subfolder(root, product).unwrap_or_default());
    if let Err(error) = disk::write(&path, &record) {
        // The game is complete without it.
        eprintln!("openbnet: could not write {PRODUCT_DB}: {error}");
    }
}

/// Adds the record to a game that openbnet installed before it wrote any.
pub fn complete(install: &Install) {
    let root = &install.root;
    if let Some(build) = install.builds.iter().find(|build| !build.product.is_empty())
        && matches!(root.join(PRODUCT_DB).try_exists(), Ok(false))
    {
        write(root, &build.product);
    }
}

/// What the official client calls the installation of `product`, where that
/// is not the product code. It also tells the game so when it starts it
/// (`-uid`). From the public catalog.
pub fn identifier(product: &str) -> String {
    let name = match product {
        "hsb" => "hs_beta",
        "pro" => "prometheus",
        "prot" => "prometheus_test",
        "hero" => "heroes",
        "herot" => "heroes_ptr",
        "d3" => "diablo3",
        "d3t" => "diablo3_ptr",
        "drtl" => "d1",
        "drtl2" => "d1h",
        "war1" => "w1",
        "w2bn" => "w2",
        "lazr" => "lazarus",
        "fenristest" => "fenris_ptr",
        "fenrisb" => "fenris_beta",
        "osit" => "osi_test",
        "auksb" => "auks_beta",
        "foreb" => "fore_beta",
        "zeusb" => "zeus_beta",
        "s1t" => "s1_ptr",
        "s2t" => "s2_ptr",
        "wow_anniversary" => "wow_classic_anniversary",
        "wowt" => "wow_ptr",
        "wowxptr" => "wow_ptr_x",
        // Such as `lbra-demo`.
        other => return other.replace('-', "_"),
    };
    name.to_owned()
}

/// The folder of `product` in one that several share, such as `_retail_`.
fn subfolder(root: &Path, product: &str) -> Option<String> {
    fs::read_dir(root).ok()?.flatten().find_map(|entry| {
        let text = fs::read_to_string(entry.path().join(".flavor.info")).ok()?;
        let is_it = text.lines().nth(1) == Some(product);
        is_it.then(|| entry.file_name().to_string_lossy().into_owned())
    })
}

fn encode(root: &Path, build: &InstalledBuild, subfolder: &str) -> Vec<u8> {
    let mut settings = Vec::new();
    // As games see it, under Wine.
    bytes(&mut settings, 1, format!("Z:{}", root.display()).as_bytes());
    bytes(&mut settings, 2, build.branch.as_bytes());
    if let Some(Languages { text, speech }) = build.languages() {
        number(&mut settings, 5, 3);
        bytes(&mut settings, 6, text.as_bytes());
        bytes(&mut settings, 7, speech.as_bytes());
        // 1 for text, 2 for speech.
        let all = if text == speech { vec![(text, 3)] } else { vec![(text, 1), (speech, 2)] };
        for (language, parts) in all {
            let mut one = Vec::new();
            bytes(&mut one, 1, language.as_bytes());
            number(&mut one, 2, parts);
            bytes(&mut settings, 8, &one);
        }
    }
    bytes(&mut settings, 13, subfolder.as_bytes());

    let mut base = Vec::new();
    // Installed, playable and complete.
    for flag in 1..=3 {
        number(&mut base, flag, 1);
    }
    bytes(&mut base, 7, build.version.as_bytes());
    // The active and the installed build.
    for field in [12, 14] {
        bytes(&mut base, field, build.build_key.as_bytes());
    }
    bytes(&mut base, 17, build.tags.as_bytes());
    let mut state = Vec::new();
    bytes(&mut state, 1, &base);

    let mut record = Vec::new();
    bytes(&mut record, 1, identifier(&build.product).as_bytes());
    bytes(&mut record, 2, build.product.as_bytes());
    bytes(&mut record, 3, &settings);
    bytes(&mut record, 4, &state);
    record
}

/// Whether this was written here: the official client always adds how far
/// its work is, after the state.
fn is_ours(record: &[u8]) -> bool {
    let fields = |bytes| fields(bytes).unwrap_or_default();
    let all = fields(record);
    let numbers: Vec<u64> = all.iter().map(|(field, _)| *field).collect();
    numbers == [1, 2, 3, 4] && fields(all[3].1).iter().map(|(field, _)| *field).eq([1])
}

/// The fields of a message that has only texts and messages.
fn fields(mut rest: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut found = Vec::new();
    while !rest.is_empty() {
        let key = take_varint(&mut rest)?;
        let size = usize::try_from(take_varint(&mut rest)?).ok()?;
        if key & 7 != 2 || size > rest.len() {
            return None;
        }
        let (value, after) = rest.split_at(size);
        found.push((key >> 3, value));
        rest = after;
    }
    Some(found)
}

fn take_varint(rest: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, after) = rest.split_first()?;
        *rest = after;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn number(out: &mut Vec<u8>, field: u64, value: u64) {
    varint(out, field << 3);
    varint(out, value);
}

fn bytes(out: &mut Vec<u8>, field: u64, value: &[u8]) {
    varint(out, field << 3 | 2);
    varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

#[cfg(test)]
mod tests {
    use openbnet_core::install::BUILD_INFO;

    use super::*;

    const TABLE: &str = "\
Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Path!STRING:0|Tags!STRING:0|Version!STRING:0|Product!STRING:0
us|1|aabb|tpr/hs|Windows enUS speech?:Windows deDE text?|1.2.3|hsb
";

    #[test]
    fn installations_have_names_of_their_own() {
        let names = ["lazr", "osit", "lbra-demo", "osi"].map(identifier);
        assert_eq!(names, ["lazarus", "osi_test", "lbra_demo", "osi"]);
    }

    #[test]
    fn a_game_gets_the_record_it_lacks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(BUILD_INFO), TABLE).unwrap();
        let install = || Install::detect(root).unwrap().unwrap();
        complete(&install());
        let record = fs::read(root.join(PRODUCT_DB)).unwrap();
        let all = fields(&record).unwrap();
        assert_eq!(all[..2], [(1, &b"hs_beta"[..]), (2, &b"hsb"[..])]);
        let holds = |text: &str| record.windows(text.len()).any(|part| part == text.as_bytes());
        assert!(holds("Z:/") && holds("1.2.3") && holds("aabb") && holds("enUS") && holds("deDE"));
        assert_eq!(install().build("hsb").unwrap().version, "1.2.3");
        assert_eq!(openbnet_core::install::unfinished(root, "hsb"), None);

        // Its own is brought up to date, by an update.
        fs::write(root.join(BUILD_INFO), TABLE.replace("1.2.3", "1.2.4")).unwrap();
        complete(&install());
        assert_eq!(fs::read(root.join(PRODUCT_DB)).unwrap(), record);
        write(root, "hsb");
        assert_ne!(fs::read(root.join(PRODUCT_DB)).unwrap(), record);
    }

    #[test]
    fn a_record_is_enough_to_know_a_game() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(BUILD_INFO), TABLE).unwrap();
        let before = Install::detect(root).unwrap().unwrap();
        complete(&before);
        // As the official client does when it takes over a game without a
        // storage.
        fs::remove_file(root.join(BUILD_INFO)).unwrap();
        let after = Install::detect(root).unwrap().unwrap();
        let (build, old) = (after.build("hsb").unwrap(), &before.builds[0]);
        assert_eq!((&build.version, &build.build_key), (&old.version, &old.build_key));
        assert_eq!((&build.tags, &build.branch), (&old.tags, &old.branch));

        let client = InstalledBuild { product: "bna".to_owned(), ..old.clone() };
        fs::write(root.join(PRODUCT_DB), encode(root, &client, "")).unwrap();
        assert!(Install::detect(root).unwrap().is_none(), "the official client is no game");
        fs::write(root.join(PRODUCT_DB), b"\x12\x40x").unwrap();
        assert!(Install::detect(root).unwrap().is_none());
    }

    #[test]
    fn a_record_of_the_official_client_stays() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(BUILD_INFO), TABLE).unwrap();
        let build = Install::detect(root).unwrap().unwrap().builds.remove(0);
        let mut theirs = encode(root, &build, "");
        assert!(is_ours(&theirs));
        number(&mut theirs, 7, 0);
        assert!(!is_ours(&theirs) && !is_ours(b"") && !is_ours(b"\xff"));
        fs::write(root.join(PRODUCT_DB), &theirs).unwrap();
        write(root, "hsb");
        assert_eq!(fs::read(root.join(PRODUCT_DB)).unwrap(), theirs);
    }

    #[test]
    fn a_shared_folder_names_the_games_own() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("_demo_")).unwrap();
        let text = "Product Flavor!STRING:0\ndemo\n";
        fs::write(dir.path().join("_demo_/.flavor.info"), text).unwrap();
        assert_eq!(subfolder(dir.path(), "demo").as_deref(), Some("_demo_"));
        assert_eq!(subfolder(dir.path(), "other"), None);
    }
}
