// SPDX-License-Identifier: GPL-3.0-or-later
//! The game pages of the games with a CD key, which the publisher's content
//! service has none for: made from the public page of the product in the
//! shop, the same for everyone. It has the game's art, the features with
//! their pictures, and the icon of the game in the shop's list of games.

use openbnet_core::ribbit::Region;
use openbnet_core::transport::Transport;
use serde_json::{Value, json};

use crate::cache::Cache;
use crate::page::{array, asset, string, text};
use crate::{Card, Error, ImageRef, Page, alert, image, sale, web};

/// The page is large: its data comes with all of the page.
const LIMIT: u64 = 32 * 1024 * 1024;
/// The picture beside a feature is 370 pixels wide.
const FEATURE_WIDTH: u32 = 740;

/// What the shop's page of a product has for a game page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Product {
    /// The shop's page itself. Always `https:`.
    pub url: String,
    /// The large picture of the product, upright.
    pub art: Option<ImageRef>,
    /// The game's icon, where the shop's list of games has one by the
    /// product's name.
    pub icon: Option<ImageRef>,
    /// The features, under the headings of their sections.
    pub page: Page,
}

fn url(slug: &str, region: Region) -> String {
    let language = openbnet_core::locale::current().dashed;
    format!("https://{}.shop.battle.net/{language}/product/{slug}", region.code())
}

