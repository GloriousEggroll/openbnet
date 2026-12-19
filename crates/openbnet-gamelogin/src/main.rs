// SPDX-License-Identifier: GPL-3.0-or-later
//! Hands a login to a Blizzard game and starts it. Runs inside the game's
//! Wine prefix, because the token is encrypted with the Windows user's key
//! (`CryptProtectData`), which only exists there.
//!
//! The only argument is the path of a file with one JSON object, deleted as
//! soon as it is read. The launcher creates it readable by its owner only.
//! (Standard input would be neater but does not get through umu.)
//!
//! `{"key":"WoW","values":{"REGION":"US"},"secrets":{"WEB_TOKEN":"…"},
//!   "exe":"Z:\\…\\Wow.exe","args":["-launcherlogin"]}`
//!
//! Values go to `HKCU\Software\Blizzard Entertainment\Battle.net\Launch
//! Options\<key>`, where the games look for them. The secrets are deleted
//! again when the game ends. The exit status is the game's own.

// Without a console: Wine would show a window for it.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    windows::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("openbnet-gamelogin only does something as a Windows program");
    std::process::exit(2);
}
