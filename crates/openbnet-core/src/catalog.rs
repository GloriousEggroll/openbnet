// SPDX-License-Identifier: GPL-3.0-or-later
//! The curated list of titles the launcher shows.
//!
//! A *title* is what appears as one game in the launcher; each title has one
//! or more *variants* (live game, public test realm, classic flavours), and
//! every variant is a separate product code on the version service.
//!
//! World of Warcraft is three titles that offer the same list of variants,
//! as in the official client: choosing a variant shows it on the title that
//! is its *home*.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Franchise {
    Warcraft,
    Diablo,
    Overwatch,
    StarCraft,
    Hearthstone,
    Heroes,
    Arcade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    /// Product code on the version service.
    pub product: &'static str,
    pub label: &'static str,
    /// Id of the title that shows this variant, when several titles list
    /// it; `None` for a variant only one title has.
    pub home: Option<&'static str>,
    /// Variants of one title are listed in groups: a separator goes between
    /// two neighbours whose groups differ.
    pub group: u8,
    /// A public test realm or beta rather than the live game.
    pub test: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Title {
    /// Stable identifier used in settings and directory names.
    pub id: &'static str,
    pub name: &'static str,
    /// Two- or three-letter mark shown where the official client shows art.
    pub mark: &'static str,
    pub franchise: Franchise,
    pub summary: &'static str,
    /// Playable without buying anything. Such a title may be missing from an
    /// account's library until it is first played, so its absence there
    /// does not mean the account cannot play it.
    pub free_to_play: bool,
    /// Id of the title that stands for this one in an account's library.
    /// Differs from `id` only for games split over several titles, which are
    /// one game to the account.
    pub library_id: &'static str,
    /// Every variant on offer, in the order to list them.
    pub variants: &'static [Variant],
    /// Product code of the variant shown when none was chosen.
    pub default: &'static str,
}

/// The live game. Listed after the test realm, if there is one, and shown
/// under the game's own name.
const fn live(product: &'static str) -> Variant {
    Variant {
        product,
        label: LIVE,
        home: None,
        group: 1,
        test: false,
    }
}

/// Another release of a game, listed after it, as Diablo lists Hellfire.
const fn release(product: &'static str, label: &'static str) -> Variant {
    Variant {
        product,
        label,
        home: None,
        group: 1,
        test: false,
    }
}

/// Label of the variant that is simply the game.
pub const LIVE: &str = "Live";

const fn test_realm(product: &'static str) -> Variant {
    Variant {
        product,
        label: "Public Test Realm",
        home: None,
        group: 0,
        test: true,
    }
}

const WOW: &str = "wow";
const WOW_CLASSIC: &str = "wow-classic";
const WOW_FOREVER: &str = "wow-forever";

const fn wow(
    product: &'static str,
    label: &'static str,
    home: &'static str,
    group: u8,
) -> Variant {
    Variant {
        product,
        label,
        home: Some(home),
        group,
        test: group == 0,
    }
}

/// The versions of World of Warcraft, in the official client's order. Test
/// realms come first (group 0). Their labels leave out patch numbers, which
/// change too often to be kept here.
static WOW_VARIANTS: &[Variant] = &[
    wow("wow_classic_beta", "PTR (WoW: Forever)", WOW_FOREVER, 0),
    wow("wow_classic_ptr", "PTR (MoP Classic)", WOW_CLASSIC, 0),
    wow("wow_classic_era_ptr", "PTR (Classic Era)", WOW_CLASSIC, 0),
    wow("wowt", "PTR (Midnight)", WOW, 0),
    wow("wowxptr", "PTR (Midnight, next)", WOW, 0),
    wow("wow_anniversary", "Burning Crusade Anniversary", WOW_CLASSIC, 1),
    wow("wow_classic_era", "World of Warcraft Classic", WOW_CLASSIC, 1),
    wow("wow_classic", "Mists of Pandaria Classic", WOW_CLASSIC, 1),
    wow("wowf", "WoW: Forever", WOW_FOREVER, 2),
    wow("wow", "World of Warcraft", WOW, 3),
];

