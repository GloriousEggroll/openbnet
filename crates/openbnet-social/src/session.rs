// SPDX-License-Identifier: GPL-3.0-or-later
//! Friends, their status and the bell together, over one connection, in the
//! order the official client has them: the friends list first, then their
//! status, then what is under the bell. Each call of the server then goes
//! to whichever part it is about.

use crate::friends::{self, Event, Friends};
use crate::notifications::{self, Change, Id, Notifications};
use crate::presence::{self, OwnStatus, Presences};
use crate::rpc::{Rpc, ServerCall};
use crate::Error;

/// The service of sessions: a client with one counts as signed in, so
/// friends see it online rather than, say, on the phone only.
pub const SESSION_SERVICE: u32 =
    crate::proto::service("bnet.protocol.session.v2.client.SessionService");
pub const CREATE_SESSION: u32 = 1;
// `MarkSessionAlive`, 6, is not to be sent: the server has it disabled,
// refuses it with 3025, and disconnects whoever sent it with the same code.
pub const SESSION_LISTENER: u32 =
    crate::proto::service("bnet.protocol.session.v2.client.SessionListener");
/// The session ended: another sign-in of the account opened one of its
/// own, for one.
pub const ON_SESSION_DESTROYED: u32 = 2;

/// The status of a session that ended because the account signed in
/// somewhere else.
pub const SIGNED_IN_ELSEWHERE: u64 = 60;

/// The status with which the session ended, if `call` says that it did.
pub fn session_ended(call: &crate::rpc::ServerCall) -> Option<u64> {
    let ended = call.service == SESSION_LISTENER && call.method & 0x3fff_ffff == ON_SESSION_DESTROYED;
    ended.then(|| crate::proto::number(&call.body, 1).unwrap_or(0))
}

/// The code of the client's own program.
const APP: u32 = u32::from_be_bytes(*b"\0App");

/// Opens a session with the client's own game account, one of the
/// `game_accounts` the sign-in named, as pairs of numbers: the high number
/// holds the region and the program. Whether one was found and opened.
pub fn open_session<R: Rpc>(rpc: &mut R, game_accounts: &[(u64, u64)]) -> Result<bool, Error> {
    let own = game_accounts.iter().find(|(high, _)| *high as u32 == APP);
    let Some(&(high, low)) = own else { return Ok(false) };
    let handle = crate::proto::Writer::new()
        .number(1, low)
        .number(2, APP.into())
        .number(3, (high >> 32) & 0xff);
    let request = crate::proto::Writer::new().message(1, handle).finish();
    rpc.call(SESSION_SERVICE, CREATE_SESSION, &request)?;
    Ok(true)
}

/// Everything the social panel and the bell show.
#[derive(Debug, Clone, Default)]
pub struct Social {
    pub friends: Friends,
    pub presences: Presences,
    pub notifications: Notifications,
    /// Whether what friends do in their games is followed: see
    /// [`Social::follow_texts`].
    follows_texts: bool,
}

impl Social {
    /// Loads it all and asks the server to report changes. `marks` are the
    /// bell's seen and dismissed marks kept from an earlier run.
    pub fn start<R: Rpc>(
        rpc: &mut R,
        marks: impl IntoIterator<Item = (Id, notifications::Mark)>,
    ) -> Result<Social, Error> {
        let friends = friends::load(rpc)?;
        let accounts: Vec<u64> = friends.friends.iter().map(|friend| friend.account).collect();
        presence::subscribe(rpc, &accounts)?;
        let mut loaded: Vec<_> =
            friends.invitations.iter().filter_map(notifications::from_invitation).collect();
        // Refused to a connection that only signed in: then there are none.
        loaded.extend(notifications::load_whispers(rpc).unwrap_or_default());
        let mut notifications = Notifications::with_marks(marks);
        notifications.replace(loaded);
        Ok(Social { friends, presences: Presences::new(), notifications, follows_texts: false })
    }

    /// Follows what friends do in their games, in words: the second version
    /// of the presence service has them. It wants a session, so the server
    /// refuses this until it has said that there is one; ask again then.
    /// `own` is the account itself, followed too: what its own games say.
    /// Whether it is followed now.
    pub fn follow_texts<R: Rpc>(&mut self, rpc: &mut R, own: Option<u64>) -> Result<bool, Error> {
        if !self.follows_texts {
            let friends = self.friends.friends.iter().map(|friend| friend.account);
            let accounts: Vec<u64> = friends.chain(own).collect();
            presence::subscribe_texts(rpc, &accounts)?;
            self.follows_texts = true;
        }
        Ok(true)
    }

    /// Takes in a call of the server. Whether anything shown changed.
    pub fn handle<R: Rpc>(
        &mut self,
        rpc: &mut R,
        call: &ServerCall,
        now: u64,
    ) -> Result<bool, Error> {
        let mut changed = false;
        if let Some(event) = friends::event(call) {
            match &event {
                Event::Added(added) => {
                    let accounts: Vec<u64> = added.iter().map(|friend| friend.account).collect();
                    presence::subscribe(rpc, &accounts)?;
                    // A refusal costs only their words: the game's name
                    // still shows.
                    if self.follows_texts {
                        let _ = presence::subscribe_texts(rpc, &accounts);
                    }
                }
                Event::Removed(accounts) => {
                    presence::unsubscribe(rpc, accounts)?;
                    if self.follows_texts {
                        let _ = presence::unsubscribe_texts(rpc, accounts);
                    }
                }
                _ => {}
            }
            self.friends.apply(&event);
            changed = true;
        }
        if let Some(found) = self.presences.apply(call) {
            if !found.new_game_accounts.is_empty() {
                let games = found.new_game_accounts;
                presence::subscribe_game_accounts(rpc, &mut self.presences, &games)?;
            }
            changed |= !found.accounts.is_empty();
        }
        if let Some(changes) = notifications::from_server_call(call, now) {
            changed |= !changes.is_empty();
            self.notifications.apply(changes.into_iter().filter(keep));
        }
        Ok(changed)
    }

