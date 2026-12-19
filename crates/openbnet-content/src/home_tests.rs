// SPDX-License-Identifier: GPL-3.0-or-later
//! The news and offers in these fixtures are made up.

use openbnet_core::transport::MemoryTransport;
use serde_json::json;

use super::*;
use crate::{ImageRef, Target};

const HOST: &str = "https://blz-contentstack-images.akamaized.net";

fn item(id: &str, kind: &str, more: Value) -> Value {
    let mut properties = json!({
        "title": format!("Title {id}"),
        "url": "https://shop.example/x",
        "cxpProduct": {
            "title": "Saga &amp; Co",
            "logo": {"imageUrl": format!("{HOST}/saga.svg"), "fileType": "image/svg+xml"},
        },
    });
    for (key, value) in more.as_object().unwrap() {
        properties[key] = value.clone();
    }
    json!({"contentId": id, "contentType": kind, "properties": properties})
}

fn layout() -> Value {
    json!({
        "sections": [
            {"name": "news", "contentGroups": [
                {"contentItems": [item("n1", "blogs", json!({}))]},
            ]},
            {"name": "billboard", "contentGroups": [
                {"type": "cross_promo_rotation", "contentItems": [
                    item("h1", "shopLinks", json!({"category": "Celebrate"})),
                    item("h2", "shopLinks", json!({})),
                ]},
                {"contentItems": [item("h3", "shopLinks", json!({
                    "fullWidthStaticAsset": {"url": format!("{HOST}/wide.png"), "width": 1600},
                    "staticAsset": {"url": format!("{HOST}/small.png"), "width": 900},
                }))]},
            ]},
            {"name": "video-links", "contentGroups": [{"contentItems": [
                item("list", "cardLists", json!({"title": "Moving pictures", "items": [
                    item("v1", "youTubeVideos", json!({"videoId": "abc", "duration": "PT1M5S"})),
                    item("v1", "youTubeVideos", json!({"videoId": "abc"})),
                    7,
                ]})),
            ]}]},
            {"name": "free-to-play", "contentGroups": [{"contentItems": [5, {}]}]},
            {"name": "unheard-of", "contentGroups": [
                {"contentItems": [item("u", "blogs", json!({}))]},
            ]},
        ],
        "feed": {"contentItems": [
            item("n1", "blogs", json!({})),
            item("n2", "blogs", json!({})),
        ]},
    })
}

fn offers() -> Value {
    json!({"contentItems": [
        item("o1", "shopRecommendations", json!({
            "url": "https://us.shop.example/en-us/product/a?p=1?autoRegion=true",
            "shop": {"callToAction": "$1.99"},
        })),
        item("o2", "shopRecommendations", json!({
            "url": "file:///etc/passwd",
        })),
        "odd",
        {"properties": 3},
    ]})
}

fn ids(cards: &[HomeCard]) -> Vec<&str> {
    cards.iter().map(|card| card.card.id.as_str()).collect()
}

#[test]
fn the_parts_of_the_page() {
    let body = layout().to_string();
    let home = parse_layout(body.as_bytes(), 0).unwrap();
    assert_eq!(ids(&home.heroes), ["h1", "h3"]);
    let first = &home.heroes[0];
    assert_eq!(first.card.category.as_deref(), Some("Celebrate"));
    assert_eq!(first.game.as_deref(), Some("Saga & Co"));
    // Drawings need no scaling.
    let icon = ImageRef::Web {
        url: format!("{HOST}/saga.svg"),
    };
    assert_eq!(first.icon, Some(icon));
    let wide = ImageRef::Web {
        url: format!("{HOST}/wide.png"),
    };
    assert_eq!(home.heroes[1].card.image, Some(wide));
    assert_eq!(ids(&parse_layout(body.as_bytes(), 1).unwrap().heroes), ["h2", "h3"]);

    let sections: Vec<(&str, Vec<&str>)> = home
        .sections
        .iter()
        .map(|(heading, cards)| (heading.as_str(), ids(cards)))
        .collect();
    assert_eq!(
        sections,
        [("Moving pictures", vec!["v1"]), ("News & Updates", vec!["n1", "n2"])]
    );
    assert_eq!(home.sections[0].1[0].card.duration.as_deref(), Some("1:05"));
}

#[test]
fn announcements_are_kept_for_later() {
    let body = json!({"sections": [
        {"name": "Takeovers", "contentGroups": [
            {"contentItems": [item("t", "shopLinks", json!({}))]},
        ]},
        {"name": "marketing-notifications", "contentGroups": [
            {"contentItems": [item("a", "externalLinks", json!({"callToAction": "Look"}))]},
            {"contentItems": [item("b", "shopLinks", json!({})), 4]},
            {"contentItems": [item("a", "externalLinks", json!({}))]},
        ]},
    ]});
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path());
    assert_eq!(cached_whats_new(&cache), None);
    let transport = MemoryTransport::new().with(WHATS_NEW, body.to_string());
    let cards = whats_new(&cache, &transport).unwrap();
    assert_eq!(ids(&cards), ["a", "b"]);
    assert_eq!(cards[0].card.action.as_ref().unwrap().label, "Look");
    assert_eq!(cards[0].game.as_deref(), Some("Saga & Co"));
    assert_eq!(cached_whats_new(&cache), Some(cards));
    // A bad answer does not replace it.
    let broken = MemoryTransport::new().with(WHATS_NEW, "{}");
    assert!(whats_new(&cache, &broken).is_err());
    assert!(cached_whats_new(&cache).is_some());
}

#[test]
fn offers_have_prices_and_working_addresses() {
    let cards = parse_offers(offers().to_string().as_bytes()).unwrap();
    assert_eq!(ids(&cards), ["o1"]);
    let action = cards[0].card.action.as_ref().unwrap();
    assert_eq!(action.label, "$1.99");
    let url = "https://us.shop.example/en-us/product/a?p=1&autoRegion=true";
    assert_eq!(action.target, Target::Url(url.to_owned()));
    assert!(parse_offers(b"{}").is_none());
    assert!(parse_offers(b"<html>").is_none());
}

#[test]
fn addresses_are_repaired_only_where_broken() {
    for (broken, repaired) in [
        ("https://a.example/en-ushttps://b.example/x?y=1?z=2", "https://b.example/x?y=1&z=2"),
        ("https://a.example/en-ushttps://b.example/x", "https://b.example/x"),
        ("https://a.example/x?to=https://b.example", "https://a.example/x?to=https://b.example"),
        ("https://a.example/", "https://a.example/"),
        ("", ""),
        ("?é?", "?é&"),
    ] {
        assert_eq!(repair_url(broken), repaired);
    }
}

#[test]
fn missing_offers_do_not_matter_and_both_parts_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path());
    assert_eq!(cached(&cache), None);

    let page_only = MemoryTransport::new().with(LAYOUT, layout().to_string());
    let home = fetch(&cache, &page_only).unwrap();
    assert!(home.recommended.is_empty());
    assert_eq!(cached(&cache), Some(home));

    let both = page_only.clone().with(offers_url(HOME), offers().to_string());
    let home = fetch(&cache, &both).unwrap();
    assert_eq!(home.recommended.len(), 1);
    assert_eq!(cached(&cache), Some(home.clone()));
    // Later the previous offers stand in.
    assert_eq!(fetch(&cache, &page_only).unwrap(), home);

    let offers_only = MemoryTransport::new().with(offers_url(HOME), offers().to_string());
    assert!(fetch(&cache, &offers_only).is_err());
    assert_eq!(cached(&cache), Some(home));
}
