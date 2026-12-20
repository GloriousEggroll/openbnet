// SPDX-License-Identifier: GPL-3.0-or-later
//! The games in these fixtures are made up.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::Content;

const CDN: &str = "https://us.cdn.blizzard.com/tpr/catalogs";
const BACKUP: &str = "https://level3.ssl.blizzard.com/tpr/catalogs";
const VERSIONS: &str = "https://us.version.battle.net/v2/products/catalogs/versions";

/// Serves what it is given, and can be cut off. Records every request.
#[derive(Default)]
struct Server {
    files: Mutex<HashMap<String, Vec<u8>>>,
    requests: Mutex<Vec<String>>,
    offline: AtomicBool,
}

impl Server {
    fn put(&self, url: String, body: &[u8]) {
        self.files.lock().unwrap().insert(url, body.to_vec());
    }

    /// Publishes a file on the main server; returns its hash.
    fn publish(&self, kind: &str, body: &[u8]) -> String {
        let hash = md5_hex(body);
        self.put(url(CDN, kind, &hash), body);
        hash
    }

    /// Publishes a whole catalog and returns the root's hash.
    fn publish_catalog(&self, root: &Value) -> String {
        let root = self.publish("data", root.to_string().as_bytes());
        let config = format!("# Build Configuration\n\nroot = {root}\nbuild-num = 7\n");
        let config = self.publish("config", config.as_bytes());
        let old = "0123456789abcdef0123456789abcdef";
        // Like the real table, which has an empty ProductConfig column.
        let table = format!(
            "Region!STRING:0|BuildConfig!HEX:16|BuildId!DEC:4|ProductConfig!HEX:16\n\
             ## seqn = 1\nPUB-1|{old}|90|\nPUB-3|{config}|101|\nPUB-2|{old}|100|\n"
        );
        self.put(VERSIONS.to_owned(), table.as_bytes());
        root
    }

    fn take_requests(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }
}

impl Transport for Server {
    fn get(&self, url: &str, _limit: u64) -> openbnet_core::Result<Vec<u8>> {
        self.requests.lock().unwrap().push(url.to_owned());
        let files = self.files.lock().unwrap();
        let body = files.get(url).filter(|_| !self.offline.load(Ordering::Relaxed));
        body.cloned().ok_or_else(|| openbnet_core::Error::Http {
            url: url.to_owned(),
            message: "not found".to_owned(),
        })
    }
}

fn url(base: &str, kind: &str, hash: &str) -> String {
    format!("{base}/{kind}/{}/{}/{hash}", &hash[..2], &hash[2..4])
}

fn file(name: &str) -> Value {
    json!({"hash": md5_hex(name.as_bytes()), "name": name})
}

fn web_link(id: &str, rank: i64, url: &str) -> Value {
    let label = format!("default#{id}");
    json!({"id": id, "rank": rank, "label": label, "action": {"type": "url", "url": url}})
}

