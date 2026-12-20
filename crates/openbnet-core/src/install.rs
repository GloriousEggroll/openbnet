// SPDX-License-Identifier: GPL-3.0-or-later
//! Detecting existing installations.
//!
//! Every installation made by the official client (and by compatible
//! installers) has a `.build.info` table at its root naming the installed
//! product(s) and build. Reading it is what lets openbnet adopt a game that
//! another client installed.
//!
//! The table's `Product` cell is not always filled in: some games leave it
//! empty. The installer also writes a small `.product.db` record beside the
//! table whose second field is the product code, and the table's `CDN Path`
//! (`tpr/<family>`) names the product family; both are used to work out what
//! an unlabelled row holds.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::Result;
use crate::bpsv::Table;

pub const BUILD_INFO: &str = ".build.info";

/// The installer's own record of what it put in the folder: a protobuf
/// message whose field 1 is the install's identifier and field 2 its product
/// code.
pub const PRODUCT_DB: &str = ".product.db";

/// A `.product.db` is a few hundred bytes; anything much larger is not one.
const PRODUCT_DB_LIMIT: u64 = 1 << 20;

/// How many parent directories [`Install::locate`] looks through, so that
/// picking a game's `x86_64` or `_retail_` folder still finds the root.
const LOCATE_PARENTS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledBuild {
    /// Product code. Empty when the table does not say and nothing else in
    /// the folder does either; see [`Install::build`].
    pub product: String,
    /// The `CDN Path` cell, such as `tpr/wow`.
    pub cdn_path: String,
    pub branch: String,
    pub active: bool,
    pub version: String,
    pub build_key: String,
    pub cdn_key: String,
    pub tags: String,
}

impl InstalledBuild {
    /// The languages installed, as its tags say. `None` when they do not.
    pub fn languages(&self) -> Option<Languages> {
        Languages::of_tags(&self.tags)
    }
}

/// The languages a game is installed in, written like `enUS`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Languages {
    pub text: String,
    pub speech: String,
}

impl Languages {
    pub fn both(locale: &str) -> Languages {
        Languages { text: locale.to_owned(), speech: locale.to_owned() }
    }

    /// Reads the tags of `.build.info`: groups of words separated by `:`,
    /// the one with `speech` for what is spoken and the one with `text` for
    /// what is written. A group with neither is for both.
    pub fn of_tags(tags: &str) -> Option<Languages> {
        let (mut text, mut speech, mut any) = (None, None, None);
        for group in tags.split(':') {
            let Some(locale) = group.split_whitespace().map(plain).find(|word| is_locale(word))
            else {
                continue;
            };
            let place = match kind(group) {
                Some("text") => &mut text,
                Some(_) => &mut speech,
                None => &mut any,
            };
            place.get_or_insert(locale.to_owned());
        }
        let first = any.clone().or_else(|| text.clone()).or_else(|| speech.clone())?;
        Some(Languages {
            text: text.unwrap_or_else(|| first.clone()),
            speech: speech.unwrap_or(first),
        })
    }

    /// `tags` with these languages in place of its own; the rest stays.
    pub fn applied_to(&self, tags: &str) -> String {
        let group = |words: &str, kind: &str, locale: &str| {
            let kept = words
                .split_whitespace()
                .filter(|word| !is_locale(plain(word)) && !matches!(plain(word), "text" | "speech"));
            let mut words: Vec<&str> = kept.collect();
            let kind = format!("{kind}?");
            words.extend([locale, &kind]);
            words.join(" ")
        };
        let find = |wanted| tags.split(':').find(|words| kind(words) == Some(wanted));
        let first = tags.split(':').next().unwrap_or_default();
        let speech = find("speech").unwrap_or(first);
        let text = find("text").unwrap_or(first);
        format!(
            "{}:{}",
            group(speech, "speech", &self.speech),
            group(text, "text", &self.text)
        )
    }
}

/// Whether the tags of `.build.info` have all of `pack`, the tags of an
/// optional part.
pub fn has_pack(tags: &str, pack: &[String]) -> bool {
    pack.iter().all(|tag| tags.split([' ', ':']).any(|word| plain(word) == tag))
}

