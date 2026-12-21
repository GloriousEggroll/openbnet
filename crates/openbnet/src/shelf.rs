// SPDX-License-Identifier: GPL-3.0-or-later
//! Every game there is: those openbnet's own catalog describes, and those
//! only the publisher's does. Also the rules of the library page (its
//! collections, search and order) and of the favorites bar.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, PoisonError};

use openbnet_account::{Library, License};
use openbnet_content::{Game, Presentation, Target};
use openbnet_core::catalog::{self, Franchise, LIVE, TITLES, Title, Variant};
use serde::{Deserialize, Serialize};

use crate::model;
use crate::news::is_safe_url;

/// One game on the shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub title: &'static Title,
    /// What the publisher's catalog says about it, once that is there.
    pub game: Option<Game>,
}

impl Entry {
    /// As the publisher calls it.
    pub fn name(&self) -> &str {
        self.game.as_ref().map_or(self.title.name, |game| &game.name)
    }

    pub fn genre(&self) -> Option<&str> {
        self.game.as_ref()?.genre.as_deref()
    }

    /// Whether there is anything to install: a game may only be announced.
    pub fn is_out(&self) -> bool {
        self.game.as_ref().is_none_or(|game| !game.products.is_empty())
    }

    /// Whether only the publisher's catalog knows the game.
    pub fn is_outside(&self) -> bool {
        catalog::title(self.title.id).is_none()
    }

    fn free_to_start(&self) -> bool {
        match &self.game {
            Some(game) => game.free_to_start,
            None => self.title.free_to_play,
        }
    }

    /// Whether the account has the game. Those that the account crate knows
    /// are matched there; for the others, a game account carries the same
    /// program code that the catalog files the game under, and a game
    /// registered with a key only its name.
    pub fn is_new(&self) -> bool {
        self.game.as_ref().is_some_and(|game| game.is_new)
    }

    /// The account's license for a game that only the publisher's catalog
    /// knows, such as those of Call of Duty: it has the game's program code.
    pub fn license<'a>(&self, library: &'a Library) -> Option<&'a License> {
        let game = self.game.as_ref().filter(|_| self.is_outside())?;
        library.licenses.iter().find(|it| it.program.eq_ignore_ascii_case(&game.id))
    }

    /// Whether the account bought the game, as far as its purchase history
    /// says: see [`bought`].
    pub fn is_bought(&self, library: &Library) -> bool {
        bought(self, library)
    }

    pub fn is_owned(&self, library: &Library) -> bool {
        // A game with a CD key is the account's with the key.
        let game = openbnet_core::classic::find(self.title.default);
        if let Some(game) = game {
            let is_it = |name: &str| {
                openbnet_core::classic::named(name).is_some_and(|it| it.product == game.product)
            };
            return library.has_key_for(is_it) == Some(true);
        }
        if !self.is_outside() {
            return self.title.is_owned(|id| library.owns(id));
        }
        let Some(game) = &self.game else {
            return false;
        };
        self.license(library).is_some()
            || library.entries.iter().any(|entry| {
                entry.title.is_none() && plain_name(&entry.name) == plain_name(&game.name)
            })
    }
}

/// A name without trademark signs, case and double spaces, for comparing.
/// Whether the account bought `entry`'s game, as far as the library says.
/// For a game of another publisher in Xbox Game Pass, only its purchase
/// history counts, of any edition: a game account alone does not say it was
/// bought, as playing it through Game Pass makes one too. The rest are owned
/// as ever: Blizzard's own bought long ago or given may be missing from that
/// history.
fn bought(entry: &Entry, library: &Library) -> bool {
    if !entry.is_outside() || !entry.in_game_pass() {
        return entry.is_owned(library);
    }
    let Some(game) = &entry.game else { return false };
    let name = plain_name(&game.name);
    library.entries.iter().any(|owned| {
        owned.evidence == openbnet_account::Evidence::Purchase
            && owned.title.is_none()
            && plain_name(&owned.name).starts_with(&name)
    })
}