/// A game with a live version, a classic one with its own tab, and realms.
fn saga() -> Value {
    json!({
        "fragment_id": "saga",
        "files": {"default": {
            "saga#ICON": file("icon.svg"),
            "saga#LOGO": file("logo.png"),
            "saga#ART": file("art.webp"),
            "saga#OLD_ICON": file("old_icon.svg"),
            "saga#OLD_LOGO": file("old_logo.png"),
            "saga#OLD_ART": file("old_art.webp"),
            "saga#BAD": {"hash": "../../x", "name": "bad.png"},
        }},
        "strings": {
            "default": {
                "saga#NAME": "Saga", "saga#OLD": "Saga Classic", "saga#PTR": "PTR",
                "saga#NEXT": "Chapter 2.1",
            },
            "deDE": {"saga#NAME": "Sage"},
        },
        "installs": {
            "saga": {"tact_product": "sg"},
            "saga_old": {"tact_product": "sg_classic"},
            "saga_next": {"tact_product": "sgt"},
            "saga_vendor": {"tact_product": "sgv"},
            "saga_retired": {"tact_product": "sgv"},
            "saga_odd": {"tact_product": "../sg"},
        },
        "types": {"definitions": [
            {"id": "next", "product_defaults": {
                "name_style": "type_name_suffix", "type_name": "default#PTR",
            }},
        ]},
        "products": [
            {"id": "SGC", "base": {
                "icon_svg": "saga#OLD_ICON", "logo": "saga#LOGO", "key_art": "saga#OLD_ART",
            }},
            {"id": "SG", "base": {
                "uid": "saga",
                "default_product_type": "retail",
                "name": "saga#NAME",
                "icon_svg": "saga#ICON",
                "logo": "saga#LOGO",
                "background": "saga#ART",
                "content_id": "saga",
                "override_product_id": "SG",
                "breaking_news_url": "nydus://client/saga/alert",
                "alt_content_url": "nydus://client/shop/embedded/product/saga-1",
                "starter_items": [
                    {"id": "website", "label": "default#shop", "rank": 2, "style": "link",
                     "action": {"type": "url", "url": "https://saga.example/"}},
                    {"id": "free", "label": "default#shop", "rank": 1,
                     "action": {"type": "install"}},
                    {"id": "phone", "type": "qr_code", "rank": 3},
                ],
                "quick_links": [
                    {"id": "add_to_favorites", "label": "default#shop", "rank": 1,
                     "action": {"type": "add_to_favorites"}},
                    web_link("support", 305, "nydus://client/support/game/saga"),
                    web_link("website", 200, "http://saga.example/?a=b"),
                    web_link("forums", 303, "nydus://client/forum/Saga"),
                    web_link("shop", 302, "nydus://client/shop/family/saga"),
                    web_link("upgrade", 100, "nydus://client/shop/product/saga-2"),
                    web_link("evil", 1, "javascript:alert(1)"),
                    web_link("sneaky", 1, "nydus://client/../x?y"),
                ],
                "types": {
                    "retail": {"quick_links": [
                        {"id": "patch_notes", "rank": 307, "label": "default#patch_notes",
                         "action": {"type": "patch_notes", "cms_id": "wow"}},
                        {"id": "tour", "rank": 1, "label": "default#shop", "action": {
                            "type": "url", "target": "web_window external-sso",
                            "url": "nydus://client/saga/tour"}},
                    ]},
                    "classic": {
                        "uid": "saga_old", "name": "saga#OLD", "logo": "saga#OLD_LOGO",
                        "background": "saga#BAD", "content_id": "saga-classic",
                        "override_product_id": "SGC",
                        "quick_links": [
                            web_link("shop", 302, "nydus://client/shop/family/saga-classic"),
                            {"id": "forums", "hidden": true},
                            {"id": "patch_notes", "rank": 307, "label": "default#patch_notes",
                             "action": {"type": "patch_notes", "cms_id": "not&safe"}},
                        ],
                    },
                    "next": {"name": "saga#PTR", "type_name": "saga#NEXT"},
                    "gone": {"uid": "saga_retired", "name": "saga#OLD", "deprecated": true},
                    "vendor": {"uid": "SAGA_Vendor"},
                    "odd": {"uid": "saga_odd"},
                },
            }, "variants": {
                "SGX1": {"types": {"retail": {"logo": "saga#OLD_LOGO"}}},
                "SGX2": {"types": {"retail": {"background": "saga#ART"}}},
                "SGDev": {"types": {"retail": {}}},
            }},
        ],
    })
}

/// Another game, without any uid in its base, test realm included.
fn quest() -> Value {
    json!({
        "installs": {"quest": {"tact_product": "qst"}, "quest_ptr": {"tact_product": "qstt"}},
        "files": {"default": {"quest#ICON": file("quest.svg")}},
        "strings": {"default": {"quest#NAME": "Quest &amp; Co"}},
        "products": [{"id": "QST", "base": {
            "name": "quest#NAME", "icon_svg": "quest#ICON", "logo": "quest#NOWHERE",
            "content_id": "bad/id", "default_product_type": "retail",
            "types": {"retail": {"uid": "quest"}, "ptr": {}},
        }}],
    })
}

