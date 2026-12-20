// SPDX-License-Identifier: GPL-3.0-or-later
//! Tabs that are there for a time, such as that of an event.
//!
//! The publisher's catalog says when they show, but not what they are called
//! or which page they lead to. For a game's tab both follow from the game;
//! those of other events have to be known here.

use std::sync::Mutex;

use openbnet_content::{Game, Period, Promotion};

/// A tab: equal if it is called the same and leads to the same page.
#[derive(Debug, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    /// Always `https:`.
    pub url: String,
    /// The tab of a sale: green, in a box, and not in capitals.
    pub sale: bool,
}

/// By the catalog's ID.
const KNOWN: [(&str, &str, &str); 2] = [
    (
        "anniversary",
        "Battle.net Anniversary",
        "https://shop.battle.net/family/30-anniversary-celebration",
    ),
    ("blizzcon", "BlizzCon", "https://blizzcon.com/"),
];

/// The page of each sale, by the catalog's tag for it.
const SALES: [(&str, &str); 1] =
    [("anniversary_sale_30", "https://shop.battle.net/sale/anniversary-sale-2026")];
/// For a sale not known here.
const SHOP: &str = "https://shop.battle.net/";

/// The tabs for `promotions` and when they show. `now` only decides whether
/// it is worth a word that one is not known.
pub fn events(
    promotions: &[Promotion],
    games: &[Game],
    now: u64,
) -> Vec<(&'static Event, Vec<Period>)> {
    let event = |id: &str, tag: Option<&str>| -> Option<&'static Event> {
        if id == "sale" {
            let known = SALES.iter().find(|(known, _)| Some(*known) == tag);
            if known.is_none() {
                eprintln!("openbnet: the official client has a sale openbnet does not know: {tag:?}");
            }
            return Some(intern_sale(known.map_or(SHOP, |(_, url)| url)));
        }
        if let Some((_, name, url)) = KNOWN.iter().find(|(known, ..)| *known == id) {
            return Some(intern(name, url));
        }
        let game = games.iter().find(|game| game.id.eq_ignore_ascii_case(id))?;
        Some(intern(&game.name, game.shop_url.as_deref()?))
    };
    promotions
        .iter()
        .filter_map(|promotion| {
            let event = event(&promotion.id, promotion.tag.as_deref());
            if event.is_none() && promotion.periods.iter().any(|period| period.contains(now)) {
                eprintln!(
                    "openbnet: the official client has a tab for an event that openbnet does \
                     not know: {:?}",
                    promotion.id
                );
            }
            Some((event?, promotion.periods.clone()))
        })
        .collect()
}

/// Keeps an event for good, once, so that a page can be named by it. There
/// are a handful in the life of the program.
fn intern(name: &str, url: &str) -> &'static Event {
    interned(name, url, false)
}

fn intern_sale(url: &str) -> &'static Event {
    interned("Sale", url, true)
}

fn interned(name: &str, url: &str, sale: bool) -> &'static Event {
    static EVENTS: Mutex<Vec<&'static Event>> = Mutex::new(Vec::new());
    let mut events = EVENTS.lock().unwrap_or_else(|error| error.into_inner());
    let same = |event: &&&Event| event.name == name && event.url == url && event.sale == sale;
    if let Some(event) = events.iter().find(same) {
        return event;
    }
    let event: &'static Event = Box::leak(Box::new(Event {
        name: name.to_owned(),
        url: url.to_owned(),
        sale,
    }));
    events.push(event);
    event
}

/// BlizzCon's tab, which the menu opens whether the catalog has the event or
/// not, as the official client's menu does.
pub fn blizzcon() -> &'static Event {
    intern(KNOWN[1].1, KNOWN[1].2)
}

#[cfg(test)]
pub fn anniversary() -> &'static Event {
    intern(KNOWN[0].1, KNOWN[0].2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_name_their_tabs_and_others_are_known_or_left_out() {
        let game = |id: &str, shop: Option<&str>| Game {
            starter: Default::default(),
            id: id.to_owned(),
            name: format!("The Game {id}"),
            genre: None,
            products: Vec::new(),
            icon: None,
            key_art: None,
            content_id: None,
            shop_url: shop.map(str::to_owned),
            free_to_start: false,
            handheld: false,
            mobile: false,
            macos: false,
            game_pass: false,
            is_new: false,
        };
        let games = [game("Quest", Some("https://shop.battle.net/quest")), game("Saga", None)];
        let periods = vec![Period { from: 1, until: 2 }];
        let promotions = ["quest", "saga", "mystery", "anniversary"].map(|id| Promotion {
            tag: None,
            id: id.to_owned(),
            periods: periods.clone(),
        });
        let shown = events(&promotions, &games, 1);
        let names: Vec<&str> = shown.iter().map(|(event, _)| event.name.as_str()).collect();
        assert_eq!(names, ["The Game Quest", "Battle.net Anniversary"]);
        assert_eq!(shown[0].0.url, "https://shop.battle.net/quest");
        assert_eq!(shown[1], (anniversary(), periods));
        // The same again, not another one.
        assert!(std::ptr::eq(events(&promotions, &games, 1)[0].0, shown[0].0));
    }

    #[test]
    fn a_sale_says_sale_and_leads_to_its_page() {
        let sale = |tag: &str| Promotion {
            id: "sale".to_owned(),
            periods: vec![Period { from: 1, until: 2 }],
            tag: Some(tag.to_owned()),
        };
        let shown = events(&[sale("anniversary_sale_30"), sale("later_sale")], &[], 1);
        assert!(shown.iter().all(|(event, _)| event.sale && event.name == "Sale"));
        assert_eq!(shown[0].0.url, "https://shop.battle.net/sale/anniversary-sale-2026");
        assert_eq!(shown[1].0.url, "https://shop.battle.net/");
    }
}
