// SPDX-License-Identifier: GPL-3.0-or-later
//! What the dialog before an install shows and asks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use openbnet_core::classic::{self, Classic};
use openbnet_core::install::Languages;
use openbnet_core::product_config::{Pack, ProductConfig};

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
    /// Optional parts.
    pub packs: Vec<Pack>,
}

impl Facts {
    pub fn classic(classic: &Classic) -> Facts {
        Facts {
            dirname: Some(classic.folder.to_owned()),
            locales: classic::LOCALES.map(str::to_owned).into(),
            required: Some(classic.space),
            shared: classic.needs.is_some(),
            packs: classic::expansion_of(classic.product).map(expansion_pack).into_iter().collect(),
        }
    }

    pub fn new(config: ProductConfig) -> Facts {
        Facts {
            dirname: config.install_dir_name.filter(|name| is_folder_name(name)),
            locales: config.supported_locales,
            required: config.required_space,
            shared: config.shared_subfolder.is_some(),
            packs: config.packs,
        }
    }
}

/// The expansion of a game with a CD key, as a part of it that comes with a
/// license: its tag is its product.
pub fn expansion_pack(expansion: &Classic) -> Pack {
    let name = openbnet_core::catalog::title_for_product(expansion.product)
        .map_or(expansion.product, |(_, variant)| variant.label);
    Pack {
        tags: vec![expansion.product.to_owned()],
        is_default: false,
        is_licensed: true,
        titles: [("default".to_owned(), name.to_owned())].into(),
        blurbs: Default::default(),
    }
}

/// The expansion that `pack` stands for, if it is one.
pub fn expansion_in(pack: &Pack) -> Option<&'static Classic> {
    let [tag] = &pack.tags[..] else { return None };
    classic::find(tag).filter(|classic| classic.needs.is_some())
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
    /// The optional parts of the game.
    pub packs: Packs,
    /// What its files take, counted from its current build.
    pub measured: Option<u64>,
    /// They are being counted, which takes some seconds.
    pub counting: bool,
}

/// Optional parts of a game, as the user ticks them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Packs {
    pub choices: Vec<Choice>,
    /// `None` while they are being worked out.
    pub sizes: Option<Vec<u64>>,
    /// They could not be.
    pub sizes_failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub pack: Pack,
    /// Whether it is installed.
    pub had: bool,
    pub wanted: bool,
    /// The shop says that the account has the pack, which is for those who
    /// have a license for it.
    pub owned: bool,
}

impl Packs {
    /// For a game to be installed.
    fn offered(packs: &[Pack]) -> Packs {
        let choice = |pack: &Pack| Choice {
            pack: pack.clone(),
            had: false,
            wanted: pack.is_default,
            owned: false,
        };
        Packs { choices: packs.iter().map(choice).collect(), ..Packs::default() }
    }

    /// Keeps the choices that `keep` says, and their sizes.
    pub fn retain(&mut self, keep: impl Fn(&Choice) -> bool) {
        let kept: Vec<bool> = self.choices.iter().map(&keep).collect();
        if let Some(sizes) = &mut self.sizes {
            let mut kept = kept.iter();
            sizes.retain(|_| kept.next().copied().unwrap_or(true));
        }
        let mut kept = kept.iter();
        self.choices.retain(|_| kept.next().copied().unwrap_or(true));
    }

    pub fn choose(&mut self, index: usize, wanted: bool) {
        if let Some(choice) = self.choices.get_mut(index) {
            choice.wanted = wanted;
        }
    }

    /// Ticks the packs for those with a license that the account turns out to
    /// have, as the official client does, unless they are installed already.
    /// One that the user has unticked stays so.
    pub fn owned(&mut self, has: impl Fn(&Pack) -> bool) {
        let licensed = self.choices.iter_mut().filter(|choice| choice.pack.is_licensed);
        for choice in licensed.filter(|choice| !choice.owned && has(&choice.pack)) {
            choice.owned = true;
            choice.wanted |= !choice.had;
        }
    }

    /// Whether a pack for those with a license is offered.
    pub fn has_licensed(&self) -> bool {
        self.choices.iter().any(|choice| choice.pack.is_licensed)
    }

    pub fn sized(&mut self, sizes: Option<Vec<u64>>) {
        self.sizes_failed = sizes.is_none();
        self.sizes = sizes;
    }

    pub fn is_changed(&self) -> bool {
        self.choices.iter().any(|choice| choice.had != choice.wanted)
    }

