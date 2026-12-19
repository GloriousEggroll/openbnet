// SPDX-License-Identifier: GPL-3.0-or-later
//! The home page.
//!
//! It is made of two documents: a page like those of the games, and offers
//! picked by the shop. Both are asked for the way a visitor who is not
//! signed in would, so the picks are general ones.

use std::collections::HashSet;

use openbnet_core::transport::Transport;
use serde_json::Value;

use crate::cache::Cache;
use crate::page::{array, asset, card, cards_of_group, sections, string, text, today};
use crate::{Error, Home, HomeCard};

const LAYOUT: &str = "https://api.blizzard.com/content-api/v4/layoutTemplates/blt65ab46b1bb5151b5\
    /layout?cxpProductId=battle-net\
    &sections%5B%5D=billboard%2Cbanner%2CFeatured%2Cnews%2Cfree-to-play%2Cvideo-links\
    &includeFeed=true&feedLimit=12&feedFreshness=RECENT&feedProductScope=USER\
    &feedStrategy=FILL";
/// What the official client lists under "What's New".
const WHATS_NEW: &str = "https://api.blizzard.com/content-api/v4/layoutTemplates/\
    blt478cfc6c41578ddb/layout?cxpProductId=battle-net\
    &sections%5B%5D=marketing-notifications";
/// Content ID of the home page.
const HOME: &str = "battle-net";
const LIMIT: u64 = 8 * 1024 * 1024;

/// Cache name. Content IDs have no dots, so no game page has it, nor those
/// of [`offers_file`].
const LAYOUT_FILE: &str = "home.layout";
const WHATS_NEW_FILE: &str = "whats-new.layout";

/// Sections below the offers, in order, with the headings of the official
/// page. Videos bring their own heading.
const SECTIONS: [(&str, &str); 4] = [
    ("video-links", "New and Trending Videos"),
    ("Featured", "Featured Games"),
    ("news", "News & Updates"),
    ("free-to-play", "Start Your Adventure For Free"),
];

pub(crate) fn fetch(cache: &Cache, transport: &dyn Transport) -> Result<Home, Error> {
    let (layout, offers) = std::thread::scope(|scope| {
        let offers = scope.spawn(|| offers(cache, transport, HOME));
        (transport.get(LAYOUT, LIMIT), offers.join())
    });
    let layout = layout?;
    let mut home = parse_layout(&layout, today())?;
    cache.store_page(LAYOUT_FILE, &layout);
    home.recommended = offers.unwrap_or_default();
    Ok(home)
}

/// What the shop recommends for a page. A page is worth showing without, or
/// with the previous ones, so this does not fail.
pub(crate) fn offers(cache: &Cache, transport: &dyn Transport, id: &str) -> Vec<HomeCard> {
    let body = transport.get(&offers_url(id), LIMIT).ok();
    match body.as_deref().and_then(|body| Some((body, parse_offers(body)?))) {
        Some((body, cards)) => {
            cache.store_page(&offers_file(id), body);
            cards
        }
        None => cached_offers(cache, id),
    }
}

pub(crate) fn cached(cache: &Cache) -> Option<Home> {
    let mut home = parse_layout(&cache.page(LAYOUT_FILE, LIMIT)?, today()).ok()?;
    home.recommended = cached_offers(cache, HOME);
    Some(home)
}

pub(crate) fn cached_offers(cache: &Cache, id: &str) -> Vec<HomeCard> {
    cache
        .page(&offers_file(id), LIMIT)
        .and_then(|body| parse_offers(&body))
        .unwrap_or_default()
}

pub(crate) fn whats_new(cache: &Cache, transport: &dyn Transport) -> Result<Vec<HomeCard>, Error> {
    let body = transport.get(WHATS_NEW, LIMIT)?;
    let cards = parse_whats_new(&body, today())?;
    cache.store_page(WHATS_NEW_FILE, &body);
    Ok(cards)
}

pub(crate) fn cached_whats_new(cache: &Cache) -> Option<Vec<HomeCard>> {
    parse_whats_new(&cache.page(WHATS_NEW_FILE, LIMIT)?, today()).ok()
}

fn parse_whats_new(body: &[u8], day: u64) -> Result<Vec<HomeCard>, Error> {
    let layout: Value = serde_json::from_slice(body).map_err(|error| Error::Format {
        what: "list of what is new",
        detail: error.to_string(),
    })?;
    let cards = groups(sections(&layout)?, "marketing-notifications")
        .into_iter()
        .flat_map(|group| cards_of_group(group, day, |item| home_card(item, false)))
        .collect();
    Ok(unique(cards))
}

