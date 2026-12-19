// SPDX-License-Identifier: GPL-3.0-or-later
//! The news in these fixtures is made up.

use openbnet_core::transport::MemoryTransport;
use serde_json::json;

use super::*;

const HOST: &str = "https://blz-contentstack-images.akamaized.net";

fn parse_value(layout: &Value, day: u64) -> Page {
    parse(layout.to_string().as_bytes(), day).unwrap()
}

fn picture(url: &str, width: u32) -> Value {
    json!({"imageUrl": url, "url": url, "fileType": "image/png", "width": width})
}

fn item(id: &str, kind: &str, properties: Value) -> Value {
    json!({"contentId": id, "contentType": kind, "properties": properties})
}

fn section(name: &str, items: Vec<Value>) -> Value {
    let groups: Vec<Value> = items
        .into_iter()
        .map(|item| json!({"contentItems": [item]}))
        .collect();
    json!({"name": name, "contentGroups": groups})
}

fn web_url(image: &Option<ImageRef>) -> &str {
    match image {
        Some(ImageRef::Web { url }) => url,
        _ => "",
    }
}

#[test]
fn banners_and_cards() {
    let wide = format!("{HOST}/wide.png");
    let card = format!("{HOST}/card.png");
    let play = json!({"tactProductCode": "sg"});
    let layout = json!({"sections": [
        section("carousel", vec![item("a", "playScreenLinks", json!({
            "title": "Chapter &amp; verse", "summary": "", "subHeadline": " Out\nnow ",
            "category": "", "callToAction": "", "cxpProduct": play,
            "staticAsset": picture(&card, 1920),
            "fullWidthStaticAsset": picture(&card, 1600),
            "fullWidthStaticTextlessAsset": picture(&wide, 1600),
            "logo": picture(&format!("{HOST}/logo.png"), 6000),
            "cardActions": [
                {"type": "blogs", "callToAction": "Read on", "newsUrl": "https://news.example/1"},
                {"type": "blogs", "callToAction": "Broken"},
                {"type": "playScreenLinks", "cxpProduct": play},
            ],
        }))]),
        section("banner", vec![item("b", "shopLinks", json!({
            "title": "Sale", "url": "https://shop.example/x", "callToAction": "Buy Now",
            "fullWidthStaticTextlessAsset": picture("https://elsewhere.example/a.png", 1600),
            "staticAsset": picture(&card, 1920),
        }))]),
        section("Featured", vec![
            item("c", "youTubeVideos", json!({
                "title": "Trailer", "category": "Video", "videoId": "aB3_-x",
                "duration": "PT2M39S", "staticAsset": {
                    "imageUrl": "//bnetcmsus-a.akamaihd.net/cms/c d.jpg",
                },
            })),
            item("c", "youTubeVideos", json!({"title": "Trailer again", "videoId": "x"})),
        ]),
        section("somethingElse", vec![item("d", "blogs", json!({"title": "Hidden"}))]),
    ]});
    let page = parse_value(&layout, 0);

    let [first, second] = &page.banners[..] else {
        panic!("{page:?}");
    };
    assert_eq!(first.title, "Chapter & verse");
    assert_eq!(first.summary, "Out now");
    assert_eq!(first.category, None);
    assert_eq!(web_url(&first.image), wide);
    assert_eq!(web_url(&first.logo), format!("{HOST}/logo.png?width=800&disable=upscale"));
    let play = CardAction {
        label: "Play Now".to_owned(),
        target: Target::Play {
            product: Some("sg".to_owned()),
        },
    };
    let read = CardAction {
        label: "Read on".to_owned(),
        target: Target::Url("https://news.example/1".to_owned()),
    };
    assert_eq!(first.action.as_ref(), Some(&play));
    assert_eq!(first.more, [read, play]);
    // An image elsewhere is passed over.
    assert_eq!(web_url(&second.image), format!("{card}?width=1600&disable=upscale"));

    let [video] = &page.featured[..] else {
        panic!("{page:?}");
    };
    assert_eq!(video.title, "Trailer");
    assert_eq!(video.duration.as_deref(), Some("2:39"));
    assert_eq!(web_url(&video.image), "https://bnetcmsus-a.akamaihd.net/cms/c%20d.jpg");
    let action = video.action.as_ref().unwrap();
    assert_eq!(action.label, "Watch Now");
    assert_eq!(action.target, Target::Url("https://www.youtube.com/watch?v=aB3_-x".to_owned()));
}

#[test]
fn unknown_kinds_need_an_address_and_one_bad_item_spoils_nothing() {
    let layout = json!({"sections": [1, {"name": "Featured", "contentGroups": [
        null,
        {"contentItems": 5},
        {"contentItems": [
            null,
            {"contentType": "blogs"},
            item("a", "blogs", json!({"title": 7})),
            item("b", "polls", json!({"title": "Poll"})),
            item("c", "polls", json!({"title": "Poll", "url": "javascript:x"})),
            item("d", "polls", json!({"title": "Poll", "url": "http://polls.example"})),
            item("e", "youTubeVideos", json!({"title": "V", "videoId": "a&b=c", "duration": 3})),
            item("f", "playScreenLinks", json!({
                "title": "P", "cxpProduct": {"tactProductCode": "../x"}, "cardActions": "?",
                "logo": [], "staticAsset": {"imageUrl": 4, "url": "file:///x"},
            })),
        ]},
    ]}]});
    let page = parse_value(&layout, 0);
    let ids: Vec<&str> = page.featured.iter().map(|card| card.id.as_str()).collect();
    assert_eq!(ids, ["d", "e", "f"]);
    let target = |index: usize| page.featured[index].action.as_ref().map(|a| a.target.clone());
    assert_eq!(target(0), Some(Target::Url("https://polls.example".to_owned())));
    assert_eq!(target(1), None);
    assert_eq!(target(2), Some(Target::Play { product: None }));
}

