// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts World of Warcraft signed in with the saved openbnet session:
//! `wow <Wow.exe> <product> [license name]`. Never prints the token.

use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use openbnet_account::Account;
use openbnet_runner::login::{self, GameLogin};
use openbnet_runner::{Launch, Umu, game_id, proton};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [exe, product, rest @ ..] = args.as_slice() else {
        return Err("usage: wow <Wow.exe> <product> [license name]".into());
    };
    let dirs = directories::ProjectDirs::from("", "", "openbnet").ok_or("no home directory")?;
    let data_dir = dirs.data_dir();
    let account = Account::new(data_dir);
    // Run on purpose, to talk to the login server: whoever does has chosen to.
    account.use_services(true);

    let library = account.cached_library().ok_or("no saved library")?;
    let license = match rest.first() {
        Some(name) => library.licenses_for("WoW").find(|license| &license.name == name),
        None => library
            .licenses_for("WoW")
            .find(|license| license.region == "US" && !license.is_trial()),
    }
    .ok_or("no such license")?;
    println!("license: {}", license.label());

    let token = match account.game_token("WoW")? {
        Some(token) => token,
        None => {
            println!("sign in to the game in the window");
            account.sign_in_to_game("WoW", "World of Warcraft", &AtomicBool::new(false))?
        }
    };
    let helper = login::install_helper(data_dir).ok_or("openbnet-gamelogin.exe not found")?;
    let login = GameLogin::world_of_warcraft(
        helper,
        data_dir,
        token.secret().to_owned(),
        &license.name,
        &license.catalog_region(),
    );
    let launch = Launch {
        exe: exe.into(),
        args: login::wow_arguments(product),
        proton: proton::proton_path(None, None, None)
            .unwrap_or_else(|| proton::LATEST_GE.to_owned()),
        game_id: game_id(product),
        prefix: None,
        log: Some(data_dir.join("logs/wow-login-test.log")),
        options: Default::default(),
    };
    let started = SystemTime::now();
    let status = Umu::resolve(data_dir)?.launch_signed_in(&launch, &login)?.wait()?;
    println!("the game ended: {status}");
    if login::wow_refused_login(&launch.exe, started) {
        println!("the login was refused");
    }
    Ok(())
}