fn root(fragments: &[(&str, bool)]) -> Value {
    let fragments: Vec<Value> = fragments
        .iter()
        .map(|(hash, conditional)| {
            if *conditional {
                json!({"hash": hash, "name": "f", "requires": {"type": "licenses"}})
            } else {
                json!({"hash": hash, "name": "f"})
            }
        })
        .collect();
    json!({
        "fragments": fragments,
        "strings": {"default": {
            "default#shop": "Shop", "default#forums": "Forums", "default#website": "Website",
            "default#support": "Support", "default#patch_notes": "Patch Notes",
            "default#evil": "Evil", "default#sneaky": "Sneaky", "default#upgrade": "Upgrade",
            "default#PTR": "PTR",
        }},
        "types": {"definitions": [
            {"id": "ptr", "product_defaults": {
                "name_style": "type_name_suffix", "type_name": "default#PTR",
            }},
            {"id": "retail", "product_defaults": {"name_style": "default"}},
        ]},
    })
}

fn sample() -> Catalog {
    assemble(&root(&[]), &[saga(), quest()], Region::Eu)
}

fn name_of(image: &Option<ImageRef>) -> &str {
    match image {
        Some(ImageRef::Catalog { name, .. }) => name,
        _ => "",
    }
}

#[test]
fn the_user_s_language_goes_before_the_default() {
    let tables = serde_json::json!({
        "default": { "a": "Play", "b": "Shop" },
        "deDE": { "a": "Spielen" },
    });
    let of = |code| translated(&tables, code).collect::<HashMap<_, _>>();
    assert_eq!((of("deDE")["a"].as_str(), of("deDE")["b"].as_str()), (Some("Spielen"), Some("Shop")));
    assert_eq!(of("enUS")["a"], "Play");
}

#[test]
fn live_version_uses_the_base() {
    let saga = sample().product("sg").unwrap();
    assert_eq!(saga.name.as_deref(), Some("Saga"));
    assert_eq!(name_of(&saga.icon), "icon.svg");
    assert_eq!(name_of(&saga.logo), "logo.png");
    assert_eq!(name_of(&saga.background), "art.webp");
    assert_eq!(saga.content_id.as_deref(), Some("saga"));
    assert!(saga.alert.as_ref().unwrap().contains("/saga/live/"));
    let starter = &saga.starter;
    assert_eq!(starter.product.as_deref(), Some("saga-1"));
    assert!(starter.url.as_ref().unwrap().contains("shop.battle.net/en-us/embedded/product/saga-1"));
    let items: Vec<_> = starter.items.iter().map(|item| (&item.action, item.is_link)).collect();
    let website = crate::StarterAction::Open("https://saga.example/".to_owned());
    assert_eq!(items, [(&crate::StarterAction::Install, false), (&website, true)]);
    let links: Vec<(&str, &str, &str)> = saga
        .links
        .iter()
        .map(|link| (link.id.as_str(), link.label.as_str(), link.url.as_str()))
        .collect();
    const NYDUS: &str = "https://nydus.battle.net/App/enUS/client";
    assert_eq!(
        links,
        [
            ("upgrade", "Upgrade", &*format!("{NYDUS}/shop/product/saga-2?targetRegion=EU")),
            ("website", "Website", "https://saga.example/?a=b"),
            ("shop", "Shop", &*format!("{NYDUS}/shop/family/saga?targetRegion=EU")),
            ("forums", "Forums", &*format!("{NYDUS}/forum/Saga?targetRegion=EU")),
            ("support", "Support", "https://eu.support.blizzard.com/en/help/games/saga"),
            (
                "patch_notes",
                "Patch Notes",
                &*crate::patch_notes::page("wow", "retail", Region::Eu).unwrap()
            ),
        ]
    );
    assert!(saga.links[0].offer && !saga.links[1].offer);
    let editions: Vec<_> = saga.editions.iter().map(|edition| edition.id.as_str()).collect();
    assert_eq!(editions, ["SGX2", "SGX1"]);
    assert_eq!(name_of(&saga.editions[1].logo), "old_logo.png");
}