#[test]
fn rotating_slots_show_one_candidate_a_day() {
    let items: Vec<Value> = ["x", "y", "broken", "z"]
        .iter()
        .map(|id| match *id {
            "broken" => item(id, "shopLinks", json!({})),
            _ => item(id, "shopLinks", json!({"title": id, "url": "https://shop.example"})),
        })
        .collect();
    let layout = json!({"sections": [{"name": "Featured", "contentGroups": [
        {"type": "cross_promo_rotation", "contentItems": items},
        {"contentItems": [item("other", "blogs", json!({"title": "o"}))]},
    ]}]});
    let shown = |day| -> Vec<String> {
        let page = parse_value(&layout, day);
        page.featured.into_iter().map(|card| card.id).collect()
    };
    assert_eq!(shown(0), ["x", "other"]);
    assert_eq!(shown(1), ["y", "other"]);
    assert_eq!(shown(2), ["z", "other"]);
    assert_eq!(shown(3), ["x", "other"]);
}

#[test]
fn durations() {
    let show = |iso| duration(iso).unwrap_or_default();
    assert_eq!(show("PT2M39S"), "2:39");
    assert_eq!(show("PT1H7M54S"), "1:07:54");
    assert_eq!(show("PT45S"), "0:45");
    assert_eq!(show("PT2H"), "2:00:00");
    for bad in [
        "", "PT", "P0D", "PT0S", "PT5", "PTS", "PT5X", "PT99999999999S", "PT9999999H", "PTéS",
    ] {
        assert_eq!(duration(bad), None, "{bad}");
    }
}

#[test]
fn pages_are_kept_for_offline_use() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path());
    let body = json!({"sections": [section("Featured", vec![
        item("a", "blogs", json!({"title": "News", "newsUrl": "https://news.example"})),
    ])]});
    let online = MemoryTransport::new().with(page_url("saga"), body.to_string());
    assert_eq!(cached(&cache, "saga"), None);
    let page = fetch(&cache, &online, "saga").unwrap();
    assert_eq!(page.featured.len(), 1);
    assert_eq!(cached(&cache, "saga"), Some(page.clone()));

    // Neither a failure nor nonsense replaces it.
    assert!(fetch(&cache, &MemoryTransport::new(), "saga").is_err());
    for nonsense in ["<html>", "{}", "[]", "{\"sections\":3}"] {
        let transport = MemoryTransport::new().with(page_url("saga"), nonsense);
        assert!(fetch(&cache, &transport, "saga").is_err(), "{nonsense}");
    }
    assert_eq!(cached(&cache, "saga"), Some(page));
}

#[test]
fn content_ids_cannot_leave_their_place() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path());
    for bad in ["", "../x", "a/b", "a&b=c", "a.b", "é", &"x".repeat(200)] {
        let error = fetch(&cache, &MemoryTransport::new(), bad).unwrap_err();
        assert!(matches!(error, Error::Refused(_)), "{bad}: {error}");
        assert_eq!(cached(&cache, bad), None);
    }
}

#[test]
fn videos_news_and_offers() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path());
    let list = item("l", "cardLists", json!({"title": "Story Time", "items": [
        item("v", "youTubeVideos", json!({
            "title": "Example", "videoId": "x", "duration": "PT1M", "viewCount": 1234,
            "lastUpdated": "1970-01-02T00:00:00Z",
        })),
        item("v", "youTubeVideos", json!({"title": "Again", "videoId": "x"})),
        {"contentType": "youTubeVideos"},
    ]}));
    let empty = item("m", "cardLists", json!({"title": "Nothing", "items": []}));
    let news = |id: &str| item(id, "blogs", json!({
        "title": id, "summary": "Words", "newsUrl": "https://news.example",
    }));
    let pages = |offset: u64, more: bool| json!({
        "feedOffset": offset, "feedLimit": 12, "hasNextPage": more,
    });
    let layout = json!({
        "sections": [section("video-links", vec![list, empty])],
        "feed": {"contentItems": [news("n1"), news("n2")], "pagination": pages(0, true)},
    });
    let offers = json!({"contentItems": [item("o", "shopRecommendations", json!({
        "title": "Hat", "url": "https://shop.example", "shop": {"callToAction": "$1"},
    }))]});
    let more = json!({"contentItems": [news("n3")], "pagination": pages(12, false)});
    let online = MemoryTransport::new()
        .with(page_url("saga"), layout.to_string())
        .with(home::offers_url("saga"), offers.to_string())
        .with(news_url("saga", 12), more.to_string());

    let page = fetch(&cache, &online, "saga").unwrap();
    let [(heading, videos)] = &page.videos[..] else {
        panic!("{page:?}");
    };
    assert_eq!((heading.as_str(), videos.len()), ("Story Time", 1));
    assert_eq!((videos[0].views, videos[0].published), (Some(1234), Some(86_400)));
    assert_eq!(page.recommended.len(), 1);
    assert_eq!((page.news.cards.len(), page.news.next), (2, Some(12)));
    assert_eq!(cached(&cache, "saga"), Some(page));

    let rest = more_news(&online, "saga", 12).unwrap();
    assert_eq!((rest.cards[0].id.as_str(), rest.next), ("n3", None));
    assert!(more_news(&online, "saga", 24).is_err());
    assert!(more_news(&online, "../x", 12).is_err());
    let nonsense = MemoryTransport::new().with(news_url("saga", 12), "{}");
    assert!(more_news(&nonsense, "saga", 12).is_err());
}