/// `tags` with those in `packs` that are to be there, and without the others.
pub fn with_packs(tags: &str, packs: &BTreeMap<String, bool>) -> String {
    let group = |words: &str| {
        let kept = words.split_whitespace().filter(|word| !packs.contains_key(plain(word)));
        let mut words: Vec<String> = kept.map(str::to_owned).collect();
        // After the platform, where the official client has them.
        let place = words.iter().position(|word| word.ends_with('?')).unwrap_or(words.len());
        let wanted = packs.iter().filter(|(_, wanted)| **wanted).map(|(tag, _)| format!("{tag}?"));
        words.splice(place..place, wanted);
        words.join(" ")
    };
    tags.split(':').map(group).collect::<Vec<_>>().join(":")
}

/// A word of the tags without the `?` of those that need not be known.
fn plain(word: &str) -> &str {
    word.trim_end_matches('?')
}

fn kind(group: &str) -> Option<&str> {
    group.split_whitespace().map(plain).find(|word| matches!(*word, "text" | "speech"))
}

/// Whether a tag is a language, such as `enUS`.
fn is_locale(word: &str) -> bool {
    word.len() == 4
        && word[..].bytes().take(2).all(|byte| byte.is_ascii_lowercase())
        && word[..].bytes().skip(2).all(|byte| byte.is_ascii_uppercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub root: PathBuf,
    pub builds: Vec<InstalledBuild>,
}

impl Install {
    /// Reads the installation rooted at `dir`; `None` if it has neither
    /// `.build.info` nor, as games without a storage that the official client
    /// has taken over, a `.product.db` that says as much.
    pub fn detect(dir: &Path) -> Result<Option<Install>> {
        let mut install = match fs::read_to_string(dir.join(BUILD_INFO)) {
            Ok(text) => Install::parse(dir.to_path_buf(), &text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let build = read_record(&dir.join(PRODUCT_DB)).and_then(|it| recorded_build(&it));
                let root = dir.to_path_buf();
                return Ok(build.map(|build| Install { root, builds: vec![build] }));
            }
            Err(error) => return Err(error.into()),
        };
        if install.builds.iter().any(|build| build.product.is_empty())
            && let Some(product) = read_product_db(dir)
        {
            install.label_unnamed(&product);
        }
        Ok(Some(install))
    }

    /// Gives every row without a product code the code `product`.
    fn label_unnamed(&mut self, product: &str) {
        for build in &mut self.builds {
            if build.product.is_empty() {
                build.product = product.to_owned();
            }
        }
    }

    /// Like [`Install::detect`], but also accepts a folder inside the
    /// installation.
    pub fn locate(dir: &Path) -> Result<Option<Install>> {
        for candidate in dir.ancestors().take(LOCATE_PARENTS + 1) {
            if let Some(install) = Install::detect(candidate)? {
                return Ok(Some(install));
            }
        }
        Ok(None)
    }

    pub fn parse(root: PathBuf, build_info: &str) -> Result<Install> {
        let table = Table::parse(build_info)?;
        let builds = table
            .rows()
            .map(|row| {
                let text = |column: &str| row.get(column).unwrap_or_default().to_owned();
                InstalledBuild {
                    product: text("Product"),
                    cdn_path: text("CDN Path"),
                    branch: text("Branch"),
                    active: row.get("Active") == Some("1"),
                    version: text("Version"),
                    build_key: text("Build Key"),
                    cdn_key: text("CDN Key"),
                    tags: text("Tags"),
                }
            })
            .collect();
        Ok(Install { root, builds })
    }

    /// The installed build of `product`, preferring the active row when a
    /// product is listed for several branches.
    ///
    /// A row that names no product at all counts as `product` when its CDN
    /// path is `tpr/<product>`: games that leave the cell empty are the only
    /// product of their family.
    pub fn build(&self, product: &str) -> Option<&InstalledBuild> {
        let named = |build: &&InstalledBuild| build.product == product;
        let unnamed = |build: &&InstalledBuild| {
            build.product.is_empty() && cdn_family(&build.cdn_path) == Some(product)
        };
        prefer_active(self.builds.iter().filter(named))
            .or_else(|| prefer_active(self.builds.iter().filter(unnamed)))
    }
}

fn prefer_active<'a>(
    mut matching: impl Iterator<Item = &'a InstalledBuild>,
) -> Option<&'a InstalledBuild> {
    let first = matching.next()?;
    if first.active {
        return Some(first);
    }
    matching.find(|build| build.active).or(Some(first))
}

