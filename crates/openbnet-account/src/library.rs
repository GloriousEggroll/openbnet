// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning what the account site lists into [`Owned`] entries.

use openbnet_core::catalog::{TITLES, Title};

use crate::parse::{self, GameAccount, Purchase};
use crate::{Evidence, License, Owned};

/// Sold as one product that contains both remasters.
const BATTLE_CHEST: &[&str] = &["warcraft", "remastered", "battle chest"];
const BATTLE_CHEST_TITLES: &[&str] = &["warcraft1r", "warcraft2r"];

/// A purchase whose status mentions one of these was undone.
const UNDONE_STATUSES: &[&str] = &["refund", "chargeback", "cancel", "revers"];

/// The account's licenses: one per game account whose game has a readable
/// program code, ordered by game (as the site orders them), then by account
/// name and region.
pub(crate) fn licenses(accounts: &[GameAccount]) -> Vec<License> {
    let mut licenses: Vec<(usize, License)> = Vec::new();
    for account in accounts {
        let Some(program) = account.title_id.and_then(parse::decode_fourcc) else {
            continue;
        };
        let name = account.account_name.clone().unwrap_or_default();
        let region = account.region.clone().unwrap_or_default();
        let key = match (account.region_id, account.account_id) {
            (Some(region_id), Some(account_id)) => format!("{region_id}:{account_id}"),
            (None, Some(account_id)) => format!("{region}:{account_id}"),
            _ => format!("{region}:{name}"),
        };
        let license = License {
            title: account
                .title_id
                .and_then(parse::title_for_title_id)
                .map(|title| title.id.to_owned()),
            game: account.name.clone().unwrap_or_default(),
            status: account.status.clone(),
            program,
            name,
            region,
            key,
        };
        if licenses.iter().any(|(_, known)| *known == license) {
            continue;
        }
        let game = licenses
            .iter()
            .find(|(_, known)| known.program == license.program)
            .map_or(licenses.len(), |(game, _)| *game);
        licenses.push((game, license));
    }
    licenses.sort_by(|(game_a, a), (game_b, b)| {
        game_a
            .cmp(game_b)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.region.cmp(&b.region))
    });
    licenses.into_iter().map(|(_, license)| license).collect()
}

/// Builds the library entries. Game accounts are the strongest evidence;
/// classic games are listed as the site names them; purchases only add
/// catalog titles nothing else showed, matched conservatively.
pub(crate) fn entries(
    accounts: &[GameAccount],
    classics: &[String],
    purchases: &[Purchase],
) -> Vec<Owned> {
    let mut entries: Vec<Owned> = Vec::new();
    let push = |entries: &mut Vec<Owned>, entry: Owned| {
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    };

    for account in accounts {
        let code = account.title_id.and_then(parse::decode_fourcc);
        let title = account.title_id.and_then(parse::title_for_title_id);
        let Some(name) = account.name.clone().or(code) else {
            continue;
        };
        push(
            &mut entries,
            Owned {
                title: title.map(|title| title.id.to_owned()),
                name,
                evidence: Evidence::GameAccount,
                status: account.status.clone(),
                region: account.region.clone(),
            },
        );
    }

    for name in classics {
        if entries.iter().any(|entry| {
            entry.evidence == Evidence::ClassicGame && entry.name.eq_ignore_ascii_case(name)
        }) {
            continue;
        }
        push(
            &mut entries,
            Owned {
                title: None,
                name: name.clone(),
                evidence: Evidence::ClassicGame,
                status: None,
                region: None,
            },
        );
    }

    for purchase in purchases.iter().filter(|purchase| !is_undone(purchase)) {
        for title_id in purchased_titles(&purchase.product_title) {
            if entries
                .iter()
                .any(|entry| entry.title.as_deref() == Some(title_id))
            {
                continue;
            }
            push(
                &mut entries,
                Owned {
                    title: Some(title_id.to_owned()),
                    name: purchase.product_title.clone(),
                    evidence: Evidence::Purchase,
                    status: purchase.statuses.first().cloned(),
                    region: None,
                },
            );
        }
    }
    entries
}

fn is_undone(purchase: &Purchase) -> bool {
    purchase.statuses.iter().any(|status| {
        let status = status.to_lowercase();
        UNDONE_STATUSES.iter().any(|word| status.contains(word))
    })
}