fn plain_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(|mark| !matches!(mark, '®' | '™' | '©'))
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// Title id of a game that openbnet's own catalog does not have. It names
/// the game in the settings and its log file.
pub fn outside_id(game: &str) -> String {
    let safe: String = game
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    format!("bnet-{safe}")
}

/// How a game without any version is presented, as the catalog presents
/// versions: by product code, for which its title id stands in.
pub fn announced(game: &Game) -> Presentation {
    let shop = game.shop_url.as_ref().map(|url| openbnet_content::Link {
        id: "shop".to_owned(),
        label: t!("Shop").to_owned(),
        url: url.clone(),
        icon: None,
        external: false,
        offer: false,
        code: None,
    });
    Presentation {
        editions: Vec::new(),
        starter: game.starter.clone(),
        name: None,
        menu_name: None,
        icon: game.icon.clone(),
        logo: None,
        background: game.key_art.clone(),
        content_id: game.content_id.clone(),
        alert: None,
        links: shop.into_iter().collect(),
    }
}

/// The same text, kept once for as long as openbnet runs.
pub fn intern(text: &str) -> &'static str {
    static KNOWN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(kept) = known.get(text) {
        return kept;
    }
    let kept = keep(text);
    known.insert(kept);
    kept
}

/// Keeps a text for as long as openbnet runs; see [`Shelf::update`].
fn keep(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

/// A title for a game that only the publisher's catalog knows.
fn outside_title(game: &Game, name_of: &impl Fn(&str) -> Option<String>) -> Title {
    let id = keep(&outside_id(&game.id));
    let mut products = game.products.iter();
    let default = products.next().map_or(id, |product| keep(product));
    let live = Variant {
        product: default,
        label: LIVE,
        home: None,
        group: 1,
        test: false,
    };
    // Test versions, demos, art books… above the game, as elsewhere.
    let mut variants: Vec<Variant> = products
        .map(|product| Variant {
            product: keep(product),
            label: keep(&name_of(product).unwrap_or_else(|| product.clone())),
            home: None,
            group: 0,
            test: product
                .split(['-', '_'])
                .any(|word| matches!(word, "ptr" | "beta" | "test")),
        })
        .collect();
    variants.push(live);
    let mark: String = game
        .name
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .filter(|c| c.is_uppercase() || c.is_numeric())
        .take(3)
        .collect();
    Title {
        id,
        name: keep(&game.name),
        mark: keep(if mark.is_empty() { "?" } else { &mark }),
        // Not shown: `theme::accent` knows these games by their id.
        franchise: Franchise::Arcade,
        summary: "",
        free_to_play: game.free_to_start,
        library_id: id,
        variants: Box::leak(variants.into_boxed_slice()),
        default,
    }
}

#[derive(Debug, Clone)]
pub struct Shelf {
    /// In the order of the publisher's catalog.
    entries: Vec<Entry>,
    /// Every title made by [`outside_title`].
    made: Vec<&'static Title>,
}

impl Default for Shelf {
    /// What openbnet knows by itself.
    fn default() -> Shelf {
        let entry = |title| Entry { title, game: None };
        Shelf {
            entries: TITLES.iter().map(entry).collect(),
            made: Vec::new(),
        }
    }
}

impl Shelf {
    /// Puts up the games of the publisher's catalog. `name_of` gives its
    /// name for a product.
    ///
    /// Titles live as long as the program, so one made for a game is used
    /// again unless the catalog changed what it says, which is rare.
    pub fn update(&mut self, games: &[Game], name_of: impl Fn(&str) -> Option<String>) {
        if games.is_empty() {
            return;
        }
        let mut entries: Vec<Entry> = Vec::new();
        for game in games {
            let known = game
                .products
                .iter()
                .find_map(|product| catalog::title_for_product(product));
            let title = match known {
                Some((title, _)) => title,
                None => self.outside(game, &name_of),
            };
            if entries.iter().all(|entry| entry.title.id != title.id) {
                let game = Some(game.clone());
                entries.push(Entry { title, game });
            }
        }
        // Whatever the catalog leaves out, openbnet still offers.
        for title in TITLES {
            if entries.iter().all(|entry| entry.title.id != title.id) {
                entries.push(Entry { title, game: None });
            }
        }
        self.entries = entries;
    }

    fn outside(
        &mut self,
        game: &Game,
        name_of: &impl Fn(&str) -> Option<String>,
    ) -> &'static Title {
        let id = outside_id(&game.id);
        let unchanged = self.made.iter().find(|title| {
            let same_products = match game.products.split_first() {
                None => title.default == id && title.variants.len() == 1,
                Some((first, others)) => {
                    title.default == first
                        && title.variants.len() == others.len() + 1
                        && others.iter().zip(title.variants).all(|(product, variant)| {
                            variant.product == product
                                && name_of(product).is_none_or(|name| name == variant.label)
                        })
                }
            };
            title.id == id && title.name == game.name && same_products
        });
        if let Some(title) = unchanged {
            return title;
        }
        let title: &'static Title = Box::leak(Box::new(outside_title(game, name_of)));
        self.made.push(title);
        title
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.title.id == id)
    }

    pub fn title(&self, id: &str) -> Option<&'static Title> {
        self.get(id).map(|entry| entry.title)
    }

    /// Name of a title; its own if it is not on the shelf (any more).
    pub fn name_of<'a>(&'a self, title: &'a Title) -> &'a str {
        self.get(title.id).map_or(title.name, Entry::name)
    }

    /// The title a product belongs to, and the version it is.
    pub fn title_for_product(&self, product: &str) -> Option<(&'static Title, &'static Variant)> {
        catalog::title_for_product(product).or_else(|| {
            self.entries
                .iter()
                .filter(|entry| entry.is_outside() && entry.is_out())
                .find_map(|entry| Some((entry.title, entry.title.variant(product)?)))
        })
    }

    /// The product that the publisher's pages call `code`, its catalog ID.
    /// They tell the versions of World of Warcraft apart by a number.
    pub fn product_of(&self, code: &str, edition: Option<u64>) -> Option<String> {
        match (code, edition) {
            ("WoW", Some(19)) => return Some("wowf".to_owned()),
            ("WoW", Some(12)) => return Some("wow_anniversary".to_owned()),
            _ => {}
        }
        let games = self.entries.iter().filter_map(|entry| entry.game.as_ref());
        games
            .filter(|game| game.id.eq_ignore_ascii_case(code))
            .find_map(|game| game.products.first().cloned())
    }

    /// The game with this ID in the publisher's catalog.
    pub fn title_of_code(&self, code: &str) -> Option<&'static Title> {
        let is = |entry: &&Entry| entry.game.as_ref().is_some_and(|game| game.id == code);
        self.entries.iter().find(is).map(|entry| entry.title)
    }

    /// Name of a product for messages; see [`model::product_name`].
    pub fn product_name(&self, product: &str) -> String {
        if catalog::title_for_product(product).is_some() {
            return model::product_name(product);
        }
        match self.title_for_product(product) {
            Some((title, variant)) if variant.label == LIVE => title.name.to_owned(),
            Some((_, variant)) => variant.label.to_owned(),
            None => product.to_owned(),
        }
    }

    /// Whether openbnet can do what a button or a card promises.
    pub fn is_usable(&self, target: &Target) -> bool {
        match target {
            Target::Url(url) => is_safe_url(url),
            Target::Play { product } => product
                .as_deref()
                .is_some_and(|product| self.title_for_product(product).is_some()),
        }
    }
}

