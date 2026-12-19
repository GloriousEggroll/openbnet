// SPDX-License-Identifier: GPL-3.0-or-later
//! What the dialog before an install shows and asks.

use std::path::{Path, PathBuf};

use openbnet_core::product_config::ProductConfig;

pub const DEFAULT_LOCALE: &str = "enUS";

/// What the publisher says about installing a product.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Name of the folder, if it is one.
    pub dirname: Option<String>,
    pub locales: Vec<String>,
    /// Bytes.
    pub required: Option<u64>,
    /// It lives in one folder with others, such as the versions of World of
    /// Warcraft.
    pub shared: bool,
}

impl Facts {
    pub fn new(config: ProductConfig) -> Facts {
        Facts {
            dirname: config.install_dir_name.filter(|name| is_folder_name(name)),
            locales: config.supported_locales,
            required: config.required_space,
            shared: config.shared_subfolder.is_some(),
        }
    }
}

fn is_folder_name(name: &str) -> bool {
    !name.starts_with('.') && !name.contains(['/', '\\', '\0', ':']) && !name.trim().is_empty()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Nothing,
    /// The product itself, whatever its version and state.
    Game,
    Other,
}

/// A folder to install to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub free: Option<u64>,
    pub holds: Holds,
}

pub struct Dialog {
    pub product: &'static str,
    /// `None` until the publisher answered.
    pub facts: Option<Result<Facts, String>>,
    /// Empty until the facts are there.
    pub folder: PathBuf,
    /// The user cannot choose: another version's folder is the only one.
    pub fixed: bool,
    pub locale: String,
    /// `None` while looking at the folder.
    pub place: Option<Place>,
}

impl Dialog {
    pub fn new(product: &'static str) -> Dialog {
        Dialog {
            product,
            facts: None,
            folder: PathBuf::new(),
            fixed: false,
            locale: DEFAULT_LOCALE.to_owned(),
            place: None,
        }
    }

    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()?.as_ref().ok()
    }

    pub fn can_start(&self) -> bool {
        self.facts().is_some() && self.place.is_some()
    }

    /// Whether the folder has less room than the publisher asks for.
    pub fn is_tight(&self) -> bool {
        let required = self.facts().and_then(|facts| facts.required);
        let free = self.place.as_ref().and_then(|place| place.free);
        required.zip(free).is_some_and(|(required, free)| free < required)
    }

    /// What to know about the folder before pressing the button.
    pub fn warning(&self) -> Option<&'static str> {
        let holds = self.place.as_ref()?.holds;
        match holds {
            _ if self.fixed => None,
            Holds::Nothing => None,
            Holds::Game => Some(
                t!("The game is already in this folder. What is there is kept, and the rest is \
                 downloaded."),
            ),
            Holds::Other => Some(
                t!("This folder is not empty. Files with the same names as the game's are replaced."),
            ),
        }
    }
}

/// The folder for a game in the one the user picked: a folder of its own,
/// unless it is that folder already.
pub fn folder_in(picked: &Path, dirname: &str) -> PathBuf {
    let same = picked
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(dirname));
    if same { picked.to_owned() } else { picked.join(dirname) }
}

/// The first of `wishes` that the game has, else English, else any. A wish
/// is written like `enUS`, or as in `LANG`.
pub fn choose_locale<'a>(
    offered: &[String],
    wishes: impl IntoIterator<Item = &'a str>,
) -> String {
    let find = |wish: &str| {
        let plain: String = wish
            .split(['.', '@'])
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !matches!(c, '_' | '-'))
            .collect();
        let exact = offered.iter().find(|locale| **locale == plain);
        // Another country's form of the language is better than another one.
        exact.or_else(|| {
            let language = plain.get(..2)?;
            offered.iter().find(|locale| locale.starts_with(language))
        })
    };
    let wishes = wishes.into_iter().filter(|wish| wish.len() >= 4);
    let chosen = wishes.chain([DEFAULT_LOCALE]).find_map(find).or_else(|| offered.first());
    chosen.map_or(DEFAULT_LOCALE, String::as_str).to_owned()
}

/// A language as a list of `offered` ones has it: without the country where
/// that is the only one of the language, as in the official client.
pub fn locale_label(locale: &str, offered: &[String]) -> String {
    let name = locale_name(locale);
    let language = locale.get(..2).unwrap_or(locale);
    let others = offered.iter().any(|other| other != locale && other.starts_with(language));
    match name.split_once(" (") {
        Some((plain, _)) if !others => plain.to_owned(),
        _ => name.to_owned(),
    }
}

/// A language in its own words.
pub fn locale_name(locale: &str) -> &str {
    match locale {
        "enUS" => "English (US)",
        "enGB" => "English (EU)",
        "deDE" => "Deutsch",
        "esES" => "Español (EU)",
        "esMX" => "Español (AL)",
        "frFR" => "Français",
        "itIT" => "Italiano",
        "plPL" => "Polski",
        "ptBR" => "Português (BR)",
        "ptPT" => "Português (EU)",
        "ruRU" => "Русский",
        "trTR" => "Türkçe",
        "jaJP" => "日本語",
        "koKR" => "한국어",
        "thTH" => "ไทย",
        "zhCN" => "简体中文",
        "zhTW" => "繁體中文",
        other => other,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn facts(shared: bool) -> Facts {
        Facts {
            dirname: Some("Example Game".to_owned()),
            locales: ["enUS", "deDE", "ptBR"].map(str::to_owned).into(),
            required: Some(30_000_000_000),
            shared,
        }
    }

    #[test]
    fn the_language_is_the_users_where_the_game_has_it() {
        let offered = facts(false).locales;
        let choose = |wishes: &[&str]| choose_locale(&offered, wishes.iter().copied());
        assert_eq!(choose(&["deDE", "pt_BR.UTF-8"]), "deDE");
        assert_eq!(choose(&["", "pt_BR.UTF-8"]), "ptBR");
        assert_eq!(choose(&["de_AT.UTF-8"]), "deDE");
        assert_eq!(choose(&["nl_NL.UTF-8"]), "enUS");
        assert_eq!(choose(&["C", "C.UTF-8"]), "enUS");
        assert_eq!(choose_locale(&["koKR".to_owned()], []), "koKR");
        assert_eq!(choose_locale(&[], ["frFR"]), "enUS");
    }

    #[test]
    fn a_game_gets_a_folder_of_its_own() {
        let folder = |picked| folder_in(Path::new(picked), "Example Game");
        assert_eq!(folder("/games"), Path::new("/games/Example Game"));
        assert_eq!(folder("/games/example game"), Path::new("/games/example game"));
        for name in ["..", "a/b", "a\\b", "", "C:"] {
            assert!(!is_folder_name(name), "{name}");
        }
    }

    #[test]
    fn the_dialog_warns_of_folders_and_drives() {
        let mut dialog = Dialog::new("demo");
        assert!(!dialog.can_start() && !dialog.is_tight() && dialog.warning().is_none());
        dialog.facts = Some(Ok(facts(false)));
        dialog.place = Some(Place { free: Some(1), holds: Holds::Other });
        assert!(dialog.can_start() && dialog.is_tight());
        assert!(dialog.warning().unwrap().contains("not empty"));
        dialog.place = Some(Place { free: Some(40_000_000_000), holds: Holds::Game });
        assert!(!dialog.is_tight() && dialog.warning().unwrap().contains("already"));
        dialog.fixed = true;
        assert_eq!(dialog.warning(), None);
    }
}
