// SPDX-License-Identifier: GPL-3.0-or-later
//! Connects to the login server with the login openbnet stored, follows the
//! status of the account's friends for a while, as the app would, and prints
//! how many are online, away, busy, offline, in a game or on the mobile app.
//! Counts and program codes only: never names, numbers or times. Changes
//! nothing on the account.
//!
//! `cargo run -p openbnet-social --example presence_probe -- [seconds]`

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use openbnet_social::presence::{self, Presences, Status};
use openbnet_social::proto::{self, Writer};
use openbnet_social::rpc::Rpc;

/// Reads the friends list, read only, for their account numbers.
fn friends(connection: &mut impl Rpc) -> Vec<u64> {
    let service = proto::service("bnet.protocol.friends.v2.client.FriendsService");
    let mut accounts = Vec::new();
    let mut continuation = None;
    loop {
        let mut request = Writer::new();
        if let Some(next) = continuation {
            request = request.number(2, next);
        }
        let Ok(answer) = connection.call(service, 5, &request.finish()) else { break };
        for friend in proto::all_bytes(&answer, 1) {
            accounts.extend(proto::number(friend, 1));
        }
        continuation = proto::number(&answer, 2).filter(|next| *next != 0);
        if continuation.is_none() {
            break;
        }
    }
    accounts
}

fn tally(presences: &Presences, accounts: &[u64]) {
    let mut counts = BTreeMap::new();
    for account in accounts {
        let kind = match presences.get(*account) {
            None => "not told".to_owned(),
            Some(presence) => {
                let status = match presence.status {
                    Status::Online => "online",
                    Status::Away(_) => "away",
                    Status::Busy => "busy",
                    Status::Offline(_) => "offline",
                };
                let code = |game: &presence::Game| presence::program_code(game.program);
                let games: Vec<String> = presence.games.iter().map(code).collect();
                let mobile = if presence.mobile { " mobile" } else { "" };
                format!("{status}{mobile} {games:?}")
            }
        };
        *counts.entry(kind).or_insert(0) += 1;
    }
    for (kind, count) in counts {
        println!("{count:4} {kind}");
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
    let accounts = friends(&mut connection);
    println!("friends: {}", accounts.len());
    let mut presences = Presences::new();
    match presence::subscribe(&mut connection, &accounts) {
        Ok(refused) => println!("subscribed; refused: {}", refused.len()),
        Err(error) => {
            println!("subscribe: {error}");
            return;
        }
    }
    let start = Instant::now();
    let (mut calls, mut changes) = (0, 0);
    while start.elapsed() < Duration::from_secs(seconds) {
        let call = match connection.next_call() {
            Ok(Some(call)) => call,
            Ok(None) => continue,
            Err(error) => {
                println!("ended after {} s: {error}", start.elapsed().as_secs());
                break;
            }
        };
        let Some(changed) = presences.apply(&call) else { continue };
        calls += 1;
        if call.method & 0x3fff_ffff == presence::listener::ON_STATE_CHANGED {
            changes += 1;
        }
        if !changed.new_game_accounts.is_empty() {
            let games = changed.new_game_accounts;
            match presence::subscribe_game_accounts(&mut connection, &mut presences, &games) {
                Ok(refused) => {
                    println!("game accounts: {}, refused {}", games.len(), refused.len())
                }
                Err(error) => println!("game accounts: {error}"),
            }
        }
    }
    println!("presence calls: {calls}, of which changes: {changes}");
    tally(&presences, &accounts);
}
