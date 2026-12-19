// SPDX-License-Identifier: GPL-3.0-or-later
//! The players the account blocked: they cannot send it friend requests or
//! messages. "Block..." in the menu about a friend adds one; the block list
//! in the settings shows them and takes them off.

use crate::Error;
use crate::proto::{self, Writer};
use crate::rpc::Rpc;

pub const SERVICE: u32 =
    proto::service("bnet.protocol.block_list.v1.client.BlockListService");

/// Methods of [`SERVICE`].
pub mod method {
    pub const SUBSCRIBE: u32 = 1;
    pub const UNSUBSCRIBE: u32 = 2;
    pub const GET_STATE: u32 = 3;
    pub const BLOCK_PLAYER: u32 = 4;
    pub const UNBLOCK_PLAYER: u32 = 5;
}

/// Someone the account blocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub account: u64,
    /// With its number, `Name#1234`.
    pub battle_tag: String,
}

impl Blocked {
    fn read(message: &[u8]) -> Option<Blocked> {
        Some(Blocked {
            account: proto::number(message, 1).filter(|&id| id != 0)?,
            battle_tag: proto::string(message, 2).unwrap_or_default().to_owned(),
        })
    }
}

/// Subscribes to the block list, as the official client does before it
/// reads or changes it, and gives the list as it is.
pub fn subscribe(rpc: &mut dyn Rpc) -> Result<Vec<Blocked>, Error> {
    let answer = rpc.call(SERVICE, method::SUBSCRIBE, &[])?;
    Ok(read_state(&answer))
}

fn read_state(answer: &[u8]) -> Vec<Blocked> {
    let state = proto::bytes(answer, 1).unwrap_or_default();
    proto::all_bytes(state, 1).into_iter().filter_map(Blocked::read).collect()
}

/// Everyone the account blocked, in the order the server keeps them.
pub fn blocked(rpc: &mut dyn Rpc) -> Result<Vec<Blocked>, Error> {
    let answer = rpc.call(SERVICE, method::GET_STATE, &[])?;
    Ok(read_state(&answer))
}

/// The request about one account: its options, with the account in them.
fn about(account: u64) -> Vec<u8> {
    Writer::new().message(2, Writer::new().number(1, account)).finish()
}

pub fn block(rpc: &mut dyn Rpc, account: u64) -> Result<(), Error> {
    rpc.call(SERVICE, method::BLOCK_PLAYER, &about(account)).map(|_| ())
}

pub fn unblock(rpc: &mut dyn Rpc, account: u64) -> Result<(), Error> {
    rpc.call(SERVICE, method::UNBLOCK_PLAYER, &about(account)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    #[test]
    fn the_block_list_is_read_and_changed() {
        let player = |id: u64, tag: &str| Writer::new().number(1, id).bytes(2, tag.as_bytes());
        let state = Writer::new().message(1, player(5, "Ann#1")).message(1, player(6, "Bo#2"));
        let mut server = FakeServer::answering([Writer::new().message(1, state).finish()]);
        let found = blocked(&mut server).unwrap();
        assert_eq!(
            found,
            [
                Blocked { account: 5, battle_tag: "Ann#1".into() },
                Blocked { account: 6, battle_tag: "Bo#2".into() },
            ]
        );
        block(&mut server, 7).unwrap();
        unblock(&mut server, 5).unwrap();
        let (service, method, body) = &server.asked[1];
        assert_eq!((*service, *method), (SERVICE, method::BLOCK_PLAYER));
        assert_eq!(proto::number(proto::bytes(body, 2).unwrap(), 1), Some(7));
        let (_, method, body) = &server.asked[2];
        assert_eq!(*method, method::UNBLOCK_PLAYER);
        assert_eq!(proto::number(proto::bytes(body, 2).unwrap(), 1), Some(5));
    }
}
