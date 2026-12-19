// SPDX-License-Identifier: GPL-3.0-or-later
//! The players the account recently played a game with, which "Add a Friend"
//! offers under "Recently Played With". Games tell the login server of them;
//! the client only reads the list.

use crate::proto;
use crate::Error;
use crate::rpc::Rpc;

pub const SERVICE: u32 =
    proto::service("bnet.protocol.recent_players.v1.client.RecentPlayersService");

/// Methods of [`SERVICE`].
pub mod method {
    pub const SUBSCRIBE: u32 = 1;
    pub const UNSUBSCRIBE: u32 = 2;
    pub const GET_STATE: u32 = 3;
}

/// Someone the account played with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentPlayer {
    pub account: u64,
    /// With its number, `Name#1234`, when the game gave it.
    pub battle_tag: Option<String>,
    /// When, in microseconds since the Unix epoch.
    pub when: Option<u64>,
}

impl RecentPlayer {
    fn read(message: &[u8]) -> Option<RecentPlayer> {
        // A string attribute that reads like a BattleTag.
        let battle_tag = proto::all_bytes(message, 4).into_iter().find_map(|attribute| {
            let value = proto::bytes(attribute, 2)?;
            let tag = proto::string(value, 4)?;
            tag.contains('#').then(|| tag.to_owned())
        });
        Some(RecentPlayer {
            account: proto::number(message, 1).filter(|&id| id != 0)?,
            battle_tag,
            when: proto::number(message, 6).or_else(|| proto::number(message, 5)),
        })
    }
}

/// The players the account recently played with, latest first; each once.
pub fn recent_players(rpc: &mut dyn Rpc) -> Result<Vec<RecentPlayer>, Error> {
    let answer = rpc.call(SERVICE, method::GET_STATE, &[])?;
    let state = proto::bytes(&answer, 1).unwrap_or_default();
    let mut players: Vec<RecentPlayer> =
        proto::all_bytes(state, 1).into_iter().filter_map(RecentPlayer::read).collect();
    players.sort_by(|a, b| b.when.cmp(&a.when));
    let mut seen = std::collections::BTreeSet::new();
    players.retain(|player| seen.insert(player.account));
    Ok(players)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Writer;
    use crate::rpc::FakeServer;

    #[test]
    fn recent_players_are_read_latest_first() {
        let tag = |name: &str| {
            Writer::new()
                .bytes(1, b"battle_tag")
                .message(2, Writer::new().bytes(4, name.as_bytes()))
        };
        let player = |id: u64, when: u64, name: Option<&str>| {
            let player = Writer::new().number(1, id).number(6, when);
            match name {
                Some(name) => player.message(4, tag(name)),
                None => player,
            }
        };
        let state = Writer::new()
            .message(1, player(5, 10, Some("Old#1")))
            .message(1, player(6, 30, None))
            .message(1, player(5, 20, Some("Old#1")));
        let mut server = FakeServer::answering([Writer::new().message(1, state).finish()]);
        let players = recent_players(&mut server).unwrap();
        assert_eq!((server.asked[0].0, server.asked[0].1), (SERVICE, method::GET_STATE));
        assert_eq!(
            players,
            vec![
                RecentPlayer { account: 6, battle_tag: None, when: Some(30) },
                RecentPlayer { account: 5, battle_tag: Some("Old#1".into()), when: Some(20) },
            ]
        );
    }
}
