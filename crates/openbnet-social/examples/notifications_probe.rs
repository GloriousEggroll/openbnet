// SPDX-License-Identifier: GPL-3.0-or-later
//! Signs in with the login openbnet stored and asks, read only, for what the
//! bell would show: the friend requests waiting and the whisper
//! conversations with something unread. Then listens for a while. Prints
//! counts, field numbers and sizes only, never names, ids or text.
//!
//! `cargo run -p openbnet-social --example notifications_probe -- [seconds]`
//!
//! Marks nothing read and dismisses nothing: it never calls
//! `AdvanceViewTime`, `AdvanceClearTime` or anything that answers a request.

use std::time::{Duration, Instant};

use openbnet_social::notifications::{self, Notifications};
use openbnet_social::proto;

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

fn main() {
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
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
    // The server finishes signing in with calls of its own; whispers may
    // need that done.
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_secs(3) {
        match connection.next_call() {
            Ok(Some(call)) => println!("early call: {:#010x} {}", call.service, call.method),
            Ok(None) => break,
            Err(error) => {
                println!("ended: {error}");
                return;
            }
        }
    }

    let subscribed =
        connection.call(notifications::FRIENDS_SERVICE, notifications::FRIENDS_SUBSCRIBE, &[]);
    println!("friends subscribe: {:?}", subscribed.map(|body| body.len()));

    let requests = connection.call(
        notifications::FRIENDS_SERVICE,
        notifications::GET_RECEIVED_INVITATIONS,
        &[],
    );
    match &requests {
        Ok(body) => {
            let invitations = proto::all_bytes(body, 1);
            println!("received invitations: {} (answer {})", invitations.len(), shape(body));
            let more = proto::number(body, 2).is_some_and(|next| next != 0);
            println!("  says there are more pages: {more}");
            if let Some(first) = invitations.first() {
                println!("  one invitation has fields {}", shape(first));
            }
        }
        Err(error) => println!("received invitations: {error}"),
    }

    let whispers =
        connection.call(notifications::WHISPER_SERVICE, notifications::WHISPER_SUBSCRIBE, &[]);
    match &whispers {
        Ok(body) => {
            let views = proto::all_bytes(body, 1);
            println!("whisper conversations: {} (answer {})", views.len(), shape(body));
            if let Some(first) = views.first() {
                println!("  one conversation has fields {}", shape(first));
                if let Some(marker) = proto::bytes(first, 2) {
                    println!("  its view marker has fields {}", shape(marker));
                    let digits = proto::number(marker, 2).map(|n| n.to_string().len());
                    println!("  digits of its last message time: {digits:?}");
                }
            }
        }
        Err(error) => println!("whisper conversations: {error}"),
    }

    let mut bell = Notifications::new();
    match notifications::load(&mut connection) {
        Ok(loaded) => {
            bell.replace(loaded);
            let kinds: Vec<_> = bell.list().iter().map(|n| n.kind()).collect();
            println!("loaded {} notifications, {} unread", kinds.len(), bell.unread_count());
            for kind in [notifications::Kind::FriendRequest, notifications::Kind::Whisper] {
                println!("  {kind:?}: {}", kinds.iter().filter(|k| **k == kind).count());
            }
        }
        Err(error) => println!("load: {error}"),
    }

    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        match connection.next_call() {
            Ok(Some(call)) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                let changes = match notifications::from_server_call(&call, now) {
                    Some(changes) => {
                        let described: Vec<String> =
                            changes.iter().map(|change| change.describe()).collect();
                        format!("[{}]", described.join(", "))
                    }
                    None => "not a notification".into(),
                };
                println!(
                    "call: service {:#010x} method {} ({} bytes) -> {changes}",
                    call.service,
                    call.method,
                    call.body.len(),
                );
            }
            Ok(None) => {}
            Err(error) => {
                println!("ended: {error}");
                break;
            }
        }
    }
}
