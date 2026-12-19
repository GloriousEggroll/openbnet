// SPDX-License-Identifier: GPL-3.0-or-later
//! The account's friends and friend requests, as the official client has
//! them: from the login server's friends service, version 2.
//!
//! The client first subscribes, so that the server tells it of changes, then
//! asks for the friends and the requests, then applies the changes that came
//! meanwhile. With [`load`] and [`Friends::apply`] openbnet does the same:
//!
//! ```no_run
//! # use openbnet_account::LoginConnection;
//! # fn run(connection: &mut LoginConnection) -> Result<(), openbnet_social::Error> {
//! use openbnet_social::friends;
//! let mut friends = friends::load(connection)?;
//! while let Some(call) = connection.next_call()? {
//!     if let Some(event) = friends::event(&call) {
//!         friends.apply(&event);
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! Services and methods are numbered as the client's own interface
//! definitions number them; see `docs/SOURCES.md`.

use crate::Error;
use crate::proto::{self, EntityId, Writer};
use crate::rpc::{Rpc, ServerCall};

/// The service the client asks: `bnet.protocol.friends.v2.client.FriendsService`.
pub const SERVICE: u32 = proto::service("bnet.protocol.friends.v2.client.FriendsService");
/// The service the server calls with changes, once subscribed:
/// `bnet.protocol.friends.v2.client.FriendsListener`.
pub const LISTENER: u32 = proto::service("bnet.protocol.friends.v2.client.FriendsListener");

/// Methods of [`SERVICE`].
pub mod method {
    /// Asks the server to call [`super::LISTENER`] with changes.
    pub const SUBSCRIBE: u32 = 1;
    pub const UNSUBSCRIBE: u32 = 2;
    pub const GET_SENT_INVITATIONS: u32 = 3;
    pub const GET_RECEIVED_INVITATIONS: u32 = 4;
    pub const GET_FRIENDS: u32 = 5;
    /// The friends of a friend: the client's "View › Friends".
    pub const VIEW_FRIENDS: u32 = 7;
    pub const SEND_INVITATION: u32 = 8;
    pub const ACCEPT_INVITATION: u32 = 9;
    pub const REVOKE_INVITATION: u32 = 10;
    /// Declines a request: the client's "Decline".
    pub const IGNORE_INVITATION: u32 = 12;
    pub const REMOVE_FRIEND: u32 = 13;
    /// Sets a friend's note or groups.
    pub const UPDATE_FRIEND_STATE: u32 = 14;
}

/// Methods of [`LISTENER`]. None of them is answered.
pub mod listener {
    pub const FRIEND_ADDED: u32 = 1;
    pub const FRIEND_REMOVED: u32 = 2;
    pub const RECEIVED_INVITATION_ADDED: u32 = 3;
    pub const RECEIVED_INVITATION_REMOVED: u32 = 4;
    pub const SENT_INVITATION_ADDED: u32 = 5;
    pub const SENT_INVITATION_REMOVED: u32 = 6;
    pub const FRIEND_STATE_UPDATED: u32 = 7;
}

/// The names of the attributes a friend has, as the server names them.
const NOTE: &str = "friend_note";
const GROUP: &str = "group_membership";
/// The group of favorites.
const FAVORITES: u64 = 1;
/// No account has more; stops a server that never says "the end".
const MAX_PAGES: usize = 100;

/// How close a friend is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Level {
    /// Friends by BattleTag.
    #[default]
    BattleTag,
    /// Friends by real name too ("Real ID"), who see each other's names.
    RealId,
}

impl Level {
    fn read(number: u64) -> Level {
        match number {
            2 => Level::RealId,
            _ => Level::BattleTag,
        }
    }
}

/// A friend of the account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Friend {
    /// The friend's account number. Stays the same when the BattleTag
    /// changes: what to know a friend by.
    pub account: u64,
    /// With its number, `Name#1234`.
    pub battle_tag: String,
    /// The friend's real name, for [`Level::RealId`] friends only.
    pub full_name: Option<String>,
    pub level: Level,
    /// In the Favorites group.
    pub favorite: bool,
    /// What the user wrote about the friend.
    pub note: Option<String>,
    /// When they became friends, in seconds since the Unix epoch.
    pub since: Option<u64>,
}

