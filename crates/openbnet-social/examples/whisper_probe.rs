// SPDX-License-Identifier: GPL-3.0-or-later
//! Signs in with the login openbnet stored, opens a session as the app
//! does, and looks at whispers, raw: how many conversations there are (a
//! count and their shape only), then the history of the conversation with
//! one friend, named by BattleTag on the command line, in full.
//!
//! `cargo run -p openbnet-social --example whisper_probe -- Name#1234 [seconds]`
//!
//! Sends nothing and marks nothing read.

use std::time::{Duration, Instant};

use openbnet_social::{friends, proto, session};

const SERVICE: u32 = proto::service("bnet.protocol.whisper.v2.client.WhisperService");

fn shape(message: &[u8]) -> String {
    let Some(fields) = proto::fields(message) else {
        return "unreadable".into();
    };
    let mut seen: Vec<(u32, usize, &str)> = Vec::new();
    for (field, value) in fields {
        let kind = match value {
            proto::Value::Number(_) => "number",
            proto::Value::Bytes(_) => "bytes",
        };
        match seen.iter_mut().find(|(id, _, _)| *id == field) {
            Some(entry) => entry.1 += 1,
            None => seen.push((field, 1, kind)),
        }
    }
    let parts: Vec<String> =
        seen.iter().map(|(id, count, kind)| format!("{id}:{kind}x{count}")).collect();
    parts.join(" ")
}

/// Every field of a message from the chosen conversation, nested ones too.
fn dump(message: &[u8], depth: usize) {
    for (field, value) in proto::fields(message).unwrap_or_default() {
        let pad = "  ".repeat(depth);
        match value {
            proto::Value::Number(number) => println!("{pad}{field}: {number}"),
            proto::Value::Bytes(bytes) => match proto::fields(bytes) {
                Some(inner) if !inner.is_empty() && !bytes.iter().all(|b| b.is_ascii_graphic()) => {
                    println!("{pad}{field}: {{");
                    dump(bytes, depth + 1);
                    println!("{pad}}}");
                }
                _ => println!("{pad}{field}: {:?}", String::from_utf8_lossy(bytes)),
            },
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let tag = args.next().expect("a friend's BattleTag");
    let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(5);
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
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_secs(3) {
        match connection.next_call_within(Duration::from_millis(500)) {
            Ok(Some(call)) => println!("early call: {:#010x} {}", call.service, call.method),
            Ok(None) => break,
            Err(error) => return println!("ended: {error}"),
        }
    }
    let games = connection.game_accounts().to_vec();
    println!("session: {:?}", session::open_session(&mut connection, &games));
    let own = connection.account();
    println!("own account known: {}", own.is_some());

    match connection.call(SERVICE, 1, &[]) {
        Ok(body) => {
            let views = proto::all_bytes(&body, 1);
            println!("subscribe: {} conversations (answer {})", views.len(), shape(&body));
            if let Some(first) = views.first() {
                println!("  one has fields {}", shape(first));
            }
        }
        Err(error) => println!("subscribe: {error}"),
    }

    let list = friends::load(&mut connection).expect("friends");
    let Some(friend) = list.friends.iter().find(|friend| friend.battle_tag == tag) else {
        println!("no such friend among {}", list.friends.len());
        return;
    };
    let peer = friend.account;
    println!("friend found: account {peer}");

    match connection.call(SERVICE, 1, &[]) {
        Ok(body) => {
            for view in proto::all_bytes(&body, 1) {
                if proto::number(view, 1) == Some(peer) {
                    println!("their conversation's view:");
                    dump(view, 1);
                }
            }
        }
        Err(error) => println!("subscribe again: {error}"),
    }

    let request = proto::Writer::new().number(1, peer).finish();
    match connection.call(SERVICE, 3, &request) {
        Ok(body) => {
            println!("history (answer {}):", shape(&body));
            for whisper in proto::all_bytes(&body, 1) {
                println!("whisper {{");
                dump(whisper, 1);
                println!("}}");
            }
            println!("continuation: {:?}", proto::number(&body, 2));
        }
        Err(error) => println!("history: {error}"),
    }
    let options = proto::Writer::new().number(3, 2).number(4, 1);
    let request = proto::Writer::new().number(1, peer).message(2, options).finish();
    match connection.call(SERVICE, 3, &request) {
        Ok(body) => {
            let count = proto::all_bytes(&body, 1).len();
            println!("history of 2, ascending: {count} (answer {})", shape(&body));
            for whisper in proto::all_bytes(&body, 1) {
                let id = proto::bytes(whisper, 1).unwrap_or_default();
                println!("  id {:?} {:?}", proto::number(id, 1), proto::number(id, 2));
            }
            println!("continuation: {:?}", proto::number(&body, 2));
        }
        Err(error) => println!("history of 2: {error}"),
    }

    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        match connection.next_call_within(Duration::from_secs(1)) {
            Ok(Some(call)) => println!(
                "call: {:#010x} {} ({} bytes)",
                call.service,
                call.method,
                call.body.len()
            ),
            Ok(None) => {}
            Err(error) => return println!("ended: {error}"),
        }
    }
}
