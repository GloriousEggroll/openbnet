// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading the account site's JSON.
//!
//! The field names come from the account page's own script, but nobody has
//! seen a signed-in response, so the nesting is a guess. Parsing is
//! therefore tolerant: a named array is looked for at the top level and one
//! level down, unknown fields are ignored, and an entry missing what is
//! needed is skipped rather than failing the whole response.

use openbnet_core::classic::{self, CdKey, Classic};
use openbnet_core::catalog::{self, Title};
use serde_json::{Map, Value};

use crate::Error;
use crate::http::Reply;

/// What `/api/` says about the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ApiState {
    pub authenticated: bool,
    pub account_id: Option<u64>,
}

/// A game account from `/api/games-and-subs`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GameAccount {
    pub title_id: Option<u32>,
    /// The game's name, `localizedGameName`.
    pub name: Option<String>,
    pub status: Option<String>,
    pub region: Option<String>,
    /// The account's own name, `gameAccountName`; only some games name
    /// their accounts.
    pub account_name: Option<String>,
    /// `gameAccountUniqueId.gameAccountId`, or the older top-level
    /// `gameAccountId`.
    pub account_id: Option<u64>,
    /// `gameAccountUniqueId.gameServiceRegionId`.
    pub region_id: Option<u64>,
}

/// A purchase from `/api/transactions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Purchase {
    pub product_title: String,
    /// Every textual status field, for spotting refunds.
    pub statuses: Vec<String>,
}

/// The reply's body as JSON, or [`Error::Format`] naming `what`.
pub(crate) fn json(what: &'static str, reply: &Reply) -> Result<Value, Error> {
    if !reply.is_json() {
        return Err(Error::Format {
            what,
            detail: format!(
                "HTTP {} with content type {} instead of JSON",
                reply.status,
                reply.content_type.as_deref().unwrap_or("(none)")
            ),
        });
    }
    serde_json::from_slice(&reply.body).map_err(|error| Error::Format {
        what,
        detail: format!("HTTP {} with invalid JSON: {error}", reply.status),
    })
}

/// Reads `/api/`, which answers 200 or 401 with the same JSON shape.
pub(crate) fn api_state(reply: &Reply) -> Result<ApiState, Error> {
    const WHAT: &str = "session check";
    let value = json(WHAT, reply)?;
    let object = value.as_object().ok_or_else(|| Error::Format {
        what: WHAT,
        detail: "not a JSON object".to_owned(),
    })?;
    let authenticated = match object.get("authenticated") {
        Some(Value::Bool(authenticated)) => *authenticated,
        _ => {
            return Err(Error::Format {
                what: WHAT,
                detail: "no boolean `authenticated`".to_owned(),
            });
        }
    };
    Ok(ApiState {
        authenticated,
        account_id: object.get("accountId").and_then(as_u64),
    })
}

/// The array called `key` at the top level of `value` or inside one of its
/// top-level objects.
pub(crate) fn find_array<'a>(value: &'a Value, key: &str) -> Option<&'a Vec<Value>> {
    let object = value.as_object()?;
    if let Some(Value::Array(array)) = object.get(key) {
        return Some(array);
    }
    object.values().find_map(|inner| match inner {
        Value::Object(inner) => match inner.get(key) {
            Some(Value::Array(array)) => Some(array),
            _ => None,
        },
        _ => None,
    })
}

/// Game accounts. [`Error::Format`] when the array is missing altogether, so
/// a change of shape shows instead of looking like an empty library.
pub(crate) fn game_accounts(value: &Value) -> Result<Vec<GameAccount>, Error> {
    let array = find_array(value, "gameAccounts").ok_or_else(|| Error::Format {
        what: "games-and-subs",
        detail: "no `gameAccounts` array".to_owned(),
    })?;
    Ok(array
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|entry| {
            let unique = entry.get("gameAccountUniqueId").and_then(Value::as_object);
            let account = GameAccount {
                title_id: entry
                    .get("titleId")
                    .and_then(as_u64)
                    .and_then(|id| u32::try_from(id).ok()),
                name: text(entry, "localizedGameName"),
                status: text(entry, "gameAccountStatus"),
                region: text(entry, "gameAccountRegion"),
                account_name: text(entry, "gameAccountName"),
                account_id: unique
                    .and_then(|unique| unique.get("gameAccountId"))
                    .or_else(|| entry.get("gameAccountId"))
                    .and_then(as_u64),
                region_id: unique
                    .and_then(|unique| unique.get("gameServiceRegionId"))
                    .and_then(as_u64),
            };
            (account.title_id.is_some() || account.name.is_some()).then_some(account)
        })
        .collect())
}

