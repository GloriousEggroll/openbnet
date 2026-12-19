// SPDX-License-Identifier: GPL-3.0-or-later
//! The news pages of the games.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use openbnet_core::ribbit::is_valid_product;
use openbnet_core::transport::Transport;
use serde_json::Value;

use crate::cache::Cache;
use crate::{Card, CardAction, Error, Feed, ImageRef, Page, Target, home, image, web};

const TEMPLATE: &str =
    "https://api.blizzard.com/content-api/v4/layoutTemplates/blt387258f1fd825b72";
/// Articles asked for at a time. The service gives at most 25.
const NEWS: u64 = 12;
const PAGE_LIMIT: u64 = 8 * 1024 * 1024;

/// Widths images are asked for, enough for a high-density screen.
const BANNER_WIDTH: u32 = 1600;
pub(crate) const CARD_WIDTH: u32 = 960;
const LOGO_WIDTH: u32 = 800;

pub(crate) fn fetch(
    cache: &Cache,
    transport: &dyn Transport,
    content_id: &str,
) -> Result<Page, Error> {
    if !is_content_id(content_id) {
        return Err(Error::Refused(format!("page {content_id:?}")));
    }
    let (body, offers) = std::thread::scope(|scope| {
        let offers = scope.spawn(|| home::offers(cache, transport, content_id));
        (transport.get(&page_url(content_id), PAGE_LIMIT), offers.join())
    });
    let body = body?;
    let mut page = parse(&body, today())?;
    cache.store_page(content_id, &body);
    page.recommended = offers.unwrap_or_default();
    Ok(page)
}

pub(crate) fn more_news(
    transport: &dyn Transport,
    content_id: &str,
    next: u64,
) -> Result<Feed, Error> {
    if !is_content_id(content_id) {
        return Err(Error::Refused(format!("page {content_id:?}")));
    }
    let body = transport.get(&news_url(content_id, next), PAGE_LIMIT)?;
    let feed: Value = serde_json::from_slice(&body).map_err(|error| news_error(&error))?;
    if feed.get("contentItems").is_none_or(|items| !items.is_array()) {
        return Err(news_error(&"it has no items"));
    }
    Ok(parse_feed(&feed))
}

fn news_error(detail: &dyn std::fmt::Display) -> Error {
    Error::Format {
        what: "news",
        detail: detail.to_string(),
    }
}

pub(crate) fn cached(cache: &Cache, content_id: &str) -> Option<Page> {
    if !is_content_id(content_id) {
        return None;
    }
    let mut page = parse(&cache.page(content_id, PAGE_LIMIT)?, today()).ok()?;
    page.recommended = home::cached_offers(cache, content_id);
    Some(page)
}

/// Content IDs become parts of addresses and file names.
pub(crate) fn is_content_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) fn page_url(content_id: &str) -> String {
    format!(
        "{TEMPLATE}/layout?cxpProductId={content_id}\
         &sections%5B%5D=carousel%2Cbanner%2CFeatured%2Cvideo-links\
         &includeFeed=true&feedLimit={NEWS}"
    )
}

fn news_url(content_id: &str, offset: u64) -> String {
    format!("{TEMPLATE}/feed?cxpProductId={content_id}&feedLimit={NEWS}&feedOffset={offset}")
}

/// Days since 1970, which is what rotating slots go by.
pub(crate) fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() / (24 * 60 * 60))
}

fn parse(body: &[u8], day: u64) -> Result<Page, Error> {
    let layout: Value = serde_json::from_slice(body).map_err(|error| Error::Format {
        what: "game page",
        detail: error.to_string(),
    })?;

    let mut page = Page::default();
    for section in sections(&layout)? {
        let (cards, is_banner) = match string(section, "name") {
            Some("carousel" | "banner") => (&mut page.banners, true),
            Some("Featured") => (&mut page.featured, false),
            Some("video-links") => {
                page.videos.extend(video_rows(section));
                continue;
            }
            _ => continue,
        };
        for group in array(section, "contentGroups") {
            cards.extend(cards_of_group(group, day, |item| card(item, is_banner)));
        }
    }
    for cards in [&mut page.banners, &mut page.featured] {
        unique(cards);
    }
    page.news = layout.get("feed").map(parse_feed).unwrap_or_default();
    Ok(page)
}

