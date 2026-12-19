// SPDX-License-Identifier: GPL-3.0-or-later
//! Signs in with the stored login, opens a session with the client's own
//! game account, and reports whether the server took it, and what the own
//! account's presence then says: kinds and counts only, no ids or names.
//!
//! `cargo run -p openbnet-social --example session_probe`

use std::time::{Duration, Instant};

use openbnet_social::proto::{self, Writer};
use openbnet_social::rpc::Rpc;

const SESSION: u32 = proto::service("bnet.protocol.session.v2.client.SessionService");
const CREATE_SESSION: u32 = 1;

fn code(program: u64) -> String {
    (program as u32).to_be_bytes().iter().filter(|b| **b != 0).map(|b| *b as char).collect()
}

fn main() {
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
    let games: Vec<(u64, u64)> = connection.game_accounts().to_vec();
    println!("signed in; {} game accounts named", games.len());
    for (high, _) in &games {
        println!("  kind {:#x} region {} program {}", high >> 56, (high >> 32) & 0xff, code(*high));
    }
    let Some(&(high, low)) = games.iter().find(|(high, _)| code(*high) == "App") else {
        println!("no App game account");
        return;
    };
    let handle = Writer::new()
        .number(1, low)
        .number(2, u64::from(u32::from_be_bytes(*b"\0App")))
        .number(3, (high >> 32) & 0xff);
    let request = Writer::new().message(1, handle).finish();
    match Rpc::call(&mut connection, SESSION, CREATE_SESSION, &request) {
        Ok(answer) => {
            let fields = proto::fields(&answer).unwrap_or_default();
            let kinds: Vec<u32> = fields.iter().map(|(field, _)| *field).collect();
            println!("session created; answer fields {kinds:?}");
        }
        Err(error) => println!("session refused: {error}"),
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        match connection.next_call_within(Duration::from_secs(1)) {
            Ok(Some(call)) => println!(
                "call: service {:#010x} method {} ({} bytes)",
                call.service,
                call.method,
                call.body.len()
            ),
            Ok(None) => {}
            Err(error) => {
                println!("ended: {error}");
                break;
            }
        }
    }
}
