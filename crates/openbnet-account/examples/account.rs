// SPDX-License-Identifier: GPL-3.0-or-later
//! Drives the account layer from the command line.
//!
//! ```text
//! cargo run -p openbnet-account --example account -- <status|sign-in|library|sign-out> [--data-dir DIR]
//! ```
//!
//! `sign-in` uses openbnet's own sign-in window when it is available and the
//! web browser otherwise; `sign-in --browser` always uses the browser.
//!
//! Never prints cookies: only the profile and the library.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use openbnet_account::{Account, Error, Evidence, Library, Profile, Surface};
use openbnet_core::catalog::TITLES;

const USAGE: &str =
    "usage: account <status|sign-in [--browser]|library|sign-out> [--data-dir DIR]";

fn main() -> ExitCode {
    let mut command = None;
    let mut data_dir = None;
    let mut browser = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => match args.next() {
                Some(dir) => data_dir = Some(PathBuf::from(dir)),
                None => return usage(),
            },
            "--browser" => browser = true,
            "status" | "sign-in" | "library" | "sign-out" if command.is_none() => {
                command = Some(arg)
            }
            _ => return usage(),
        }
    }
    let Some(command) = command else {
        return usage();
    };
    if browser && command != "sign-in" {
        return usage();
    }
    let Some(data_dir) = data_dir.or_else(default_data_dir) else {
        eprintln!("no data directory; pass --data-dir");
        return ExitCode::FAILURE;
    };
    let account = Account::new(&data_dir);

    let result = match command.as_str() {
        "status" => {
            status(&account);
            Ok(())
        }
        "sign-in" => sign_in(&account, browser).map(|profile| {
            println!("signed in");
            print_profile(&profile);
        }),
        "library" => account.refresh_library().map(|library| print_library(&library)),
        _ => account.sign_out().map(|()| println!("signed out")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Signs in in the built-in window, falling back to the browser when that
/// window cannot be opened, or straight in the browser with `--browser`.
fn sign_in(account: &Account, browser: bool) -> Result<Profile, Error> {
    let cancel = AtomicBool::new(false);
    if !browser {
        match account.sign_in(Surface::Window, &cancel) {
            Err(Error::NoWindow(reason)) => {
                eprintln!("built-in sign-in window unavailable ({reason}); using the web browser");
            }
            result => return result,
        }
    }
    account.sign_in(Surface::Browser, &cancel)
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// The same directory the launcher uses.
fn default_data_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "openbnet").map(|dirs| dirs.data_dir().to_owned())
}

fn status(account: &Account) {
    match account.saved_profile() {
        Some(profile) => {
            println!("session stored (not checked with the site)");
            print_profile(&profile);
        }
        None => println!("not signed in"),
    }
    match account.cached_library() {
        Some(library) => {
            println!(
                "cached library: {} entries, fetched at {} (Unix time)",
                library.entries.len(),
                library.fetched_at
            );
            print_owned_titles(&library);
        }
        None => println!("no cached library"),
    }
}

fn print_profile(profile: &Profile) {
    println!(
        "  BattleTag:  {}",
        profile.battle_tag.as_deref().unwrap_or("(unknown)")
    );
    match profile.account_id {
        Some(id) => println!("  account id: {id}"),
        None => println!("  account id: (unknown)"),
    }
}

fn print_library(library: &Library) {
    println!(
        "{:<16} {:<40} {:<12} {:<12} {}",
        "TITLE", "NAME", "EVIDENCE", "STATUS", "REGION"
    );
    for entry in &library.entries {
        let evidence = match entry.evidence {
            Evidence::GameAccount => "game account",
            Evidence::ClassicGame => "classic",
            Evidence::Purchase => "purchase",
        };
        println!(
            "{:<16} {:<40} {:<12} {:<12} {}",
            entry.title.as_deref().unwrap_or("-"),
            entry.name,
            evidence,
            entry.status.as_deref().unwrap_or("-"),
            entry.region.as_deref().unwrap_or("-"),
        );
    }
    println!();
    if !library.skipped.is_empty() {
        println!("could not be read, so games may be missing above:");
        for line in &library.skipped {
            println!("  {line}");
        }
        println!();
    }
    print_owned_titles(library);
}

fn print_owned_titles(library: &Library) {
    println!("catalog titles:");
    for title in TITLES {
        let state = if library.owns(title.id) {
            "owned"
        } else if title.free_to_play {
            "not listed (free to play)"
        } else {
            "not owned"
        };
        println!("  {:<16} {:<32} {state}", title.id, title.name);
    }
}