/// The lists of videos in a section, as far as they have any.
fn video_rows(section: &Value) -> Vec<(String, Vec<Card>)> {
    array(section, "contentGroups")
        .iter()
        .flat_map(|group| array(group, "contentItems"))
        .filter(|item| home::is_list(item))
        .filter_map(|list| {
            let properties = list.get("properties")?;
            let heading = text(properties, "title").unwrap_or_else(|| "Videos".to_owned());
            let mut cards = cards(array(properties, "items"));
            unique(&mut cards);
            (!cards.is_empty()).then_some((heading, cards))
        })
        .collect()
}

fn parse_feed(feed: &Value) -> Feed {
    let mut cards = cards(array(feed, "contentItems"));
    unique(&mut cards);
    let next = feed.get("pagination").and_then(|pagination| {
        let number = |key| pagination.get(key).and_then(Value::as_u64);
        let more = pagination.get("hasNextPage").and_then(Value::as_bool)?;
        let limit = number("feedLimit").filter(|limit| *limit > 0)?;
        number("feedOffset")?.checked_add(limit).filter(|_| more)
    });
    Feed { cards, next }
}

fn cards(items: &[Value]) -> Vec<Card> {
    items.iter().filter_map(|item| card(item, false)).collect()
}

fn unique(cards: &mut Vec<Card>) {
    let mut seen = HashSet::new();
    cards.retain(|card| card.id.is_empty() || seen.insert(card.id.clone()));
}

pub(crate) fn sections(layout: &Value) -> Result<&[Value], Error> {
    let sections = layout.get("sections").and_then(Value::as_array);
    sections.map(Vec::as_slice).ok_or_else(|| Error::Format {
        what: "page",
        detail: "it has no sections".to_owned(),
    })
}

/// What to show of a group of items, after making cards of them.
pub(crate) fn cards_of_group<T>(
    group: &Value,
    day: u64,
    make: impl Fn(&Value) -> Option<T>,
) -> Vec<T> {
    let mut cards: Vec<T> = array(group, "contentItems").iter().filter_map(make).collect();
    // Such a group is one slot with several candidates, up to seven
    // advertisements. They take turns, a day each.
    if string(group, "type") == Some("cross_promo_rotation") && cards.len() > 1 {
        let turn = day % cards.len() as u64;
        cards = vec![cards.swap_remove(turn as usize)];
    }
    cards
}

pub(crate) fn card(item: &Value, is_banner: bool) -> Option<Card> {
    let kind = string(item, "contentType").unwrap_or_default();
    let properties = item.get("properties")?;
    let title = text(properties, "title")?;
    let action = action(kind, properties);
    let is_known = matches!(
        kind,
        "blogs" | "shopLinks" | "externalLinks" | "youTubeVideos" | "playScreenLinks"
    );
    if action.is_none() && !is_known {
        return None;
    }

    let video = kind == "youTubeVideos";
    let (assets, width): (&[&str], u32) = if is_banner && video {
        // Beside the text, with the title drawn on the picture.
        (&["staticAsset", "staticTextlessAsset"], BANNER_WIDTH)
    } else if is_banner {
        (
            &[
                "fullWidthStaticTextlessAsset",
                "fullWidthStaticAsset",
                "staticTextlessAsset",
                "staticAsset",
            ],
            BANNER_WIDTH,
        )
    } else {
        (&["staticAsset", "staticTextlessAsset"], CARD_WIDTH)
    };
    Some(Card {
        id: string(item, "contentId").unwrap_or_default().to_owned(),
        title,
        summary: text(properties, "summary")
            .or_else(|| text(properties, "subHeadline"))
            .unwrap_or_default(),
        category: text(properties, "category"),
        image: assets.iter().find_map(|key| asset(properties, key, Some(width))),
        logo: asset(properties, "logo", Some(LOGO_WIDTH)),
        duration: string(properties, "duration").and_then(duration),
        views: properties.get("viewCount").and_then(Value::as_u64),
        published: string(properties, "lastUpdated").and_then(web::timestamp),
        action,
        more: array(properties, "cardActions")
            .iter()
            .filter_map(|extra| action_of_card(extra))
            .collect(),
        video,
    })
}

