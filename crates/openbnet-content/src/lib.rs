// SPDX-License-Identifier: GPL-3.0-or-later
//! Artwork and news for the game pages, fetched from the publisher's public
//! servers when they are needed and cached on disk. Nothing of it ships
//! with openbnet.
//!
//! All calls block; run them off the UI thread.

#![cfg_attr(test, recursion_limit = "256")]

mod alert;
mod cache;
mod catalog;
mod home;
mod image;
mod page;
mod product;
mod sale;
pub mod patch_notes;
mod web;

use std::path::Path;
use std::sync::Arc;

use cache::Cache;
pub use catalog::{Catalog, Period, Promotion};
pub use product::Product;

use openbnet_core::ribbit::Region;
use openbnet_core::transport::{HttpTransport, Transport};

/// The content-api addresses a game's page is built from: the news-page
/// layout and the shop recommendations shown beside it, as `(page, offers)`.
/// `None` when `content_id` is not a valid one.
///
/// These are what [`Content::page`] fetches, anonymously. The addresses are
/// exposed so the signed-in and anonymous responses can be compared, to find
/// out whether a user's token makes the service answer with their own,
/// account-specific version of the page.
pub fn api_urls(content_id: &str) -> Option<(String, String)> {
    page::is_content_id(content_id)
        .then(|| (page::page_url(content_id), home::offers_url(content_id)))
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] openbnet_core::Error),
    #[error("unexpected {what}: {detail}")]
    Format { what: &'static str, detail: String },
    #[error("refused address {0}")]
    Refused(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Xbox Game Pass's logo, as Battle.net's pages and the official client
/// show it: one colour, `currentColor`, 189 by 32.
pub const GAME_PASS_LOGO: &str = "https://baseui.akamaized.net/icons/xbox-gamepass-logo.svg";

/// An image that can be fetched with [`Content::image`]. Compares and
/// hashes by identity, so it can key a map of loaded images.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImageRef {
    /// A catalog file, by MD5 (lowercase hex). Its content never changes.
    Catalog { hash: String, name: String },
    /// An image on one of the publisher's web hosts.
    Web { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Image {
    Svg(Vec<u8>),
    /// PNG, JPEG or WebP, still encoded.
    Raster(Vec<u8>),
}

/// How one product (version of a game) is presented.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Presentation {
    /// `PTR (Midnight 12.1.7)`, `Mists of Pandaria Classic`…
    pub name: Option<String>,
    /// What the version menu calls it, when that is not `name`: `Hellfire`
    /// for Diablo's expansion, which goes by `Diablo` elsewhere.
    pub menu_name: Option<String>,
    /// Icon for the game's tab (that of the product's home tab).
    pub icon: Option<ImageRef>,
    pub logo: Option<ImageRef>,
    pub background: Option<ImageRef>,
    /// What to pass to [`Content::page`].
    pub content_id: Option<String>,
    /// What to pass to [`Content::alert`].
    pub alert: Option<String>,
    /// Buttons above the page: Shop, Forums, Patch Notes, Support…, in the
    /// order to show them.
    pub links: Vec<Link>,
    /// Other art for accounts with an expansion, the best one first.
    pub editions: Vec<Edition>,
    /// What those without the game get to see.
    pub starter: Starter,
}

/// How a game presents itself to those who do not have it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Starter {
    /// The name of the game's page in the shop, which shows in the place of
    /// the news.
    pub product: Option<String>,
    /// That page, made for showing inside a client. Always `https:`.
    pub url: Option<String>,
    /// What shows in the place of the Play button, in that order.
    pub items: Vec<StarterItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterItem {
    pub label: String,
    pub action: StarterAction,
    /// Shown as words to click rather than as a button.
    pub is_link: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StarterAction {
    Install,
    /// Always `https:`.
    Open(String),
    /// Show another game, by its ID in the catalog.
    Show(String),
}

/// How a game looks to those who have one of its expansions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edition {
    /// The catalog's ID, such as `FenX2`.
    pub id: String,
    pub logo: Option<ImageRef>,
    pub background: Option<ImageRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// `shop`, `forums`, `patch_notes`, `support`…
    pub id: String,
    pub label: String,
    /// Always `https:`.
    pub url: String,
    pub icon: Option<ImageRef>,
    /// Opens outside of the official client.
    pub external: bool,
    /// Offers something to buy, to accounts that do not have it.
    pub offer: bool,
    /// Shown in place of a page; `url` is empty then.
    pub code: Option<Code>,
}

/// A picture to scan with a phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub image: ImageRef,
    /// What it is for.
    pub text: String,
}

/// A game as the library lists it, with all its versions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Game {
    /// The catalog's ID, `WoWF`, `Fen`…
    pub id: String,
    pub name: String,
    pub genre: Option<String>,
    /// Version-service codes of the versions players can have, the default
    /// one first. Empty for a game that is not out yet.
    pub products: Vec<String>,
    pub icon: Option<ImageRef>,
    /// Portrait cover.
    pub key_art: Option<ImageRef>,
    /// What to pass to [`Content::page`].
    pub content_id: Option<String>,
    /// Always `https:`.
    pub shop_url: Option<String>,
    /// Free, or with a free trial.
    pub free_to_start: bool,
    /// Playable on handheld computers.
    pub handheld: bool,
    pub mobile: bool,
    pub macos: bool,
    /// Included with Xbox Game Pass: the catalog gives it that badge.
    pub game_pass: bool,
    /// Marked as new in the list of games.
    pub is_new: bool,
    /// What those without the game get to see.
    pub starter: Starter,
}