/// `fenris` for the CDN path `tpr/fenris`.
fn cdn_family(cdn_path: &str) -> Option<&str> {
    cdn_path.rsplit('/').next().filter(|name| !name.is_empty())
}

/// An update or installation that the official client has begun in a folder
/// and not ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unfinished {
    /// Enough is there to start the game.
    pub playable: bool,
    /// Bytes downloaded, of `total`.
    pub done: u64,
    pub total: u64,
    /// Where in `total` the game can be started, and where it has all that
    /// matters. What is most important is downloaded first. 0 if not known.
    pub available: u64,
    pub optimal: u64,
    /// When the official client last said so.
    pub at: SystemTime,
}

/// How good a game is that is still being downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// It cannot be started yet.
    Setup,
    /// It can be, but lacks textures and loads slowly.
    Available,
    /// What is missing hardly matters.
    Optimal,
}

impl Unfinished {
    /// With `done` bytes, by whichever client.
    pub fn readiness(&self, done: u64) -> Readiness {
        let reached = |limit: u64| limit > 0 && done >= limit;
        if !self.playable && !reached(self.available) {
            Readiness::Setup
        } else if self.optimal == 0 || reached(self.optimal) {
            Readiness::Optimal
        } else {
            Readiness::Available
        }
    }
}

/// What the folder's `.product.db` says about work of the official client
/// on `product` that is not finished. `.build.info` names the new version
/// long before all of it is there.
pub fn unfinished(root: &Path, product: &str) -> Option<Unfinished> {
    let record = root.join(PRODUCT_DB);
    let changed = |path: &Path| fs::metadata(path).and_then(|found| found.modified()).ok();
    let at = changed(&record)?;
    // The official client writes the record last. With `.build.info` newer,
    // openbnet has finished what is begun there.
    if changed(&root.join(BUILD_INFO)) > Some(at) {
        return None;
    }
    let bytes = read_record(&record)?;
    (product_db_code(&bytes).as_deref() == Some(product)).then(|| unfinished_in(&bytes, at))?
}

fn unfinished_in(record: &[u8], at: SystemTime) -> Option<Unfinished> {
    let state = message(record, 4)?;
    let base = message(state, 1)?;
    let flag = |field| matches!(find(base, field), Some(Value::Number(1)));
    let is_complete = flag(3);
    let progress = message(state, 4)?;
    let amount = |field| match find(progress, field) {
        Some(Value::Number(bytes)) => bytes,
        _ => 0,
    };
    let (total, left) = (amount(4), amount(5));
    let done = total.checked_sub(left)?;
    // With nothing done, it is only known that there is an update.
    let begun = !is_complete && left > 0 && done > 0;
    // The sizes of three groups of files, in the order of their importance.
    let mut groups = message(progress, 6).unwrap_or_default();
    let mut sizes = Vec::new();
    while let Some((field, value)) = take_field(&mut groups) {
        if let (7, Value::Number(size)) = (field, value) {
            sizes.push(size);
        }
    }
    let (available, optimal) = match sizes[..] {
        [required, recommended, _] => (required, required.saturating_add(recommended)),
        _ => (0, 0),
    };
    begun.then(|| Unfinished { playable: flag(2), done, total, available, optimal, at })
}

fn read_record(path: &Path) -> Option<Vec<u8>> {
    let size = fs::metadata(path).ok()?.len();
    if size > PRODUCT_DB_LIMIT { None } else { fs::read(path).ok() }
}

