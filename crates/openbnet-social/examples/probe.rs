// SPDX-License-Identifier: GPL-3.0-or-later
//! Connects to the login server with the login openbnet stored, listens for
//! a while, and prints what kinds of call the server makes: their service,
//! method and size only, never their content.
//!
//! `cargo run -p openbnet-social --example probe -- [seconds]`

use std::time::{Duration, Instant};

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
    println!("signed in; account number known: {}", connection.account().is_some());
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        match connection.next_call() {
            Ok(Some(call)) => {
                println!("call: service {:#010x} method {} ({} bytes)", call.service, call.method, call.body.len());
            }
            Ok(None) => {}
            Err(error) => {
                println!("ended: {error}");
                break;
            }
        }
    }
}