/// Names of classic games; an absent array means none.
pub(crate) fn classic_games(value: &Value) -> Vec<String> {
    find_array(value, "classicGames")
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|entry| text(entry, "localizedGameName"))
        .collect()
}

/// The first CD key listed for `classic`. Only what can be one counts, in
/// whatever way the site wraps it.
pub(crate) fn cd_key(value: &Value, classic: &Classic) -> Option<CdKey> {
    fn find(value: &Value) -> Option<CdKey> {
        match value {
            Value::String(text) => classic::cd_key(text),
            Value::Array(values) => values.iter().find_map(find),
            Value::Object(fields) => fields.values().find_map(find),
            _ => None,
        }
    }
    find_array(value, "classicGames")?
        .iter()
        .filter_map(Value::as_object)
        .filter(|entry| {
            text(entry, "localizedGameName").and_then(|name| classic::named(&name)) == Some(classic)
        })
        .find_map(|entry| ["cdKeys", "cdKey"].iter().find_map(|field| find(entry.get(*field)?)))
}

/// Purchases; an absent array means none.
pub(crate) fn purchases(value: &Value) -> Vec<Purchase> {
    find_array(value, "purchases")
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|entry| {
            Some(Purchase {
                product_title: text(entry, "productTitle")?,
                statuses: ["status", "localizedStatus"]
                    .iter()
                    .filter_map(|key| text(entry, key))
                    .collect(),
            })
        })
        .collect()
}

/// The first string under a key `battleTag`, anywhere in `value`.
pub(crate) fn battle_tag(value: &Value) -> Option<String> {
    match value {
        Value::Object(object) => {
            if let Some(Value::String(tag)) = object.get("battleTag")
                && !tag.trim().is_empty()
            {
                return Some(tag.trim().to_owned());
            }
            object.values().find_map(battle_tag)
        }
        Value::Array(array) => array.iter().find_map(battle_tag),
        _ => None,
    }
}

/// A non-empty string field. Numbers are accepted too, as their text, since
/// fields like a region may be either.
fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    match object.get(key)? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// A non-negative integer, as a JSON number or a string of digits.
fn as_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// The program code a `titleId` stands for: its bytes, big-endian, as
/// ASCII, without leading zero bytes. `None` if that is not a plain
/// alphanumeric code.
pub fn decode_fourcc(title_id: u32) -> Option<String> {
    let bytes = title_id.to_be_bytes();
    let start = bytes.iter().position(|&byte| byte != 0)?;
    let code = &bytes[start..];
    code.iter()
        .all(u8::is_ascii_alphanumeric)
        .then(|| code.iter().map(|&byte| byte as char).collect())
}

/// The catalog product code for a program code. Mostly the code in lower
/// case; a few products were renamed after their program code was fixed.
pub fn product_for_code(code: &str) -> String {
    match code {
        "Fen" => "fenris".to_owned(),
        "WTCG" => "hsb".to_owned(),
        "GRY" => "gryphon".to_owned(),
        "D1" => "drtl".to_owned(),
        "W1" => "war1".to_owned(),
        "W2" => "w2bn".to_owned(),
        _ => code.to_ascii_lowercase(),
    }
}

/// The catalog title a `titleId` belongs to.
pub fn title_for_title_id(title_id: u32) -> Option<&'static Title> {
    let code = decode_fourcc(title_id)?;
    catalog::title_for_product(&product_for_code(&code)).map(|(title, _)| title)
}

/// Prints the shape of the account's subscriptions to stderr, to learn how
/// the site lists one such as Xbox Game Pass: the keys of each entry with the
/// kind of their values, and the words of keys that name a kind or a state.
/// Numbers, ids and dates are never printed.
pub(crate) fn describe_subscriptions(value: &Value) {
    let Some(subscriptions) = find_array(value, "subscriptions") else {
        eprintln!("openbnet: subscriptions: none listed; the reply: {}", layout(value, 0));
        return;
    };
    eprintln!("openbnet: subscriptions: {}", subscriptions.len());
    for (index, entry) in subscriptions.iter().enumerate() {
        eprintln!("openbnet: subscription {index}: {}", shape(entry, 0));
    }
}