/// A part of the library, in the column beside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Collection {
    #[default]
    Mine,
    Installed,
    Favorites,
    All,
    Free,
    Handheld,
    Mobile,
    MacOs,
}

impl Collection {
    /// Those about the player; a line separates them from the others.
    pub const OWN: [Collection; 3] =
        [Collection::Mine, Collection::Installed, Collection::Favorites];
    pub const GENERAL: [Collection; 5] = [
        Collection::All,
        Collection::Free,
        Collection::Handheld,
        Collection::Mobile,
        Collection::MacOs,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Collection::Mine => t!("My Games"),
            Collection::Installed => t!("Installed"),
            Collection::Favorites => t!("Favorites"),
            Collection::All => t!("All Games"),
            Collection::Free => t!("Start For Free"),
            Collection::Handheld => t!("Handheld"),
            Collection::Mobile => t!("Mobile"),
            Collection::MacOs => t!("MacOS"),
        }
    }
}

/// What the collections depend on besides the games.
#[derive(Clone, Copy)]
pub struct Player<'a> {
    pub library: Option<&'a Library>,
    /// Whether the shop says that the account has it.
    pub bought: &'a dyn Fn(&Title) -> bool,
    pub favorites: &'a [String],
    pub installed: &'a dyn Fn(&Title) -> bool,
}

