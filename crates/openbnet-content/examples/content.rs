// SPDX-License-Identifier: GPL-3.0-or-later
//! Shows what the publisher's servers currently offer for the game pages.
//!
//!     content [--cache DIR] catalog [PRODUCT...]
//!     content [--cache DIR] games
//!     content [--cache DIR] home
//!     content [--cache DIR] page CONTENT_ID
//!     content [--cache DIR] images PRODUCT|games|home

use std::error::Error;
use std::path::PathBuf;

use openbnet_content::{
    Card, CardAction, Content, Game, Home, HomeCard, Image, ImageRef, Target,
};
use openbnet_core::catalog::TITLES;
use openbnet_core::ribbit::Region;

/// Codes worth checking besides those of the launcher's own list.
const MORE_PRODUCTS: &[&str] = &[
    "wowxptr",
    "wow_classic_ptr",
    "wow_classic_era_ptr",
    "wow_anniversary",
    "wow_classic_beta",
    "wowf",
    "d3t",
];

fn main() -> Result<(), Box<dyn Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut cache = std::env::temp_dir().join("openbnet-content-example");
    if args.first().is_some_and(|arg| arg == "--cache") {
        cache = PathBuf::from(args.get(1).ok_or("--cache needs a directory")?);
        args.drain(..2);
    }
    let content = Content::new(&cache);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["catalog", ref products @ ..] => catalog(&content, products),
        ["games"] => games(&content),
        ["home"] => home(&content),
        ["page", id] => page(&content, id),
        ["images", "games"] => {
            let games = content.catalog(Region::Us)?.games();
            let art = games.into_iter().flat_map(|game| {
                [("game icon", game.icon), ("key art", game.key_art)]
            });
            show_images(&content, art.collect())
        }
        ["images", "home"] => show_images(&content, home_images(content.home()?)),
        ["images", product] => images(&content, product),
        _ => {
            let commands = "catalog | games | home | page ID | images PRODUCT|games|home";
            Err(format!("usage: content [--cache DIR] {commands}").into())
        }
    }
}

fn catalog(content: &Content, products: &[&str]) -> Result<(), Box<dyn Error>> {
    let catalog = content.catalog(Region::Us)?;
    let mut products = products.to_vec();
    if products.is_empty() {
        let variants = TITLES.iter().flat_map(|title| title.variants);
        let listed = variants.map(|variant| variant.product);
        for product in listed.chain(MORE_PRODUCTS.iter().copied()) {
            if !products.contains(&product) {
                products.push(product);
            }
        }
    }
    for product in products {
        let Some(found) = catalog.product(product) else {
            println!("{product}: not in the catalog\n");
            continue;
        };
        println!("{product}: {}", found.name.as_deref().unwrap_or("(no name)"));
        println!("  icon        {}", describe(found.icon.as_ref()));
        println!("  logo        {}", describe(found.logo.as_ref()));
        println!("  background  {}", describe(found.background.as_ref()));
        println!("  content_id  {}", found.content_id.as_deref().unwrap_or("-"));
        for link in &found.links {
            println!("  {:<11} {} <{}>", link.id, link.label, link.url);
        }
        println!();
    }
    Ok(())
}

fn page(content: &Content, id: &str) -> Result<(), Box<dyn Error>> {
    let page = content.page(id)?;
    for (heading, cards) in [("banner", &page.banners), ("card", &page.featured)] {
        for card in cards {
            print_card(heading, card);
        }
    }
    println!("{} banners, {} cards", page.banners.len(), page.featured.len());
    Ok(())
}

fn games(content: &Content) -> Result<(), Box<dyn Error>> {
    let games = content.catalog(Region::Us)?.games();
    for game in &games {
        println!("{} {}: {}", game.id, game.name, game.genre.as_deref().unwrap_or("-"));
        println!("  products {:?}, page {:?}", game.products, game.content_id);
        println!("  icon {}", describe(game.icon.as_ref()));
        println!("  key art {}", describe(game.key_art.as_ref()));
        println!("  shop {}", game.shop_url.as_deref().unwrap_or("-"));
        let (free, handheld) = (game.free_to_start, game.handheld);
        let (mobile, macos) = (game.mobile, game.macos);
        println!("  free {free}, handheld {handheld}, mobile {mobile}, macOS {macos}\n");
    }
    let count = |is: fn(&Game) -> bool| games.iter().filter(|game| is(game)).count();
    println!(
        "{} games: {} free to start, {} handheld, {} mobile, {} macOS",
        games.len(),
        count(|game| game.free_to_start),
        count(|game| game.handheld),
        count(|game| game.mobile),
        count(|game| game.macos)
    );
    Ok(())
}