#[test]
fn version_with_its_own_tab() {
    let classic = sample().product("sg_classic").unwrap();
    assert_eq!(classic.name.as_deref(), Some("Saga Classic"));
    // The icon is the tab's, the logo the version's, and the unusable
    // background falls back to the base.
    assert_eq!(name_of(&classic.icon), "old_icon.svg");
    assert_eq!(name_of(&classic.logo), "old_logo.png");
    assert_eq!(name_of(&classic.background), "art.webp");
    assert_eq!(classic.content_id.as_deref(), Some("saga-classic"));
    let ids: Vec<&str> = classic.links.iter().map(|link| link.id.as_str()).collect();
    assert_eq!(ids, ["upgrade", "website", "shop", "support"]);
    assert!(classic.links[2].url.contains("/saga-classic?"));
}

#[test]
fn versions_are_found_without_a_uid() {
    let catalog = sample();
    assert_eq!(catalog.product("sgt").unwrap().name.as_deref(), Some("PTR (Chapter 2.1)"));
    assert_eq!(catalog.product("qstt").unwrap().name.as_deref(), Some("Quest & Co (PTR)"));
    let quest = catalog.product("qst").unwrap();
    assert_eq!(quest.name.as_deref(), Some("Quest & Co"));
    assert_eq!(quest.logo, None);
    assert_eq!(quest.content_id, None);
}

#[test]
fn current_version_wins_over_a_retired_one() {
    let catalog = sample();
    assert_eq!(catalog.product("sgv").unwrap().name.as_deref(), Some("Saga"));
    assert_eq!(catalog.product("../sg"), None);
    assert_eq!(catalog.product("saga"), None);
}

#[test]
fn odd_shapes_are_ignored() {
    let odd = [
        json!({"products": {"a": 1}, "installs": [1], "files": 3, "strings": {"default": [1]}}),
        json!({"products": [1, {}, {"base": []}, {"id": 4, "base": {"types": {"a": 3}}}]}),
        json!({"installs": {"x": 1, "y": {"tact_product": "y"}}, "types": {"definitions": 1},
            "products": [{"id": "Y", "base": {"quick_links": [1, {"id": "shop"}],
            "types": {"t": {"uid": "y", "quick_links": {"id": 1}}}}}]}),
    ];
    let catalog = assemble(&json!({"fragments": "x"}), &odd, Region::Us);
    assert_eq!(catalog.product("y"), Some(Presentation::default()));
    let root = json!({"fragments": [1, {"hash": "../x"}, {}]});
    assert!(fragment_hashes(&root, Region::Us).is_empty());
}

#[test]
fn fetches_once_and_reads_back_offline() {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    let content = Content::with_transport(dir.path(), server.clone());
    assert!(content.cached_catalog().is_none());

    let saga_hash = server.publish("data", saga().to_string().as_bytes());
    let quest = quest().to_string();
    let quest_hash = md5_hex(quest.as_bytes());
    // The main server has a damaged copy.
    server.put(url(CDN, "data", &quest_hash), b"{}");
    server.put(url(BACKUP, "data", &quest_hash), quest.as_bytes());
    let missing = "ffffffffffffffffffffffffffffffff";
    let conditional = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
    let fragments =
        [(&*saga_hash, false), (missing, false), (&*quest_hash, false), (conditional, true)];
    server.publish_catalog(&root(&fragments));

    let catalog = content.catalog(Region::Us).unwrap();
    assert!(catalog.product("sg").unwrap().links[2].url.ends_with("targetRegion=US"));
    assert!(catalog.product("qst").is_some());
    assert!(!server.take_requests().iter().any(|url| url.contains(conditional)));

    // Nothing but the version table and what was missing is asked for again.
    content.catalog(Region::Us).unwrap();
    let again = server.take_requests();
    assert!(
        again.iter().all(|url| url.contains("version.battle.net") || url.contains(missing)),
        "{again:?}"
    );

    server.offline.store(true, Ordering::Relaxed);
    assert!(content.catalog(Region::Us).is_err());
    server.take_requests();
    let cached = content.cached_catalog().unwrap();
    assert_eq!(cached.products, catalog.products);
    assert!(server.take_requests().is_empty());

    // Without its root the catalog is gone.
    std::fs::remove_dir_all(dir.path().join("objects")).unwrap();
    assert!(content.cached_catalog().is_none());
    std::fs::write(dir.path().join("catalog.json"), "[").unwrap();
    assert!(content.cached_catalog().is_none());
}

