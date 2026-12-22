// SPDX-License-Identifier: GPL-3.0-or-later
//! Games the publisher still gives to those who have a CD key, but not
//! through the version service: Diablo II and its expansion. Each is in one
//! large archive, which its own installer unpacks; openbnet does what that
//! installer does.

use std::{fmt, fs};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Classic {
    /// Stands in for a product code.
    pub product: &'static str,
    /// What the publisher's download page calls it.
    pub code: &'static str,
    /// Name of the game's folder.
    pub folder: &'static str,
    /// A file that only an installation with it has.
    pub file: &'static str,
    /// What it adds to, and cannot be installed without.
    pub needs: Option<&'static str>,
    /// Bytes for the download and the game, in the largest language.
    pub space: u64,
    /// The archive of the game that the installer adds files to: those in
    /// the folder `parts` of the download, the CD key as `key_file`, and the
    /// name of its owner as [`OWNER_FILE`].
    pub container: &'static str,
    pub parts: &'static str,
    pub key_file: &'static str,
    /// The page id of its own game page, which is made from the shop's
    /// page of the product: `shop:` and the name of that.
    pub page: &'static str,
    /// Its logo, for its game page: the shop's page has none.
    pub logo: &'static str,
}

pub const ALL: [Classic; 2] = [
    Classic {
        product: "d2",
        code: "D2DV",
        folder: "Diablo II",
        file: "d2data.mpq",
        needs: None,
        space: 3_600_000_000,
        container: "d2data.mpq",
        parts: "PC-100",
        key_file: "data\\global\\sfx\\cursor\\wavindx.wav",
        page: "shop:diablo-ii",
        logo: "https://images.blz-contentstack.com/v3/assets/bltf408a0557f4e4998/\
               bltfbf0b8d069ea0757/62cc7f8c36cb8f7e70b94c88/252-product-logo.png",
    },
    Classic {
        product: "d2lod",
        code: "D2XP",
        folder: "Diablo II",
        file: "d2exp.mpq",
        needs: Some("d2"),
        space: 1_700_000_000,
        container: "d2char.mpq",
        parts: "PC-100x",
        key_file: "data\\global\\chars\\am\\cof\\amblxbow.cof",
        page: "shop:diablo-ii-lord-of-destruction",
        logo: "https://images.blz-contentstack.com/v3/assets/bltf408a0557f4e4998/\
               bltf0827ec80660905e/62cc7f8c86408f6142a03dbd/253-product-logo.png",
    },
];

pub const OWNER_FILE: &str = "data\\global\\sfx\\cursor\\curindx.wav";

/// Where the download is kept in the game's folder until it is unpacked.
pub const DOWNLOAD: &str = ".openbnet-installer";
/// Where that of an expansion is, which can be there beside the game's.
pub const EXPANSION_DOWNLOAD: &str = ".openbnet-installer-expansion";
/// The archive with the whole game.
pub const TOME: &str = "Installer Tome.mpq";

/// Which of the games the account site means by `name`, in its list of those
/// that were registered with a key. The names are in the site's language, but
/// only the expansion's goes on after the number.
pub fn named(name: &str) -> Option<&'static Classic> {
    const DIABLO: [&str; 4] = ["diablo", "디아블로", "暗黑破壞神", "暗黑破坏神"];
    let ignored = |c: &char| !c.is_whitespace() && !matches!(c, '®' | '™' | '©');
    let name = name.chars().filter(ignored).collect::<String>().to_lowercase();
    let number = DIABLO.iter().find_map(|diablo| name.strip_prefix(diablo))?;
    let rest = number.strip_prefix("ii").or_else(|| number.strip_prefix('2'))?;
    match rest {
        "" => find("d2"),
        _ if rest.starts_with('i') || rest.contains("resurrected") => None,
        _ => find("d2lod"),
    }
}

/// A licence, which is nobody's business: it does not show in debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct CdKey(String);

impl CdKey {
    /// As it is written to the game.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CdKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CdKey(…)")
    }
}

/// A CD key from what the user typed or the account site says. `None` if it
/// cannot be one. Whether it is right, only Battle.net knows.
pub fn cd_key(typed: &str) -> Option<CdKey> {
    const LETTERS: &str = "246789BCDEFGHJKMNPRTVWXYZ";
    let ignored = |c: &char| !c.is_whitespace() && *c != '-';
    let key: String = typed.chars().filter(ignored).map(|c| c.to_ascii_uppercase()).collect();
    (key.len() == 26 && key.chars().all(|c| LETTERS.contains(c))).then_some(CdKey(key))
}

/// The languages there are installers for. The publisher refuses others.
pub const LOCALES: [&str; 9] =
    ["deDE", "enGB", "enUS", "esES", "frFR", "itIT", "koKR", "plPL", "zhTW"];

/// Starts the game, also with the expansion.
pub const PROGRAM: &str = "Diablo II.exe";
/// Where the installer writes down the game's folder, below `Software`.
pub const REGISTRY_KEY: &str = "Blizzard Entertainment\\Diablo II";
pub const REGISTRY_VALUE: &str = "InstallPath";
/// The product whose umu id all of them have, as they are one program.
pub const PREFIX: &str = "d2";
/// Page of the account with the CD keys.
pub const KEYS_PAGE: &str = "https://account.battle.net/games#classic-game-accounts";
/// Has the game's version.
const GAME: &str = "Game.exe";

