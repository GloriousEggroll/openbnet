// SPDX-License-Identifier: GPL-3.0-or-later
//! "Recommended on Sale" on the home page, while the catalog has a sale on.
//!
//! NOTE: these are not the official client's entries. Its home page asks
//! the content service for `shop/sales` (beside `shop/recommendations`),
//! and that answers only with the official client's own sign-in token: with
//! none it gives an empty list, and a developer key or a token of an API
//! client of one's own is refused. openbnet does not use the official
//! client's identity, so it fills the row from the public page of the sale
//! in the shop instead: the sale's own items, the same for everyone, rather
//! than those picked for the account. See `docs/OFFICIAL-TOKEN-ONLY.md`.

use openbnet_core::transport::Transport;
use serde_json::Value;

use crate::cache::Cache;
use crate::page::{CARD_WIDTH, asset, string, text};
use crate::{Card, CardAction, HomeCard, Target};

/// As many as the official row has.
const MOST: usize = 10;
/// The page of a sale is large: its items come with all of the page.
const LIMIT: u64 = 32 * 1024 * 1024;
/// Cache name: the items found, not the page.
const FILE: &str = "home.sale";
/// Where the shop's own addresses start.
const SHOP: &str = "https://shop.battle.net";

/// The discounted items of the sale whose page is `url`, the first ones
/// first. A page that cannot be had leaves those found before.
pub(crate) fn offers(cache: &Cache, transport: &dyn Transport, url: &str) -> Vec<HomeCard> {
    let found = transport.get_page(url, LIMIT).ok().map(|page| items(&page));
    match found.filter(|items| !items.is_empty()) {
        Some(items) => {
            let kept = Value::Array(items.clone());
            cache.store_page(FILE, kept.to_string().as_bytes());
            items.iter().filter_map(card).collect()
        }
        None => cached(cache),
    }
}

pub(crate) fn cached(cache: &Cache) -> Vec<HomeCard> {
    let Some(kept) = cache.page(FILE, LIMIT) else { return Vec::new() };
    let items: Vec<Value> = serde_json::from_slice(&kept).unwrap_or_default();
    items.iter().filter_map(card).collect()
}

/// The data of a page of the shop, which comes as pieces of text handed to
/// its scripts.
pub(crate) fn data(page: &[u8]) -> String {
    let page = String::from_utf8_lossy(page);
    let mut data = String::new();
    const START: &str = "self.__next_f.push([1,";
    let mut rest = page.as_ref();
    while let Some(at) = rest.find(START) {
        rest = &rest[at + START.len()..];
        // A string as JSON writes it, read as JSON.
        let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        if let Some(Ok(piece)) = stream.next() {
            data.push_str(&piece);
            rest = &rest[stream.byte_offset()..];
        }
    }
    data
}

/// Together the pieces hold an object for each item, which begins with its
/// `cmsId`.
fn items(page: &[u8]) -> Vec<Value> {
    let data = data(page);
    let mut found: Vec<Value> = Vec::new();
    let mut rest = data.as_str();
    while let Some(at) = rest.find("{\"cmsId\":") {
        rest = &rest[at..];
        let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        match stream.next() {
            Some(Ok(item)) => {
                rest = &rest[stream.byte_offset()..];
                let discounted = item["price"]["discountPercentage"].as_f64().is_some_and(|p| p > 0.0);
                let slug = string(&item, "slug");
                let again = found.iter().any(|known| string(known, "slug") == slug);
                if discounted && slug.is_some() && !again {
                    found.push(item);
                }
                if found.len() == MOST {
                    break;
                }
            }
            _ => rest = &rest[1..],
        }
    }
    found
}

/// The page writes a dollar sign twice, as its scripts' format wants.
fn amount(price: &Value, key: &str) -> Option<String> {
    Some(string(price, key)?.replace("$$", "$"))
}

fn card(item: &Value) -> Option<HomeCard> {
    let title = text(item, "title")?;
    let destination = string(item, "destination")?;
    let url = if destination.starts_with("https://") {
        destination.to_owned()
    } else {
        format!("{SHOP}{destination}")
    };
    let price = &item["price"];
    let percent = price["discountPercentage"].as_f64()?;
    // The sale price and how much is off, as the official cards show them.
    let label = match (amount(price, "discountAmount"), amount(price, "fullAmount")) {
        (Some(now), _) => format!("{now}  -{percent:.0}%"),
        (None, Some(full)) => full,
        (None, None) => format!("-{percent:.0}%"),
    };
    let franchise = item.get("franchiseIcon").unwrap_or(&Value::Null);
    Some(HomeCard {
        card: Card {
            id: string(item, "slug").unwrap_or_default().to_owned(),
            title,
            summary: text(item, "marketingText").unwrap_or_default(),
            image: asset(item, "image", Some(CARD_WIDTH)),
            action: Some(CardAction { label, target: Target::Url(url) }),
            ..Card::default()
        },
        game: text(franchise, "name"),
        icon: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discounted_items_are_read_from_the_pieces_of_the_page() {
        let item = |slug: &str, percent: &str| {
            format!(
                r#"{{"cmsId":"b","slug":"{slug}","title":"Game {slug}","destination":"/product/{slug}","marketingText":"Fun","franchiseIcon":{{"name":"Series"}},"price":{{"fullAmount":"$$20.00","discountAmount":"$$10.00","discountPercentage":{percent}}},"image":{{"url":"https://blz-contentstack-images.akamaized.net/a.png","width":100}}}}"#
            )
        };
        let data = format!("x:[{},{},{}]", item("a", "50"), item("b", "null"), item("a", "50"));
        let half = data.len() / 2;
        let piece = |text: &str| format!("self.__next_f.push([1,{}])", Value::from(text));
        let page = format!(
            "<script>{}</script><script>{}</script>",
            piece(&data[..half]),
            piece(&data[half..])
        );
        let found = items(page.as_bytes());
        assert_eq!(found.len(), 1, "the one without a discount and the repeat are left out");
        let card = card(&found[0]).unwrap();
        assert_eq!(card.card.title, "Game a");
        assert_eq!(card.game.as_deref(), Some("Series"));
        let action = card.card.action.unwrap();
        assert_eq!(action.label, "$10.00  -50%");
        assert_eq!(action.target, Target::Url("https://shop.battle.net/product/a".to_owned()));
        assert!(card.card.image.is_some());
    }

    /// Reads the live page of the current sale. Network; run by hand.
    #[test]
    #[ignore]
    fn live_sale_page() {
        let transport = openbnet_core::transport::HttpTransport::new();
        let page = transport
            .get_page("https://shop.battle.net/sale/anniversary-sale-2026", LIMIT)
            .unwrap();
        let cards: Vec<HomeCard> = items(&page).iter().filter_map(card).collect();
        for card in &cards {
            let label = card.card.action.as_ref().map(|a| a.label.as_str());
            println!("{} | {:?} | {:?}", card.card.title, label, card.game);
        }
        assert!(!cards.is_empty());
    }
}