/// The home page, as shown to someone who is not signed in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Home {
    /// Slides of the big banner. The tile below it that selects a slide is
    /// labelled with the card's `category`.
    pub heroes: Vec<HomeCard>,
    /// Offers of the shop. The label of the action may be a price.
    pub recommended: Vec<HomeCard>,
    /// Items of the current sale, for "Recommended on Sale"; not filled
    /// here but by [`Content::sale_offers`]. The label of the action is the
    /// sale price and how much is off.
    pub on_sale: Vec<HomeCard>,
    /// What follows, with headings, in the order to show it.
    pub sections: Vec<(String, Vec<HomeCard>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeCard {
    pub card: Card,
    /// Name of the game it is about, to show above the title.
    pub game: Option<String>,
    pub icon: Option<ImageRef>,
}

/// A game page: the rotating banner and what is below it, from top to
/// bottom.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// The features of a game with a CD key, under their headings: see
    /// [`Content::shop_product`].
    pub features: Vec<(String, Vec<Card>)>,
    pub banners: Vec<Card>,
    pub featured: Vec<Card>,
    /// Rows of videos, with their headings.
    pub videos: Vec<(String, Vec<Card>)>,
    /// Offers of the shop, as in [`Home::recommended`].
    pub recommended: Vec<HomeCard>,
    pub news: Feed,
}

/// News articles, the latest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    pub cards: Vec<Card>,
    /// What to pass to [`Content::more_news`] for those that follow.
    pub next: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub summary: String,
    /// `Limited-Time Event`, `Video`…
    pub category: Option<String>,
    /// For a banner the wide, text-free image when there is one.
    pub image: Option<ImageRef>,
    /// Logo drawn over a banner.
    pub logo: Option<ImageRef>,
    /// Length of a video, as `2:39` or `1:07:54`.
    pub duration: Option<String>,
    /// How often a video has been watched.
    pub views: Option<u64>,
    /// In seconds since the Unix epoch.
    pub published: Option<u64>,
    /// What clicking the card does; also the first button of a banner.
    pub action: Option<CardAction>,
    /// Further banner buttons.
    pub more: Vec<CardAction>,
    /// A video, which a banner shows beside its text rather than under it.
    pub video: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardAction {
    pub label: String,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Open in the user's browser. Always `https:`.
    Url(String),
    /// Show the page of this product (version-service code).
    Play { product: Option<String> },
}

#[derive(Clone)]
pub struct Content {
    cache: Cache,
    transport: Arc<dyn Transport>,
}

impl Content {
    /// Caches under `cache_dir`, which is created when first needed.
    pub fn new(cache_dir: &Path) -> Content {
        Content::with_transport(cache_dir, Arc::new(HttpTransport::new()))
    }

    pub fn with_transport(cache_dir: &Path, transport: Arc<dyn Transport>) -> Content {
        Content {
            cache: Cache::new(cache_dir),
            transport,
        }
    }

    /// The last catalog fetched, without touching the network.
    pub fn cached_catalog(&self) -> Option<Catalog> {
        catalog::cached(&self.cache)
    }

    /// Downloads whatever changed since the last time. `region` selects the
    /// version service asked and the sites [`Presentation::links`] lead to.
    pub fn catalog(&self, region: Region) -> Result<Catalog, Error> {
        // First, so that old files go even when nothing can be fetched.
        self.cache.prune();
        catalog::fetch(&self.cache, &self.transport, region)
    }

    /// The last version of the page fetched, without touching the network.
    pub fn cached_page(&self, content_id: &str) -> Option<Page> {
        page::cached(&self.cache, content_id)
    }

    pub fn page(&self, content_id: &str) -> Result<Page, Error> {
        page::fetch(&self.cache, &self.transport, content_id)
    }

    /// The page of a game with a CD key, which the content service has none
    /// for, from the shop's page of the product named `slug`.
    pub fn shop_product(&self, slug: &str, region: Region) -> Result<Product, Error> {
        product::fetch(&self.cache, &self.transport, slug, region)
    }

    /// The last version of that fetched, without touching the network.
    pub fn cached_shop_product(&self, slug: &str, region: Region) -> Option<Product> {
        product::cached(&self.cache, slug, region)
    }

    /// The news that follow those of a page; `next` is from [`Feed::next`].
    pub fn more_news(&self, content_id: &str, next: u64) -> Result<Feed, Error> {
        page::more_news(&self.transport, content_id, next)
    }

    /// What the publisher says is wrong with a game right now, if anything.
    pub fn alert(&self, address: &str) -> Result<Option<String>, Error> {
        alert::fetch(&self.transport, address)
    }

    /// The last version of the home page fetched, without touching the
    /// network.
    pub fn cached_home(&self) -> Option<Home> {
        home::cached(&self.cache)
    }

    pub fn home(&self) -> Result<Home, Error> {
        home::fetch(&self.cache, &self.transport)
    }

    /// The last announcements fetched, without touching the network.
    pub fn cached_whats_new(&self) -> Option<Vec<HomeCard>> {
        home::cached_whats_new(&self.cache)
    }

    /// The items of the sale whose shop page is `url`, for "Recommended on
    /// Sale". See [`sale`] for why not the official client's own.
    pub fn sale_offers(&self, url: &str) -> Vec<HomeCard> {
        sale::offers(&self.cache, &self.transport, url)
    }

    /// Those found last time, without touching the network.
    pub fn cached_sale_offers(&self) -> Vec<HomeCard> {
        sale::cached(&self.cache)
    }

    /// The publisher's current announcements, the most important one first.
    pub fn whats_new(&self) -> Result<Vec<HomeCard>, Error> {
        home::whats_new(&self.cache, &self.transport)
    }

    /// From the cache when possible.
    pub fn image(&self, image: &ImageRef) -> Result<Image, Error> {
        image::load(&self.cache, &self.transport, image)
    }
}