impl Friend {
    /// The account as the other services name it, such as presence.
    pub fn entity(&self) -> EntityId {
        EntityId::account(self.account)
    }

    fn read(message: &[u8]) -> Option<Friend> {
        let mut friend = Friend {
            account: proto::number(message, 1)?,
            level: Level::read(proto::number(message, 2).unwrap_or(1)),
            battle_tag: proto::string(message, 3).unwrap_or_default().to_owned(),
            full_name: proto::string(message, 4).filter(|n| !n.is_empty()).map(str::to_owned),
            since: proto::number(message, 6).filter(|&time| time != 0),
            ..Friend::default()
        };
        friend.set(&attributes(message, 5));
        Some(friend)
    }

    /// Takes the attributes given; one without a value is taken away.
    fn set(&mut self, attributes: &[Attribute]) {
        for attribute in attributes {
            match attribute.name.as_str() {
                NOTE => {
                    self.note = attribute.text.clone().filter(|note| !note.is_empty());
                }
                GROUP => self.favorite = attribute.number == Some(FAVORITES),
                _ => {}
            }
        }
    }
}

/// An attribute of a friend: a name and a value, of which only the kinds
/// openbnet reads are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub text: Option<String>,
    pub number: Option<u64>,
}

/// The attributes in the repeated `field` of `message`.
fn attributes(message: &[u8], field: u32) -> Vec<Attribute> {
    let read = |attribute: &[u8]| {
        let value = proto::bytes(attribute, 2).unwrap_or_default();
        Some(Attribute {
            name: proto::string(attribute, 1)?.to_owned(),
            // A string, or else an unsigned or a signed number.
            text: proto::string(value, 4).map(str::to_owned),
            number: proto::number(value, 6).or_else(|| proto::number(value, 2)),
        })
    };
    proto::all_bytes(message, field).into_iter().filter_map(read).collect()
}

/// What changed about a friend: its level, and the attributes given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FriendState {
    pub account: u64,
    pub level: Option<Level>,
    pub attributes: Vec<Attribute>,
}

impl FriendState {
    fn read(message: &[u8]) -> Option<FriendState> {
        Some(FriendState {
            account: proto::number(message, 1)?,
            level: proto::number(message, 2).map(Level::read),
            attributes: attributes(message, 3),
        })
    }
}

/// Whether the account received a friend request or sent it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Received,
    Sent,
}

/// A friend request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    /// What to accept, decline or revoke it by.
    pub id: u64,
    pub direction: Direction,
    /// Who sent it, for a received one; the server does not say whom a sent
    /// one went to, other than by [`Invitation::name`].
    pub account: Option<u64>,
    /// The sender's BattleTag, or what the account sent it to: a BattleTag
    /// or an email address.
    pub name: String,
    /// The sender's real name, for a request to be [`Level::RealId`] friends.
    pub full_name: Option<String>,
    pub level: Level,
    /// When it was sent, in seconds since the Unix epoch.
    pub created: Option<u64>,
    /// When a received one lapses, in seconds since the Unix epoch.
    pub expires: Option<u64>,
    /// The program a sent one was sent from, such as `App` for the
    /// desktop client (`presence::program_code`).
    pub program: Option<u32>,
}

impl Invitation {
    fn received(message: &[u8]) -> Option<Invitation> {
        let inviter = proto::bytes(message, 2).unwrap_or_default();
        Some(Invitation {
            id: proto::number(message, 1)?,
            direction: Direction::Received,
            account: proto::number(inviter, 1),
            name: proto::string(inviter, 2).unwrap_or_default().to_owned(),
            full_name: proto::string(inviter, 3).filter(|n| !n.is_empty()).map(str::to_owned),
            level: Level::read(proto::number(message, 4).unwrap_or(1)),
            created: proto::number(message, 7).filter(|&time| time != 0),
            expires: proto::number(message, 8).filter(|&time| time != 0),
            program: None,
        })
    }