/// Only the field names of `value`, two levels deep, and how long its lists
/// are: no values at all.
fn layout(value: &Value, depth: usize) -> String {
    match value {
        Value::Object(map) if depth < 2 => {
            let fields: Vec<String> =
                map.iter().map(|(key, value)| format!("{key}:{}", layout(value, depth + 1))).collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Object(map) => format!("{{{} fields}}", map.len()),
        Value::Array(items) => format!("[{}]", items.len()),
        Value::String(_) => "string".to_owned(),
        Value::Number(_) => "number".to_owned(),
        Value::Bool(_) => "bool".to_owned(),
        Value::Null => "null".to_owned(),
    }
}

fn shape(value: &Value, depth: usize) -> String {
    match value {
        Value::Object(map) if depth < 3 => {
            let fields: Vec<String> = map
                .iter()
                .map(|(key, value)| match value {
                    Value::String(text) if is_wording(key) && !text.chars().any(|c| c == '@') => {
                        format!("{key}={:?}", text.chars().take(40).collect::<String>())
                    }
                    _ => format!("{key}:{}", shape(value, depth + 1)),
                })
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Object(_) => "object".to_owned(),
        Value::Array(items) => match items.first() {
            Some(first) if depth < 3 => format!("[{}; {}]", shape(first, depth + 1), items.len()),
            _ => format!("[{}]", items.len()),
        },
        Value::String(_) => "string".to_owned(),
        Value::Number(_) => "number".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_owned(),
    }
}

/// Keys whose values are the site's words, not the account's data.
fn is_wording(key: &str) -> bool {
    const WORDS: [&str; 9] =
        ["type", "status", "state", "name", "product", "title", "tier", "kind", "category"];
    const PERSONAL: [&str; 6] = ["tag", "account", "email", "user", "date", "time"];
    let key = key.to_ascii_lowercase();
    WORDS.iter().any(|word| key.contains(word))
        && !PERSONAL.iter().any(|word| key.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(status: u16, content_type: &str, body: &str) -> Reply {
        Reply {
            status,
            content_type: Some(content_type.to_owned()),
            body: body.as_bytes().to_vec(),
        }
    }

    fn fourcc(code: &str) -> u32 {
        code.bytes().fold(0, |id, byte| (id << 8) | u32::from(byte))
    }

    #[test]
    fn fourcc_decodes_known_title_ids() {
        assert_eq!(decode_fourcc(22323).as_deref(), Some("W3"));
        assert_eq!(decode_fourcc(21297).as_deref(), Some("S1"));
        assert_eq!(decode_fourcc(21298).as_deref(), Some("S2"));
        assert_eq!(decode_fourcc(5730135).as_deref(), Some("WoW"));
        assert_eq!(decode_fourcc(1095647827).as_deref(), Some("ANBS"));
    }

    #[test]
    fn fourcc_rejects_zero_and_odd_bytes() {
        assert_eq!(decode_fourcc(0), None);
        assert_eq!(decode_fourcc(0x5700_0033), None); // interior zero
        assert_eq!(decode_fourcc(0x57C3_A933), None); // non-ASCII
        assert_eq!(decode_fourcc(0x2020_2020), None); // spaces
    }

    #[test]
    fn title_ids_map_to_catalog_titles() {
        let id = |code| title_for_title_id(fourcc(code)).map(|title| title.id);
        assert_eq!(id("W3"), Some("warcraft3"));
        assert_eq!(id("S1"), Some("starcraft"));
        assert_eq!(id("S2"), Some("starcraft2"));
        assert_eq!(id("WoW"), Some("wow"));
        assert_eq!(id("ANBS"), Some("diablo-immortal"));
        assert_eq!(id("D3"), Some("diablo3"));
        assert_eq!(id("OSI"), Some("diablo2r"));
        assert_eq!(id("Pro"), Some("overwatch"));
        assert_eq!(id("Hero"), Some("heroes"));
        assert_eq!(id("RTRO"), Some("arcade"));
        assert_eq!(id("W1R"), Some("warcraft1r"));
        assert_eq!(id("W2R"), Some("warcraft2r"));
    }

    #[test]
    fn renamed_products_map_through_exceptions() {
        let id = |code| title_for_title_id(fourcc(code)).map(|title| title.id);
        assert_eq!(id("Fen"), Some("diablo4"));
        assert_eq!(id("WTCG"), Some("hearthstone"));
        assert_eq!(id("GRY"), Some("warcraft-rumble"));
        assert_eq!(id("D1"), Some("diablo"));
        assert_eq!(id("W1"), Some("bnet-w1"));
        assert_eq!(id("W2"), Some("bnet-w2"));
    }

    #[test]
    fn unknown_codes_map_to_nothing() {
        assert_eq!(title_for_title_id(fourcc("ZZZZ")), None);
        assert_eq!(title_for_title_id(0), None);
        assert_eq!(product_for_code("App"), "app");
    }

    #[test]
    fn api_state_reads_signed_out_and_signed_in() {
        let signed_out = reply(
            401,
            "application/json;charset=UTF-8",
            r#"{"authenticated":false,"accountId":null,"loginUri":"x","userIp":"192.0.2.1"}"#,
        );
        assert_eq!(
            api_state(&signed_out).unwrap(),
            ApiState {
                authenticated: false,
                account_id: None
            }
        );
        let signed_in = reply(200, "application/json", r#"{"authenticated":true,"accountId":123}"#);
        assert_eq!(
            api_state(&signed_in).unwrap(),
            ApiState {
                authenticated: true,
                account_id: Some(123)
            }
        );
    }

    #[test]
    fn api_state_never_reads_html_as_json() {
        let html = reply(401, "text/html;charset=UTF-8", "{\"authenticated\":true}");
        assert!(matches!(
            api_state(&html),
            Err(Error::Format { what: "session check", .. })
        ));
        let no_flag = reply(200, "application/json", r#"{"accountId":1}"#);
        assert!(matches!(api_state(&no_flag), Err(Error::Format { .. })));
        let broken = reply(200, "application/json", "{");
        assert!(matches!(api_state(&broken), Err(Error::Format { .. })));
    }

    #[test]
    fn game_accounts_at_top_level() {
        let value = json!({
            "gameAccounts": [
                {"titleId": 5730135, "localizedGameName": "World of Warcraft",
                 "gameAccountName": "WoW1", "gameAccountRegion": "US",
                 "gameAccountStatus": "GOOD", "gameAccountId": 1, "extra": [1, 2]}
            ]
        });
        assert_eq!(
            game_accounts(&value).unwrap(),
            [GameAccount {
                title_id: Some(5730135),
                name: Some("World of Warcraft".to_owned()),
                status: Some("GOOD".to_owned()),
                region: Some("US".to_owned()),
                account_name: Some("WoW1".to_owned()),
                account_id: Some(1),
                region_id: None,
            }]
        );
    }

    #[test]
    fn game_accounts_read_the_unique_id() {
        let value = json!({
            "gameAccounts": [
                {"titleId": 5730135, "gameAccountName": "WoW2", "gameAccountRegion": "EU",
                 "gameAccountUniqueId":
                    {"gameAccountId": 42, "gameServiceRegionId": 2, "programId": 5730135}},
                {"titleId": 4613486, "gameAccountName": "",
                 "gameAccountUniqueId": "not an object"}
            ]
        });
        let accounts = game_accounts(&value).unwrap();
        assert_eq!(accounts[0].account_name.as_deref(), Some("WoW2"));
        assert_eq!(accounts[0].account_id, Some(42));
        assert_eq!(accounts[0].region_id, Some(2));
        assert_eq!(accounts[1].account_name, None);
        assert_eq!(accounts[1].account_id, None);
        assert_eq!(accounts[1].region_id, None);
    }

    #[test]
    fn a_subscription_is_described_without_its_data() {
        let entry = json!({"id": 123, "productName": "Some Pass", "status": "ACTIVE",
                           "battleTagName": "Someone#1", "endDate": "2027", "nested": {"a": [1]}});
        let line = shape(&entry, 0);
        assert!(line.contains(r#"productName="Some Pass""#) && line.contains(r#"status="ACTIVE""#));
        assert!(!line.contains("123") && !line.contains("Someone") && !line.contains("2027"));
        assert!(line.contains("nested:{a:[number; 1]}"));
    }

    #[test]
    fn the_layout_has_no_values() {
        let value = json!({"data": {"gameAccounts": [{"name": "Someone"}], "count": 4}});
        assert_eq!(layout(&value, 0), "{data:{count:number, gameAccounts:[1]}}");
    }

    #[test]
    fn game_accounts_nested_one_level() {
        let value = json!({"data": {"subscriptions": [], "gameAccounts": [{"titleId": 22323}]}});
        let accounts = game_accounts(&value).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].title_id, Some(22323));
        assert_eq!(accounts[0].name, None);
    }

    #[test]
    fn game_accounts_skip_unusable_entries() {
        let value = json!({"gameAccounts": [
            "not an object",
            {"gameAccountName": "nothing useful"},
            {"titleId": "21298", "gameAccountRegion": 2},
            {"titleId": -5, "localizedGameName": "Odd Game"},
            {"titleId": 99999999999u64},
            {"titleId": {"nested": true}, "localizedGameName": ["wrong"]}
        ]});
        let accounts = game_accounts(&value).unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].title_id, Some(21298));
        assert_eq!(accounts[0].region.as_deref(), Some("2"));
        assert_eq!(accounts[1].title_id, None);
        assert_eq!(accounts[1].name.as_deref(), Some("Odd Game"));
    }

    #[test]
    fn game_accounts_missing_array_is_a_format_error() {
        for value in [json!({}), json!([]), json!({"gameAccounts": {}}), json!({"a": {"b": {"gameAccounts": []}}})] {
            assert!(matches!(
                game_accounts(&value),
                Err(Error::Format { what: "games-and-subs", .. })
            ));
        }
        assert!(game_accounts(&json!({"gameAccounts": []})).unwrap().is_empty());
    }

    #[test]
    fn cd_keys_are_found_for_the_right_game() {
        let (game, expansion) = ("2468BCDFGHJKMNPRTVWXZ24678", "8642BCDFGHJKMNPRTVWXZ24678");
        let value = json!({"classicGames": [
            {"localizedGameName": "Diablo\u{ae}\u{a0}II: Lord of Destruction\u{ae}", "cdKeys": [{"key": expansion}]},
            {"localizedGameName": "Diablo\u{ae}\u{a0}II", "displayOrder": 1, "cdKeys": ["not one", game]},
        ]});
        let key = |value: &Value, product: &str| cd_key(value, classic::find(product).unwrap());
        assert_eq!(key(&value, "d2").unwrap().reveal(), game);
        assert_eq!(key(&value, "d2lod").unwrap().reveal(), expansion);
        for other in [json!({}), json!({"classicGames": [{"localizedGameName": "Diablo II"}]})] {
            assert_eq!(key(&other, "d2"), None);
        }
    }

    #[test]
    fn non_json_success_is_a_format_error() {
        let html = reply(200, "text/html", "<html></html>");
        assert!(matches!(
            json("classic-games", &html),
            Err(Error::Format { what: "classic-games", .. })
        ));
    }

    #[test]
    fn classic_games_tolerate_shapes() {
        let top = json!({"classicGames": [{"localizedGameName": "Diablo"}, {"x": 1}, {"localizedGameName": ""}]});
        assert_eq!(classic_games(&top), ["Diablo"]);
        let nested = json!({"result": {"classicGames": [{"localizedGameName": "StarCraft", "key": "?"}]}});
        assert_eq!(classic_games(&nested), ["StarCraft"]);
        assert!(classic_games(&json!({"other": []})).is_empty());
    }

    #[test]
    fn purchases_collect_textual_statuses() {
        let value = json!({"page": {"purchases": [
            {"productTitle": "Diablo IV", "date": "2023-06-01", "quantity": 1,
             "status": "Completed", "statusId": 3, "localizedStatus": "Abgeschlossen"},
            {"productTitle": "StarCraft II", "status": 4},
            {"date": "no title"}
        ]}});
        assert_eq!(
            purchases(&value),
            [
                Purchase {
                    product_title: "Diablo IV".to_owned(),
                    statuses: vec!["Completed".to_owned(), "Abgeschlossen".to_owned()],
                },
                Purchase {
                    product_title: "StarCraft II".to_owned(),
                    statuses: vec!["4".to_owned()],
                },
            ]
        );
    }

    #[test]
    fn battle_tag_is_found_at_any_depth() {
        assert_eq!(
            battle_tag(&json!({"account": {"names": [{"battleTag": "Someone#1234"}]}})).as_deref(),
            Some("Someone#1234")
        );
        assert_eq!(battle_tag(&json!({"battleTag": null, "x": 1})), None);
        assert_eq!(battle_tag(&json!({"battleTag": 5})), None);
    }
}
