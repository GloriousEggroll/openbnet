// SPDX-License-Identifier: GPL-3.0-or-later
//! The publisher's product catalog: names, artwork and links of every game.
//!
//! It is published like a game build, as the product `catalogs`. The build
//! config names a root document, which lists *fragments*, one per game:
//!
//! - `installs` maps the publisher's name for an installation (its *uid*) to
//!   a version-service code;
//! - `products` holds games. A game's `base` describes it, and `base.types`
//!   its versions (live, test realm…), each naming its uid and overriding
//!   parts of the base;
//! - `files` and `strings` resolve the references (`game#LOGO`) used above.
//!
//! Some fragments have conditions and adjust games described by others. Those
//! whose condition certainly holds are applied ([`holds`]), and what some say
//! about accounts with an expansion is kept apart ([`EXPANSION_ART`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use openbnet_core::bpsv::Table;
use openbnet_core::ribbit::{Region, Ribbit, is_valid_product};
use openbnet_core::transport::Transport;
use serde_json::{Map, Value, json};

use crate::cache::{Cache, is_hash, md5_hex};
use crate::{
    Code, Edition, Error, Game, ImageRef, Link, Presentation, Starter, StarterAction, StarterItem,
    alert, page, patch_notes, web,
};

const PRODUCT: &str = "catalogs";
/// Servers known to carry the catalog, used next to the advertised ones.
const SERVERS: [&str; 2] = ["https://us.cdn.blizzard.com", "https://level3.ssl.blizzard.com"];
const CDN_PATH: &str = "tpr/catalogs";

const TABLE_LIMIT: u64 = 1024 * 1024;
const CONFIG_LIMIT: u64 = 1024 * 1024;
const DOCUMENT_LIMIT: u64 = 16 * 1024 * 1024;
/// There are about 50; more than this is not a catalog.
const MAX_FRAGMENTS: usize = 512;
const MAX_THREADS: usize = 8;

/// Categories of versions that are not released games.
const UNRELEASED: [&str; 5] = [
    "cat_in_development",
    "cat_vendor",
    "cat_event",
    "cat_professional",
    "cat_tournament",
];

/// The publisher's public product catalog.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    /// By version-service code.
    products: Arc<BTreeMap<String, Presentation>>,
    games: Arc<Vec<Game>>,
    promotions: Arc<Vec<Promotion>>,
    /// When the home page has a row of things on sale.
    sales_section: Arc<Vec<Period>>,
}

/// A time with a beginning and an end, in seconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub from: u64,
    pub until: u64,
}

/// A tab that the official client shows for a time, such as that of an
/// event. The catalog does not say what its page is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promotion {
    /// The catalog's, without what all have in common: `anniversary`.
    pub id: String,
    /// When it shows.
    pub periods: Vec<Period>,
    /// What the catalog tags it with, such as the sale a sale tab is for.
    pub tag: Option<String>,
}

impl Period {
    const ALWAYS: Period = Period {
        from: 0,
        until: u64::MAX,
    };

    pub fn contains(self, now: u64) -> bool {
        (self.from..self.until).contains(&now)
    }
}

impl Catalog {
    /// The tabs that show for a time, also those whose time is over or has
    /// not come.
    pub fn promotions(&self) -> &[Promotion] {
        &self.promotions
    }

    /// When the home page has "Recommended on Sale".
    pub fn sales_section(&self) -> &[Period] {
        &self.sales_section
    }

    /// Presentation of the product with version-service code `product`
    /// (`wow_classic_era`, `fenris`…); `None` if the catalog lacks it.
    pub fn product(&self, product: &str) -> Option<Presentation> {
        self.products.get(product).cloned()
    }

    /// Every game the official client lists, in the order of its tabs.
    pub fn games(&self) -> Vec<Game> {
        self.games.to_vec()
    }
}

pub(crate) fn default_bases() -> Vec<String> {
    SERVERS.map(str::to_owned).to_vec()
}

/// The file `hash` from the cache or the first server with an intact copy.
/// `kind` is `config` or `data`, and `hash` must be valid ([`is_hash`]).
pub(crate) fn object(
    cache: &Cache,
    transport: &dyn Transport,
    bases: &[String],
    kind: &str,
    hash: &str,
    limit: u64,
) -> Result<Vec<u8>, Error> {
    if let Some(bytes) = cache.object(hash, limit) {
        return Ok(bytes);
    }
    let mut last = format_error("catalog", "no server to fetch it from");
    for base in bases {
        let url = format!("{base}/{CDN_PATH}/{kind}/{}/{}/{hash}", &hash[..2], &hash[2..4]);
        match transport.get(&url, limit) {
            Ok(bytes) => {
                let actual = md5_hex(&bytes);
                if actual == hash {
                    cache.store_object(hash, &bytes);
                    return Ok(bytes);
                }
                last = Error::Core(openbnet_core::Error::Integrity {
                    what: url,
                    expected: hash.to_owned(),
                    actual,
                });
            }
            Err(error) => last = error.into(),
        }
    }
    Err(last)
}