    fn sent(message: &[u8]) -> Option<Invitation> {
        Some(Invitation {
            id: proto::number(message, 1)?,
            direction: Direction::Sent,
            account: None,
            name: proto::string(message, 2).unwrap_or_default().to_owned(),
            full_name: None,
            level: Level::read(proto::number(message, 3).unwrap_or(1)),
            created: proto::number(message, 6).filter(|&time| time != 0),
            expires: None,
            program: proto::number(message, 4).and_then(|p| u32::try_from(p).ok()),
        })
    }
}

/// Why a friend request went away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Accepted,
    Declined,
    Revoked,
    Ignored,
    Expired,
    Canceled,
    Other(u64),
}

impl Removal {
    fn read(number: u64) -> Removal {
        match number {
            0 => Removal::Accepted,
            1 => Removal::Declined,
            2 => Removal::Revoked,
            3 => Removal::Ignored,
            4 => Removal::Expired,
            5 => Removal::Canceled,
            other => Removal::Other(other),
        }
    }
}

/// A change the server told of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// New friends, or friends anew: replace any with the same account.
    Added(Vec<Friend>),
    /// The accounts of friends no longer.
    Removed(Vec<u64>),
    /// Friends whose level, favorite or note changed.
    Updated(Vec<FriendState>),
    InvitationAdded(Vec<Invitation>),
    /// Requests gone: their direction, id, and why.
    InvitationRemoved(Vec<(Direction, u64, Removal)>),
}

/// What a call from the server says about friends, if it is a call of the
/// friends listener. `None` for every other call.
pub fn event(call: &ServerCall) -> Option<Event> {
    if call.service != LISTENER {
        return None;
    }
    // Field 1 is the account the change was made by; field 2, the changes.
    let items = proto::all_bytes(&call.body, 2);
    let removed = |direction| {
        let read = |item: &[u8]| {
            let reason = Removal::read(proto::number(item, 2).unwrap_or(0));
            Some((direction, proto::number(item, 1)?, reason))
        };
        Event::InvitationRemoved(items.iter().filter_map(|item| read(item)).collect())
    };
    let event = match call.method {
        listener::FRIEND_ADDED => {
            Event::Added(items.iter().filter_map(|item| Friend::read(item)).collect())
        }
        listener::FRIEND_REMOVED => {
            Event::Removed(items.iter().filter_map(|item| proto::number(item, 1)).collect())
        }
        listener::FRIEND_STATE_UPDATED => {
            Event::Updated(items.iter().filter_map(|item| FriendState::read(item)).collect())
        }
        listener::RECEIVED_INVITATION_ADDED => Event::InvitationAdded(
            items.iter().filter_map(|item| Invitation::received(item)).collect(),
        ),
        listener::SENT_INVITATION_ADDED => {
            Event::InvitationAdded(items.iter().filter_map(|item| Invitation::sent(item)).collect())
        }
        listener::RECEIVED_INVITATION_REMOVED => removed(Direction::Received),
        listener::SENT_INVITATION_REMOVED => removed(Direction::Sent),
        _ => return None,
    };
    Some(event)
}

/// The friends and friend requests of the account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Friends {
    pub friends: Vec<Friend>,
    /// Received and sent requests.
    pub invitations: Vec<Invitation>,
}