impl Player<'_> {
    pub fn has(&self, collection: Collection, entry: &Entry) -> bool {
        let flag = |flag: fn(&Game) -> bool| entry.game.as_ref().is_some_and(flag);
        match collection {
            Collection::Mine => {
                self.library.is_some_and(|library| entry.is_bought(library))
                    || (self.installed)(entry.title)
                    || (self.bought)(entry.title)
            }
            Collection::Installed => (self.installed)(entry.title),
            Collection::Favorites => self.favorites.iter().any(|id| id == entry.title.id),
            Collection::All => true,
            Collection::Free => entry.free_to_start(),
            Collection::Handheld => flag(|game| game.handheld),
            Collection::Mobile => flag(|game| game.mobile),
            Collection::MacOs => flag(|game| game.macos),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    LastPlayed,
    Name,
    /// The order of the publisher's catalog; also for one saved that is no
    /// more, such as `not_owned`, now a filter.
    #[serde(other)]
    Featured,
}

impl Sort {
    /// For the player's own games, and for all others.
    pub const OWN: &[Sort] = &[Sort::Featured, Sort::LastPlayed, Sort::Name];
    pub const GENERAL: &[Sort] = Sort::OWN;

    pub fn name(self) -> &'static str {
        match self {
            Sort::LastPlayed => t!("Last Played"),
            Sort::Featured => t!("Featured"),
            Sort::Name => t!("Name"),
        }
    }

    /// Orders games that come in the order of the catalog, which those never
    /// played keep.
    pub fn apply(self, entries: &mut [&Entry], last_played: &BTreeMap<String, u64>) {
        match self {
            Sort::LastPlayed => entries.sort_by_key(|entry| {
                std::cmp::Reverse(last_played.get(entry.title.id).copied())
            }),
            Sort::Featured => {}
            Sort::Name => entries.sort_by_key(|entry| entry.name().to_lowercase()),
        }
    }
}

impl Entry {
    /// Included with Xbox Game Pass, as the publisher's catalog says.
    pub fn in_game_pass(&self) -> bool {
        self.game.as_ref().is_some_and(|game| game.game_pass)
    }

    /// Whether a version of the game has Ricochet, which does not run on
    /// Linux.
    pub fn has_ricochet(&self) -> bool {
        use crate::model::{AutoLogin, auto_login};
        let ricochet = |product: &str| auto_login(product) == Some(AutoLogin::Ricochet);
        let products = self.game.as_ref().map(|game| game.products.as_slice()).unwrap_or_default();
        products.iter().any(|product| ricochet(product))
            || self.title.variants.iter().any(|variant| ricochet(variant.product))
    }
}

/// Whether a game is what someone types `search` for: every word of it
/// begins a word of the name, or the name contains it as a whole.
pub fn matches(name: &str, search: &str) -> bool {
    let name = plain_name(name);
    let search = plain_name(search);
    name.contains(&search)
        || search
            .split(' ')
            .all(|word| name.split([' ', ':', '-']).any(|part| part.starts_with(word)))
}