pub(crate) fn fetch(
    cache: &Cache,
    transport: &dyn Transport,
    region: Region,
) -> Result<Catalog, Error> {
    let config_hash = current_build(transport, region)?;
    let bases = servers(transport, region);
    let config = object(cache, transport, &bases, "config", &config_hash, CONFIG_LIMIT)?;
    let root_hash = root_of(&config)?;
    let root = object(cache, transport, &bases, "data", &root_hash, DOCUMENT_LIMIT)?;
    let root = parse(&root)?;

    let hashes = fragment_hashes(&root, region);
    let (fragments, error) = fetch_fragments(cache, transport, &bases, &hashes);
    // A few fragments are always missing from the servers. When most are,
    // the connection broke, and the last good catalog must not be replaced
    // by a nearly empty one.
    if fragments.len() * 2 < hashes.len()
        && let Some(error) = error
    {
        return Err(error);
    }

    let index = json!({"region": region.code(), "root": root_hash});
    cache.store_index(index.to_string().as_bytes());
    Ok(assemble(&root, &fragments, region))
}

pub(crate) fn cached(cache: &Cache) -> Option<Catalog> {
    let index: Value = serde_json::from_slice(&cache.index()?).ok()?;
    let code = index.get("region")?.as_str()?;
    let region = Region::ALL.into_iter().find(|region| region.code() == code)?;
    let root = index.get("root")?.as_str().filter(|hash| is_hash(hash))?;
    let root = parse(&cache.object(root, DOCUMENT_LIMIT)?).ok()?;
    let hashes = fragment_hashes(&root, region);
    let fragments: Vec<Value> = hashes
        .iter()
        .filter_map(|hash| parse(&cache.object(hash, DOCUMENT_LIMIT)?).ok())
        .collect();
    // Files leave the cache by their age: one that lost most of them would
    // show a nearly empty catalog until the next is fetched.
    let enough = !fragments.is_empty() && fragments.len() * 2 >= hashes.len();
    enough.then(|| assemble(&root, &fragments, region))
}

/// Build config of the newest catalog. There is one row per format version
/// (`PUB-30`) rather than per region, and no product config, which is why
/// [`Ribbit::versions`] cannot read this table.
fn current_build(transport: &dyn Transport, region: Region) -> Result<String, Error> {
    let url = format!(
        "https://{}.version.battle.net/v2/products/{PRODUCT}/versions",
        region.code()
    );
    let body = transport.get(&url, TABLE_LIMIT)?;
    let text = std::str::from_utf8(&body)
        .map_err(|_| format_error("catalog versions table", "not valid UTF-8"))?;
    Table::parse(text)?
        .rows()
        .filter_map(|row| {
            let number = |column: &str| row.get(column)?.trim().parse::<u64>().ok();
            // `BuildId` starts over with each format version; `VersionsName`
            // only ever grows.
            let build = (number("VersionsName"), number("BuildId")?);
            let config = row.get("BuildConfig")?.to_ascii_lowercase();
            is_hash(&config).then_some((build, config))
        })
        .max_by_key(|(build, _)| *build)
        .map(|(_, config)| config)
        .ok_or_else(|| format_error("catalog versions table", "lists no usable build"))
}

/// Servers to try in order. The advertised plain HTTP ones are left out:
/// they tell everyone on the way which games are looked at, and some do not
/// answer at all, which makes every file missing everywhere a long wait.
fn servers(transport: &dyn Transport, region: Region) -> Vec<String> {
    let mut bases = Ribbit::new(transport, region)
        .cdn(PRODUCT)
        .map(|record| record.server_bases())
        .unwrap_or_default();
    bases.retain(|base| base.starts_with("https://"));
    for base in default_bases() {
        if !bases.contains(&base) {
            bases.push(base);
        }
    }
    bases
}

fn root_of(config: &[u8]) -> Result<String, Error> {
    String::from_utf8_lossy(config)
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "root")
        .map(|(_, value)| value.trim().to_ascii_lowercase())
        .filter(|hash| is_hash(hash))
        .ok_or_else(|| format_error("catalog build config", "names no root"))
}

fn fragment_hashes(root: &Value, region: Region) -> Vec<String> {
    let mut hashes: Vec<String> = Vec::new();
    for fragment in array(root, "fragments") {
        let is_art = string(fragment, "name").is_some_and(|name| EXPANSION_ART.contains(&name));
        let applies = fragment.get("requires").is_none_or(|condition| {
            let holds = holds(condition, region);
            condition.is_null() || holds == Some(true) || (is_art && holds.is_none())
        });
        if let Some(hash) = string(fragment, "hash")
            && applies
            && is_hash(hash)
            && !hashes.iter().any(|known| known == hash)
            && hashes.len() < MAX_FRAGMENTS
        {
            hashes.push(hash.to_owned());
        }
    }
    hashes
}