#[test]
fn broken_connection_does_not_replace_a_good_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    let content = Content::with_transport(dir.path(), server.clone());
    let saga_hash = server.publish("data", saga().to_string().as_bytes());
    server.publish_catalog(&root(&[(&saga_hash, false)]));
    content.catalog(Region::Us).unwrap();

    let gone: Vec<String> = (0..3).map(|n| format!("{n:032x}")).collect();
    let mut fragments: Vec<(&str, bool)> = gone.iter().map(|hash| (&**hash, false)).collect();
    fragments.push((&saga_hash, false));
    server.publish_catalog(&root(&fragments));
    assert!(content.catalog(Region::Us).is_err());
    assert!(content.cached_catalog().unwrap().product("sg").is_some());
}

#[test]
fn damaged_root_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    let content = Content::with_transport(dir.path(), server.clone());
    let root = server.publish_catalog(&root(&[]));
    server.put(url(CDN, "data", &root), b"tampered");
    server.put(url(BACKUP, "data", &root), b"tampered");
    let error = content.catalog(Region::Us).unwrap_err();
    assert!(
        matches!(error, Error::Core(openbnet_core::Error::Integrity { .. })),
        "{error}"
    );
    assert!(root_of(b"root = ../../x\n").is_err());
    assert!(root_of(b"\xff\xfe").is_err());
}

#[test]
fn artwork_is_fetched_by_hash() {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    let content = Content::with_transport(dir.path(), server.clone());
    let image = ImageRef::Catalog {
        hash: server.publish("data", b"<svg/>"),
        name: "misnamed.png".to_owned(),
    };
    let svg = crate::Image::Svg(b"<svg/>".to_vec());
    assert_eq!(content.image(&image).unwrap(), svg);
    server.offline.store(true, Ordering::Relaxed);
    assert_eq!(content.image(&image).unwrap(), svg);
}

#[test]
fn the_newest_build_goes_by_version_name_not_build_id() {
    struct Versions(String);
    impl Transport for Versions {
        fn get(&self, _: &str, _: u64) -> openbnet_core::Result<Vec<u8>> {
            Ok(self.0.clone().into_bytes())
        }
    }
    let (old, new) = ("a".repeat(32), "b".repeat(32));
    let table = format!(
        "Region!STRING:0|BuildConfig!HEX:16|BuildId!DEC:4|VersionsName!String:0\n\
         PUB-1|{old}|149|1590\nPUB-2|{new}|68|1747\n"
    );
    assert_eq!(current_build(&Versions(table), Region::Us).unwrap(), new);
}