impl Friends {
    /// Applies a change the server told of. Changes to friends or requests
    /// it does not know of are added, or ignored when there is nothing to
    /// add.
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::Added(friends) => {
                for friend in friends {
                    self.friends.retain(|known| known.account != friend.account);
                    self.friends.push(friend.clone());
                }
            }
            Event::Removed(accounts) => {
                self.friends.retain(|friend| !accounts.contains(&friend.account));
            }
            Event::Updated(states) => {
                for state in states {
                    let known = self.friends.iter_mut().find(|f| f.account == state.account);
                    if let Some(friend) = known {
                        friend.level = state.level.unwrap_or(friend.level);
                        friend.set(&state.attributes);
                    }
                }
            }
            Event::InvitationAdded(invitations) => {
                for invitation in invitations {
                    let same = |known: &Invitation| {
                        known.id == invitation.id && known.direction == invitation.direction
                    };
                    self.invitations.retain(|known| !same(known));
                    self.invitations.push(invitation.clone());
                }
            }
            Event::InvitationRemoved(gone) => {
                self.invitations.retain(|known| {
                    !gone.iter().any(|&(direction, id, _)| {
                        known.direction == direction && known.id == id
                    })
                });
            }
        }
    }

    pub fn friend(&self, account: u64) -> Option<&Friend> {
        self.friends.iter().find(|friend| friend.account == account)
    }

    /// The requests the account received, which the user can accept or
    /// decline.
    pub fn received(&self) -> impl Iterator<Item = &Invitation> {
        self.invitations.iter().filter(|invitation| invitation.direction == Direction::Received)
    }
}

/// Asks the server to tell of changes to the friends and requests, through
/// calls of [`LISTENER`]. Before [`friends`] and the rest, so that no change
/// is missed between them.
pub fn subscribe(rpc: &mut dyn Rpc) -> Result<(), Error> {
    rpc.call(SERVICE, method::SUBSCRIBE, &[]).map(|_| ())
}

pub fn unsubscribe(rpc: &mut dyn Rpc) -> Result<(), Error> {
    rpc.call(SERVICE, method::UNSUBSCRIBE, &[]).map(|_| ())
}

/// The items of every page of a list: the server says, in field 2 of each
/// answer, where the next page starts, and nothing (or zero) after the last.
fn pages<T>(
    rpc: &mut dyn Rpc,
    method: u32,
    request: impl Fn(Option<u64>) -> Vec<u8>,
    read: impl Fn(&[u8]) -> Option<T>,
) -> Result<Vec<T>, Error> {
    let mut items = Vec::new();
    let mut continuation = None;
    for _ in 0..MAX_PAGES {
        let answer = rpc.call(SERVICE, method, &request(continuation))?;
        items.extend(proto::all_bytes(&answer, 1).into_iter().filter_map(&read));
        continuation = proto::number(&answer, 2).filter(|&next| next != 0);
        if continuation.is_none() {
            break;
        }
    }
    Ok(items)
}

/// Every friend of the account, with their BattleTags.
pub fn friends(rpc: &mut dyn Rpc) -> Result<Vec<Friend>, Error> {
    let request = |continuation: Option<u64>| {
        // Options: with the names.
        let request = Writer::new().message(1, Writer::new().number(1, 1));
        match continuation {
            Some(next) => request.number(2, next).finish(),
            None => request.finish(),
        }
    };
    pages(rpc, method::GET_FRIENDS, request, Friend::read)
}

/// Someone on a friend's friends list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendOfFriend {
    pub account: u64,
    /// With its number, `Name#1234`.
    pub battle_tag: String,
}

impl FriendOfFriend {
    fn read(message: &[u8]) -> Option<FriendOfFriend> {
        Some(FriendOfFriend {
            account: proto::number(message, 1)?,
            battle_tag: proto::string(message, 4).filter(|tag| !tag.is_empty())?.to_owned(),
        })
    }
}

/// The friends of the friend with this account number.
pub fn view_friends(rpc: &mut dyn Rpc, account: u64) -> Result<Vec<FriendOfFriend>, Error> {
    let request = |continuation: Option<u64>| {
        let request = Writer::new().number(1, account);
        match continuation {
            Some(next) => request.number(2, next).finish(),
            None => request.finish(),
        }
    };
    pages(rpc, method::VIEW_FRIENDS, request, FriendOfFriend::read)
}

