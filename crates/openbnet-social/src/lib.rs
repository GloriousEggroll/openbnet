// SPDX-License-Identifier: GPL-3.0-or-later
//! Friends, the status the account shows them, and the account's
//! notifications, as the official client has them: over the connection to
//! Blizzard's login server that it keeps open while it runs
//! ([`openbnet_account::LoginConnection`]).
//!
//! Each part speaks to the server through [`rpc::Rpc`], so that it is tested
//! with a made-up server, and reads what the server sends of its own accord
//! from [`rpc::ServerCall`]s.

pub mod block_list;
pub mod club;
pub mod embed;
pub mod friends;
pub mod notifications;
pub mod presence;
pub mod proto;
pub mod resources;
pub mod recent_players;
pub mod report;
pub mod rpc;
pub mod session;
pub mod voice;
pub mod whisper;

pub use openbnet_account::Error;