    /// Shows friends `status`. The account's number is the server's.
    pub fn publish<R: Rpc>(
        rpc: &mut R,
        own: u64,
        status: OwnStatus,
        now: u64,
    ) -> Result<(), Error> {
        presence::publish(rpc, own, status, now)
    }

    /// Shows friends `avatar` as the account's, in the form the server was
    /// seen to hold avatars in: without one seen, nothing is sent.
    pub fn publish_avatar<R: Rpc>(&self, rpc: &mut R, own: u64, avatar: u32) -> Result<(), Error> {
        let Some(kind) = self.presences.avatar_kind() else {
            return Err(Error::LoginServer("no account's avatar was seen yet".to_owned()));
        };
        presence::publish_avatar(rpc, own, avatar, kind)
    }
}

/// Every change, so far; here so that the bell can leave some out later.
fn keep(_: &Change) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Writer;
    use crate::rpc::FakeServer;

    fn friend(account: u64, tag: &str) -> Writer {
        Writer::new().number(1, account).number(2, 1).bytes(3, tag.as_bytes()).number(6, 1)
    }

    #[test]
    fn a_session_that_ended_says_why() {
        let call = |method, body: &[u8]| crate::rpc::ServerCall {
            service: SESSION_LISTENER,
            method,
            body: body.to_vec(),
        };
        let status = crate::proto::Writer::new().number(1, 60).number(2, 7).finish();
        assert_eq!(session_ended(&call(ON_SESSION_DESTROYED, &status)), Some(SIGNED_IN_ELSEWHERE));
        assert_eq!(session_ended(&call(ON_SESSION_DESTROYED, &[])), Some(0));
        assert_eq!(session_ended(&call(1, &status)), None);
    }

    #[test]
    fn friends_are_loaded_and_their_status_asked_for() {
        let friends = Writer::new().message(1, friend(7, "Pat#1")).message(1, friend(8, "Lee#2"));
        let mut server = FakeServer::answering([
            Vec::new(),
            friends.finish(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ]);
        let social = Social::start(&mut server, []).unwrap();
        assert_eq!(social.friends.friends.len(), 2);
        assert!(social.notifications.list().is_empty());
        let asked: Vec<u32> = server.asked.iter().map(|(service, _, _)| *service).collect();
        assert_eq!(asked[0], friends::SERVICE, "the friends list comes first");
        assert!(asked.contains(&presence::SERVICE), "then their status: {asked:x?}");
    }

    #[test]
    fn the_session_is_opened_with_the_clients_own_game_account() {
        let app = 0x0200_0001_0000_0000 | u64::from(APP);
        let wow = 0x0200_0001_0000_0000 | u64::from(u32::from_be_bytes(*b"\0WoW"));
        let mut server = FakeServer::default();
        assert!(open_session(&mut server, &[(wow, 5), (app, 9)]).unwrap());
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SESSION_SERVICE, CREATE_SESSION));
        let handle = crate::proto::bytes(body, 1).unwrap();
        assert_eq!(crate::proto::number(handle, 1), Some(9));
        assert_eq!(crate::proto::number(handle, 2), Some(u64::from(APP)));
        assert_eq!(crate::proto::number(handle, 3), Some(1), "the region");
        assert!(!open_session(&mut FakeServer::default(), &[(wow, 5)]).unwrap());
    }

    #[test]
    fn what_friends_do_is_followed_once_the_server_allows_it() {
        let friends = Writer::new().message(1, friend(7, "Pat#1")).message(1, friend(8, "Lee#2"));
        let mut server = FakeServer::answering([Vec::new(), friends.finish()]);
        let mut social = Social::start(&mut server, []).unwrap();
        // Refused while there is no session: asked again later.
        let before = server.asked.len();
        server.answers.push_back(Err(Error::LoginServer("refused with code 3".to_owned())));
        assert!(social.follow_texts(&mut server, Some(3)).is_err());
        assert!(social.follow_texts(&mut server, Some(3)).unwrap());
        // Once followed, it is not asked for again.
        assert!(social.follow_texts(&mut server, Some(3)).unwrap());
        let asked = &server.asked[before..];
        assert_eq!(asked.len(), 2);
        // The friends, and the account itself.
        let request = Writer::new().packed(1, [7, 8, 3]).finish();
        assert!(asked.iter().all(|call| *call == (presence::SERVICE_V2, 3, request.clone())));
    }

    #[test]
    fn calls_about_nothing_shown_change_nothing() {
        let mut social = Social::default();
        let call = ServerCall { service: 1, method: 1, body: Vec::new() };
        let changed = social.handle(&mut FakeServer::default(), &call, 0).unwrap();
        assert!(!changed);
    }
}
