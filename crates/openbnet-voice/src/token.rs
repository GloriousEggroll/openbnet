// SPDX-License-Identifier: GPL-3.0-or-later
//! What a Vivox access token says in the open: three parts with dots
//! between them, the middle one JSON in the alphabet of base64 for
//! addresses. Vivox's documentation gives the names: `iss` who issued it,
//! `f` the address of the account it is for, `t` that of the channel.
//!
//! A token is a password: what is read here is not to be printed.

/// The text under `name`.
pub fn claim(token: &str, name: &str) -> Option<String> {
    let claims: serde_json::Value = serde_json::from_slice(&decoded(token.split('.').nth(1)?)?).ok()?;
    claims.get(name)?.as_str().filter(|text| !text.is_empty()).map(str::to_owned)
}

/// The account's name as the library takes it, `.issuer.name.`. Battle.net
/// gives only the last part of it; the token has it all.
pub fn account(given: &str, token: &str) -> String {
    let named = claim(token, "f").map(|address| bare(&address).to_owned());
    if let Some(name) = named.filter(|name| is_full(name)) {
        return name;
    }
    let given = bare(given);
    match claim(token, "iss") {
        Some(issuer) if !is_full(given) => format!(".{issuer}.{given}."),
        _ => given.to_owned(),
    }
}

/// The library refuses any other with "Invalid Argument".
fn is_full(name: &str) -> bool {
    name.len() > 2 && name.starts_with('.') && name.ends_with('.')
}

/// A name without the address around it.
fn bare(address: &str) -> &str {
    let name = address.strip_prefix("sip:").unwrap_or(address);
    name.split('@').next().unwrap_or(name)
}

fn decoded(text: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut bits, mut count) = (Vec::new(), 0u32, 0);
    for digit in text.trim_end_matches('=').bytes() {
        let value = match digit {
            b'A'..=b'Z' => digit - b'A',
            b'a'..=b'z' => digit - b'a' + 26,
            b'0'..=b'9' => digit - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(value)) & 0xffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `{"iss":"made","f":"sip:.made.up-1.@voice.example"}`
    const FULL: &str =
        "e30.eyJpc3MiOiJtYWRlIiwiZiI6InNpcDoubWFkZS51cC0xLkB2b2ljZS5leGFtcGxlIn0.c2ln";
    /// `{"iss":"made"}`
    const ISSUER: &str = "e30.eyJpc3MiOiJtYWRlIn0.c2ln";

    #[test]
    fn the_account_is_the_one_the_token_is_for() {
        assert_eq!(account("up-1", FULL), ".made.up-1.");
        assert_eq!(account("up-1", ISSUER), ".made.up-1.");
        assert_eq!(account(".made.up-1.", ISSUER), ".made.up-1.");
        // A token that says nothing changes nothing.
        assert_eq!(account("sip:.made.up.@voice.example", "x"), ".made.up.");
        assert_eq!(account("up", "a.!.b"), "up");
    }
}
