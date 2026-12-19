// SPDX-License-Identifier: GPL-3.0-or-later
//! What the shop says about its products to the account that is signed in:
//! its own price, and whether it has the product already. The shop's site
//! asks this for the cards on its pages.

use std::collections::HashMap;

use openbnet_weblogin::Cookie;
use serde::Deserialize;

use crate::{Error, http};

/// Passes through the sign-in service and comes back with a session of the
/// shop, if the cookies sign in there.
const LOGIN_URL: &str = "https://us.shop.battle.net/api/auth/login";
const USER_URL: &str = "https://us.shop.battle.net/api/user-next";
const CARDS_URL: &str = "https://us.shop.battle.net/api/user-browsing-cards";
const PRODUCT_URL: &str = "https://us.shop.battle.net/api/user-product-eligibility";

const PAGE_LIMIT: u64 = 8 * 1024 * 1024;
const JSON_LIMIT: u64 = 1024 * 1024;
/// Longest price worth showing.
const MAX_PRICE: usize = 40;

/// A product of the shop as one account sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShopCard {
    pub owned: bool,
    /// The account has a smaller edition, for which this is an upgrade.
    pub upgrade: bool,
    /// Ready to show: `From $29.99`.
    pub price: Option<String>,
}

/// Asks about the cards `ids`, and about the products whose pages have the
/// names `products`, which are the keys of their answers. The session of the
/// shop lives no longer than this; `cookies` stay as they are.
pub(crate) fn cards(
    cookies: &[Cookie],
    ids: &[String],
    products: &[String],
) -> Result<HashMap<String, ShopCard>, Error> {
    let agent = http::agent();
    http::fill_jar(&agent, cookies, http::unix_now());
    let failed = |url: &str, error: ureq::Error| Error::Http {
        url: url.to_owned(),
        message: error.to_string(),
    };
    let read = |url: &str, limit: u64| {
        let mut response = agent.get(url).call().map_err(|error| failed(url, error))?;
        let body = response.body_mut().with_config().limit(limit).read_to_vec();
        body.map_err(|error| failed(url, error))
    };
    read(LOGIN_URL, PAGE_LIMIT)?;
    if !is_user(&read(USER_URL, JSON_LIMIT)?) {
        return Err(Error::SessionExpired);
    }
    let mut found = HashMap::new();
    for name in products.iter().filter(|name| is_name(name)) {
        // One that the shop no longer has must not cost the others.
        let url = format!("{PRODUCT_URL}?slug={name}&lang={}", openbnet_core::locale::current().dashed);
        let answer = agent.get(&url).call().map(|mut response| {
            let body = response.body_mut().with_config().limit(JSON_LIMIT).read_to_vec();
            (response.status().as_u16(), body.unwrap_or_default())
        });
        let (status, body) = answer.unwrap_or_default();
        if let Some(card) = product(&body) {
            found.insert(name.clone(), card);
        } else {
            eprintln!(
                "openbnet: the shop did not say whether the account has {name} \
                 (HTTP {status}, {} bytes)",
                body.len()
            );
        }
    }
    if ids.is_empty() {
        return Ok(found);
    }
    let question = serde_json::json!({ "cardIds": ids, "lang": openbnet_core::locale::current().dashed }).to_string();
    let mut response = agent
        .post(CARDS_URL)
        .header("Content-Type", "application/json")
        .send(question.as_bytes())
        .map_err(|error| failed(CARDS_URL, error))?;
    match response.status().as_u16() {
        200 => {}
        // Nothing to say about them.
        204 => return Ok(found),
        status => {
            return Err(Error::Http {
                url: CARDS_URL.to_owned(),
                message: format!("HTTP status {status}"),
            });
        }
    }
    let body = response.body_mut().with_config().limit(JSON_LIMIT).read_to_vec();
    found.extend(parse(&body.map_err(|error| failed(CARDS_URL, error))?)?);
    Ok(found)
}

/// The name of a product in the address of its page.
fn is_name(name: &str) -> bool {
    let is_safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    !name.is_empty() && name.len() <= 128 && name.bytes().all(is_safe)
}

/// What the editions of a product are to the account, taken together: one of
/// them is enough to have it. `None` if the shop does not say.
fn product(body: &[u8]) -> Option<ShopCard> {
    let answer: ProductAnswer = serde_json::from_slice(body).ok()?;
    let editions: Vec<Eligibility> =
        answer.products.into_iter().filter_map(|edition| edition.eligibility).collect();
    (!editions.is_empty()).then(|| ShopCard {
        owned: editions.iter().any(|edition| edition.owned == Some(true)),
        upgrade: editions.iter().any(|edition| edition.upgrade == Some(true)),
        price: None,
    })
}