/// Puts `id` before the favorite `before`, or at the end.
pub fn reorder(favorites: &mut Vec<String>, id: &str, before: Option<&str>) {
    if before == Some(id) {
        return;
    }
    let Some(at) = favorites.iter().position(|favorite| favorite == id) else {
        return;
    };
    let moved = favorites.remove(at);
    let to = before
        .and_then(|before| favorites.iter().position(|favorite| favorite == before))
        .unwrap_or(favorites.len());
    favorites.insert(to, moved);
}

/// Width of an icon in the favorites bar, and of what stands beside them.
pub const TAB_WIDTH: f32 = 53.0;
/// With the heading in front of the icons.
pub const HEADING_WIDTH: f32 = 97.0;
pub const BUTTON_WIDTH: f32 = 46.0;

/// How many of `count` favorites fit a bar this wide. If not all do, there
/// is a button for the others next to the one that adds more.
pub fn fitting(count: usize, width: f32) -> usize {
    let room = width - HEADING_WIDTH - BUTTON_WIDTH;
    let fit = |room: f32| (room.max(0.0) / TAB_WIDTH) as usize;
    if count <= fit(room) { count } else { fit(room - BUTTON_WIDTH) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openbnet_account::{Evidence, License, Owned};

    fn game(id: &str, name: &str, products: &[&str]) -> Game {
        Game {
            id: id.to_owned(),
            name: name.to_owned(),
            products: products.iter().map(|product| (*product).to_owned()).collect(),
            ..Game::default()
        }
    }

    fn shelf() -> Shelf {
        let mut shelf = Shelf::default();
        let handheld = Game {
            handheld: true,
            free_to_start: true,
            ..game("EXA", "Example Quest\u{2122}", &["exa", "exa-beta", "exa-art"])
        };
        shelf.update(
            &[
                game("Fen", "Diablo IV", &["fenris"]),
                handheld,
                game("SOON", "Announced Game", &[]),
                game("W3", "Warcraft III", &["w3", "w3-legacy-tft"]),
                game("OLD", "An Old Game", &["old"]),
            ],
            |product| (product == "exa-art").then(|| "Art of the Example".to_owned()),
        );
        shelf
    }

    fn library(entries: Vec<Owned>, programs: &[&str]) -> Library {
        Library {
            fetched_at: 1,
            entries,
            skipped: Vec::new(),
            licenses: programs
                .iter()
                .map(|program| License {
                    program: (*program).to_owned(),
                    title: None,
                    name: String::new(),
                    region: "US".to_owned(),
                    game: String::new(),
                    status: None,
                    key: "1".to_owned(),
                })
                .collect(),
        }
    }

    fn owned(title: Option<&str>, name: &str) -> Owned {
        Owned {
            title: title.map(str::to_owned),
            name: name.to_owned(),
            evidence: Evidence::ClassicGame,
            status: None,
            region: None,
        }
    }

    fn ids(shelf: &Shelf, test: impl Fn(&Entry) -> bool) -> Vec<&'static str> {
        shelf
            .entries()
            .iter()
            .filter(|entry| test(entry))
            .map(|entry| entry.title.id)
            .collect()
    }

    #[test]
    fn games_of_both_catalogs_are_on_the_shelf_once() {
        let shelf = shelf();
        let all = ids(&shelf, |_| true);
        assert_eq!(
            all[..5],
            ["diablo4", "bnet-exa", "bnet-soon", "warcraft3", "bnet-old"]
        );
        assert_eq!(all.len(), TITLES.len() + 3);
        assert_eq!(shelf.get("warcraft3").unwrap().name(), "Warcraft III");
        assert_eq!(shelf.get("overwatch").unwrap().name(), "Overwatch");

        let (title, variant) = shelf.title_for_product("exa-beta").unwrap();
        assert_eq!((title.id, title.default, variant.test), ("bnet-exa", "exa", true));
        assert_eq!(title.default_variant().label, LIVE);
        assert_eq!(shelf.product_name("exa"), "Example Quest\u{2122}");
        assert_eq!(shelf.product_name("exa-art"), "Art of the Example");
        assert_eq!(shelf.product_name("fenris"), "Diablo IV");
        assert_eq!(shelf.product_name("nope"), "nope");

        // Not out: a page, but no product.
        let soon = shelf.get("bnet-soon").unwrap();
        assert!(!soon.is_out());
        assert_eq!(soon.title.default_variant().product, "bnet-soon");
        assert!(shelf.title_for_product("bnet-soon").is_none());
    }

    #[test]
    fn titles_are_made_again_only_when_the_catalog_changed() {
        let mut shelf = Shelf::default();
        let name = |product: &str| (product == "a-x").then(|| "Extra".to_owned());
        let mut games = vec![game("A", "Game A", &["a", "a-x"]), game("B", "Game B", &[])];
        shelf.update(&games, name);
        let before = shelf.title("bnet-a").unwrap();
        shelf.update(&games, name);
        assert!(std::ptr::eq(before, shelf.title("bnet-a").unwrap()));
        assert_eq!(shelf.made.len(), 2);

        games[1].products.push("b".to_owned());
        shelf.update(&games, name);
        assert_eq!(shelf.title("bnet-b").unwrap().default, "b");
        // A catalog that could not be read does not clear the shelf.
        shelf.update(&[], name);
        assert!(shelf.title("bnet-b").is_some());
    }

    #[test]
    fn owned_games_are_matched_by_program_or_name() {
        let shelf = shelf();
        let mine = |library: &Library| ids(&shelf, |entry| entry.is_owned(library));
        assert_eq!(mine(&library(vec![], &["EXA", "ZZZ"])), ["bnet-exa"]);
        assert_eq!(
            mine(&library(vec![owned(None, "An  old Game\u{ae}")], &[])),
            ["bnet-old"]
        );
        // Part of a name is not enough.
        assert!(mine(&library(vec![owned(None, "Example Quest II")], &[])).is_empty());
        // All three World of Warcraft titles are one game to the account.
        let wow = library(vec![owned(Some("wow"), "World of Warcraft")], &[]);
        assert_eq!(mine(&wow), ["wow-forever", "wow", "wow-classic"]);
    }

    #[test]
    fn a_game_of_game_pass_is_bought_only_by_a_purchase() {
        let mut shelf = Shelf::default();
        let in_pass = Game { game_pass: true, ..game("ARK", "Far Worlds 2", &["ark"]) };
        shelf.update(&[in_pass, game("OLD", "An Old Game", &["old"])], |_| None);
        let entry = |id: &str| shelf.get(intern(&outside_id(id))).unwrap();
        let purchase = |name: &str| Owned { evidence: Evidence::Purchase, ..owned(None, name) };
        // Played through Game Pass: a game account, not a purchase.
        let played = library(vec![], &["ARK", "OLD"]);
        assert!(entry("ARK").is_owned(&played) && !entry("ARK").is_bought(&played));
        // Not in Game Pass, as before.
        assert!(entry("OLD").is_bought(&played));
        // Bought, of any edition.
        let bought = library(vec![purchase("Far Worlds\u{2122} 2 Premium Edition")], &["ARK"]);
        assert!(entry("ARK").is_bought(&bought));
        let other = library(vec![purchase("Far Worlds 3")], &["ARK"]);
        assert!(!entry("ARK").is_bought(&other));
    }

    #[test]
    fn collections() {
        let shelf = shelf();
        let library = library(vec![], &["EXA"]);
        let favorites = ["bnet-old".to_owned(), "gone".to_owned()];
        let player = Player {
            library: Some(&library),
            favorites: &favorites,
            installed: &|title| title.id == "diablo4",
            bought: &|_| false,
        };
        let of = |collection| ids(&shelf, |entry| player.has(collection, entry));
        assert_eq!(of(Collection::Mine), ["diablo4", "bnet-exa"]);
        assert_eq!(of(Collection::Installed), ["diablo4"]);
        assert_eq!(of(Collection::Favorites), ["bnet-old"]);
        assert_eq!(of(Collection::All).len(), shelf.entries().len());
        assert_eq!(of(Collection::Handheld), ["bnet-exa"]);
        assert!(of(Collection::Mobile).is_empty());
        // Where the publisher's catalog says nothing, openbnet's own does.
        assert!(of(Collection::Free).contains(&"overwatch"));
        assert!(of(Collection::Free).contains(&"bnet-exa"));
        assert!(!of(Collection::Free).contains(&"diablo4"));
    }

    #[test]
    fn sorting() {
        let shelf = shelf();
        let order = |sort: Sort, played: &[(&str, u64)]| {
            let played = played.iter().map(|(id, at)| ((*id).to_owned(), *at)).collect();
            let mut entries: Vec<&Entry> = shelf.entries().iter().take(5).collect();
            sort.apply(&mut entries, &played);
            entries.iter().map(|entry| entry.title.id).collect::<Vec<_>>()
        };
        assert_eq!(
            order(Sort::LastPlayed, &[("warcraft3", 5), ("bnet-old", 9)]),
            ["bnet-old", "warcraft3", "diablo4", "bnet-exa", "bnet-soon"]
        );
        assert_eq!(
            order(Sort::Name, &[("warcraft3", 5)]),
            ["bnet-old", "bnet-soon", "diablo4", "bnet-exa", "warcraft3"]
        );
        // One saved by an older openbnet, which had filters among them.
        for old in ["\"not_owned\"", "\"game_pass\""] {
            assert_eq!(serde_json::from_str::<Sort>(old).unwrap(), Sort::Featured);
        }
        let included = Entry {
            title: shelf.entries()[1].title,
            game: Some(Game { game_pass: true, ..Default::default() }),
        };
        assert!(included.in_game_pass() && !shelf.entries()[1].in_game_pass());
        let products = vec!["nina".to_owned()];
        let ricochet = Entry { game: Some(Game { products, ..Default::default() }), ..included };
        assert!(ricochet.has_ricochet() && !shelf.entries()[1].has_ricochet());
    }

    #[test]
    fn searching() {
        for search in ["crash", "CRASH 4", "about", "4: it's", " bandi "] {
            assert!(matches("Crash Bandicoot\u{2122} 4: It's About Time", search), "{search}");
        }
        assert!(!matches("Crash Bandicoot 4", "andicoot crash"));
        assert!(!matches("Diablo IV", "overwatch"));
    }

    #[test]
    fn favorites_are_moved() {
        let moved = |id: &str, before: Option<&str>| {
            let mut favorites = ["a", "b", "c", "d"].map(str::to_owned).to_vec();
            reorder(&mut favorites, id, before);
            favorites.concat()
        };
        assert_eq!(moved("a", Some("c")), "bacd");
        assert_eq!(moved("d", Some("a")), "dabc");
        assert_eq!(moved("b", None), "acdb");
        assert_eq!(moved("b", Some("b")), "abcd");
        assert_eq!(moved("x", Some("a")), "abcd");
    }

    #[test]
    fn favorites_that_do_not_fit_are_counted() {
        let width = |tabs: f32, buttons: f32| {
            HEADING_WIDTH + tabs * TAB_WIDTH + buttons * BUTTON_WIDTH
        };
        assert_eq!(fitting(16, width(16.0, 1.0)), 16);
        assert_eq!(fitting(16, width(16.0, 1.0) - 1.0), 15);
        assert_eq!(fitting(16, width(14.0, 2.0)), 14);
        assert_eq!(fitting(0, 100.0), 0);
        assert_eq!(fitting(3, 100.0), 0);
    }
}