/// The friend requests the account received, then those it sent.
pub fn invitations(rpc: &mut dyn Rpc) -> Result<Vec<Invitation>, Error> {
    let request = |continuation: Option<u64>| match continuation {
        Some(next) => Writer::new().number(1, next).finish(),
        None => Vec::new(),
    };
    let mut all = pages(rpc, method::GET_RECEIVED_INVITATIONS, request, Invitation::received)?;
    all.extend(pages(rpc, method::GET_SENT_INVITATIONS, request, Invitation::sent)?);
    Ok(all)
}

/// The friend requests the account sent that are not answered yet, as the
/// server has them now.
pub fn sent_invitations(rpc: &mut dyn Rpc) -> Result<Vec<Invitation>, Error> {
    let request = |continuation: Option<u64>| match continuation {
        Some(next) => Writer::new().number(1, next).finish(),
        None => Vec::new(),
    };
    pages(rpc, method::GET_SENT_INVITATIONS, request, Invitation::sent)
}

/// Subscribes, then reads the friends and requests: what the friends list
/// starts from. Then hand each call of the server to [`event`] and apply
/// what it gives, beginning with those that came while this read.
pub fn load(rpc: &mut dyn Rpc) -> Result<Friends, Error> {
    subscribe(rpc)?;
    Ok(Friends { friends: friends(rpc)?, invitations: invitations(rpc)? })
}

/// Sends a friend request to the owner of `target`: a BattleTag with its
/// number, or an email address. `real_id` asks for a Real ID friend, who
/// sees the real name.
pub fn send_invitation(rpc: &mut dyn Rpc, target: &str, real_id: bool) -> Result<(), Error> {
    let field = if target.contains('@') { 11 } else { 12 };
    let target = Writer::new().bytes(field, target.as_bytes());
    let level = if real_id { 2 } else { 1 };
    let options = Writer::new().number(1, level);
    let request = Writer::new().message(1, target).message(2, options).finish();
    rpc.call(SERVICE, method::SEND_INVITATION, &request).map(|_| ())
}

/// The code the server refused a request with, if it gave one.
pub fn refusal_code(error: &Error) -> Option<u32> {
    let Error::LoginServer(message) = error else { return None };
    message.rsplit_once("refused with code ")?.1.trim().parse().ok()
}

fn with_number(rpc: &mut dyn Rpc, method: u32, id: u64) -> Result<(), Error> {
    rpc.call(SERVICE, method, &Writer::new().number(1, id).finish()).map(|_| ())
}

/// Accepts a received friend request.
pub fn accept(rpc: &mut dyn Rpc, invitation: u64) -> Result<(), Error> {
    with_number(rpc, method::ACCEPT_INVITATION, invitation)
}

/// Declines a received friend request.
pub fn decline(rpc: &mut dyn Rpc, invitation: u64) -> Result<(), Error> {
    with_number(rpc, method::IGNORE_INVITATION, invitation)
}

/// Takes back a sent friend request.
pub fn revoke(rpc: &mut dyn Rpc, invitation: u64) -> Result<(), Error> {
    with_number(rpc, method::REVOKE_INVITATION, invitation)
}

/// Removes the friend with this account number.
pub fn remove(rpc: &mut dyn Rpc, account: u64) -> Result<(), Error> {
    with_number(rpc, method::REMOVE_FRIEND, account)
}

/// Sets one attribute of a friend: `value` is a `Variant`, or empty to
/// take the attribute away.
fn update(rpc: &mut dyn Rpc, account: u64, name: &str, value: Writer) -> Result<(), Error> {
    let attribute = Writer::new().bytes(1, name.as_bytes()).message(2, value);
    let options = Writer::new().message(1, attribute);
    let request = Writer::new().number(1, account).message(2, options).finish();
    rpc.call(SERVICE, method::UPDATE_FRIEND_STATE, &request).map(|_| ())
}

/// Sets the note about a friend; an empty one takes it away.
pub fn set_note(rpc: &mut dyn Rpc, account: u64, note: &str) -> Result<(), Error> {
    let value = if note.is_empty() { Writer::new() } else { Writer::new().bytes(4, note.as_bytes()) };
    update(rpc, account, NOTE, value)
}