pub fn find(product: &str) -> Option<&'static Classic> {
    ALL.iter().find(|classic| classic.product == product)
}

/// The expansion of the game `product`, which is installed into its folder.
pub fn expansion_of(product: &str) -> Option<&'static Classic> {
    ALL.iter().find(|classic| classic.needs == Some(product))
}

/// Whether `product` is an expansion, which is offered as a part of its game
/// rather than on its own.
pub fn is_expansion(product: &str) -> bool {
    find(product).is_some_and(|classic| classic.needs.is_some())
}

impl Classic {
    /// The folder of its download in the game's folder `root`.
    pub fn download_in(&self, root: &Path) -> PathBuf {
        root.join(if self.needs.is_some() { EXPANSION_DOWNLOAD } else { DOWNLOAD })
    }

    /// The version installed in `dir`, if it is there. Empty if the game
    /// does not say.
    pub fn version_in(&self, dir: &Path) -> Option<String> {
        file_in(dir, self.file)?;
        file_in(dir, PROGRAM)?;
        let game = file_in(dir, GAME).and_then(|path| fs::read(path).ok());
        Some(game.and_then(|game| file_version(&game)).unwrap_or_default())
    }
}

/// The file `name` of `dir`, in small or capital letters.
pub fn file_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_file() {
        return Some(exact);
    }
    let same = |path: &PathBuf| {
        let found = path.file_name().unwrap_or_default().to_string_lossy();
        found.eq_ignore_ascii_case(name) && path.is_file()
    };
    fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path()).find(same)
}

/// The version in a Windows program's `VS_FIXEDFILEINFO`.
fn file_version(program: &[u8]) -> Option<String> {
    const SIGNATURE: [u8; 4] = 0xfeef_04bd_u32.to_le_bytes();
    let at = program.windows(4).position(|bytes| bytes == SIGNATURE)?;
    let half = |from: usize| {
        let bytes = program.get(at + from..at + from + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    Some(format!("{}.{}.{}.{}", half(10)?, half(8)?, half(14)?, half(12)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installation_is_known_by_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let (game, expansion) = (find("d2").unwrap(), find("d2lod").unwrap());
        assert_eq!(game.version_in(dir.path()), None);
        fs::write(dir.path().join("D2DATA.MPQ"), b"").unwrap();
        fs::write(dir.path().join("Diablo II.exe"), b"").unwrap();
        assert_eq!(game.version_in(dir.path()).as_deref(), Some(""));
        assert_eq!(expansion.version_in(dir.path()), None);
        let mut program = b"MZ......".to_vec();
        program.extend(0xfeef_04bd_u32.to_le_bytes());
        for half in [0, 1, 14, 1, 71, 3u16] {
            program.extend(half.to_le_bytes());
        }
        fs::write(dir.path().join("game.exe"), program).unwrap();
        fs::write(dir.path().join("d2exp.mpq"), b"").unwrap();
        assert_eq!(game.version_in(dir.path()).as_deref(), Some("1.14.3.71"));
        assert_eq!(expansion.version_in(dir.path()).as_deref(), Some("1.14.3.71"));
    }

    #[test]
    fn the_account_site_names_them() {
        let product = |name| named(name).map(|classic| classic.product);
        for name in ["Diablo®\u{a0}II", "DIABLO II", "디아블로 II", "暗黑破壞神2"] {
            assert_eq!(product(name), Some("d2"), "{name}");
        }
        for name in ["Diablo®\u{a0}II: Lord of Destruction®", "디아블로 II: 파괴의 군주"] {
            assert_eq!(product(name), Some("d2lod"), "{name}");
        }
        for name in ["Diablo®", "Diablo® III", "Diablo® II: Resurrected™", "Warcraft II", "StarCraft®"] {
            assert_eq!(product(name), None, "{name}");
        }
    }

    #[test]
    fn a_cd_key_may_be_typed_in_any_way() {
        let key = "2468BCDFGHJKMNPRTVWXZ24678";
        assert_eq!(cd_key(key).unwrap().reveal(), key);
        assert!(!format!("{:?}", cd_key(key)).contains("2468"));
        assert_eq!(cd_key(" 2468bc-dfghjk-mnprtv-wxz2-4678\n").unwrap().reveal(), key);
        assert_eq!(cd_key(&key[1..]), None);
        assert_eq!(cd_key(&key.replace('Z', "0")), None);
        assert_eq!(cd_key(""), None);
    }

    #[test]
    fn they_are_a_title_of_their_own() {
        for classic in &ALL {
            let (title, variant) = crate::catalog::title_for_product(classic.product).unwrap();
            assert_eq!(title.id, "diablo2");
            // The game is what the title starts with, not its expansion.
            assert!(!variant.test && (title.default == classic.product) == classic.needs.is_none());
            assert!(classic.needs.is_none_or(|needed| find(needed).is_some()));
            assert!(classic.page.starts_with("shop:"));
        }
        assert_eq!(find("osi"), None);
    }
}