/// Whether the condition of a fragment holds for a current client on
/// Windows, which is what the games run on here. `None` if that depends on
/// the account (country, licences) or on anything else not known.
fn holds(condition: &Value, region: Region) -> Option<bool> {
    if let Some(constant) = condition.as_bool() {
        return Some(constant);
    }
    let any = |key: &str, wanted: bool| {
        let results: Vec<Option<bool>> = array(condition, key)
            .iter()
            .map(|part| holds(part, region))
            .collect();
        if results.contains(&Some(wanted)) {
            Some(true)
        } else if results.contains(&None) {
            None
        } else {
            Some(false)
        }
    };
    if condition.get("all_of").is_some() {
        return any("all_of", false).map(|failed| !failed);
    }
    if condition.get("any_of").is_some() {
        return any("any_of", true);
    }
    if condition.get("none_of").is_some() {
        return any("none_of", true).map(|found| !found);
    }
    if let Some(inner) = condition.get("not") {
        return holds(inner, region).map(|result| !result);
    }

    match string(condition, "type")? {
        "platform" => {
            let is_windows = string(condition, "platform")? == "win";
            let version = string(condition, "version");
            // Windows 11 calls itself 10.0, too.
            Some(is_windows && version.is_none_or(|version| version == "10.0"))
        }
        "login_region" => {
            if let Some(list) = condition.get("include") {
                Some(lists(list, login_region(region)))
            } else {
                let list = condition.get("exclude")?;
                Some(!lists(list, login_region(region)))
            }
        }
        "client_version" => match string(condition, "op")? {
            "greater" | "greater_equal" => Some(true),
            "less" | "less_equal" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// When the condition of a feature holds. What cannot be known is taken to
/// hold, such as whether an account is in the sample of nearly all that gets
/// to see something.
fn periods(condition: &Value, features: &[&Value], region: Region, depth: u8) -> Vec<Period> {
    const DEEPEST: u8 = 8;
    let always = vec![Period::ALWAYS];
    if depth > DEEPEST {
        return Vec::new();
    }
    let of = |part: &Value| periods(part, features, region, depth + 1);
    let parts = |key: &str| condition.get(key).and_then(Value::as_array);
    if let Some(parts) = parts("all_of") {
        return parts.iter().map(of).fold(always, |known, part| overlap(&known, &part));
    }
    if let Some(parts) = parts("any_of") {
        return parts.iter().flat_map(of).collect();
    }
    match string(condition, "type") {
        Some("server_time") => {
            let time = |key, otherwise| match string(condition, key) {
                Some(time) => web::timestamp(time),
                None => Some(otherwise),
            };
            // A time that cannot be read is no reason to show it for good.
            match (time("begin", 0), time("end", u64::MAX)) {
                (Some(from), Some(until)) if from < until => vec![Period { from, until }],
                _ => Vec::new(),
            }
        }
        Some("feature") => features
            .iter()
            .find(|feature| string(feature, "id") == string(condition, "id"))
            .and_then(|feature| feature.get("requires"))
            .map_or(always, of),
        _ if holds(condition, region) == Some(false) => Vec::new(),
        _ => always,
    }
}

/// The times that are in both.
fn overlap(some: &[Period], others: &[Period]) -> Vec<Period> {
    some.iter()
        .flat_map(|a| {
            others.iter().map(|b| Period {
                from: a.from.max(b.from),
                until: a.until.min(b.until),
            })
        })
        .filter(|period| period.from < period.until)
        .collect()
}

/// The catalog's name for a region. Taiwan has no servers of its own.
fn login_region(region: Region) -> &'static str {
    match region {
        Region::Us => "US",
        Region::Eu => "EU",
        Region::Kr | Region::Tw => "KR",
    }
}

/// Whether `list`, an array or a single string, has `item`.
fn lists(list: &Value, item: &str) -> bool {
    match list {
        Value::Array(items) => items.iter().any(|entry| entry == item),
        _ => list == item,
    }
}

/// The fragments that could be had, in order, and an error if any failed.
fn fetch_fragments(
    cache: &Cache,
    transport: &dyn Transport,
    bases: &[String],
    hashes: &[String],
) -> (Vec<Value>, Option<Error>) {
    let next = AtomicUsize::new(0);
    let results = Mutex::new((BTreeMap::new(), None));
    std::thread::scope(|scope| {
        for _ in 0..hashes.len().min(MAX_THREADS) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(hash) = hashes.get(index) else {
                        break;
                    };
                    let result = object(cache, transport, bases, "data", hash, DOCUMENT_LIMIT)
                        .and_then(|bytes| parse(&bytes));
                    let mut results = results.lock().unwrap_or_else(PoisonError::into_inner);
                    match result {
                        Ok(fragment) => {
                            results.0.insert(index, fragment);
                        }
                        Err(error) => results.1 = Some(error),
                    }
                }
            });
        }
    });
    let (fragments, error) = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    (fragments.into_values().collect(), error)
}