#[test]
fn conditions_are_decided_only_when_certain() {
    let check = |condition: Value| holds(&condition, Region::Tw);
    let windows = json!({"type": "platform", "platform": "win"});
    let mac = json!({"type": "platform", "platform": "mac"});
    let licence = json!({"type": "licenses", "licenses": [1]});
    assert_eq!(check(json!(true)), Some(true));
    assert_eq!(check(windows.clone()), Some(true));
    let version = |version: &str| {
        json!({"type": "platform", "platform": "win", "version": version})
    };
    assert_eq!(check(version("10.0")), Some(true));
    assert_eq!(check(version("6.1")), Some(false));
    assert_eq!(check(licence.clone()), None);
    assert_eq!(check(json!({"all_of": [windows, licence]})), None);
    assert_eq!(check(json!({"all_of": [mac, licence]})), Some(false));
    assert_eq!(check(json!({"any_of": [windows, licence]})), Some(true));
    assert_eq!(check(json!({"any_of": [mac, licence]})), None);
    assert_eq!(check(json!({"none_of": [mac]})), Some(true));
    assert_eq!(check(json!({"none_of": [windows]})), Some(false));
    assert_eq!(check(json!({"not": licence})), None);
    assert_eq!(check(json!({"not": mac})), Some(true));
    // Taiwan signs in to the Korean region.
    assert_eq!(check(json!({"type": "login_region", "include": "KR"})), Some(true));
    assert_eq!(check(json!({"type": "login_region", "include": ["US"]})), Some(false));
    assert_eq!(check(json!({"type": "login_region", "exclude": ["CN"]})), Some(true));
    let client = json!({"type": "client_version", "op": "greater_equal", "version": "2.0"});
    assert_eq!(check(client), Some(true));
    for odd in [json!(null), json!(3), json!({}), json!({"type": 4}), json!({"all_of": [1]})] {
        assert_eq!(check(odd), None);
    }
}

/// The games of [`saga`] and [`quest`] as the library would list them, with
/// more games whose base is `extra`.
fn library(extra: &[(&str, Value)], region: Region) -> Vec<Game> {
    let products: Vec<Value> = extra
        .iter()
        .map(|(id, base)| json!({"id": id, "base": base}))
        .collect();
    let about_saga = json!({
        "strings": {"default": {"more#GENRE": "Epic"}},
        "files": {"default": {"more#COVER": file("cover.jpg")}},
        "products": [
            {"id": "SG", "base": {
                "genre": "more#GENRE", "key_art": "more#COVER", "tab_order": 2,
                "supported_platforms": ["win", "mobile"], "milestone": {"state": "new"},
                "handheld_status": ["handheld_unsupported"],
                "types": {"next": {"deprecated": false}},
            }},
            {"id": "SGC", "base": {
                "name": "saga#OLD", "tab_order": 1, "default_product_type": "classic",
                "handheld_status": ["handheld_optimized"], "misc_flags": ["try_for_free"],
                "badges": [{"id": "game_pass", "hidden": true}, {"id": "other"}],
                "shop_url": "nydus://client/shop/family/saga-classic",
            }},
        ],
    });
    let fragments = [saga(), quest(), about_saga, json!({"products": products})];
    assemble(&root(&[]), &fragments, region).games()
}

#[test]
fn games_in_the_library() {
    let games = library(&[], Region::Us);
    let ids: Vec<&str> = games.iter().map(|game| game.id.as_str()).collect();
    assert_eq!(ids, ["SGC", "SG", "QST"]);

    let classic = &games[0];
    assert_eq!(classic.name, "Saga Classic");
    assert_eq!(classic.products, ["sg_classic"]);
    assert_eq!(name_of(&classic.icon), "old_icon.svg");
    assert_eq!(name_of(&classic.key_art), "old_art.webp");
    // Said only of the main game.
    assert_eq!(classic.genre.as_deref(), Some("Epic"));
    assert!(classic.shop_url.as_ref().unwrap().contains("/shop/family/saga-classic?"));
    assert!(classic.free_to_start && classic.handheld && classic.macos && !classic.mobile);
    assert!(games[1].is_new && !classic.is_new);
    assert!(classic.game_pass && !games[1].game_pass);

    let saga = &games[1];
    assert_eq!(saga.products[0], "sg");
    assert!(!saga.products.contains(&"sg_classic".to_owned()));
    assert_eq!(name_of(&saga.key_art), "cover.jpg");
    assert!(saga.shop_url.as_ref().unwrap().contains("/shop/family/saga?"));
    assert!(!saga.free_to_start && !saga.handheld && saga.mobile && !saga.macos);

    // Test realms count, unlike other unreleased versions.
    assert_eq!(games[2].products, ["qst", "qstt"]);
    assert_eq!(games[2].shop_url, None);
}