/// What a `.product.db` says is installed. The official client and its
/// updater have one too, which are no games.
fn recorded_build(record: &[u8]) -> Option<InstalledBuild> {
    let product = product_db_code(record)?;
    let base = message(message(record, 4)?, 1)?;
    let text = |within, field| match find(within, field) {
        Some(Value::Bytes(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
        _ => String::new(),
    };
    let is_installed = matches!(find(base, 1), Some(Value::Number(1)));
    let build_key = text(base, 14);
    if !is_installed || build_key.is_empty() || matches!(product.as_str(), "agent" | "bna") {
        return None;
    }
    Some(InstalledBuild {
        product,
        cdn_path: String::new(),
        branch: message(record, 3).map(|settings| text(settings, 2)).unwrap_or_default(),
        active: true,
        version: text(base, 7),
        build_key,
        cdn_key: String::new(),
        tags: text(base, 17),
    })
}

/// The product code recorded in the folder's `.product.db`, if there is a
/// readable one.
fn read_product_db(dir: &Path) -> Option<String> {
    product_db_code(&read_record(&dir.join(PRODUCT_DB))?)
}

/// Reads the product code out of a `.product.db` message: field 2, or
/// field 1 when there is no field 2. `None` for anything that is not a
/// well-formed message carrying a plausible code.
fn product_db_code(bytes: &[u8]) -> Option<String> {
    let mut rest = bytes;
    let mut identifier = None;
    while !rest.is_empty() {
        match take_field(&mut rest)? {
            (2, Value::Bytes(value)) => return product_code(value),
            (1, Value::Bytes(value)) => identifier = product_code(value),
            _ => {}
        }
    }
    identifier
}

/// The value of a field in a protobuf message.
enum Value<'a> {
    Number(u64),
    /// Text, or a message of its own.
    Bytes(&'a [u8]),
    /// Of a kind not needed here.
    Other,
}

fn find(message: &[u8], field: u64) -> Option<Value<'_>> {
    let mut rest = message;
    while !rest.is_empty() {
        let (number, value) = take_field(&mut rest)?;
        if number == field {
            return Some(value);
        }
    }
    None
}

fn message(within: &[u8], field: u64) -> Option<&[u8]> {
    match find(within, field)? {
        Value::Bytes(bytes) => Some(bytes),
        _ => None,
    }
}

fn take_field<'a>(rest: &mut &'a [u8]) -> Option<(u64, Value<'a>)> {
    let key = take_varint(rest)?;
    let value = match key & 7 {
        0 => Value::Number(take_varint(rest)?),
        kind @ (1 | 5) => {
            *rest = rest.get(if kind == 1 { 8 } else { 4 }..)?;
            Value::Other
        }
        2 => {
            let length = usize::try_from(take_varint(rest)?).ok()?;
            let value = rest.get(..length)?;
            *rest = &rest[length..];
            Value::Bytes(value)
        }
        _ => return None,
    };
    Some((key >> 3, value))
}