fn assemble(root: &Value, fragments: &[Value], region: Region) -> Catalog {
    let mut names = Names::default();
    let mut codes: HashMap<String, &str> = HashMap::new();
    // By product ID, with the fragments' contributions merged.
    let mut bases: Vec<(&str, Value)> = Vec::new();
    for document in std::iter::once(root).chain(fragments) {
        names.add(document);
        for (uid, install) in object_entries(document, "installs") {
            if let Some(code) = string(install, "tact_product") {
                codes.entry(uid.to_ascii_lowercase()).or_insert(code);
            }
        }
        for product in array(document, "products") {
            if let (Some(id), Some(base)) = (string(product, "id"), product.get("base")) {
                let mut base = base.clone();
                if let Some(art) =
                    string(document, "fragment_id").filter(|id| EXPANSION_ART.contains(id))
                {
                    base = json!({ VARIANTS: { art: { LOOK: base } } });
                }
                // Kept with the base, which has nothing of that name.
                if let (Some(fields), Some(variants)) =
                    (base.as_object_mut(), product.get("variants"))
                {
                    fields.insert(VARIANTS.to_owned(), variants.clone());
                }
                match bases.iter_mut().find(|(known, _)| *known == id) {
                    Some((_, known)) => merge(known, &base),
                    None => bases.push((id, base)),
                }
            }
        }
    }

    let versions: Vec<Version> = bases
        .iter()
        .flat_map(|(owner, base)| {
            let (names, codes, bases) = (&names, &codes, &bases);
            object_entries(base, "types").filter_map(move |(id, overrides)| {
                let code = *codes.get(&uid_of(base, id, overrides)?)?;
                let own = (*owner, base);
                let (home_id, home) = string(overrides, "override_product_id")
                    .and_then(|home| bases.iter().find(|(id, _)| *id == home))
                    .map_or(own, |(id, home)| (*id, home));
                is_valid_product(code).then_some(Version {
                    names,
                    id,
                    code,
                    overrides,
                    home_id,
                    home,
                    base,
                })
            })
        })
        .collect();

    let mut products = BTreeMap::new();
    // Retired versions may share their code with a current one.
    let (retired, current): (Vec<&Version>, Vec<_>) =
        versions.iter().partition(|version| version.is_retired());
    for version in current.into_iter().chain(retired) {
        products
            .entry(version.code.to_owned())
            .or_insert_with(|| version.present(region));
    }

    let mut games: Vec<(i64, Game)> = bases
        .iter()
        .filter_map(|(id, base)| {
            let order = base.get("tab_order").and_then(Value::as_i64).unwrap_or(i64::MAX);
            Some((order, game(id, base, &names, &versions, region)?))
        })
        .collect();
    games.sort_by(|(a, first), (b, second)| (a, &first.id).cmp(&(b, &second.id)));
    let features: Vec<&Value> = std::iter::once(root)
        .chain(fragments)
        .flat_map(|document| array(document, "features"))
        .collect();
    let promotions = features
        .iter()
        .filter_map(|feature| {
            let id = string(feature, "id")?;
            // BlizzCon's is the only one with a name of another form.
            // And the sale's, which is green and says only "Sale".
            let short = match id {
                "blizzcon_tab" => "blizzcon",
                "sale_tab" => "sale",
                _ => id.strip_suffix("_promo_tab")?,
            };
            let periods = periods(feature.get("requires")?, &features, region, 0);
            (!periods.is_empty()).then(|| Promotion {
                id: short.to_owned(),
                periods,
                tag: string(feature, "tag").map(str::to_owned),
            })
        })
        .collect();
    let sales_section = features
        .iter()
        .find(|feature| string(feature, "id") == Some("cui_sales_section"))
        .and_then(|feature| feature.get("requires"))
        .map(|requires| periods(requires, &features, region, 0))
        .unwrap_or_default();
    Catalog {
        promotions: Arc::new(promotions),
        sales_section: Arc::new(sales_section),
        products: Arc::new(products),
        games: Arc::new(games.into_iter().map(|(_, game)| game).collect()),
    }
}