#[test]
fn games_not_for_everyone_are_left_out() {
    let game = |flags: Value| json!({"name": "saga#NAME", "region_permission_flags": flags});
    let closed_in = |kind: &str, code: &str| {
        game(json!({"default": "unrestricted", "overrides": [
            {code: "disabled_invisible", "override_type": kind},
        ]}))
    };
    let mut opened = game(json!({"default": "requires_account"}));
    opened["types"] = json!({"retail": {
        "uid": "quest", "region_permission_flags": {"default": "requires_account_visible"},
    }});
    let extra = [
        ("Open", game(json!({"default": "requires_account_visible"}))),
        ("Opened", opened),
        ("Secret", game(json!({"default": "requires_account"}))),
        ("Off", game(json!({"default": "disabled"}))),
        ("NotUs", closed_in("region", "US")),
        ("NotKorea", closed_in("country", "KOR")),
        ("Elsewhere", json!({"name": "saga#NAME", "supported_regions": ["CN"]})),
        ("Global", json!({"name": "saga#NAME", "supported_regions": ["GLOBAL"]})),
        ("Nameless", json!({})),
    ];
    let listed = |region| -> Vec<String> {
        let games = library(&extra, region).into_iter().map(|game| game.id);
        games.filter(|id| !["SG", "SGC", "QST"].contains(&id.as_str())).collect()
    };
    assert_eq!(listed(Region::Us), ["Global", "NotKorea", "Open", "Opened"]);
    assert_eq!(listed(Region::Kr), ["Global", "NotUs", "Open", "Opened"]);
}

#[test]
fn builds_for_developers_are_not_for_players() {
    let definition = |id: &str, category: &str| json!({
        "id": id, "category": category, "product_defaults": {},
    });
    let ids = ["retail", "artbook", "ptr", "saga_ptr_x", "ptr_dev", "beta_rc", "dev", "vendor_1"];
    let types: Map<String, Value> =
        ids.iter().map(|id| ((*id).to_owned(), json!({"uid": id}))).collect();
    let installs: Map<String, Value> =
        ids.iter().map(|id| ((*id).to_owned(), json!({"tact_product": id}))).collect();
    let document = json!({
        "installs": installs,
        "strings": {"default": {"n": "N"}},
        "types": {"definitions": [
            definition("artbook", "cat_live"),
            definition("ptr", "cat_in_development"),
            definition("saga_ptr_x", "cat_in_development"),
            definition("ptr_dev", "cat_in_development"),
            definition("beta_rc", "cat_in_development"),
            definition("dev", "cat_in_development"),
            definition("vendor_1", "cat_vendor"),
        ]},
        "products": [{"id": "N", "base": {"name": "n", "types": types}}],
    });
    let games = assemble(&json!({}), &[document], Region::Us).games();
    assert_eq!(games[0].products, ["retail", "artbook", "ptr", "saga_ptr_x"]);
}