fn take_varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Product codes are short lowercase names such as `wow_classic_era`.
fn product_code(value: &[u8]) -> Option<String> {
    let plausible = !value.is_empty()
        && value.len() <= 64
        && value
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_');
    plausible.then(|| String::from_utf8_lossy(value).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARED: &str = "\
Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|Install Key!HEX:16|IM Size!DEC:4|CDN Path!STRING:0|CDN Hosts!STRING:0|CDN Servers!STRING:0|Tags!STRING:0|Armadillo!STRING:0|Last Activated!STRING:0|Version!STRING:0|KeyRing!HEX:16|Product!STRING:0
us|1|c48c90b0e794a715ab3cb605fd964645|a5bee1bb8d8c1d424b443a4a22437d02|||tpr/wow|host.example|http://host.example/?maxhosts=4|Windows x86_64 US? enUS speech?:Windows x86_64 US? enUS text?||2026-12-01T10:00:00Z|12.1.7.71423||wow
eu|0|aaaa90b0e794a715ab3cb605fd964645|a5bee1bb8d8c1d424b443a4a22437d02|||tpr/wow|host.example||Windows x86_64 EU? enUS speech?|||5.5.3.70000||wow_classic
us|1|bbbb90b0e794a715ab3cb605fd964645|a5bee1bb8d8c1d424b443a4a22437d02|||tpr/wow|host.example||Windows x86_64 US? enUS speech?|||5.5.4.71317||wow_classic
";

    #[test]
    fn the_languages_are_read_from_the_tags_and_changed_in_them() {
        let tags = "Windows x86_64 US? acct-USA? enUS speech?:Windows x86_64 US? acct-USA? deDE text?";
        let found = Languages::of_tags(tags).unwrap();
        assert_eq!((found.text.as_str(), found.speech.as_str()), ("deDE", "enUS"));
        assert_eq!(found.applied_to(tags), tags);
        let changed = Languages { text: "frFR".into(), speech: "deDE".into() };
        assert_eq!(
            changed.applied_to(tags),
            "Windows x86_64 US? acct-USA? deDE speech?:Windows x86_64 US? acct-USA? frFR text?"
        );
        // One group for both, and none that says.
        assert_eq!(Languages::of_tags("Windows koKR"), Some(Languages::both("koKR")));
        assert_eq!(
            Languages::both("enUS").applied_to("Windows koKR"),
            "Windows enUS speech?:Windows enUS text?"
        );
        assert_eq!(Languages::of_tags("Windows acct-USA?"), None);
        assert_eq!(Languages::of_tags(""), None);
    }

    #[test]
    fn reads_every_product_of_a_shared_installation() {
        let install = Install::parse(PathBuf::from("/games/wow"), SHARED).unwrap();
        assert_eq!(install.builds.len(), 3);

        let retail = install.build("wow").unwrap();
        assert_eq!(retail.version, "12.1.7.71423");
        assert!(retail.active);
        assert_eq!(retail.build_key, "c48c90b0e794a715ab3cb605fd964645");
        assert!(retail.tags.contains("enUS"));

        assert!(install.build("wow_classic_era").is_none());
    }

    #[test]
    fn prefers_the_active_branch() {
        let install = Install::parse(PathBuf::from("/games/wow"), SHARED).unwrap();
        assert_eq!(install.build("wow_classic").unwrap().version, "5.5.4.71317");
    }

    #[test]
    fn old_files_without_a_product_column_still_parse() {
        let text = "Branch!STRING:0|Active!DEC:1|Version!STRING:0\nus|1|1.2.3\n";
        let install = Install::parse(PathBuf::from("/g"), text).unwrap();
        assert_eq!(install.builds[0].product, "");
        assert_eq!(install.builds[0].version, "1.2.3");
        assert!(install.build("w3").is_none());
    }

    #[test]
    fn packs_are_chosen_by_their_tags() {
        let with = "Windows hires? US? enUS speech?:Windows hires? US? enUS text?";
        let without = "Windows US? enUS speech?:Windows US? enUS text?";
        let packs = |wanted| BTreeMap::from([("hires".to_owned(), wanted)]);
        for tags in [with, without] {
            assert_eq!(with_packs(tags, &packs(true)), with);
            assert_eq!(with_packs(tags, &packs(false)), without);
        }
        let pack = ["hires".to_owned()];
        assert!(has_pack(with, &pack) && !has_pack(without, &pack));
    }

    #[test]
    fn detect_and_locate_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Warcraft III");
        let nested = root.join("x86_64");
        fs::create_dir_all(&nested).unwrap();

        assert!(Install::detect(&root).unwrap().is_none());
        assert!(Install::locate(&nested).unwrap().is_none());

        fs::write(
            root.join(BUILD_INFO),
            "Branch!STRING:0|Active!DEC:1|Version!STRING:0|Product!STRING:0\nus|1|3.0.1.24371|w3\n",
        )
        .unwrap();

        let install = Install::locate(&nested).unwrap().unwrap();
        assert_eq!(install.root, root);
        assert_eq!(install.build("w3").unwrap().version, "3.0.1.24371");

        // Too deep: the search is bounded.
        let deep = nested.join("a").join("b");
        fs::create_dir_all(&deep).unwrap();
        assert!(Install::locate(&deep).unwrap().is_none());
    }

    /// A table like the ones some games write: the `Product` column exists
    /// but its cell is empty.
    const UNNAMED: &str = "\
Branch!STRING:0|Active!DEC:1|CDN Path!STRING:0|Version!STRING:0|Product!STRING:0
us|1|tpr/fenris|2.5.1.69864|
";

    /// A `.product.db` with identifier `ident`, product code `code` and a
    /// few fields of other kinds around them.
    fn product_db(ident: &str, code: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        let text = |bytes: &mut Vec<u8>, field: u8, value: &[u8]| {
            bytes.push(field << 3 | 2);
            bytes.push(value.len() as u8);
            bytes.extend_from_slice(value);
        };
        text(&mut bytes, 1, ident.as_bytes());
        if !code.is_empty() {
            text(&mut bytes, 2, code.as_bytes());
        }
        text(&mut bytes, 3, &[0x08, 0x96, 0x01]);
        bytes.extend_from_slice(&[7 << 3, 0xac, 0x02]);
        text(&mut bytes, 8, b"C:/Games/Example");
        bytes
    }

    #[test]
    fn an_unnamed_row_is_matched_by_its_cdn_family() {
        let install = Install::parse(PathBuf::from("/games/d4"), UNNAMED).unwrap();
        assert_eq!(install.builds[0].product, "");
        assert_eq!(install.build("fenris").unwrap().version, "2.5.1.69864");
        assert!(install.build("fenrisb").is_none());
        assert!(install.build("wow").is_none());

        // A named row is never claimed through its CDN family.
        let shared = Install::parse(PathBuf::from("/games/wow"), SHARED).unwrap();
        assert!(shared.build("tpr").is_none());
        let named = "CDN Path!STRING:0|Version!STRING:0|Product!STRING:0\ntpr/wow|1.0|wowt\n";
        let named = Install::parse(PathBuf::from("/games/wow"), named).unwrap();
        assert!(named.build("wow").is_none());
        assert_eq!(named.build("wowt").unwrap().version, "1.0");
    }

    #[test]
    fn detect_names_an_unnamed_row_from_the_product_db() {
        let dir = tempfile::tempdir().unwrap();
        let unnamed = "\
Branch!STRING:0|Active!DEC:1|CDN Path!STRING:0|Version!STRING:0|Product!STRING:0
us|1|tpr/family|1.2.3|
";
        fs::write(dir.path().join(BUILD_INFO), unnamed).unwrap();
        assert!(Install::detect(dir.path()).unwrap().unwrap().build("variant_b").is_none());

        // The product code wins over the identifier, which may differ.
        fs::write(dir.path().join(PRODUCT_DB), product_db("variant_b_enus", "variant_b")).unwrap();
        let install = Install::detect(dir.path()).unwrap().unwrap();
        assert_eq!(install.builds[0].product, "variant_b");
        assert_eq!(install.build("variant_b").unwrap().version, "1.2.3");
        assert!(install.build("family").is_none());
    }

    #[test]
    fn the_product_db_never_renames_a_named_row() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(BUILD_INFO), SHARED).unwrap();
        fs::write(dir.path().join(PRODUCT_DB), product_db("other", "other")).unwrap();
        let install = Install::detect(dir.path()).unwrap().unwrap();
        assert!(install.build("other").is_none());
        assert!(install.build("wow").is_some());
    }

    #[test]
    fn reads_the_code_from_a_product_db() {
        assert_eq!(product_db_code(&product_db("fenris", "fenris")).as_deref(), Some("fenris"));
        assert_eq!(product_db_code(&product_db("wow_enus", "wow")).as_deref(), Some("wow"));
        // No product code field: the identifier is all there is.
        assert_eq!(product_db_code(&product_db("w3", "")).as_deref(), Some("w3"));
    }

    /// A record with 25 of 100 bytes left, if not `complete`.
    fn state(playable: u8, complete: u8, left: u8) -> Vec<u8> {
        let base = [1 << 3, 1, 2 << 3, playable, 3 << 3, complete];
        // With the fraction that stands before the amounts.
        let mut progress = vec![2 << 3 | 1];
        progress.extend_from_slice(&0.75f64.to_le_bytes());
        progress.extend_from_slice(&[4 << 3, 100, 5 << 3, left]);
        progress.extend_from_slice(&[6 << 3 | 2, 6, 7 << 3, 40, 7 << 3, 20, 7 << 3, 40]);
        let mut state = vec![1 << 3 | 2, base.len() as u8];
        state.extend_from_slice(&base);
        state.extend_from_slice(&[4 << 3 | 2, progress.len() as u8]);
        state.extend_from_slice(&progress);
        let mut record = product_db("fenris", "fenris");
        record.extend_from_slice(&[4 << 3 | 2, state.len() as u8]);
        record.extend_from_slice(&state);
        record
    }

    #[test]
    fn an_update_the_official_client_has_not_finished() {
        let unfinished_in = |record: &[u8]| unfinished_in(record, SystemTime::UNIX_EPOCH);
        let found = unfinished_in(&state(1, 0, 25)).unwrap();
        assert_eq!((found.playable, found.done, found.total), (true, 75, 100));
        assert_eq!((found.available, found.optimal), (40, 60));
        assert!(!unfinished_in(&state(0, 0, 25)).unwrap().playable);
        assert_eq!(unfinished_in(&state(1, 1, 0)), None);
        // Not begun, and sizes that make no sense.
        assert_eq!(unfinished_in(&state(1, 0, 100)), None);
        assert_eq!(unfinished_in(&state(1, 0, 101)), None);
        assert_eq!(unfinished_in(&product_db("fenris", "fenris")), None);
        assert_eq!(unfinished_in(&[0x80]), None);
    }

    #[test]
    fn a_game_gets_better_while_it_is_downloaded() {
        let begun = Unfinished {
            playable: false,
            done: 1,
            total: 100,
            available: 40,
            optimal: 60,
            at: SystemTime::UNIX_EPOCH,
        };
        let stages = [39, 40, 59, 60].map(|done| begun.readiness(done));
        use Readiness::{Available, Optimal, Setup};
        assert_eq!(stages, [Setup, Available, Available, Optimal]);
        // Without the limits, the record still says whether it can start.
        let vague = Unfinished { available: 0, optimal: 0, ..begun };
        assert_eq!(vague.readiness(99), Setup);
        assert_eq!(Unfinished { playable: true, ..vague }.readiness(1), Optimal);
    }

    #[test]
    fn a_newer_build_info_ends_what_was_unfinished() {
        let dir = tempfile::tempdir().unwrap();
        let (info, record) = (dir.path().join(BUILD_INFO), dir.path().join(PRODUCT_DB));
        fs::write(&info, UNNAMED).unwrap();
        assert_eq!(unfinished(dir.path(), "fenris"), None);
        fs::write(&record, state(1, 0, 25)).unwrap();
        let at = |path: &Path, seconds| {
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
        };
        at(&info, 1_000);
        at(&record, 2_000);
        assert!(unfinished(dir.path(), "fenris").is_some());
        assert_eq!(unfinished(dir.path(), "wow"), None);
        at(&info, 3_000);
        assert_eq!(unfinished(dir.path(), "fenris"), None);
    }

    #[test]
    fn a_damaged_product_db_is_ignored() {
        assert_eq!(product_db_code(b""), None);
        // A length running past the end of the file.
        assert_eq!(product_db_code(&[0x12, 0x40, b'w', b'o', b'w']), None);
        // An unfinished varint, and a wire type that does not exist.
        assert_eq!(product_db_code(&[0x80]), None);
        assert_eq!(product_db_code(&[0x0f, 0x00]), None);
        // Not a product code.
        assert_eq!(product_db_code(&[0x12, 0x03, b'A', b' ', b'/']), None);
        assert_eq!(product_db_code(&[0x12, 0x00]), None);

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(BUILD_INFO), UNNAMED).unwrap();
        fs::write(dir.path().join(PRODUCT_DB), [0x12, 0x40, b'x']).unwrap();
        let install = Install::detect(dir.path()).unwrap().unwrap();
        assert_eq!(install.builds[0].product, "");
        assert!(install.build("fenris").is_some());
    }

    #[test]
    fn corrupt_build_info_is_an_error_not_a_missing_install() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(BUILD_INFO), "A!STRING:0|B!STRING:0\njust-one\n").unwrap();
        assert!(Install::detect(dir.path()).is_err());
    }
}