fn home(content: &Content) -> Result<(), Box<dyn Error>> {
    let home = content.home()?;
    let mut parts = vec![
        ("Heroes".to_owned(), home.heroes),
        ("Recommended".to_owned(), home.recommended),
    ];
    parts.extend(home.sections);
    for (heading, cards) in &parts {
        println!("==== {heading}: {}\n", cards.len());
        for HomeCard { card, game, icon } in cards {
            println!("({}, {})", game.as_deref().unwrap_or("-"), describe(icon.as_ref()));
            print_card("card", card);
        }
    }
    Ok(())
}

fn print_card(heading: &str, card: &Card) {
    println!("{heading} {}: {}", card.id, card.title);
    println!("  {}", card.summary);
    let category = card.category.as_deref().unwrap_or("-");
    println!("  category {category}, duration {}", card.duration.as_deref().unwrap_or("-"));
    println!("  image {}", describe(card.image.as_ref()));
    if card.logo.is_some() {
        println!("  logo  {}", describe(card.logo.as_ref()));
    }
    for CardAction { label, target } in card.action.iter().chain(&card.more) {
        match target {
            Target::Url(url) => println!("  [{label}] {url}"),
            Target::Play { product } => println!("  [{label}] plays {product:?}"),
        }
    }
    println!();
}

fn images(content: &Content, product: &str) -> Result<(), Box<dyn Error>> {
    let catalog = match content.cached_catalog() {
        Some(catalog) => catalog,
        None => content.catalog(Region::Us)?,
    };
    let found = catalog.product(product).ok_or("not in the catalog")?;
    let art = [
        ("icon", found.icon),
        ("logo", found.logo),
        ("background", found.background),
    ];
    let mut wanted: Vec<(&str, Option<ImageRef>)> = art.into();
    if let Some(id) = &found.content_id {
        let page = content.page(id)?;
        for card in page.banners {
            wanted.push(("banner", card.image));
            if card.logo.is_some() {
                wanted.push(("banner logo", card.logo));
            }
        }
        for card in page.featured {
            wanted.push(("card", card.image));
        }
    }
    show_images(content, wanted)
}

fn home_images(home: Home) -> Vec<(&'static str, Option<ImageRef>)> {
    let sections = home.sections.into_iter().map(|(_, cards)| ("section", cards));
    let parts = [("hero", home.heroes), ("offer", home.recommended)];
    let mut wanted = Vec::new();
    for (role, cards) in parts.into_iter().chain(sections) {
        for HomeCard { card, icon, .. } in cards {
            wanted.push((role, card.image));
            wanted.push(("card icon", icon));
            if card.logo.is_some() {
                wanted.push(("logo", card.logo));
            }
        }
    }
    wanted
}

fn show_images(
    content: &Content,
    wanted: Vec<(&str, Option<ImageRef>)>,
) -> Result<(), Box<dyn Error>> {
    for (role, image) in wanted {
        let Some(image) = image else {
            println!("{role:<12} none");
            continue;
        };
        let kind = match content.image(&image) {
            Ok(Image::Svg(bytes)) => format!("SVG, {} bytes", bytes.len()),
            Ok(Image::Raster(bytes)) => format!("{}, {} bytes", raster(&bytes), bytes.len()),
            Err(error) => format!("FAILED: {error}"),
        };
        println!("{role:<12} {kind}  {}", describe(Some(&image)));
    }
    Ok(())
}

fn describe(image: Option<&ImageRef>) -> &str {
    match image {
        Some(ImageRef::Catalog { name, .. }) => name,
        Some(ImageRef::Web { url }) => url,
        None => "-",
    }
}

/// Format and dimensions, as far as they are easy to find.
fn raster(bytes: &[u8]) -> String {
    let byte = |at: usize| bytes.get(at).map_or(0, |b| u32::from(*b));
    let big = |at: usize| byte(at) << 8 | byte(at + 1);
    let little = |at: usize| byte(at) | byte(at + 1) << 8;
    if bytes.starts_with(b"\x89PNG") {
        return format!("PNG {}x{}", big(18), big(22));
    }
    if bytes.starts_with(b"RIFF") {
        return match bytes.get(12..16) {
            Some(b"VP8 ") => format!("WebP {}x{}", little(26) & 0x3fff, little(28) & 0x3fff),
            Some(b"VP8L") => {
                let bits = little(21) | little(23) << 16;
                format!("WebP {}x{}", (bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1)
            }
            _ => format!("WebP {}x{}", little(24) + 1, little(27) + 1),
        };
    }
    let mut at = 2;
    while at + 9 < bytes.len() {
        let marker = byte(at + 1);
        if matches!(marker, 0xc0..=0xc3) {
            return format!("JPEG {}x{}", big(at + 7), big(at + 5));
        }
        at += 2 + big(at + 2) as usize;
    }
    "JPEG".to_owned()
}