#[test]
fn tabs_for_a_time() {
    let shown = |requires: Value, region| -> Vec<Period> {
        let fragment = json!({"features": [
            {"id": "other", "requires": true},
            {"id": "off", "requires": false},
            {"id": "loop", "requires": {"type": "feature", "id": "loop"}},
            {"id": "party_promo_tab", "requires": requires},
        ]});
        let catalog = assemble(&root(&[]), &[fragment], region);
        assert!(catalog.promotions().iter().all(|promotion| promotion.id == "party"));
        catalog.promotions().iter().flat_map(|promotion| promotion.periods.clone()).collect()
    };
    let days = |begin: u8, end: u8| json!({
        "type": "server_time",
        "begin": format!("1970-01-{begin:02}T00:00:00Z"),
        "end": format!("1970-01-{end:02}T00:00:00Z"),
    });
    let period = |begin: u64, end: u64| Period {
        from: (begin - 1) * 86_400,
        until: (end - 1) * 86_400,
    };
    let with = |part: Value| json!({"all_of": [
        days(2, 5),
        {"type": "random_sample", "fraction": 0.95},
        part,
    ]});
    let not_in = |region: &str| json!({"type": "login_region", "exclude": region});

    let once = shown(with(not_in("CN")), Region::Us);
    assert_eq!(once, [period(2, 5)]);
    assert!(!once[0].contains(86_399) && once[0].contains(86_400));
    assert!(once[0].contains(345_599) && !once[0].contains(345_600));
    assert_eq!(shown(days(2, 5), Region::Us), once);
    assert_eq!(shown(with(not_in("US")), Region::Us), []);

    let twice = json!({"any_of": [days(1, 3), days(4, 9)]});
    assert_eq!(shown(twice.clone(), Region::Us), [period(1, 3), period(4, 9)]);
    assert_eq!(shown(with(twice), Region::Us), [period(2, 3), period(4, 5)]);
    let feature = |id: &str| json!({"type": "feature", "id": id});
    assert_eq!(shown(with(feature("other")), Region::Us), once);
    assert_eq!(shown(with(feature("off")), Region::Us), []);
    assert_eq!(shown(with(feature("loop")), Region::Us), []);

    assert_eq!(shown(json!(false), Region::Us), []);
    assert_eq!(shown(json!(true), Region::Us), [Period::ALWAYS]);
    assert_eq!(shown(json!({"type": "server_time", "end": "soon"}), Region::Us), []);
    assert_eq!(shown(days(5, 2), Region::Us), []);

    let blizzcon = json!({"features": [{"id": "blizzcon_tab", "requires": days(1, 2)}]});
    let catalog = assemble(&root(&[]), &[blizzcon], Region::Us);
    assert_eq!(catalog.promotions()[0].id, "blizzcon");
    assert_eq!(sample().promotions(), []);
}

#[test]
fn a_version_named_for_the_menu_goes_by_that_name() {
    let root = json!({
        "strings": {"default": {"g#NAME": "Saga", "g#NAME_EXTRA": "Saga: Extra"}},
        "installs": {"S": {"tact_product": "sg"}, "X": {"tact_product": "sgx"}},
        "products": [{"id": "SAGA", "base": {"name": "g#NAME", "types": {
            "retail": {"uid": "S"},
            "extra": {"uid": "X", "selector_display_name": "g#NAME_EXTRA"},
        }}}],
    });
    let catalog = assemble(&root, &[], Region::Us);
    assert_eq!(catalog.products["sg"].menu_name, None);
    assert_eq!(catalog.products["sgx"].name.as_deref(), Some("Saga"));
    assert_eq!(catalog.products["sgx"].menu_name.as_deref(), Some("Saga: Extra"));
}

/// What Diablo II: Resurrected's has: a fragment for accounts with a license.
#[test]
fn the_art_of_an_expansion_is_kept_apart() {
    let name = EXPANSION_ART[0];
    let art = json!({
        "fragment_id": name,
        "files": {"default": {"art#LOGO": file("expansion_logo.png")}},
        "products": [{"id": "SG", "base": {"logo": "art#LOGO"}}],
    });
    let catalog = assemble(&root(&[]), &[saga(), art], Region::Us);
    let game = catalog.product("sg").unwrap();
    assert_eq!(name_of(&game.logo), "logo.png");
    let edition = game.editions.iter().find(|edition| edition.id == name).unwrap();
    assert_eq!(name_of(&edition.logo), "expansion_logo.png");
    assert_eq!(edition.background, None);

    // Only this one is had without knowing the licenses, and not where the
    // publisher says it is not for.
    let of = |name: &str| {
        let hash = md5_hex(name.as_bytes());
        json!({"hash": hash, "name": name, "requires": {"all_of": [
            {"not": {"include": "CN", "type": "login_region"}},
            {"licenses": [1], "type": "licenses"},
        ]}})
    };
    let root = json!({"fragments": [of(name), of("other")]});
    assert_eq!(fragment_hashes(&root, Region::Us), [md5_hex(name.as_bytes())]);
    let nowhere = json!({"fragments": [{"hash": md5_hex(b"x"), "name": name, "requires": false}]});
    assert!(fragment_hashes(&nowhere, Region::Us).is_empty());
}
