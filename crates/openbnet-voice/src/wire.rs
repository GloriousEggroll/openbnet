// SPDX-License-Identifier: GPL-3.0-or-later
//! What the launcher and the helper tell each other, one JSON object to a
//! line. Passwords of the voice service only ever pass here, between the
//! two, and never on a command line or in a log.

use serde::{Deserialize, Serialize};

/// What the launcher asks.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    /// Join a channel, leaving the one before.
    Join {
        /// Comes back in what is told of this channel.
        number: u64,
        server: String,
        account: String,
        login_token: String,
        channel: String,
        channel_token: String,
    },
    Leave,
    /// The microphone.
    Mute { on: bool },
    /// Someone else, for the user only.
    MuteOther { who: String, on: bool },
    /// The devices by the sound server's names; nothing is its default.
    Devices { input: Option<String>, output: Option<String> },
    /// 0 to 100, with 50 as loud as it is.
    Levels { input: u8, output: u8 },
}

/// Someone in the channel.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Person {
    /// What to mute them by.
    pub uri: String,
    /// Their name in the voice service.
    pub account: String,
    pub own: bool,
    pub speaking: bool,
}

/// What the helper tells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Event {
    Joined { number: u64 },
    /// Left, or dropped.
    Left { number: u64 },
    /// It could not be joined: at which step, and the service's code.
    Failed { number: u64, step: Step, code: i64 },
    /// Everyone in the channel, whenever something about them changed.
    People { people: Vec<Person> },
    /// The library could not be used; the helper ends.
    Unusable { why: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Connect,
    Login,
    Channel,
}

/// As a line.
pub fn line(value: &impl Serialize) -> Vec<u8> {
    let mut line = serde_json::to_vec(value).unwrap_or_default();
    line.push(b'\n');
    line
}