/// Every title, in the order of the tabs.
pub static TITLES: &[Title] = &[
    Title {
        id: WOW_FOREVER,
        name: "WoW: Forever",
        mark: "WF",
        franchise: Franchise::Warcraft,
        summary: "World of Warcraft: Forever and its test realm.",
        free_to_play: false,
        library_id: WOW,
        variants: WOW_VARIANTS,
        default: "wowf",
    },
    Title {
        id: "warcraft3",
        name: "Warcraft III: Reforged",
        mark: "W3",
        franchise: Franchise::Warcraft,
        summary: "Real-time strategy game with a world editor.",
        free_to_play: false,
        library_id: "warcraft3",
        variants: &[
            test_realm("w3t"),
            Variant {
                label: "Warcraft III - Legacy TFT 1.29",
                ..live("w3-legacy-tft")
            },
            live("w3"),
        ],
        default: "w3",
    },
    Title {
        id: WOW,
        name: "World of Warcraft",
        mark: "WoW",
        franchise: Franchise::Warcraft,
        summary: "Massively multiplayer role-playing game set in Azeroth.",
        free_to_play: false,
        library_id: WOW,
        variants: WOW_VARIANTS,
        default: "wow",
    },
    Title {
        id: WOW_CLASSIC,
        name: "World of Warcraft Classic",
        mark: "WC",
        franchise: Franchise::Warcraft,
        summary: "Earlier eras of World of Warcraft on realms of their own.",
        free_to_play: false,
        library_id: WOW,
        variants: WOW_VARIANTS,
        default: "wow_classic",
    },
    Title {
        id: "overwatch",
        name: "Overwatch",
        mark: "OW",
        franchise: Franchise::Overwatch,
        summary: "Team-based hero shooter.",
        free_to_play: true,
        library_id: "overwatch",
        variants: &[live("pro")],
        default: "pro",
    },
    Title {
        id: "diablo4",
        name: "Diablo IV",
        mark: "D4",
        franchise: Franchise::Diablo,
        summary: "Open-world action role-playing game.",
        free_to_play: false,
        library_id: "diablo4",
        variants: &[test_realm("fenristest"), live("fenris")],
        default: "fenris",
    },
    Title {
        id: "heroes",
        name: "Heroes of the Storm",
        mark: "HotS",
        franchise: Franchise::Heroes,
        summary: "Team brawler with heroes from several universes.",
        free_to_play: true,
        library_id: "heroes",
        variants: &[test_realm("herot"), live("hero")],
        default: "hero",
    },
    Title {
        id: "hearthstone",
        name: "Hearthstone",
        mark: "HS",
        franchise: Franchise::Hearthstone,
        summary: "Collectible card game.",
        free_to_play: true,
        library_id: "hearthstone",
        variants: &[live("hsb")],
        default: "hsb",
    },
    Title {
        id: "diablo-immortal",
        name: "Diablo Immortal",
        mark: "DI",
        franchise: Franchise::Diablo,
        summary: "Online action role-playing game (Windows build).",
        free_to_play: true,
        library_id: "diablo-immortal",
        variants: &[live("anbs")],
        default: "anbs",
    },
    Title {
        id: "diablo2r",
        name: "Diablo II: Resurrected",
        mark: "D2R",
        franchise: Franchise::Diablo,
        summary: "Remaster of Diablo II and its expansion.",
        free_to_play: false,
        library_id: "diablo2r",
        variants: &[
            test_realm("osit"),
            live("osi"),
        ],
        default: "osi",
    },
    Title {
        id: "diablo3",
        name: "Diablo III",
        mark: "D3",
        franchise: Franchise::Diablo,
        summary: "Action role-playing game.",
        free_to_play: false,
        library_id: "diablo3",
        variants: &[live("d3")],
        default: "d3",
    },
    Title {
        id: "diablo",
        name: "Diablo",
        mark: "D1",
        franchise: Franchise::Diablo,
        summary: "The 1996 action role-playing game, and its expansion Hellfire.",
        free_to_play: false,
        library_id: "diablo",
        variants: &[live("drtl"), release("drtl2", "Diablo: Hellfire")],
        default: "drtl",
    },
    // With a CD key, as `crate::classic` has them; the expansion is a part of
    // the game rather than a version of its own.
    Title {
        id: "diablo2",
        name: "Diablo II",
        mark: "D2",
        franchise: Franchise::Diablo,
        summary: "The 2000 action role-playing game, and its expansion Lord of Destruction.",
        free_to_play: false,
        library_id: "diablo2",
        variants: &[live("d2"), release("d2lod", "Diablo II: Lord of Destruction")],
        default: "d2",
    },
    Title {
        id: "starcraft2",
        name: "StarCraft II",
        mark: "SC2",
        franchise: Franchise::StarCraft,
        summary: "Real-time strategy game.",
        free_to_play: true,
        library_id: "starcraft2",
        variants: &[test_realm("s2t"), live("s2")],
        default: "s2",
    },
    Title {
        id: "starcraft",
        name: "StarCraft: Remastered",
        mark: "SC",
        franchise: Franchise::StarCraft,
        summary: "Remaster of the original real-time strategy game.",
        free_to_play: true,
        library_id: "starcraft",
        variants: &[test_realm("s1t"), live("s1")],
        default: "s1",
    },
    Title {
        id: "warcraft-rumble",
        name: "Warcraft Rumble",
        mark: "WR",
        franchise: Franchise::Warcraft,
        summary: "Tower-offence strategy game (Windows build).",
        free_to_play: true,
        library_id: "warcraft-rumble",
        variants: &[live("gryphon")],
        default: "gryphon",
    },
    Title {
        id: "warcraft2r",
        name: "Warcraft II: Remastered",
        mark: "W2",
        franchise: Franchise::Warcraft,
        summary: "Remaster of the 1995 real-time strategy game.",
        free_to_play: false,
        library_id: "warcraft2r",
        variants: &[live("w2r")],
        default: "w2r",
    },
    Title {
        id: "warcraft1r",
        name: "Warcraft: Remastered",
        mark: "W1",
        franchise: Franchise::Warcraft,
        summary: "Remaster of the 1994 real-time strategy game.",
        free_to_play: false,
        library_id: "warcraft1r",
        variants: &[live("w1r")],
        default: "w1r",
    },
    // The originals have the ids that the settings knew them by before they
    // were in this list: as games that only the publisher's catalog has.
    Title {
        id: "bnet-w2",
        name: "Warcraft II: Battle.net Edition",
        mark: "W2",
        franchise: Franchise::Warcraft,
        summary: "The 1999 edition of the real-time strategy game of 1995.",
        free_to_play: false,
        library_id: "bnet-w2",
        variants: &[live("w2bn")],
        default: "w2bn",
    },
    Title {
        id: "bnet-w1",
        name: "Warcraft: Orcs & Humans",
        mark: "W1",
        franchise: Franchise::Warcraft,
        summary: "The real-time strategy game of 1994.",
        free_to_play: false,
        library_id: "bnet-w1",
        variants: &[live("war1")],
        default: "war1",
    },
    Title {
        id: "arcade",
        name: "Blizzard Arcade Collection",
        mark: "BAC",
        franchise: Franchise::Arcade,
        summary: "Collection of early console games.",
        free_to_play: false,
        library_id: "arcade",
        variants: &[live("rtro")],
        default: "rtro",
    },
];