/// Applies what a fragment says about a game to what is known of it. Lists
/// of things with IDs are matched by ID; other lists are replaced.
fn merge(known: &mut Value, change: &Value) {
    match (known, change) {
        (Value::Object(known), Value::Object(change)) => {
            for (key, value) in change {
                match known.get_mut(key) {
                    Some(old) => merge(old, value),
                    None => {
                        known.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (Value::Array(known), Value::Array(change))
            if !change.is_empty() && change.iter().all(|item| string(item, "id").is_some()) =>
        {
            for item in change {
                let id = item.get("id");
                match known.iter_mut().find(|old| old.get("id") == id) {
                    Some(old) => merge(old, item),
                    None => known.push(item.clone()),
                }
            }
        }
        (known, change) => *known = change.clone(),
    }
}

/// The game `id` as the library lists it; `None` if it should not be listed.
/// World of Warcraft is three games there, but the versions of all three are
/// described with the first.
fn game(
    id: &str,
    base: &Value,
    names: &Names,
    versions: &[Version],
    region: Region,
) -> Option<Game> {
    let default = string(base, "default_product_type").unwrap_or("retail");
    let mut own: Vec<&Version> = versions.iter().filter(|version| version.home_id == id).collect();
    own.sort_by_key(|version| (version.id != default, version.is_unreleased()));
    // The main version says more precisely than the game who may see it.
    let none = Value::Null;
    let main = own.iter().find(|version| version.id == default);
    let overrides = main
        .map(|version| version.overrides)
        .or_else(|| base.get("types")?.get(default));
    // Games only some accounts know of are unannounced or internal.
    if !is_offered(&[overrides.unwrap_or(&none), base], region) {
        return None;
    }

    let owner = main.map_or(base, |version| version.base);
    let has = |key: &str, items: &[&str]| {
        base.get(key).is_some_and(|list| items.iter().any(|item| lists(list, item)))
    };
    let mut products: Vec<String> = Vec::new();
    for version in &own {
        if version.is_for_players()
            && !version.is_retired()
            && is_offered(&[version.overrides, version.base], region)
            && !products.iter().any(|code| code == version.code)
        {
            products.push(version.code.to_owned());
        }
    }
    Some(Game {
        id: id.to_owned(),
        name: names.text(base, "name")?,
        genre: names.text(base, "genre").or_else(|| names.text(owner, "genre")),
        products,
        icon: names.file(base, "icon_svg"),
        key_art: names.file(base, "key_art").or_else(|| names.file(owner, "key_art")),
        content_id: content_id(&[base]),
        starter: starter(names, &[base], region),
        shop_url: string(base, "shop_url")
            .and_then(|address| link_url(address, region))
            .or_else(|| {
                let links = links(names, &[owner, base, overrides.unwrap_or(&none)], region);
                links.into_iter().find(|link| link.id == "shop").map(|link| link.url)
            })
            // The shop page shown inside the client to those without the game.
            .or_else(|| {
                let embedded = string(base, "alt_content_url")?;
                let name = embedded.strip_prefix("nydus://client/shop/embedded/")?;
                link_url(&format!("nydus://client/shop/{name}"), region)
            }),
        free_to_start: has("misc_flags", &["play_for_free", "try_for_free"]),
        handheld: has("handheld_status", &["handheld_compatible", "handheld_optimized"]),
        is_new: base.get("milestone").and_then(|is| string(is, "state")) == Some("new"),
        mobile: has("supported_platforms", &["mobile"]),
        // Saying nothing means both desktop systems.
        macos: base.get("supported_platforms").is_none() || has("supported_platforms", &["mac"]),
        game_pass: has_badge(&[base, overrides.unwrap_or(&none)], "game_pass"),
    })
}

/// Whether one of `layers` gives the badge `id`, shown or not: the official
/// client shows Game Pass's only to those who have it.
fn has_badge(layers: &[&Value], id: &str) -> bool {
    layers.iter().filter_map(|layer| layer.get("badges")?.as_array()).flatten().any(|badge| {
        string(badge, "id") == Some(id)
    })
}

/// Whether something is there for everyone in `region` to see, though maybe
/// not to play. The first of `layers` that says anything decides.
fn is_offered(layers: &[&Value], region: Region) -> bool {
    let region_code = login_region(region);
    let regions = layers.iter().find_map(|layer| layer.get("supported_regions"));
    if regions.is_some_and(|list| !lists(list, region_code) && !lists(list, "GLOBAL")) {
        return false;
    }

    // Countries are known only where they have a region to themselves.
    let country = match region {
        Region::Kr => Some("KOR"),
        Region::Tw => Some("TWN"),
        Region::Us | Region::Eu => None,
    };
    let flags: Vec<&Value> = layers
        .iter()
        .filter_map(|layer| layer.get("region_permission_flags"))
        .collect();
    let exception = |kind: &str, code: &str| {
        flags
            .iter()
            .flat_map(|flags| array(flags, "overrides"))
            .filter(|entry| string(entry, "override_type") == Some(kind))
            .find_map(|entry| string(entry, code))
    };
    let permission = country
        .and_then(|country| exception("country", country))
        .or_else(|| exception("region", region_code))
        .or_else(|| flags.iter().find_map(|flags| string(flags, "default")));
    matches!(permission, None | Some("unrestricted" | "requires_account_visible"))
}

/// Lower-cased uid of the version `id` of a game. Some leave it out: the
/// default version, whose uid is then that of the game, and some test
/// realms, which follow the pattern `<uid of the default version>_<id>`.
fn uid_of(base: &Value, id: &str, overrides: &Value) -> Option<String> {
    if let Some(uid) = string(overrides, "uid") {
        return Some(uid.to_ascii_lowercase());
    }
    let default = string(base, "default_product_type").unwrap_or("retail");
    let main = base
        .get("types")
        .and_then(|types| types.get(default))
        .and_then(|version| string(version, "uid"))
        .or_else(|| string(base, "uid"))?
        .to_ascii_lowercase();
    Some(if id == default {
        main
    } else {
        format!("{main}_{id}")
    })
}

/// What references resolve to.
#[derive(Default)]
struct Names<'a> {
    files: HashMap<&'a str, ImageRef>,
    strings: HashMap<&'a str, String>,
    /// `product_defaults` by type ID.
    types: HashMap<&'a str, &'a Value>,
    /// Types in categories other than those for released versions.
    unreleased: HashMap<&'a str, &'a str>,
}

impl<'a> Names<'a> {
    fn add(&mut self, document: &'a Value) {
        for (key, file) in locale(document, "files") {
            if let (Some(hash), Some(name)) = (string(file, "hash"), string(file, "name")) {
                let hash = hash.to_ascii_lowercase();
                if is_hash(&hash) {
                    let name = name.to_owned();
                    self.files.insert(key, ImageRef::Catalog { hash, name });
                }
            }
        }
        for (key, text) in locale(document, "strings") {
            let text = web::clean_text(text.as_str().unwrap_or_default());
            if !text.is_empty() {
                self.strings.insert(key, text);
            }
        }
        for definition in document
            .get("types")
            .map(|types| array(types, "definitions"))
            .unwrap_or_default()
        {
            if let (Some(id), Some(defaults)) =
                (string(definition, "id"), definition.get("product_defaults"))
            {
                self.types.insert(id, defaults);
                let category = string(definition, "category");
                if let Some(category) = category.filter(|category| UNRELEASED.contains(category)) {
                    self.unreleased.insert(id, category);
                }
            }
        }
    }

    fn file(&self, object: &Value, key: &str) -> Option<ImageRef> {
        self.files.get(string(object, key)?).cloned()
    }

    fn text(&self, object: &Value, key: &str) -> Option<String> {
        self.strings.get(string(object, key)?).cloned()
    }
}

/// What a product is to accounts with certain licenses.
const VARIANTS: &str = "variants";
/// How all versions of a game look to them, in a variant made here of one of
/// [`EXPANSION_ART`].
const LOOK: &str = "look";
/// Fragments with the art of a game for accounts that have the license of an
/// expansion. Diablo II: Resurrected's, for Reign of the Warlock.
const EXPANSION_ART: &[&str] = &["osi_row_x2_art_override"];

/// One version of a game, with the places its description is spread over.
struct Version<'a> {
    names: &'a Names<'a>,
    /// Type ID, `retail`, `ptr`…
    id: &'a str,
    /// Version-service code.
    code: &'a str,
    overrides: &'a Value,
    home_id: &'a str,
    /// The game on whose tab the version is shown; often `base` itself.
    home: &'a Value,
    base: &'a Value,
}

impl Version<'_> {
    fn is_retired(&self) -> bool {
        self.overrides.get("deprecated").and_then(Value::as_bool) == Some(true)
    }

    fn is_unreleased(&self) -> bool {
        self.names.unreleased.contains_key(self.id)
    }

    /// Whether the version is meant for players: released, or a test realm or
    /// beta. Development builds share the category of the latter, and only
    /// their IDs tell them apart (`ptr`, but `ptr_dev` and `ptr_rc`).
    fn is_for_players(&self) -> bool {
        let has = |words: &[&str]| self.id.split('_').any(|word| words.contains(&word));
        match self.names.unreleased.get(self.id) {
            None => true,
            Some(&"cat_in_development") => has(&["ptr", "beta"]) && !has(&["dev", "rc"]),
            Some(_) => false,
        }
    }

    fn present(&self, region: Region) -> Presentation {
        let layers = [self.overrides, self.home, self.base];
        let file = |key| layers.iter().find_map(|layer| self.names.file(layer, key));
        Presentation {
            name: self.name(),
            menu_name: self.names.text(self.overrides, "selector_display_name"),
            icon: self
                .names
                .file(self.home, "icon_svg")
                .or_else(|| self.names.file(self.base, "icon_svg")),
            logo: file("logo"),
            background: file("background")
                .or_else(|| file("key_art"))
                .or_else(|| file("install_background")),
            content_id: content_id(&layers),
            alert: layers
                .iter()
                .find_map(|layer| string(layer, "breaking_news_url"))
                .and_then(|link| alert::address(link, region)),
            links: links(self.names, &[self.base, self.home, self.overrides], region),
            editions: self.editions(),
            starter: starter(self.names, &layers, region),
        }
    }

    /// Later expansions have higher numbers.
    fn editions(&self) -> Vec<Edition> {
        let mut editions: Vec<Edition> = object_entries(self.base, VARIANTS)
            .filter_map(|(id, variant)| {
                let own = variant.get("types").and_then(|types| types.get(self.id));
                let look = own.or_else(|| variant.get(LOOK))?;
                let edition = Edition {
                    id: id.to_owned(),
                    logo: self.names.file(look, "logo"),
                    background: self.names.file(look, "background"),
                };
                (edition.logo.is_some() || edition.background.is_some()).then_some(edition)
            })
            .collect();
        editions.sort_by(|a, b| b.id.cmp(&a.id));
        editions
    }

    fn name(&self) -> Option<String> {
        let name = [self.overrides, self.base, self.home]
            .iter()
            .find_map(|layer| self.names.text(layer, "name"))?;
        let defaults = self.names.types.get(self.id).copied().unwrap_or(&Value::Null);
        let style = string(self.overrides, "name_style").or_else(|| string(defaults, "name_style"));
        let kind = self
            .names
            .text(self.overrides, "type_name")
            .or_else(|| self.names.text(defaults, "type_name"));
        match kind {
            Some(kind) if style == Some("type_name_suffix") => Some(format!("{name} ({kind})")),
            _ => Some(name),
        }
    }
}

/// Before the name of a shop page made for showing inside a client.
const EMBEDDED: &str = "nydus://client/shop/embedded/product/";

fn content_id(layers: &[&Value]) -> Option<String> {
    layers
        .iter()
        .find_map(|layer| string(layer, "content_id"))
        .filter(|id| page::is_content_id(id))
        .map(str::to_owned)
}

/// The first layer that says something about it counts.
fn starter(names: &Names, layers: &[&Value], region: Region) -> Starter {
    let embedded = |layer: &&Value| {
        let name = string(layer, "alt_content_url")?.strip_prefix(EMBEDDED)?;
        let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        (!name.is_empty() && name.bytes().all(safe)).then(|| name.to_owned())
    };
    let product = layers.iter().find_map(embedded);
    let code = region.code();
    let url = product.as_ref().map(|name| {
        let language = openbnet_core::locale::current().dashed;
        format!("https://{code}.shop.battle.net/{language}/embedded/product/{name}?autoRegion=true")
    });
    let layer = layers.iter().find(|layer| layer.get("starter_items").is_some());
    let mut items: Vec<(i64, StarterItem)> = layer
        .map_or(&[][..], |layer| array(layer, "starter_items"))
        .iter()
        .filter_map(|item| {
            let action = item.get("action")?;
            let action = match string(action, "type")? {
                "install" => StarterAction::Install,
                "url" => StarterAction::Open(link_url(string(action, "url")?, region)?),
                "select_product" => StarterAction::Show(string(action, "product_id")?.to_owned()),
                _ => return None,
            };
            let item_of = StarterItem {
                label: names.text(item, "label")?,
                action,
                is_link: string(item, "style") == Some("link"),
            };
            Some((item.get("rank").and_then(Value::as_i64).unwrap_or(i64::MAX), item_of))
        })
        .collect();
    items.sort_by_key(|(rank, _)| *rank);
    Starter { product, url, items: items.into_iter().map(|(_, item)| item).collect() }
}

/// The links of a game. Later layers complete or change those of earlier
/// ones, matched by ID; an override may consist of just `hidden`.
fn links(names: &Names, layers: &[&Value], region: Region) -> Vec<Link> {
    let mut merged: Vec<(&str, Map<String, Value>)> = Vec::new();
    let known = known_links();
    let is_known = |layer: &&Value| string(layer, "program_id") == Some("OSI");
    let more = layers.iter().copied().find(is_known).map(|_| &known);
    for layer in more.into_iter().chain(layers.iter().copied()) {
        for link in array(layer, "quick_links") {
            let (Some(id), Some(fields)) = (string(link, "id"), link.as_object()) else {
                continue;
            };
            let position = merged.iter().position(|(known, _)| *known == id);
            let index = position.unwrap_or_else(|| {
                merged.push((id, Map::new()));
                merged.len() - 1
            });
            let fields = fields.iter().map(|(key, value)| (key.clone(), value.clone()));
            merged[index].1.extend(fields);
        }
    }

    let mut links: Vec<(i64, Link)> = merged
        .into_iter()
        .filter_map(|(id, fields)| {
            let fields = Value::Object(fields);
            let rank = fields.get("rank").and_then(Value::as_i64).unwrap_or(i64::MAX);
            Some((rank, link(names, id, &fields, layers, region)?))
        })
        .collect();
    links.sort_by_key(|(rank, _)| *rank);
    links.into_iter().map(|(_, link)| link).collect()
}

/// What the official client shows for Diablo II: Resurrected without saying so
/// in the catalog.
fn known_links() -> Value {
    json!({"quick_links": [{
        "id": "upgrade",
        "rank": 100,
        "label": "default#QUICK_LINK_UPGRADE_AVAILABLE",
        "icon": "default#QUICK_LINK_ICON_UPGRADE",
        "color": "#6cdb00",
        "action": {
            "type": "upgrade",
            "url": "nydus://client/shop/product/diablo_ii_resurrected_reign_of_the_warlock",
        },
    }]})
}

fn link(
    names: &Names,
    id: &str,
    fields: &Value,
    layers: &[&Value],
    region: Region,
) -> Option<Link> {
    if fields.get("hidden").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let action = fields.get("action")?;
    let mut code = None;
    let url = match string(action, "type")? {
        // Made for a window inside the client, and no use in a browser.
        "url" if string(action, "target").is_some_and(|t| t.contains("web_window")) => {
            return None;
        }
        "url" | "upgrade" => link_url(string(action, "url")?, region)?,
        "custom_action" if string(action, "custom_action_id") == Some(MOBILE) => {
            let text = layers.iter().find_map(|layer| names.text(layer, "mobile_qr_code_text"));
            code = Some(Code {
                image: layers.iter().find_map(|layer| names.file(layer, "mobile_qr_code"))?,
                text: text.unwrap_or_default(),
            });
            String::new()
        }
        "patch_notes" => {
            let kind = string(action, "cms_type").unwrap_or("retail");
            patch_notes::page(string(action, "cms_id")?, kind, region)?
        },
        _ => return None,
    };
    Some(Link {
        id: id.to_owned(),
        label: names.text(fields, "label")?,
        url,
        icon: names.file(fields, "icon"),
        external: action.get("external").and_then(Value::as_bool) == Some(true),
        offer: string(fields, "color").is_some() || id.split('_').any(|word| word == "upgrade"),
        code,
    })
}

/// What a link does that shows where to get a game for a phone.
const MOBILE: &str = "open_play_on_mobile_modal";

/// Resolves the `nydus:` addresses of the publisher's redirection service;
/// others must be web addresses already.
fn link_url(address: &str, region: Region) -> Option<String> {
    let Some(path) = address.strip_prefix("nydus://") else {
        return web::https_url(address);
    };
    let is_safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.');
    if path.is_empty() || path.contains("..") || !path.bytes().all(is_safe) {
        return None;
    }
    let code = region.code();
    // The service sends these to a support page that no longer exists; the
    // support site has working pages under the same names.
    if let Some(game) = path.strip_prefix("client/support/game/") {
        return Some(format!("https://{code}.support.blizzard.com/en/help/games/{game}"));
    }
    Some(format!(
        "https://nydus.battle.net/App/{}/{path}?targetRegion={}",
        openbnet_core::locale::current().code,
        code.to_ascii_uppercase()
    ))
}

fn parse(bytes: &[u8]) -> Result<Value, Error> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| format_error("catalog", error))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(format_error("catalog", "not a JSON object"))
    }
}

fn format_error(what: &'static str, detail: impl ToString) -> Error {
    Error::Format {
        what,
        detail: detail.to_string(),
    }
}

fn string<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str().filter(|text| !text.is_empty())
}

fn array<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    object.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn object_entries<'a>(
    object: &'a Value,
    key: &str,
) -> impl Iterator<Item = (&'a str, &'a Value)> + use<'a> {
    let entries = object.get(key).and_then(Value::as_object);
    entries.into_iter().flatten().map(|(key, value)| (key.as_str(), value))
}

/// Entries of `files` or `strings`: the default, which is English, and then
/// those in the user's language, which go before it.
fn locale<'a>(
    document: &'a Value,
    key: &str,
) -> impl Iterator<Item = (&'a str, &'a Value)> + use<'a> {
    let tables = document.get(key).unwrap_or(&Value::Null);
    translated(tables, openbnet_core::locale::current().code)
}

fn translated<'a>(
    tables: &'a Value,
    code: &str,
) -> impl Iterator<Item = (&'a str, &'a Value)> + use<'a> {
    object_entries(tables, "default").chain(object_entries(tables, code))
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
