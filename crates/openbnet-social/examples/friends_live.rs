// SPDX-License-Identifier: GPL-3.0-or-later
//! Loads the friends list as openbnet does, then keeps the connection open
//! for a while, asking the server something every few minutes to show that
//! it still answers. Prints counts, kinds of change and times only: never
//! names, BattleTags, numbers or notes. Reads only: changes nothing on the
//! account.
//!
//! `cargo run -p openbnet-social --example friends_live -- [minutes]`

use std::time::{Duration, Instant};

use openbnet_social::friends::{self, Event};

const CHECK_EVERY: Duration = Duration::from_secs(180);

fn kind(event: &Event) -> String {
    match event {
        Event::Added(items) => format!("added {}", items.len()),
        Event::Removed(items) => format!("removed {}", items.len()),
        Event::Updated(items) => format!("updated {}", items.len()),
        Event::InvitationAdded(items) => format!("request added {}", items.len()),
        Event::InvitationRemoved(items) => format!("request removed {}", items.len()),
    }
}

fn main() {
    let minutes: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1);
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
    let mut list = match friends::load(&mut connection) {
        Ok(list) => list,
        Err(error) => {
            eprintln!("could not load the friends: {error}");
            std::process::exit(1);
        }
    };
    let count = |list: &friends::Friends| {
        let favorites = list.friends.iter().filter(|f| f.favorite).count();
        let notes = list.friends.iter().filter(|f| f.note.is_some()).count();
        let since = list.friends.iter().filter(|f| f.since.is_some()).count();
        let tagged = list.friends.iter().filter(|f| f.battle_tag.contains('#')).count();
        format!(
            "{} friends ({favorites} favorites, {notes} with notes, {since} with a date, \
             {tagged} BattleTags with #), {} received and {} sent requests",
            list.friends.len(),
            list.received().count(),
            list.invitations.len() - list.received().count(),
        )
    };
    println!("loaded: {}", count(&list));

    let start = Instant::now();
    let mut checked = Instant::now();
    while start.elapsed() < Duration::from_secs(minutes * 60) {
        let at = start.elapsed().as_secs();
        match connection.next_call() {
            Ok(Some(call)) => match friends::event(&call) {
                Some(event) => {
                    println!("{at}s: friends: {}", kind(&event));
                    list.apply(&event);
                }
                None => println!(
                    "{at}s: other call: service {:#010x} method {} ({} bytes)",
                    call.service,
                    call.method,
                    call.body.len()
                ),
            },
            Ok(None) => {}
            Err(error) => {
                println!("{at}s: ended: {error}; open: {}", connection.is_open());
                std::process::exit(2);
            }
        }
        if checked.elapsed() >= CHECK_EVERY {
            checked = Instant::now();
            match friends::invitations(&mut connection) {
                Ok(_) => println!("{at}s: still answering"),
                Err(error) => println!("{at}s: not answering: {error}"),
            }
        }
    }
    let open = connection.is_open();
    println!("after {}s: open {open}; {}", start.elapsed().as_secs(), count(&list));
}
