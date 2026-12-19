// SPDX-License-Identifier: GPL-3.0-or-later
//! Signs in with the stored login, opens a session, subscribes to the
//! account's groups and reports their shape: counts, field numbers, types
//! and lengths, never names, members or messages, except of a group the
//! friend whose BattleTag is given is in too.
//!
//! `cargo run -p openbnet-social --example club_probe -- 'Name#1234'`

use std::time::{Duration, Instant};

use openbnet_social::proto::{self, Value, Writer};
use openbnet_social::rpc::Rpc;
use openbnet_social::{friends, session};

const MEMBERSHIP: u32 = proto::service("bnet.protocol.club.v1.ClubMembershipService");
const CLUB: u32 = proto::service("bnet.protocol.club.v1.ClubService");

/// The fields of a message, by number and kind, with numbers shown but
/// strings and bytes only by their length.
fn shape(message: &[u8], depth: usize) -> String {
    let Some(fields) = proto::fields(message) else {
        return format!("<{} bytes>", message.len());
    };
    let mut out = Vec::new();
    for (field, value) in fields {
        match value {
            Value::Number(number) => out.push(format!("{field}={number}")),
            Value::Bytes(bytes) if depth < 4 && !bytes.is_empty() => {
                match proto::fields(bytes) {
                    Some(_) if !looks_like_text(bytes) => {
                        out.push(format!("{field}{{{}}}", shape(bytes, depth + 1)))
                    }
                    _ => out.push(format!("{field}:\"{}\"", bytes.len())),
                }
            }
            Value::Bytes(bytes) => out.push(format!("{field}:[{}]", bytes.len())),
        }
    }
    out.join(" ")
}

fn looks_like_text(bytes: &[u8]) -> bool {
    bytes.len() > 1 && bytes.iter().all(|b| (0x20..0x7f).contains(b))
}

fn code(program: u64) -> String {
    (program as u32).to_be_bytes().iter().filter(|b| **b != 0).map(|b| *b as char).collect()
}

fn main() {
    let friend_tag = std::env::args().nth(1).expect("the friend's BattleTag");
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
    let games = connection.game_accounts().to_vec();
    println!("session: {:?}", session::open_session(&mut connection, &games));
    let own = connection.account().expect("own account");
    let friends = friends::load(&mut connection).expect("friends");
    let friend = friends.friends.iter().find(|friend| friend.battle_tag == friend_tag);
    let friend = friend.map(|friend| friend.account);
    println!("friend found: {}", friend.is_some());

    let answer = Rpc::call(&mut connection, MEMBERSHIP, 1, &[]);
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => {
            println!("membership subscribe refused: {error}");
            let agent = Writer::new().message(1, Writer::new().fixed32(1, 1).number(2, own));
            match Rpc::call(&mut connection, MEMBERSHIP, 1, &agent.finish()) {
                Ok(answer) => answer,
                Err(error) => {
                    println!("with agent too: {error}");
                    return;
                }
            }
        }
    };
    let state = proto::bytes(&answer, 1).unwrap_or_default();
    let descriptions = proto::all_bytes(state, 1);
    let invitations = proto::all_bytes(state, 2);
    println!(
        "membership: {} groups, {} invitations; state fields {:?}",
        descriptions.len(),
        invitations.len(),
        proto::fields(state).unwrap_or_default().iter().map(|f| f.0).collect::<Vec<_>>()
    );
    for (index, description) in descriptions.iter().enumerate() {
        let member = proto::bytes(description, 1).unwrap_or_default();
        let club = proto::bytes(description, 2).unwrap_or_default();
        let id = proto::number(club, 1).unwrap_or_default();
        let kind = proto::bytes(club, 2).unwrap_or_default();
        let program = proto::number(kind, 1).unwrap_or_default();
        let type_name = proto::string(kind, 2).unwrap_or_default();
        println!(
            "group {index}: type program {:?} name {type_name:?}; member id fields {:?}; \
             club fields {:?}; member_count {:?}",
            code(program),
            proto::fields(member).unwrap_or_default().iter().map(|f| f.0).collect::<Vec<_>>(),
            proto::fields(club).unwrap_or_default().iter().map(|f| f.0).collect::<Vec<_>>(),
            proto::number(club, 8),
        );
        // Who is in it, to know whether the friend is: only yes or no.
        let request = Writer::new().number(2, id).finish();
        let members = match Rpc::call(&mut connection, CLUB, 34, &request) {
            Ok(members) => members,
            Err(error) => {
                println!("  members refused: {error}");
                continue;
            }
        };
        let members = proto::all_bytes(&members, 1);
        let shared = members.iter().any(|member| {
            let id = proto::bytes(member, 1).unwrap_or_default();
            friend.is_some() && proto::number(id, 3) == friend
        });
        println!("  {} members read; shared with the friend: {shared}", members.len());
        if let Some(member) = members.first() {
            let fields = proto::fields(member).unwrap_or_default();
            println!("  a member's fields: {:?}", fields.iter().map(|f| f.0).collect::<Vec<_>>());
        }
        if !shared {
            continue;
        }
        println!("  shared group: {:?}", proto::string(club, 3));
        let streams = Rpc::call(&mut connection, CLUB, 105, &request);
        match streams {
            Ok(streams) => println!("  streams: {}", shape(&streams, 0)),
            Err(error) => println!("  streams refused: {error}"),
        }
    }
    for invitation in &invitations {
        let fields = proto::fields(invitation).unwrap_or_default();
        println!("invitation fields: {:?}", fields.iter().map(|f| f.0).collect::<Vec<_>>());
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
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