fn action_of_card(extra: &Value) -> Option<CardAction> {
    action(string(extra, "type").unwrap_or_default(), extra)
}

/// What an item of type `kind`, or an extra button, does.
fn action(kind: &str, properties: &Value) -> Option<CardAction> {
    let address = || {
        ["newsUrl", "url"]
            .iter()
            .find_map(|key| web::https_url(string(properties, key)?))
            .map(Target::Url)
    };
    let (target, label) = match kind {
        "playScreenLinks" => {
            let product = properties
                .get("cxpProduct")
                .and_then(|product| string(product, "tactProductCode"))
                .filter(|code| is_valid_product(code))
                .map(str::to_owned);
            (Target::Play { product }, "Play Now")
        }
        "youTubeVideos" => (video(properties).or_else(address)?, "Watch Now"),
        "shopLinks" => (address()?, "Shop Now"),
        _ => (address().or_else(|| video(properties))?, "Learn More"),
    };
    Some(CardAction {
        label: text(properties, "callToAction").unwrap_or_else(|| label.to_owned()),
        target,
    })
}

fn video(properties: &Value) -> Option<Target> {
    let id = string(properties, "videoId")?;
    let is_valid = id.len() <= 32
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    is_valid.then(|| Target::Url(format!("https://www.youtube.com/watch?v={id}")))
}

/// The image `key`, unless it is a video or on a host that is not allowed,
/// scaled down to `width` if that is given and the image may be wider.
pub(crate) fn asset(properties: &Value, key: &str, width: Option<u32>) -> Option<ImageRef> {
    let asset = properties.get(key)?;
    let kind = string(asset, "fileType").or_else(|| string(asset, "imageFileType"));
    if kind.is_some_and(|kind| !kind.starts_with("image/")) {
        return None;
    }
    let url = ["imageUrl", "url"]
        .iter()
        .filter_map(|key| web::https_url(string(asset, key)?))
        .find(|url| image::is_allowed(url))?;
    // Scaling also recompresses, so leave alone what is small enough.
    let original = asset.get("width").and_then(Value::as_u64);
    let width = width.filter(|width| original.is_none_or(|original| original > u64::from(*width)));
    Some(ImageRef::Web {
        url: match width {
            Some(width) => image::scaled(url, width),
            None => url,
        },
    })
}

/// `PT1H7M54S` as `1:07:54`. Durations with days or fractions do not occur.
fn duration(iso: &str) -> Option<String> {
    let mut rest = iso.strip_prefix("PT")?;
    let mut total: u32 = 0;
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let number: u32 = rest[..digits].parse().ok()?;
        let seconds = match rest.as_bytes().get(digits)? {
            b'H' => 3600,
            b'M' => 60,
            b'S' => 1,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(seconds)?)?;
        rest = &rest[digits + 1..];
    }
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if total == 0 {
        // Live streams have no length.
        None
    } else if hours == 0 {
        Some(format!("{minutes}:{seconds:02}"))
    } else {
        Some(format!("{hours}:{minutes:02}:{seconds:02}"))
    }
}

pub(crate) fn string<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str().filter(|text| !text.is_empty())
}

pub(crate) fn text(object: &Value, key: &str) -> Option<String> {
    Some(web::clean_text(string(object, key)?)).filter(|text| !text.is_empty())
}

pub(crate) fn array<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    object.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