/// Visitors have the ID 0.
fn is_user(body: &[u8]) -> bool {
    let user: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    match &user["id"] {
        serde_json::Value::String(id) => !id.is_empty() && id != "0",
        serde_json::Value::Number(id) => id.as_u64() != Some(0),
        _ => false,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    cms_id: String,
    eligibility: Option<Eligibility>,
    price: Option<Price>,
}

#[derive(Deserialize)]
struct ProductAnswer {
    products: Vec<ProductEdition>,
}

#[derive(Deserialize)]
struct ProductEdition {
    eligibility: Option<Eligibility>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Eligibility {
    owned: Option<bool>,
    upgrade: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Price {
    full_amount: Option<String>,
    discount_amount: Option<String>,
    label_format: Option<String>,
}

fn parse(body: &[u8]) -> Result<HashMap<String, ShopCard>, Error> {
    // Not the parser's message: it may quote the answer.
    let answers: Vec<serde_json::Value> =
        serde_json::from_slice(body).map_err(|_| Error::Format {
            what: "list of products",
            detail: "not a JSON list".to_owned(),
        })?;
    let answers = answers.into_iter().filter_map(|answer| serde_json::from_value(answer).ok());
    Ok(answers
        .map(|answer: Answer| {
            let eligibility = answer.eligibility.unwrap_or_default();
            let card = ShopCard {
                owned: eligibility.owned == Some(true),
                upgrade: eligibility.upgrade == Some(true),
                price: answer.price.and_then(price),
            };
            (answer.cms_id, card)
        })
        .collect())
}

fn price(price: Price) -> Option<String> {
    let amount = price.discount_amount.or(price.full_amount)?;
    let shown = match price.label_format {
        Some(format) if format.contains("{0}") => format.replace("{0}", &amount),
        _ => amount,
    };
    let plain = !shown.trim().is_empty() && !shown.chars().any(char::is_control);
    (plain && shown.chars().count() <= MAX_PRICE).then_some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_prices_and_what_is_owned() {
        let cards = parse(
            br#"[
                {"cmsId":"a","eligibility":null,
                 "price":{"fullAmount":"$10.00","discountAmount":null,"labelFormat":"From {0}"}},
                {"cmsId":"b","eligibility":{"owned":true,"upgrade":null},"price":null},
                {"cmsId":"c","eligibility":{"upgrade":true},
                 "price":{"fullAmount":"$20.00","discountAmount":"$15.00"}},
                {"unknown":1}
            ]"#,
        )
        .unwrap();
        assert_eq!(cards.len(), 3);
        assert_eq!(cards["a"].price.as_deref(), Some("From $10.00"));
        assert!(!cards["a"].owned && cards["b"].owned && cards["c"].upgrade);
        assert_eq!(cards["b"].price, None);
        assert_eq!(cards["c"].price.as_deref(), Some("$15.00"));
        assert!(parse(b"<html>").is_err());
    }

    #[test]
    fn one_edition_is_enough_to_have_a_product() {
        let card = |body: &str| product(body.as_bytes());
        let some = card(
            r#"{"products":[{"id":1,"name":"Saga","eligibility":{"eligible":true,"owned":true,
                    "upgrade":false,"discounted":false,"purchaseLimitDetails":null}},
                {"eligibility":{"upgrade":true},"x":1},{}]}"#,
        );
        let some = some.unwrap();
        assert!(some.owned && some.upgrade);
        let none = card(r#"{"products":[{"eligibility":{"owned":false}}]}"#).unwrap();
        assert!(!none.owned && !none.upgrade);
        // Nothing is known of these.
        assert_eq!(card(r#"{"products":[{"eligibility":null}]}"#), None);
        assert_eq!(card(""), None);
        assert!(is_name("saga-2_gold") && !is_name("a&b") && !is_name(""));
    }

    #[test]
    fn visitors_are_not_users() {
        assert!(!is_user(br#"{"id":"0","country":"USA"}"#));
        assert!(!is_user(b"<html>") && !is_user(b"{}"));
        assert!(is_user(br#"{"id":"77"}"#) && is_user(br#"{"id":77}"#));
    }

    /// Needs the network: `cargo test -p openbnet-account -- --ignored shop`.
    #[test]
    #[ignore]
    fn without_a_session_the_shop_knows_nobody() {
        let ids = ["bltcfa07a20b8dd928b".to_owned()];
        assert!(matches!(cards(&[], &ids, &[]), Err(Error::SessionExpired)));
    }
}