fn is_slug(slug: &str) -> bool {
    !slug.is_empty() && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Cache name: what was found, not the page.
fn file(slug: &str) -> String {
    format!("shop.{slug}")
}

pub(crate) fn fetch(
    cache: &Cache,
    transport: &dyn Transport,
    slug: &str,
    region: Region,
) -> Result<Product, Error> {
    if !is_slug(slug) {
        return Err(Error::Refused(slug.to_owned()));
    }
    let url = url(slug, region);
    let page = transport.get_page(&url, LIMIT)?;
    let found = found(&page, slug);
    let product = product(&found, url);
    if product.art.is_none() && product.page.features.is_empty() {
        let detail = format!("no art or features on the shop's page of {slug}");
        return Err(Error::Format { what: "shop page", detail });
    }
    cache.store_page(&file(slug), found.to_string().as_bytes());
    Ok(product)
}

/// The last version fetched, without touching the network.
pub(crate) fn cached(cache: &Cache, slug: &str, region: Region) -> Option<Product> {
    let kept = cache.page(&file(slug), LIMIT).filter(|_| is_slug(slug))?;
    let found: Value = serde_json::from_slice(&kept).ok()?;
    Some(product(&found, url(slug, region)))
}

/// The parts of the page that are used, as the page has them.
fn found(page: &[u8], slug: &str) -> Value {
    let data = sale::data(page);
    let objects = |start: &str| -> Vec<Value> {
        let mut found = Vec::new();
        let mut rest = data.as_str();
        while let Some(at) = rest.find(start) {
            rest = &rest[at..];
            let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            match stream.next() {
                Some(Ok(object)) => {
                    rest = &rest[stream.byte_offset()..];
                    found.push(object);
                }
                _ => rest = &rest[1..],
            }
        }
        found
    };
    let sections: Vec<Value> = objects("{\"featureSection\":")
        .into_iter()
        .filter_map(|object| object.get("featureSection").cloned())
        .collect();
    // The first picture of the product's gallery.
    let art = objects("{\"imageAsset\":")
        .into_iter()
        .find_map(|media| media.get("imageAsset").filter(|asset| asset.is_object()).cloned());
    // The icon is only in the page itself, in the menu of games.
    let page = String::from_utf8_lossy(page);
    let end = format!("/{slug}.svg");
    let icon = page.split(['"', '\'', ' ', '(', ')']).find(|word| {
        word.ends_with(&end) && image::is_allowed(word)
    });
    json!({"art": art, "icon": icon, "sections": sections})
}

fn product(found: &Value, url: String) -> Product {
    let sections = array(found, "sections");
    let features = sections
        .iter()
        .filter_map(|section| {
            let cards: Vec<Card> = array(section, "features").iter().filter_map(feature).collect();
            (!cards.is_empty()).then(|| (text(section, "title").unwrap_or_default(), cards))
        })
        .collect();
    let icon = string(found, "icon")
        .filter(|url| image::is_allowed(url))
        .map(|url| ImageRef::Web { url: url.to_owned() });
    Product {
        url,
        art: asset(found, "art", None),
        icon,
        page: Page { features, ..Page::default() },
    }
}

fn feature(feature: &Value) -> Option<Card> {
    let title = text(feature, "name")?;
    let summary = string(feature, "description")
        .map(|html| web::clean_text(&alert::without_tags(html)))
        .unwrap_or_default();
    Some(Card {
        id: title.clone(),
        title,
        summary,
        image: asset(feature, "image", Some(FEATURE_WIDTH)),
        ..Card::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page as the shop sends it, with made-up texts.
    fn page() -> Vec<u8> {
        let host = "https://blz-contentstack-images.akamaized.net/v3/assets/x";
        let data = format!(
            r#"5:["$","div",null,{{"galleryItems":[{{"name":null,"media":[{{"imageAsset":{{"width":700,"height":850,"url":"{host}/a/art.png"}},"videoAsset":null}}]}}]}}]
6:["$","$L4f","Heading",{{"featureSection":{{"title":"A heading","summary":"","features":[{{"name":"Be a hero","description":"<p>Fight &amp; win.</p>\n","image":{{"width":370,"height":208,"url":"{host}/b/one.jpg"}}}},{{"name":"","description":"<p>none</p>"}}]}}}}]"#
        );
        let half = data.len() / 2;
        let piece = |text: &str| format!("<script>self.__next_f.push([1,{}])</script>", Value::from(text));
        let menu = format!(r#"<a><img src="{host}/c/game.svg"/><img src="https://example.com/game.svg"/></a>"#);
        format!("<html>{menu}{}{}</html>", piece(&data[..half]), piece(&data[half..])).into_bytes()
    }

    #[test]
    fn the_art_and_features_are_read_from_the_page() {
        let found = found(&page(), "game");
        let product = product(&found, "https://us.shop.battle.net/en-us/product/game".to_owned());
        let web = |path: &str| ImageRef::Web {
            url: format!("https://blz-contentstack-images.akamaized.net/v3/assets/x/{path}"),
        };
        assert_eq!(product.art, Some(web("a/art.png")));
        assert_eq!(product.icon, Some(web("c/game.svg")));
        let [(heading, cards)] = &product.page.features[..] else { panic!("{product:?}") };
        assert_eq!(heading, "A heading");
        // The one without a name is left out.
        assert_eq!(cards.len(), 1);
        assert_eq!((&*cards[0].title, &*cards[0].summary), ("Be a hero", "Fight & win."));
        assert!(cards[0].image.is_some());
    }

    #[test]
    #[ignore = "needs network"]
    fn the_real_pages_of_diablo_ii() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        let transport = openbnet_core::transport::HttpTransport::new();
        for slug in ["diablo-ii", "diablo-ii-lord-of-destruction"] {
            let product = fetch(&cache, &transport, slug, Region::Us).unwrap();
            eprintln!("{slug}: art {:?}, icon {:?}", product.art, product.icon);
            for (heading, cards) in &product.page.features {
                let names: Vec<_> = cards.iter().map(|card| &card.title).collect();
                eprintln!("  {heading}: {names:?}");
            }
            assert!(product.art.is_some() && !product.page.features.is_empty());
        }
    }

    #[test]
    fn what_was_found_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        let transport = openbnet_core::transport::MemoryTransport::new()
            .with(url("game", Region::Us), page())
            .with(url("other", Region::Us), "<html></html>");
        let fetched = fetch(&cache, &transport, "game", Region::Us).unwrap();
        assert_eq!(cached(&cache, "game", Region::Us), Some(fetched));
        assert!(fetch(&cache, &transport, "../game", Region::Us).is_err());
        // A page without them is no page of a product.
        assert!(fetch(&cache, &transport, "other", Region::Us).is_err());
        assert_eq!(cached(&cache, "other", Region::Us), None);
    }
}
