// SPDX-License-Identifier: GPL-3.0-or-later
//! Tries `openbnet_social::whisper` against the login server, with the login
//! openbnet stored, in the conversation with one friend named on the
//! command line. Other conversations are only counted.
//!
//! `cargo run -p openbnet-social --example whisper_live -- Name#1234 [steps]`
//!
//! Steps, in this order whatever order they are given in:
//! `send=TEXT` sends TEXT to the friend; `typing` says typing, then
//! stopped; `pages` reads the history a message at a time; `read` marks
//! the conversation read; `listen=SECONDS` waits for the server's calls.

use std::time::{Duration, Instant};

use openbnet_account::LoginConnection;
use openbnet_social::whisper::{self, Event};
use openbnet_social::{friends, session};

fn describe(event: &Event, peer: u64) -> String {
    let about = match event {
        Event::Message { message, .. } | Event::Updated(message) => message.peer,
        Event::Read { peer, .. } | Event::Cleared { peer, .. } | Event::Typing { peer, .. } => {
            *peer
        }
    };
    if about == peer {
        format!("{event:?}")
    } else {
        "about another conversation".into()
    }
}

fn drain(connection: &mut LoginConnection, peer: u64, seconds: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        match connection.next_call_within(Duration::from_millis(500)) {
            Ok(Some(call)) => match whisper::event(&call) {
                Some(event) => println!(
                    "  [{:.1}s] whisper call {}: {}",
                    start.elapsed().as_secs_f32(),
                    call.method,
                    describe(&event, peer)
                ),
                None => println!(
                    "  [{:.1}s] call {:#010x} {} ({} bytes)",
                    start.elapsed().as_secs_f32(),
                    call.service,
                    call.method,
                    call.body.len()
                ),
            },
            Ok(None) => {}
            Err(error) => return println!("ended: {error}"),
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let tag = args.next().expect("a friend's BattleTag");
    let steps: Vec<String> = args.collect();
    let step = |name: &str| {
        steps.iter().find_map(|step| {
            let (key, value) = step.split_once('=').unwrap_or((step, ""));
            (key == name).then(|| value.to_owned())
        })
    };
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
    let start = Instant::now();
    println!("signed in");
    let games = connection.game_accounts().to_vec();
    println!("session asked: {:?}", session::open_session(&mut connection, &games));
    let first = whisper::subscribe(&mut connection);
    println!("subscribe at once: {:?}", first.as_ref().map(Vec::len));
    let mut conversations = first.ok();
    let mut created = false;
    while conversations.is_none() && start.elapsed() < Duration::from_secs(15) {
        match connection.next_call_within(Duration::from_millis(500)) {
            Ok(Some(call)) => {
                println!(
                    "  [{:.1}s] call {:#010x} {}",
                    start.elapsed().as_secs_f32(),
                    call.service,
                    call.method
                );
                created |= whisper::is_session_created(&call);
            }
            Ok(None) => {}
            Err(error) => return println!("ended: {error}"),
        }
        if created {
            let again = whisper::subscribe(&mut connection);
            println!(
                "  [{:.1}s] subscribe once created: {:?}",
                start.elapsed().as_secs_f32(),
                again.as_ref().map(Vec::len)
            );
            conversations = again.ok();
            break;
        }
    }
    let Some(conversations) = conversations else { return println!("never subscribed") };
    let unread = conversations.iter().filter(|c| c.unread()).count();
    println!("{} conversations, {unread} unread", conversations.len());

    let list = friends::load(&mut connection).expect("friends");
    let Some(friend) = list.friends.iter().find(|friend| friend.battle_tag == tag) else {
        return println!("no such friend among {}", list.friends.len());
    };
    let peer = friend.account;
    let theirs = conversations.iter().find(|c| c.peer == peer);
    println!("their conversation: {theirs:?} unread {:?}", theirs.map(|c| c.unread()));

    match whisper::history(&mut connection, peer, 0, None) {
        Ok(page) => {
            let (count, more) = (page.messages.len(), page.continuation);
            println!("history: {count} messages, continuation {more:?}");
            for message in &page.messages {
                println!("  {message:?}");
            }
        }
        Err(error) => println!("history: {error}"),
    }

    if let Some(text) = step("send") {
        println!("send: {:?}", whisper::send(&mut connection, peer, &text));
        drain(&mut connection, peer, 5);
    }
    if step("typing").is_some() {
        println!("typing on: {:?}", whisper::set_typing(&mut connection, peer, true));
        drain(&mut connection, peer, 2);
        println!("typing off: {:?}", whisper::set_typing(&mut connection, peer, false));
        drain(&mut connection, peer, 2);
    }
    if step("pages").is_some() {
        let mut continuation = None;
        for number in 1..=6 {
            match whisper::history(&mut connection, peer, 1, continuation) {
                Ok(page) => {
                    let texts: Vec<&str> = page.messages.iter().map(|m| m.text.as_str()).collect();
                    println!("page {number}: {texts:?} continuation {:?}", page.continuation);
                    continuation = page.continuation;
                    if continuation.is_none() {
                        break;
                    }
                }
                Err(error) => {
                    println!("page {number}: {error}");
                    break;
                }
            }
        }
    }
    if let Some(times) = step("options") {
        // `from,until,max,order` of `GetEventOptions`, `-` for none, one
        // set after another separated by `/`.
        for set in times.split('/') {
            let mut options = openbnet_social::proto::Writer::new();
            for (field, value) in (1..).zip(set.split(',')) {
                if let Ok(value) = value.parse() {
                    options = options.number(field, value);
                }
            }
            let request =
                openbnet_social::proto::Writer::new().number(1, peer).message(2, options).finish();
            match connection.call(whisper::SERVICE, whisper::GET_WHISPER_HISTORY, &request) {
                Ok(answer) => {
                    let texts: Vec<String> = openbnet_social::proto::all_bytes(&answer, 1)
                        .into_iter()
                        .map(|w| openbnet_social::proto::string(w, 5).unwrap_or("").to_owned())
                        .collect();
                    let more = openbnet_social::proto::number(&answer, 2);
                    println!("options {set}: {texts:?} continuation {more:?}");
                }
                Err(error) => println!("options {set}: {error}"),
            }
        }
    }
    if step("read").is_some() {
        println!("mark read: {:?}", whisper::mark_read(&mut connection, peer));
        drain(&mut connection, peer, 3);
    }
    if let Some(seconds) = step("listen") {
        drain(&mut connection, peer, seconds.parse().unwrap_or(10));
    }
    println!("done after {:.1}s", start.elapsed().as_secs_f32());
}
