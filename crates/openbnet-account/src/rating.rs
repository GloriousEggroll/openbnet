// SPDX-License-Identifier: GPL-3.0-or-later
//! The age rating of a product, from the data inside its page in the shop.
//! The page is the same for everyone, so it is asked for without a session.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::Error;
use crate::http::{Http, Web};

const PAGE_LIMIT: u64 = 8 * 1024 * 1024;
/// More than any rating has; what is beyond is not one.
const MAX_WORDS: usize = 12;
const MAX_WORD: usize = 60;

/// What a ratings board says about a game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rating {
    /// Address of the board's symbol.
    pub image: String,
    /// What the game contains, then how it is used online, and so on.
    pub groups: Vec<Vec<String>>,
}

/// Reads the rating from the shop's page at `url`. `None` if it has none.
pub fn rating(url: &str) -> Result<Option<Rating>, Error> {
    // The shop sends visitors through its sign-in and back, which takes
    // cookies. These are forgotten afterwards.
    let reply = Web::default().get(url, &mut Vec::new(), PAGE_LIMIT)?;
    if reply.status != 200 {
        return Err(Error::Http {
            url: url.to_owned(),
            message: format!("HTTP status {}", reply.status),
        });
    }
    Ok(parse(&String::from_utf8_lossy(&reply.body)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Board {
    image_url: String,
    #[serde(default)]
    content_groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    #[serde(default)]
    position: i64,
    contents: Vec<Content>,
}

#[derive(Deserialize)]
struct Content {
    #[serde(default)]
    position: i64,
    name: String,
}

fn parse(page: &str) -> Option<Rating> {
    const KEY: &str = "\"ratingsMap\":";
    let data = data(page);
    let map = &data[data.find(KEY)? + KEY.len()..];
    let mut values = serde_json::Deserializer::from_str(map).into_iter();
    // By edition, which all have the rating of the game.
    let editions: BTreeMap<String, Vec<Board>> = values.next()?.ok()?;
    let mut board = editions.into_values().flatten().next()?;
    board.content_groups.sort_by_key(|group| group.position);
    let mut left = MAX_WORDS;
    let groups = board.content_groups.into_iter().map(|mut group| {
        group.contents.sort_by_key(|content| content.position);
        let words = group.contents.into_iter().map(|content| content.name.trim().to_owned());
        let words = words.filter(|word| is_word(word)).take(left).collect::<Vec<_>>();
        left -= words.len();
        words
    });
    Some(Rating {
        image: board.image_url,
        groups: groups.filter(|words| !words.is_empty()).collect(),
    })
}

fn is_word(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= MAX_WORD && !word.chars().any(char::is_control)
}

/// The data that the page hands to its scripts. It comes in pieces, each a
/// string in a call, which may end anywhere.
fn data(page: &str) -> String {
    const CALL: &str = "self.__next_f.push([1,";
    let pieces = page.split(CALL).skip(1);
    let piece = |text| serde_json::Deserializer::from_str(text).into_iter::<String>().next();
    pieces.filter_map(|text| piece(text)?.ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page with `data` in two pieces.
    fn page(data: &str) -> String {
        let (first, second) = data.split_at(data.len() / 2);
        let call = |piece: &str| {
            let piece = serde_json::to_string(piece).unwrap();
            format!("<script>self.__next_f.push([1,{piece}])</script>")
        };
        format!("<html>{}{}</html>", call(first), call(second))
    }

    #[test]
    fn reads_the_symbol_and_the_words_in_order() {
        let data = r#"7:["$",{"a":1,"ratingsMap":{"5|_":[{"imageUrl":"https://a.example/t.png",
            "referenceUrl":"","contentGroups":[
              {"position":2,"contents":[{"position":1,"name":"Users Interact"}]},
              {"position":1,"contents":[{"position":9,"name":"Mild Peril"},
                {"position":3,"name":"Cartoon \"Magic\""},{"position":4,"name":" "}]}
            ]}]},"b":2}]"#;
        let rating = parse(&page(data)).unwrap();
        assert_eq!(rating.image, "https://a.example/t.png");
        assert_eq!(rating.groups[0], ["Cartoon \"Magic\"", "Mild Peril"]);
        assert_eq!(rating.groups[1], ["Users Interact"]);
    }

    #[test]
    fn a_page_may_have_no_rating() {
        let pending = r#"{"ratingsMap":{"5|_":[{"imageUrl":"https://a.example/p.png"}]}}"#;
        assert_eq!(parse(&page(pending)).unwrap().groups.len(), 0);
        assert_eq!(parse(&page(r#"{"ratingsMap":{}}"#)), None);
        assert_eq!(parse(&page(r#"{"ratingsMap":null}"#)), None);
        assert_eq!(parse("<html></html>"), None);
    }
}
