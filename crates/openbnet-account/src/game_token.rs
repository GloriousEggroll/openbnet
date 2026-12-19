// SPDX-License-Identifier: GPL-3.0-or-later
//! Tokens that sign a program in, and the sign-in page that ends with one.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

use openbnet_weblogin::Pages;

use crate::Error;
use crate::signin::{self, Clock};

/// The sign-in page of the client, as the login server names it. It ends at
/// an address with a token in it.
pub(crate) const SIGN_IN_URL: &str =
    "https://us.account.battle.net/login/en/?externalChallenge=login&app=app";

/// Signs in without a password, so treat it like one: hand it to the game it
/// is for and nothing else. `Debug` does not show it.
#[derive(Clone, PartialEq, Eq)]
pub struct GameToken(String);

impl GameToken {
    pub(crate) fn new(secret: String) -> GameToken {
        GameToken(secret)
    }

    /// `None` if `token` does not look like one.
    pub fn parse(token: &str) -> Option<GameToken> {
        let plain = token.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        (plain && (16..=128).contains(&token.len())).then(|| GameToken(token.to_owned()))
    }

    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for GameToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GameToken(..)")
    }
}

/// Polls until the window has been given a token, and returns it.
/// `note` gets the pages it was on, without anything secret.
pub(crate) fn wait(
    pages: &mut dyn Pages,
    clock: &dyn Clock,
    cancel: &AtomicBool,
    note: &mut dyn FnMut(String),
) -> Result<GameToken, Error> {
    let start = clock.now();
    let mut shown = String::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if clock.now().duration_since(start) >= signin::SIGN_IN_TIMEOUT {
            return Err(Error::TimedOut);
        }
        let urls = pages.urls().map_err(signin::browser_error)?;
        if let Some(token) = urls.iter().find_map(|url| token_in(url)) {
            note("the site gave a token".to_owned());
            return Ok(token);
        }
        let places = urls.iter().map(|url| outline(url)).collect::<Vec<_>>().join(" | ");
        if places != shown {
            note(format!("page: {places}"));
            shown = places;
        }
        clock.sleep(signin::POLL_INTERVAL);
    }
}

/// `url` with the names of its parameters only: the values are secrets.
fn outline(url: &str) -> String {
    let (page, query) = url.split_once('?').unwrap_or((url, ""));
    let page = page.split('#').next().unwrap_or_default();
    let query = query.split('#').next().unwrap_or_default();
    let names: Vec<&str> =
        query.split('&').filter_map(|pair| Some(pair.split_once('=')?.0)).collect();
    if names.is_empty() { page.to_owned() } else { format!("{page} ({})", names.join(", ")) }
}

/// The `ST` parameter of `url`, if it looks like a token.
fn token_in(url: &str) -> Option<GameToken> {
    let (_, query) = url.split('#').next()?.split_once('?')?;
    query.split('&').find_map(|pair| pair.strip_prefix("ST=")).and_then(GameToken::parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "US-0123456789abcdef0123456789abcdef-123456789";

    #[test]
    fn finds_the_token_in_the_final_address() {
        let url = format!("https://account.battle.net/?ST={TOKEN}&flowTrackingId=x#top");
        assert_eq!(token_in(&url).unwrap().secret(), TOKEN);
        for url in [
            "https://us.account.battle.net/login/en/password?app=app",
            "https://account.battle.net/",
            "https://account.battle.net/?ST=",
            "https://account.battle.net/?ST=US-01%220123456789abcdef",
            "https://account.battle.net/?LAST=US-0123456789abcdef0123",
        ] {
            assert_eq!(token_in(url), None, "{url}");
        }
    }

    #[test]
    fn notes_have_no_secrets() {
        let url = format!("https://a.example/x?ST={TOKEN}&app=WoW#secret");
        assert_eq!(outline(&url), "https://a.example/x (ST, app)");
        assert_eq!(outline("https://a.example/x#secret"), "https://a.example/x");
    }

    #[test]
    fn debug_hides_the_token() {
        assert_eq!(format!("{:?}", GameToken(TOKEN.to_owned())), "GameToken(..)");
    }
}