    /// In the form of an order. `None` if there is nothing to choose.
    pub fn tags(&self) -> Option<BTreeMap<String, bool>> {
        let tags = self.choices.iter().flat_map(|choice| {
            choice.pack.tags.iter().map(|tag| (tag.clone(), choice.wanted))
        });
        Some(tags.collect()).filter(|tags: &BTreeMap<_, _>| !tags.is_empty())
    }

    /// The room that the ticked expansions of a game with a CD key take: they
    /// are downloaded and installed with it.
    pub fn expansions(&self) -> u64 {
        let sizes = self.sizes.iter().flatten().zip(&self.choices);
        let added = |(_, choice): &(&u64, &Choice)| {
            choice.wanted && !choice.had && expansion_in(&choice.pack).is_some()
        };
        sizes.filter(added).map(|(size, _)| size).sum()
    }

    /// Bytes that the changes add and free.
    pub fn change(&self) -> (u64, u64) {
        let sizes = self.sizes.iter().flatten().zip(&self.choices);
        sizes.fold((0, 0), |(added, freed), (size, choice)| match (choice.had, choice.wanted) {
            (false, true) => (added + size, freed),
            (true, false) => (added, freed + size),
            _ => (added, freed),
        })
    }
}

/// "Modify Install": changes the languages and optional parts of an installed
/// game.
pub struct ModifyDialog {
    pub product: &'static str,
    pub had: Option<Languages>,
    pub languages: Option<Languages>,
    /// Languages there are.
    pub offered: Vec<String>,
    pub packs: Packs,
    /// Other products are in the folder, so that nothing can be freed.
    pub shared: bool,
}

impl ModifyDialog {
    pub fn is_changed(&self) -> bool {
        self.had != self.languages || self.packs.is_changed()
    }
}

/// Asks whether to take a game off the list, and its files with it.
pub struct RemoveDialog {
    pub product: &'static str,
    pub root: PathBuf,
    /// Its folder is there, so that its files can be deleted.
    pub is_there: bool,
    pub delete: bool,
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
            packs: Packs::default(),
            measured: None,
            counting: false,
        }
    }

    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()?.as_ref().ok()
    }

    /// What the publisher answered.
    pub fn answered(&mut self, facts: Result<Facts, String>) {
        self.packs = facts.as_ref().map_or_else(|_| Packs::default(), |it| Packs::offered(&it.packs));
        self.facts = Some(facts);
    }

    pub fn can_start(&self) -> bool {
        self.facts().is_some() && self.place.is_some()
    }

    /// The room the game needs: what the publisher asks for, or what its
    /// files take if that is more.
    /// `None` also while the files are being counted.
    pub fn required(&self) -> Option<u64> {
        if self.counting {
            return None;
        }
        let asked = self.facts().and_then(|facts| facts.required);
        asked.max(self.measured).map(|game| game + self.packs.expansions())
    }

    /// Whether the folder has less room than the game needs.
    pub fn is_tight(&self) -> bool {
        let required = self.required();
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

/// Asks for the CD key of a game that was downloaded.
pub struct KeyDialog {
    pub product: &'static str,
    /// As the user types it. It is kept nowhere but here and in the game.
    pub typed: String,
    /// The last one was none.
    pub wrong: bool,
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
            packs: Vec::new(),
        }
    }

    /// Made-up textures, which are as large as `sizes` in other tests.
    pub fn pack(is_default: bool) -> Pack {
        let text = |text: &str| [("default".to_owned(), text.to_owned())].into();
        Pack {
            tags: vec!["hires".to_owned()],
            is_default,
            is_licensed: false,
            titles: text("Detailed Example Textures"),
            blurbs: text("For large screens with many pixels, on computers that can show them."),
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
    fn the_classic_games_have_nine_languages() {
        for classic in &classic::ALL {
            let offered = Facts::classic(classic).locales;
            for (wish, chosen) in [
                ("koKR", "koKR"), ("esMX", "esES"), ("zhCN", "zhTW"), ("en_GB.UTF-8", "enGB"),
                ("de_AT.UTF-8", "deDE"), ("ptBR", "enUS"), ("ruRU", "enUS"), ("jaJP", "enUS"),
            ] {
                assert_eq!(choose_locale(&offered, [wish]), chosen);
            }
        }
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
        // Its files take more than the publisher asks for.
        dialog.measured = Some(80_000_000_000);
        assert_eq!(dialog.required(), Some(80_000_000_000));
        assert!(dialog.is_tight());
        dialog.measured = Some(1);
        assert_eq!(dialog.required(), Some(30_000_000_000));
        // Not what the publisher asks for, while they are being counted.
        dialog.counting = true;
        assert_eq!(dialog.required(), None);
        assert!(!dialog.is_tight());
        dialog.fixed = true;
        assert_eq!(dialog.warning(), None);
    }
}
