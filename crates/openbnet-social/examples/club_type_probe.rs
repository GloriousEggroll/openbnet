// SPDX-License-Identifier: GPL-3.0-or-later
//! Signs in with the stored login, opens a session and asks the club
//! service what it knows of the kinds of group the official client makes,
//! by program code and name: which of them it answers, and the answer's
//! shape. Nothing personal is asked or printed.
//!
//! `cargo run -p openbnet-social --example club_type_probe`

use openbnet_social::proto::{self, Writer};
use openbnet_social::rpc::Rpc;
use openbnet_social::session;

const CLUB: u32 = proto::service("bnet.protocol.club.v1.ClubService");
const GET_CLUB_TYPE: u32 = 6;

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
    let games = connection.game_accounts().to_vec();
    println!("session: {:?}", session::open_session(&mut connection, &games));
    let own = connection.account().expect("own account");
    let codes: [&[u8]; 9] =
        [b"", b"App", b"BNet", b"Bnet", b"BN", b"BNA", b"bnet", b"BNA2", b"Pro"];
    let programs = codes.map(|code| {
        let mut four = [0u8; 4];
        four[4 - code.len()..].copy_from_slice(code);
        u32::from_be_bytes(four)
    });
    for name in ["group", "multi-chat", "bnet", ""] {
        for program in programs {
            let kind = Writer::new().fixed32(1, program).bytes(2, name.as_bytes());
            let agent = Writer::new().number(3, own);
            let request = Writer::new().message(1, agent).message(2, kind).finish();
            match Rpc::call(&mut connection, CLUB, GET_CLUB_TYPE, &request) {
                Ok(answer) => {
                    println!("{name} / {program:#x}: answered {} bytes", answer.len());
                    for (field, value) in proto::fields(&answer).unwrap_or_default() {
                        match value {
                            proto::Value::Bytes(bytes) => {
                                println!("  field {field}: {} bytes", bytes.len());
                                if field == 3 || field == 1 {
                                    println!("    {:?}", proto::fields(bytes));
                                }
                                if field == 2 {
                                    for role in proto::all_bytes(bytes, 1) {
                                        let privileges = proto::bytes(role, 3).unwrap_or_default();
                                        let set: Vec<u32> = proto::fields(privileges)
                                            .unwrap_or_default()
                                            .iter()
                                            .filter(|f| f.1 == proto::Value::Number(1))
                                            .map(|f| f.0)
                                            .collect();
                                        println!(
                                            "    role {:?} state {:?} privileges {set:?}",
                                            proto::number(role, 1),
                                            proto::bytes(role, 2).and_then(proto::fields),
                                        );
                                    }
                                    println!(
                                        "    default roles {:?}",
                                        proto::fields(bytes)
                                            .unwrap_or_default()
                                            .iter()
                                            .filter(|f| f.0 != 1)
                                            .collect::<Vec<_>>()
                                    );
                                }
                            }
                            proto::Value::Number(number) => println!("  field {field}: {number}"),
                        }
                    }
                }
                Err(error) => print!("{name}/{program:#x}: {error}; "),
            }
        }
    }
}