pub fn title(id: &str) -> Option<&'static Title> {
    TITLES.iter().find(|title| title.id == id)
}

/// The title a product code belongs to, with the matching variant. For a
/// variant that several titles list, that is its home.
pub fn title_for_product(product: &str) -> Option<(&'static Title, &'static Variant)> {
    let (listed, variant) = TITLES
        .iter()
        .find_map(|title| title.variant(product).map(|variant| (title, variant)))?;
    let home = variant.home.and_then(title).unwrap_or(listed);
    Some((home, variant))
}

impl Title {
    /// Whether an account has this game, where `owns` tells which titles its
    /// library lists. Those with a Warcraft remaster have the original, too,
    /// which the library does not mention.
    pub fn is_owned(&self, owns: impl Fn(&str) -> bool) -> bool {
        let remaster = match self.id {
            "bnet-w1" => Some("warcraft1r"),
            "bnet-w2" => Some("warcraft2r"),
            _ => None,
        };
        owns(self.library_id) || remaster.is_some_and(owns)
    }

    pub fn variant(&self, product: &str) -> Option<&'static Variant> {
        self.variants.iter().find(|variant| variant.product == product)
    }

    pub fn default_variant(&self) -> &'static Variant {
        self.variant(self.default).unwrap_or(&self.variants[0])
    }

    /// Whether this title is where `variant` is shown.
    pub fn is_home_of(&self, variant: &Variant) -> bool {
        variant.home.is_none_or(|home| home == self.id)
    }

    /// The variants this title shows itself, leaving out those that choosing
    /// leads to another title.
    pub fn own_variants(&self) -> impl Iterator<Item = &'static Variant> {
        self.variants.iter().filter(|variant| self.is_home_of(variant))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ribbit::is_valid_product;
    use std::collections::HashSet;

    #[test]
    fn catalog_is_well_formed() {
        for title in TITLES {
            assert!(!title.name.is_empty() && !title.mark.is_empty(), "{}", title.id);
            assert!(!title.variants.is_empty(), "{}", title.id);
            for variant in title.variants {
                assert!(is_valid_product(variant.product), "{}", variant.product);
                assert!(!variant.label.is_empty(), "{}", variant.product);
            }
        }
    }

    #[test]
    fn ids_are_unique_and_every_product_has_one_home() {
        let ids: HashSet<_> = TITLES.iter().map(|title| title.id).collect();
        assert_eq!(ids.len(), TITLES.len());

        let products: Vec<_> = TITLES
            .iter()
            .flat_map(|title| title.own_variants().map(|variant| variant.product))
            .collect();
        let unique: HashSet<_> = products.iter().collect();
        assert_eq!(unique.len(), products.len());

        for title in TITLES {
            assert!(super::title(title.library_id).is_some(), "{}", title.id);
            assert_eq!(title.default_variant().product, title.default);
            assert!(title.is_home_of(title.default_variant()), "{}", title.id);
            for variant in title.variants {
                let (home, _) = title_for_product(variant.product).unwrap();
                assert!(home.is_home_of(variant));
                assert_eq!(home.library_id, title.library_id);
            }
        }
    }

    #[test]
    fn world_of_warcraft_is_three_titles_with_one_list() {
        let homes = |id: &str| -> Vec<_> {
            super::title(id).unwrap().own_variants().map(|v| v.product).collect()
        };
        assert_eq!(homes("wow-forever"), ["wow_classic_beta", "wowf"]);
        assert_eq!(homes("wow"), ["wowt", "wowxptr", "wow"]);
        assert_eq!(
            homes("wow-classic"),
            [
                "wow_classic_ptr",
                "wow_classic_era_ptr",
                "wow_anniversary",
                "wow_classic_era",
                "wow_classic"
            ]
        );
        for (id, default) in [
            ("wow-forever", "wowf"),
            ("wow", "wow"),
            ("wow-classic", "wow_classic"),
        ] {
            let title = super::title(id).unwrap();
            assert_eq!(title.variants, WOW_VARIANTS);
            assert_eq!(title.default, default);
            assert_eq!(title.library_id, "wow");
        }
        let groups: Vec<_> = WOW_VARIANTS.iter().map(|variant| variant.group).collect();
        assert_eq!(groups, [0, 0, 0, 0, 0, 1, 1, 1, 2, 3]);
        assert!(WOW_VARIANTS.iter().all(|variant| variant.test == (variant.group == 0)));
    }

    #[test]
    fn test_realms_come_first_in_a_group_of_their_own() {
        let listed = |id: &str| -> Vec<_> {
            let variants = super::title(id).unwrap().variants;
            variants.iter().map(|variant| (variant.product, variant.group)).collect()
        };
        for (id, test, live) in [
            ("diablo4", "fenristest", "fenris"),
            ("starcraft2", "s2t", "s2"),
            ("starcraft", "s1t", "s1"),
            ("heroes", "herot", "hero"),
        ] {
            assert_eq!(listed(id), [(test, 0), (live, 1)]);
            assert_eq!(super::title(id).unwrap().default, live);
        }
        assert_eq!(listed("diablo2r"), [("osit", 0), ("osi", 1)]);
        assert_eq!(listed("warcraft3"), [("w3t", 0), ("w3-legacy-tft", 1), ("w3", 1)]);
        for title in TITLES {
            assert!(!title.default_variant().test, "{}", title.id);
            for variant in title.variants {
                assert_eq!(variant.test, variant.group == 0, "{}", variant.product);
            }
        }
    }

    #[test]
    fn the_first_warcraft_games_are_titles_of_their_own() {
        for (product, id, remaster) in
            [("war1", "bnet-w1", "warcraft1r"), ("w2bn", "bnet-w2", "warcraft2r")]
        {
            let (original, _) = title_for_product(product).unwrap();
            assert_eq!((original.id, original.variants.len()), (id, 1));
            let newer = super::title(remaster).unwrap();
            assert_eq!(newer.variants.len(), 1);
            // The remaster comes with the original, but not the reverse.
            assert!(original.is_owned(|owned| owned == remaster));
            assert!(original.is_owned(|owned| owned == id));
            assert!(!newer.is_owned(|owned| owned == id));
            assert!(!original.is_owned(|_| false));
        }
    }

    #[test]
    fn lookups() {
        let (title, variant) = title_for_product("wow_classic").unwrap();
        assert_eq!(title.id, "wow-classic");
        assert_eq!(variant.label, "Mists of Pandaria Classic");
        assert_eq!(title_for_product("wow").unwrap().0.id, "wow");
        assert_eq!(title_for_product("wowf").unwrap().0.id, "wow-forever");
        assert_eq!(title_for_product("w3t").unwrap().0.id, "warcraft3");
        assert!(title.variant("fenris").is_none());
        assert!(title_for_product("nope").is_none());
        assert_eq!(super::title("warcraft3").unwrap().variants.len(), 3);
        assert_eq!(title_for_product("w3-legacy-tft").unwrap().0.id, "warcraft3");
        assert!(super::title("overwatch").unwrap().free_to_play);
        assert!(!super::title("wow").unwrap().free_to_play);
    }
}