fn parse_layout(body: &[u8], day: u64) -> Result<Home, Error> {
    let layout: Value = serde_json::from_slice(body).map_err(|error| Error::Format {
        what: "home page",
        detail: error.to_string(),
    })?;
    let sections = sections(&layout)?;

    let heroes = ["billboard", "banner"]
        .iter()
        .flat_map(|name| groups(sections, name))
        .flat_map(|group| cards_of_group(group, day, |item| home_card(item, true)))
        .collect();
    let mut home = Home {
        heroes: unique(heroes),
        ..Home::default()
    };
    for (name, heading) in SECTIONS {
        let mut heading = heading.to_owned();
        let mut cards = Vec::new();
        for group in groups(sections, name) {
            for list in array(group, "contentItems").iter().filter(|item| is_list(item)) {
                let properties = &list["properties"];
                if let Some(title) = text(properties, "title") {
                    heading = title;
                }
                cards.extend(home_cards(array(properties, "items")));
            }
            cards.extend(cards_of_group(group, day, |item| {
                if is_list(item) { None } else { home_card(item, false) }
            }));
        }
        // News picked by hand comes first, then the latest of every game.
        if name == "news" {
            let feed = layout.get("feed").unwrap_or(&Value::Null);
            cards.extend(home_cards(array(feed, "contentItems")));
        }
        let cards = unique(cards);
        if !cards.is_empty() {
            home.sections.push((heading, cards));
        }
    }
    Ok(home)
}

/// `None` if the document is not what it should be.
fn parse_offers(body: &[u8]) -> Option<Vec<HomeCard>> {
    let mut offers: Value = serde_json::from_slice(body).ok()?;
    let items = offers.get_mut("contentItems")?.as_array_mut()?;
    for item in items.iter_mut() {
        let Some(properties) = item.get_mut("properties").and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(url) = properties.get("url").and_then(Value::as_str) {
            let url = repair_url(url);
            properties.insert("url".to_owned(), url.into());
        }
        // The text of the button, often a price.
        if let Some(label) = properties.get("shop").and_then(|shop| shop.get("callToAction")) {
            let label = label.clone();
            properties.insert("callToAction".to_owned(), label);
        }
    }
    Some(unique(home_cards(items)))
}

/// The shop's service prefixes its own address even to complete ones
/// (`https://us.shop.battle.net/en-ushttps://…`), and adds a parameter as if
/// there were none yet (`?p=1?autoRegion=true`).
fn repair_url(url: &str) -> String {
    let path_end = url.find('?').unwrap_or(url.len());
    let start = url[..path_end].rfind("https://").unwrap_or(0);
    match url[start..].split_once('?') {
        Some((path, query)) => format!("{path}?{}", query.replace('?', "&")),
        None => url[start..].to_owned(),
    }
}

pub(crate) fn offers_url(id: &str) -> String {
    format!(
        "https://api.blizzard.com/content-api/v4/shop/recommendations\
         ?shopRecommendationsLimit=10&cxpProductId={id}"
    )
}

fn offers_file(id: &str) -> String {
    format!("{id}.offers")
}

fn groups<'a>(sections: &'a [Value], name: &str) -> Vec<&'a Value> {
    sections
        .iter()
        .filter(|section| string(section, "name") == Some(name))
        .flat_map(|section| array(section, "contentGroups"))
        .collect()
}

pub(crate) fn is_list(item: &Value) -> bool {
    string(item, "contentType") == Some("cardLists")
}

fn home_cards(items: &[Value]) -> Vec<HomeCard> {
    items.iter().filter_map(|item| home_card(item, false)).collect()
}

fn home_card(item: &Value, is_banner: bool) -> Option<HomeCard> {
    let card = card(item, is_banner)?;
    let product = item["properties"].get("cxpProduct").unwrap_or(&Value::Null);
    Some(HomeCard {
        card,
        game: text(product, "title"),
        icon: asset(product, "logo", None),
    })
}

fn unique(mut cards: Vec<HomeCard>) -> Vec<HomeCard> {
    let mut seen = HashSet::new();
    cards.retain(|card| card.card.id.is_empty() || seen.insert(card.card.id.clone()));
    cards
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