/// Catalog titles a product title names: the whole catalog name as words
/// inside it, or the battle chest bundle. Titles that are one game to the
/// account are given as the one standing for them in the library.
fn purchased_titles(product_title: &str) -> Vec<&'static str> {
    let product = plain(product_title);
    let mut titles: Vec<&'static str> = Vec::new();
    for title in TITLES {
        // "Diablo" alone is in every Diablo's name: only itself counts.
        let found = if title.id == "diablo" {
            ["diablo", "diablo + hellfire", "diablo hellfire"].contains(&product.as_str())
        } else {
            names(title).iter().any(|name| contains_phrase(&product, name))
        };
        if found
            && !titles.contains(&title.library_id)
        {
            titles.push(title.library_id);
        }
    }
    if BATTLE_CHEST.iter().all(|part| contains_phrase(&product, part)) {
        for title in BATTLE_CHEST_TITLES {
            if !titles.contains(title) {
                titles.push(title);
            }
        }
    }
    titles
}

/// What the shop may call a title, as [`plain`] text.
fn names(title: &Title) -> Vec<String> {
    let mut names = vec![plain(title.name)];
    if title.id == "warcraft1r" {
        names.push("warcraft i: remastered".to_owned());
    }
    names
}

/// `text` without trademark signs, case and unusual spaces, which the site
/// uses now and then.
fn plain(text: &str) -> String {
    let words = text.replace(['\u{ae}', '\u{2122}', '\u{a9}'], "");
    words.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Whether `phrase` occurs in `text` not glued to other letters or digits,
/// so "StarCraft II" is not found in "StarCraft III".
fn contains_phrase(text: &str, phrase: &str) -> bool {
    text.match_indices(phrase).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + phrase.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(title_id: u32, name: Option<&str>, region: &str) -> GameAccount {
        GameAccount {
            title_id: Some(title_id),
            name: name.map(str::to_owned),
            status: Some("GOOD".to_owned()),
            region: Some(region.to_owned()),
            ..GameAccount::default()
        }
    }

    const WOW: u32 = 0x0057_6f57;
    const FEN: u32 = 0x0046_656e;

    fn named(title_id: u32, name: &str, region: &str, region_id: u64, id: u64) -> GameAccount {
        GameAccount {
            account_name: (!name.is_empty()).then(|| name.to_owned()),
            account_id: Some(id),
            region_id: Some(region_id),
            ..account(title_id, Some("Example Game"), region)
        }
    }

    #[test]
    fn licenses_keep_names_and_are_ordered_by_game_then_name() {
        let accounts = [
            named(WOW, "WoW2", "EU", 2, 11),
            named(FEN, "", "GLOBAL", 100, 12),
            named(WOW, "EXAMPLE", "US", 1, 13),
            named(WOW, "WoW2", "PTR", 98, 14),
            // Listed twice by the site: kept once.
            named(WOW, "EXAMPLE", "US", 1, 13),
            // No readable program code: not a license openbnet can use.
            GameAccount {
                title_id: None,
                ..named(WOW, "Lost", "US", 1, 15)
            },
        ];
        let licenses = licenses(&accounts);
        let seen: Vec<_> = licenses
            .iter()
            .map(|l| (l.program.as_str(), l.name.as_str(), l.region.as_str(), l.key.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("WoW", "EXAMPLE", "US", "1:13"),
                ("WoW", "WoW2", "EU", "2:11"),
                ("WoW", "WoW2", "PTR", "98:14"),
                ("Fen", "", "GLOBAL", "100:12"),
            ]
        );
        assert_eq!(licenses[0].title.as_deref(), Some("wow"));
        assert_eq!(licenses[3].title.as_deref(), Some("diablo4"));
    }

    #[test]
    fn license_keys_fall_back_when_ids_are_missing() {
        let mut no_region_id = named(WOW, "WoW1", "US", 1, 7);
        no_region_id.region_id = None;
        let mut no_ids = named(WOW, "WoW1", "EU", 2, 7);
        no_ids.region_id = None;
        no_ids.account_id = None;
        let licenses = licenses(&[no_region_id, no_ids]);
        let keys: Vec<_> = licenses.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, ["EU:WoW1", "US:7"]);
    }

    fn purchase(product_title: &str, status: &str) -> Purchase {
        Purchase {
            product_title: product_title.to_owned(),
            statuses: vec![status.to_owned()],
        }
    }

    fn titles(entries: &[Owned]) -> Vec<(Option<&str>, Evidence)> {
        entries
            .iter()
            .map(|entry| (entry.title.as_deref(), entry.evidence))
            .collect()
    }

    #[test]
    fn game_accounts_map_to_titles_with_raw_fields() {
        let entries = entries(
            &[
                account(5730135, Some("World of Warcraft®"), "EU"),
                account(0x5A5A5A5A, Some("Unknown Game"), "US"),
                account(22323, None, "US"),
            ],
            &[],
            &[],
        );
        assert_eq!(
            entries[0],
            Owned {
                title: Some("wow".to_owned()),
                name: "World of Warcraft®".to_owned(),
                evidence: Evidence::GameAccount,
                status: Some("GOOD".to_owned()),
                region: Some("EU".to_owned()),
            }
        );
        assert_eq!(entries[1].title, None);
        assert_eq!(entries[2].title.as_deref(), Some("warcraft3"));
        assert_eq!(entries[2].name, "W3");
    }

    #[test]
    fn duplicates_are_removed_but_regions_kept_apart() {
        let entries = entries(
            &[
                account(5730135, Some("World of Warcraft"), "US"),
                account(5730135, Some("World of Warcraft"), "US"),
                account(5730135, Some("World of Warcraft"), "EU"),
            ],
            &["Diablo".to_owned(), "DIABLO".to_owned()],
            &[purchase("Diablo IV", "Completed"), purchase("Diablo IV Standard Edition", "Completed")],
        );
        assert_eq!(
            titles(&entries),
            [
                (Some("wow"), Evidence::GameAccount),
                (Some("wow"), Evidence::GameAccount),
                (None, Evidence::ClassicGame),
                (Some("diablo4"), Evidence::Purchase),
            ]
        );
    }

    #[test]
    fn purchases_only_add_titles_without_other_evidence() {
        let entries = entries(
            &[account(22323, Some("Warcraft III: Reforged"), "US")],
            &[],
            &[
                purchase("Warcraft III: Reforged - Spoils of War Edition", "Completed"),
                purchase("World of Warcraft: The War Within", "Completed"),
            ],
        );
        assert_eq!(
            titles(&entries),
            [
                (Some("warcraft3"), Evidence::GameAccount),
                (Some("wow"), Evidence::Purchase),
            ]
        );
        assert_eq!(entries[1].name, "World of Warcraft: The War Within");
    }

    #[test]
    fn purchase_matching_needs_the_whole_name_as_words() {
        assert!(purchased_titles("STARCRAFT II: Wings of Liberty").contains(&"starcraft2"));
        assert!(purchased_titles("StarCraft III").is_empty());
        assert_eq!(purchased_titles("Diablo"), ["diablo"]);
        assert!(purchased_titles("World of Warcraft Game Time").contains(&"wow"));
        // The three World of Warcraft titles are one game to the account.
        assert_eq!(purchased_titles("World of Warcraft Classic Upgrade"), ["wow"]);
        assert_eq!(purchased_titles("WoW: Forever"), ["wow"]);
        assert!(!purchased_titles("Warcraft III: Reforged").contains(&"wow"));
        assert!(purchased_titles("Gift card 20 EUR").is_empty());
    }

    #[test]
    fn trademark_signs_do_not_hide_a_purchase() {
        let bought = |name: &str| purchased_titles(name);
        for chest in ["Warcraft\u{ae}\u{a0}Remastered Battle Chest", "Battle Chest: Warcraft Remastered"] {
            assert_eq!(bought(chest), ["warcraft1r", "warcraft2r"], "{chest}");
        }
        assert_eq!(bought("Warcraft\u{ae} I: Remastered"), ["warcraft1r"]);
        assert_eq!(bought("Diablo\u{ae}"), ["diablo"]);
        assert!(!bought("Diablo\u{ae} IV").contains(&"diablo"));
        assert_eq!(bought("Warcraft\u{ae}\u{a0}II: Remastered"), ["warcraft2r"]);
        assert_eq!(bought("Warcraft\u{ae} II: Battle.net\u{ae} Edition"), ["bnet-w2"]);
        assert_eq!(bought("Warcraft\u{ae}: Orcs & Humans"), ["bnet-w1"]);
        assert!(bought("World of Warcraft\u{ae} Battle Chest").iter().all(|id| *id == "wow"));
    }

    #[test]
    fn battle_chest_counts_for_both_remasters() {
        let entries = entries(
            &[],
            &[],
            &[purchase("Warcraft Remastered Battle Chest", "Completed")],
        );
        assert_eq!(
            titles(&entries),
            [
                (Some("warcraft1r"), Evidence::Purchase),
                (Some("warcraft2r"), Evidence::Purchase),
            ]
        );
    }

    #[test]
    fn undone_purchases_are_skipped() {
        for status in ["Refunded", "CHARGEBACK", "Cancelled", "Payment reversed", "canceled"] {
            assert!(
                entries(&[], &[], &[purchase("Diablo IV", status)]).is_empty(),
                "{status}"
            );
        }
        let mixed = Purchase {
            product_title: "Diablo IV".to_owned(),
            statuses: vec!["4".to_owned(), "Refund pending".to_owned()],
        };
        assert!(entries(&[], &[], &[mixed]).is_empty());
        assert_eq!(entries(&[], &[], &[purchase("Diablo IV", "Completed")]).len(), 1);
    }
}
