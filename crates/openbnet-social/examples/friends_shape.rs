// SPDX-License-Identifier: GPL-3.0-or-later
//! Signs in with the login openbnet stored, asks the friends service for the
//! friends and invitations, and prints the shape of the answers: counts,
//! field numbers and attribute names. Never names, BattleTags, numbers or
//! notes. Reads only: changes nothing on the account.
//!
//! `cargo run -p openbnet-social --example friends_shape -- [seconds]`

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use openbnet_social::proto::{self, Value, Writer};

const FRIENDS: u32 = proto::service("bnet.protocol.friends.v2.client.FriendsService");
const CONNECTION: u32 = proto::service("bnet.protocol.connection.ConnectionService");

/// Which fields messages had, and how often.
fn shape(messages: &[&[u8]]) -> BTreeMap<u32, usize> {
    let mut seen = BTreeMap::new();
    for message in messages {
        let mut once = std::collections::BTreeSet::new();
        for (field, _) in proto::fields(message).unwrap_or_default() {
            once.insert(field);
        }
        for field in once {
            *seen.entry(field).or_default() += 1;
        }
    }
    seen
}

/// The names of attributes in `field` and which value fields they use.
fn attributes(messages: &[&[u8]], field: u32) -> BTreeMap<String, BTreeMap<u32, usize>> {
    let mut seen: BTreeMap<String, BTreeMap<u32, usize>> = BTreeMap::new();
    for message in messages {
        for attribute in proto::all_bytes(message, field) {
            let name = proto::string(attribute, 1).unwrap_or("?").to_owned();
            let value = proto::bytes(attribute, 2).unwrap_or_default();
            let entry = seen.entry(name).or_default();
            for (kind, _) in proto::fields(value).unwrap_or_default() {
                *entry.entry(kind).or_default() += 1;
            }
        }
    }
    seen
}

fn list(connection: &mut openbnet_account::LoginConnection, method: u32, what: &str) {
    let request = if method == 5 {
        Writer::new().message(1, Writer::new().number(1, 1)).finish()
    } else {
        Vec::new()
    };
    match connection.call(FRIENDS, method, &request) {
        Ok(answer) => {
            let items = proto::all_bytes(&answer, 1);
            println!("{what}: {} items; answer fields {:?}", items.len(), shape(&[&answer]));
            if method != 5 {
                println!("  more to come: {}", proto::number(&answer, 2).is_some_and(|n| n != 0));
            }
            println!("  item fields (field: count) {:?}", shape(&items));
            println!("  attributes (name: value field: count) {:?}", attributes(&items, 5));
            if method == 5 {
                let tagged = items
                    .iter()
                    .filter(|item| proto::string(item, 3).is_some_and(|tag| tag.contains('#')))
                    .count();
                let levels: Vec<_> = items.iter().filter_map(|i| proto::number(i, 2)).collect();
                let mut by_level = BTreeMap::<u64, usize>::new();
                for level in levels {
                    *by_level.entry(level).or_default() += 1;
                }
                println!("  BattleTags with #: {tagged}; levels {by_level:?}");
                let times = items.iter().filter(|i| proto::number(i, 6).is_some_and(|t| {
                    (1_000_000_000..2_000_000_000).contains(&t)
                }));
                println!("  creation times in seconds: {}", times.count());
                println!("  more to come: {}", proto::number(&answer, 2).is_some_and(|n| n != 0));
                let mut groups = BTreeMap::<(usize, Option<u64>), usize>::new();
                for item in &items {
                    let found: Vec<_> = proto::all_bytes(item, 5)
                        .into_iter()
                        .filter(|a| proto::string(a, 1) == Some("group_membership"))
                        .map(|a| proto::bytes(a, 2).and_then(|v| proto::number(v, 6)))
                        .collect();
                    if !found.is_empty() {
                        *groups.entry((found.len(), found[0])).or_default() += 1;
                    }
                }
                println!("  group_membership (attributes per friend, value): friends {groups:?}");
            } else {
                for (index, item) in items.iter().enumerate() {
                    let inner: Vec<_> = proto::fields(item)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|(field, value)| match value {
                            Value::Bytes(bytes) => Some((field, shape(&[bytes]))),
                            Value::Number(_) => None,
                        })
                        .collect();
                    println!("  item {index}: inner messages {inner:?}");
                }
            }
        }
        Err(error) => println!("{what}: {error}"),
    }
}

fn main() {
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let home = std::path::PathBuf::from(std::env::var_os("HOME").expect("HOME"));
    let account = openbnet_account::Account::new(&home.join(".local/share/openbnet"));
    // Run on purpose, to talk to the login server: whoever does has chosen to.
    account.use_services(true);
    let mut connection = match account.login_connection() {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("could not sign in: {error}");
            std::process::exit(1);
        }
    };
    println!("signed in");
    match connection.call(FRIENDS, 1, &[]) {
        Ok(answer) => println!("subscribe: ok, {} bytes", answer.len()),
        Err(error) => println!("subscribe: {error}"),
    }
    list(&mut connection, 5, "friends");
    list(&mut connection, 4, "received invitations");
    list(&mut connection, 3, "sent invitations");
    // Its Echo (method 3) gets a client disconnected; KeepAlive is not answered.
    match connection.send(CONNECTION, 5, &[]) {
        Ok(()) => println!("keep-alive sent"),
        Err(error) => println!("keep-alive: {error}"),
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        match connection.next_call() {
            Ok(Some(call)) => println!(
                "call at {}s: service {:#010x} method {} ({} bytes)",
                start.elapsed().as_secs(),
                call.service,
                call.method,
                call.body.len()
            ),
            Ok(None) => {}
            Err(error) => {
                println!("ended at {}s: {error}", start.elapsed().as_secs());
                return;
            }
        }
    }
    match connection.call(FRIENDS, 3, &[]) {
        Ok(_) => println!("still answering after {}s", start.elapsed().as_secs()),
        Err(error) => println!("not answering: {error}"),
    }
}