/// Makes a friend a favorite, or no longer one.
pub fn set_favorite(rpc: &mut dyn Rpc, account: u64, favorite: bool) -> Result<(), Error> {
    let value = if favorite { Writer::new().number(6, FAVORITES) } else { Writer::new() };
    update(rpc, account, GROUP, value)
}

/// Asks a BattleTag friend to become a Real ID friend.
pub fn upgrade_to_real_id(rpc: &mut dyn Rpc, account: u64) -> Result<(), Error> {
    let target = Writer::new().number(10, account);
    let options = Writer::new().number(1, 2);
    let request = Writer::new().message(1, target).message(2, options).finish();
    rpc.call(SERVICE, method::SEND_INVITATION, &request).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    #[test]
    fn friends_of_a_friend_come_in_pages() {
        let one = |id: u64, tag: &str| {
            Writer::new().number(1, id).number(2, 1).bytes(4, tag.as_bytes())
        };
        let first = Writer::new().message(1, one(5, "Ann#1")).number(2, 9).finish();
        let second = Writer::new().message(1, one(6, "Bo#2")).finish();
        let mut server = FakeServer::answering([first, second]);
        let found = view_friends(&mut server, 77).unwrap();
        let tags: Vec<_> = found.iter().map(|f| (f.account, f.battle_tag.as_str())).collect();
        assert_eq!(tags, [(5, "Ann#1"), (6, "Bo#2")]);
        let (_, method, body) = &server.asked[1];
        assert_eq!(*method, method::VIEW_FRIENDS);
        assert_eq!((proto::number(body, 1), proto::number(body, 2)), (Some(77), Some(9)));
    }

    #[test]
    fn an_email_is_a_target_of_its_own() {
        let mut server = FakeServer::default();
        send_invitation(&mut server, "someone@example.org", true).unwrap();
        let (_, _, body) = &server.asked[0];
        let target = proto::bytes(body, 1).unwrap();
        assert_eq!(proto::string(target, 11), Some("someone@example.org"));
        assert_eq!(proto::number(proto::bytes(body, 2).unwrap(), 1), Some(2));
        let refused = Error::LoginServer("refused with code 5003".into());
        assert_eq!(refusal_code(&refused), Some(5003));
    }

    #[test]
    fn notes_and_favorites_are_attributes_of_the_friend() {
        let mut server = FakeServer::default();
        set_favorite(&mut server, 7, true).unwrap();
        set_note(&mut server, 7, "hi").unwrap();
        let sent = &server.asked;
        let favorite = attribute(GROUP, Writer::new().number(6, 1));
        let options = Writer::new().message(1, favorite);
        assert_eq!(sent[0].2, Writer::new().number(1, 7).message(2, options).finish());
        let note = attribute(NOTE, Writer::new().bytes(4, b"hi"));
        let options = Writer::new().message(1, note);
        assert_eq!(sent[1].2, Writer::new().number(1, 7).message(2, options).finish());
        assert!(sent.iter().all(|call| call.1 == method::UPDATE_FRIEND_STATE));
    }

    fn attribute(name: &str, value: Writer) -> Writer {
        Writer::new().bytes(1, name.as_bytes()).message(2, value)
    }

    fn friend(account: u64, tag: &str) -> Writer {
        Writer::new().number(1, account).bytes(3, tag.as_bytes()).number(6, 1_600_000_000)
    }

    fn page(items: &[Writer], next: u64) -> Vec<u8> {
        let page = items.iter().fold(Writer::new(), |page, item| page.message(1, item.clone()));
        page.number(2, next).finish()
    }

    fn call(method: u32, items: &[Writer]) -> ServerCall {
        let body = items.iter().fold(Writer::new().number(1, 7), |b, i| b.message(2, i.clone()));
        ServerCall { service: LISTENER, method, body: body.finish() }
    }

    #[test]
    fn services_are_the_version_two_client_ones() {
        assert_eq!(SERVICE, proto::service("bnet.protocol.friends.v2.client.FriendsService"));
        assert_ne!(SERVICE, 0xa3dd_b1bd, "not the old friends service");
    }

    #[test]
    fn a_friend_reads_with_favorite_and_note() {
        let favorite = attribute(GROUP, Writer::new().number(6, 1));
        let note = attribute(NOTE, Writer::new().bytes(4, b"met in a raid"));
        let message = friend(42, "Someone#1234")
            .number(2, 2)
            .bytes(4, b"Some One")
            .message(5, favorite)
            .message(5, note)
            .finish();
        let friend = Friend::read(&message).unwrap();
        assert_eq!(friend.account, 42);
        assert_eq!(friend.battle_tag, "Someone#1234");
        assert_eq!(friend.level, Level::RealId);
        assert_eq!(friend.full_name.as_deref(), Some("Some One"));
        assert!(friend.favorite);
        assert_eq!(friend.note.as_deref(), Some("met in a raid"));
        assert_eq!(friend.since, Some(1_600_000_000));
        assert_eq!(friend.entity(), EntityId::account(42));
    }

    #[test]
    fn a_friend_without_attributes_is_no_favorite() {
        let friend = Friend::read(&friend(1, "Plain#1111").finish()).unwrap();
        assert!(!friend.favorite && friend.note.is_none() && friend.full_name.is_none());
        assert_eq!(Friend::read(&Writer::new().bytes(3, b"No#1").finish()), None, "no account");
    }

    #[test]
    fn load_subscribes_first_and_reads_every_page() {
        let mut server = FakeServer::answering([
            Vec::new(),
            page(&[friend(1, "One#1111"), friend(2, "Two#2222")], 77),
            page(&[friend(3, "Three#3333")], 0),
            page(&[Writer::new().number(1, 9).message(2, Writer::new().number(1, 5))], 0),
            page(&[Writer::new().number(1, 10).bytes(2, b"Far#4444")], 0),
        ]);
        let loaded = load(&mut server).unwrap();
        let accounts: Vec<_> = loaded.friends.iter().map(|f| f.account).collect();
        assert_eq!(accounts, [1, 2, 3]);
        let methods: Vec<_> = server.asked.iter().map(|(service, m, _)| (*service, *m)).collect();
        assert_eq!(
            methods,
            [
                (SERVICE, method::SUBSCRIBE),
                (SERVICE, method::GET_FRIENDS),
                (SERVICE, method::GET_FRIENDS),
                (SERVICE, method::GET_RECEIVED_INVITATIONS),
                (SERVICE, method::GET_SENT_INVITATIONS),
            ]
        );
        // The second page is asked for where the first ended, with names.
        let second = &server.asked[2].2;
        assert_eq!(proto::number(second, 2), Some(77));
        assert_eq!(proto::bytes(second, 1).and_then(|o| proto::number(o, 1)), Some(1));
        assert_eq!(proto::number(&server.asked[1].2, 2), None);

        let received: Vec<_> = loaded.received().map(|i| (i.id, i.account)).collect();
        assert_eq!(received, [(9, Some(5))]);
        let sent = &loaded.invitations[1];
        assert_eq!((sent.id, sent.direction), (10, Direction::Sent));
        assert_eq!(sent.name, "Far#4444");
    }

    #[test]
    fn a_failed_answer_fails_the_load() {
        let mut server = FakeServer::default();
        server.answers.push_back(Err(Error::LoginServer("refused with code 3".into())));
        assert!(load(&mut server).is_err());
        assert_eq!(server.asked.len(), 1);
    }

    #[test]
    fn listener_calls_become_events() {
        let added = event(&call(listener::FRIEND_ADDED, &[friend(4, "Four#4444")])).unwrap();
        assert!(matches!(&added, Event::Added(f) if f.len() == 1 && f[0].account == 4));

        let removed = call(listener::FRIEND_REMOVED, &[Writer::new().number(1, 4)]);
        assert_eq!(event(&removed), Some(Event::Removed(vec![4])));

        let gone = Writer::new().number(1, 9).number(2, 4);
        let expired = event(&call(listener::RECEIVED_INVITATION_REMOVED, &[gone])).unwrap();
        let expected = vec![(Direction::Received, 9, Removal::Expired)];
        assert_eq!(expired, Event::InvitationRemoved(expected));

        let inviter = Writer::new().number(1, 5).bytes(2, b"Asker#5555");
        let invitation = Writer::new().number(1, 9).message(2, inviter).number(8, 1_700_000_000);
        let Some(Event::InvitationAdded(new)) =
            event(&call(listener::RECEIVED_INVITATION_ADDED, &[invitation]))
        else {
            panic!("not an invitation");
        };
        assert_eq!((new[0].name.as_str(), new[0].expires), ("Asker#5555", Some(1_700_000_000)));
    }

    #[test]
    fn calls_of_other_services_are_not_friends_events() {
        let other = ServerCall { service: SERVICE ^ 1, method: 1, body: Vec::new() };
        assert_eq!(event(&other), None);
        let unknown = ServerCall { service: LISTENER, method: 99, body: Vec::new() };
        assert_eq!(event(&unknown), None);
    }

    #[test]
    fn events_keep_the_list_current() {
        let mut friends = Friends::default();
        friends.apply(&Event::Added(vec![Friend { account: 1, ..Friend::default() }]));
        let renamed = Friend { account: 1, battle_tag: "New#1".into(), ..Friend::default() };
        friends.apply(&Event::Added(vec![renamed]));
        assert_eq!(friends.friends.len(), 1, "added again replaces");
        assert_eq!(friends.friend(1).unwrap().battle_tag, "New#1");

        let favorite = attribute(GROUP, Writer::new().number(6, 1)).finish();
        let state = |attribute: &[u8]| {
            let message = Writer::new().number(1, 1).bytes(3, attribute).finish();
            Event::Updated(vec![FriendState::read(&message).unwrap()])
        };
        friends.apply(&state(&favorite));
        assert!(friends.friend(1).unwrap().favorite);
        friends.apply(&state(&attribute(GROUP, Writer::new()).finish()));
        assert!(!friends.friend(1).unwrap().favorite, "a group without a value takes it away");

        friends.apply(&Event::Removed(vec![1]));
        assert!(friends.friends.is_empty());
    }

    #[test]
    fn removed_invitations_leave_the_list() {
        let invitation = |id, direction| Invitation {
            id,
            direction,
            account: None,
            name: String::new(),
            full_name: None,
            level: Level::BattleTag,
            created: None,
            expires: None,
            program: None,
        };
        let mut friends = Friends::default();
        let both = vec![invitation(3, Direction::Received), invitation(3, Direction::Sent)];
        friends.apply(&Event::InvitationAdded(both));
        friends.apply(&Event::InvitationRemoved(vec![(Direction::Sent, 3, Removal::Revoked)]));
        assert_eq!(friends.invitations, [invitation(3, Direction::Received)]);
    }

    #[test]
    fn requests_are_written_as_the_service_reads_them() {
        let mut server = FakeServer::default();
        send_invitation(&mut server, "Someone#1234", false).unwrap();
        accept(&mut server, 11).unwrap();
        decline(&mut server, 12).unwrap();
        revoke(&mut server, 13).unwrap();
        remove(&mut server, 14).unwrap();
        let (_, method, body) = &server.asked[0];
        assert_eq!(*method, method::SEND_INVITATION);
        let target = proto::bytes(body, 1).unwrap();
        assert_eq!(proto::string(target, 12), Some("Someone#1234"));
        let options = proto::bytes(body, 2).unwrap();
        assert_eq!(proto::number(options, 1), Some(1));
        let rest: Vec<_> = server.asked[1..]
            .iter()
            .map(|(_, method, body)| (*method, proto::number(body, 1)))
            .collect();
        assert_eq!(
            rest,
            [
                (method::ACCEPT_INVITATION, Some(11)),
                (method::IGNORE_INVITATION, Some(12)),
                (method::REVOKE_INVITATION, Some(13)),
                (method::REMOVE_FRIEND, Some(14)),
            ]
        );
    }
}
