// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice chat, as far as Battle.net's servers have a part in it. The sound
//! itself goes through another company's service (Vivox); Battle.net says
//! who may join which voice channel there, and tells everyone who is in it
//! and who muted themselves.
//!
//! There are two kinds. A channel of a group, and a chat of several
//! friends, have voice of their own: one asks for access, joins, and tells
//! the club so ([`access`], [`tell`]). Two friends have none, so the client
//! makes a channel for the two of them, invites the other, and rings
//! ([`Calls`]).
//!
//! Access is a password of sorts: [`Credentials`] never show it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::proto::{self, EntityId, Writer};
use crate::rpc::{Rpc, ServerCall};
use crate::{Error, club};

const VOICE_SERVICE: u32 = proto::service("bnet.protocol.voice.v3.client.VoiceService");
const CREATE_LOGIN_CREDENTIALS: u32 = 1;

const CHANNEL_SERVICE: u32 = proto::service("bnet.protocol.channel.v2.ChannelService");
mod channel {
    pub const FIND_CHANNEL: u32 = 6;
    pub const SUBSCRIBE: u32 = 10;
    pub const LEAVE: u32 = 31;
    pub const SET_MEMBER_ATTRIBUTE: u32 = 40;
    pub const SEND_INVITATION: u32 = 50;
    pub const ACCEPT_INVITATION: u32 = 51;
    pub const GET_JOIN_VOICE_TOKEN: u32 = 70;
}
pub const CHANNEL_LISTENER: u32 = proto::service("bnet.protocol.channel.v2.ChannelListener");
mod channel_listener {
    pub const MEMBER_ADDED: u32 = 3;
    pub const MEMBER_REMOVED: u32 = 4;
    pub const MEMBER_ATTRIBUTE_CHANGED: u32 = 5;
}
const MEMBERSHIP_SERVICE: u32 =
    proto::service("bnet.protocol.channel.v2.membership.ChannelMembershipService");
const MEMBERSHIP_SUBSCRIBE: u32 = 1;
const MEMBERSHIP_UNSUBSCRIBE: u32 = 2;
pub const MEMBERSHIP_LISTENER: u32 =
    proto::service("bnet.protocol.channel.v2.membership.ChannelMembershipListener");
mod membership_listener {
    pub const CHANNEL_ADDED: u32 = 1;
    pub const CHANNEL_REMOVED: u32 = 2;
    pub const INVITATION_ADDED: u32 = 3;
}
const NOTIFICATION_SERVICE: u32 =
    proto::service("bnet.protocol.notification.v2.client.NotificationService");
const SEND_NOTIFICATION: u32 = 1;
pub const NOTIFICATION_LISTENER: u32 =
    proto::service("bnet.protocol.notification.v2.client.NotificationListener");
const ON_NOTIFICATION: u32 = 1;

/// The version of the voice service asked for: the one whose addresses the
/// official client is given.
const PROVIDER: u64 = 1;

/// The launcher's program code, and "enUS", which the official client names
/// its channels for two with whatever its language.
const APP: u32 = u32::from_be_bytes(*b"\0App");
const LOCALE: u32 = u32::from_be_bytes(*b"enUS");
const CHANNEL_TYPE: &str = "whisper_voice";
const IDENTITY: &str = "WHISPER_VOICE";
/// What a member of such a channel says of themselves.
const VOICE_STATE: &str = "App.MemberVoiceState";
/// The ring.
const RING: &str = "App.WhisperVoiceNotification";
const RING_TYPE: &str = "App.MessageType";
const RING_PAYLOAD: &str = "App.MessagePayload";
const CALL_REQUEST: u64 = 1;

/// How often the ring is sent again until it is answered, as the official
/// client does.
const RING_EVERY: Duration = Duration::from_secs(3);
/// How long it rings unanswered.
const RING_FOR: Duration = Duration::from_secs(60);
/// A caller that has not rung again for this long has given up.
const RING_LASTS: Duration = Duration::from_secs(10);

/// What lets one sign in to the voice service, or join a channel of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    /// The account's name there.
    pub account: String,
    pub token: String,
    /// The server's address.
    pub url: String,
    /// Only listening is allowed.
    pub muted: bool,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("muted", &self.muted).finish_non_exhaustive()
    }
}

impl Credentials {
    fn read(message: &[u8]) -> Credentials {
        let text = |field| proto::string(message, field).unwrap_or_default().to_owned();
        Credentials {
            account: text(1),
            token: text(2),
            url: text(3),
            muted: proto::number(message, 4) == Some(1),
        }
    }
}

/// A voice channel and what lets one join it.
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    pub uri: String,
    pub credentials: Credentials,
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access").field("credentials", &self.credentials).finish_non_exhaustive()
    }
}

impl Access {
    /// Of an answer with the channel's address and the credentials.
    fn read(answer: &[u8]) -> Result<Access, Error> {
        let uri = proto::string(answer, 1).filter(|uri| !uri.is_empty());
        let credentials = proto::bytes(answer, 2).map(Credentials::read);
        match (uri, credentials) {
            (Some(uri), Some(credentials)) => Ok(Access { uri: uri.to_owned(), credentials }),
            _ => Err(Error::LoginServer("no access to the voice channel was given".to_owned())),
        }
    }
}

/// What lets the account sign in to the voice service.
pub fn login(rpc: &mut dyn Rpc) -> Result<Credentials, Error> {
    let answer = rpc.call(VOICE_SERVICE, CREATE_LOGIN_CREDENTIALS, &[])?;
    proto::bytes(&answer, 1)
        .map(Credentials::read)
        .filter(|found| !found.token.is_empty() && !found.url.is_empty())
        .ok_or(Error::LoginServer("no login to the voice service was given".to_owned()))
}

/// Access to the voice of a group's channel, or of a chat of several
/// friends.
pub fn access(rpc: &mut dyn Rpc, own: u64, club: u64, stream: u64) -> Result<Access, Error> {
    let request = Writer::new()
        .message(1, Writer::new().number(3, own))
        .number(2, club)
        .number(3, stream)
        .number(4, PROVIDER);
    Access::read(&rpc.call(club::SERVICE, club::method::GET_STREAM_VOICE_TOKEN, &request.finish())?)
}

/// Tells a club that the account joined the voice of a channel, left it, or
/// muted itself; the server tells the others.
pub fn tell(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    stream: u64,
    joined: bool,
    muted: bool,
) -> Result<(), Error> {
    let voice = Writer::new()
        .number(1, stream)
        .number(2, joined.into())
        .number(3, muted.into())
        .number(4, joined.into());
    let request = Writer::new()
        .message(1, Writer::new().number(3, own))
        .number(2, club)
        .message(3, Writer::new().message(1, voice));
    rpc.call(club::SERVICE, club::method::UPDATE_SUBSCRIBER_STATE, &request.finish()).map(|_| ())
}

/// One side of a call between two friends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Side {
    /// In voice.
    pub active: bool,
    /// Muted themselves.
    pub muted: bool,
}

impl Side {
    fn read(blob: &[u8]) -> Side {
        Side {
            active: proto::number(blob, 1) == Some(1),
            muted: proto::number(blob, 2).is_some_and(|state| state != 0),
        }
    }

    /// As the official client writes it: how the microphone is only while
    /// in voice.
    fn write(self) -> Vec<u8> {
        let state = Writer::new().number(1, self.active.into());
        if self.active { state.number(2, self.muted.into()) } else { state }.finish()
    }

    /// Of the attributes of a member, if one is it.
    fn of_attributes(attributes: &[&[u8]]) -> Option<Side> {
        attributes.iter().find(|one| proto::string(one, 1) == Some(VOICE_STATE)).map(|one| {
            let value = proto::bytes(one, 2).unwrap_or_default();
            Side::read(proto::bytes(value, 5).unwrap_or_default())
        })
    }
}

/// How voice with a friend stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Call {
    pub own: Side,
    pub theirs: Side,
    /// The friend is being rung.
    pub ringing: bool,
    /// The friend rings.
    pub incoming: bool,
}

/// A channel for two, as the server names it: kept as it came, to name it
/// the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Channel {
    id: Vec<u8>,
}

impl Channel {
    fn read(id: &[u8]) -> Channel {
        Channel { id: id.to_vec() }
    }

    /// Its server and its number there.
    fn key(&self) -> (Option<u64>, Option<u64>, Option<u64>) {
        let host = proto::bytes(&self.id, 2).unwrap_or_default();
        (proto::number(host, 1), proto::number(host, 2), proto::number(&self.id, 3))
    }

    fn is(&self, id: &[u8]) -> bool {
        self.key() == Channel::read(id).key()
    }
}

#[derive(Debug, Clone)]
struct Ringing {
    id: u64,
    since: Instant,
    last: Instant,
}

#[derive(Debug, Clone, Default)]
struct Peer {
    channel: Option<Channel>,
    /// They are in the channel, not just invited.
    present: bool,
    own: Side,
    theirs: Side,
    ringing: Option<Ringing>,
    /// When they last rang.
    rung: Option<Instant>,
    /// The channel was asked for, to join its voice.
    wanted: bool,
}

/// What [`Calls`] asks to be done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wish {
    /// The channel is there: join its voice with this.
    Join { peer: u64, access: Access },
    /// It could not be had.
    Failed { peer: u64 },
}

/// Voice between the account and one friend each.
pub struct Calls {
    own: u64,
    /// The launcher's own game account, as `(number, region)`.
    game: (u64, u64),
    peers: BTreeMap<u64, Peer>,
}

/// A game account as the newer services name it, and as the older did.
fn handle((id, region): (u64, u64)) -> Writer {
    Writer::new().number(1, id).number(2, APP.into()).number(3, region)
}

fn old_handle((id, region): (u64, u64)) -> Writer {
    Writer::new().fixed32(1, id as u32).fixed32(2, APP).number(3, region)
}

fn id_and_region(game: EntityId) -> (u64, u64) {
    (game.low, (game.high >> 32) & 0xff)
}

fn attribute(name: &str, value: Writer) -> Writer {
    Writer::new().bytes(1, name.as_bytes()).message(2, value)
}

impl Calls {
    /// Starts following calls: the server then tells of channels for two
    /// and of invitations to them. `own_game` is the launcher's own game
    /// account.
    pub fn start(rpc: &mut dyn Rpc, own: u64, own_game: EntityId) -> Result<Calls, Error> {
        let mut calls = Calls { own, game: id_and_region(own_game), peers: BTreeMap::new() };
        let request = Writer::new().message(2, handle(calls.game)).finish();
        let answer = rpc.call(MEMBERSHIP_SERVICE, MEMBERSHIP_SUBSCRIBE, &request)?;
        let state = proto::bytes(&answer, 1).unwrap_or_default();
        // Left over from a connection that broke: nobody here is in their
        // voice, so they are left.
        for old in proto::all_bytes(state, 1).into_iter().filter(|found| calls.is_call(found)) {
            if let Some(id) = proto::bytes(old, 1) {
                let _ = calls.leave_channel(rpc, &Channel::read(id));
            }
        }
        for invitation in proto::all_bytes(state, 2) {
            calls.invited(rpc, invitation);
        }
        Ok(calls)
    }

    /// Stops following them.
    pub fn stop(&mut self, rpc: &mut dyn Rpc) {
        let peers: Vec<u64> = self.peers.keys().copied().collect();
        for peer in peers {
            let _ = self.leave(rpc, peer, Instant::now());
        }
        let request = Writer::new().message(2, handle(self.game)).finish();
        let _ = rpc.call(MEMBERSHIP_SERVICE, MEMBERSHIP_UNSUBSCRIBE, &request);
    }

    /// How every call stands; those where nothing happens are left out.
    pub fn shown(&self) -> BTreeMap<u64, Call> {
        let calls = self.peers.iter().map(|(&peer, state)| {
            let call = Call {
                own: state.own,
                theirs: state.theirs,
                ringing: state.ringing.is_some(),
                incoming: state.rung.is_some() && !state.own.active,
            };
            (peer, call)
        });
        calls.filter(|(_, call)| *call != Call::default()).collect()
    }

    /// Whether a channel is one for two.
    fn is_call(&self, description: &[u8]) -> bool {
        let kind = proto::bytes(description, 2).unwrap_or_default();
        proto::string(kind, 3) == Some(CHANNEL_TYPE)
    }

    /// The friend a channel is for: the one of its two who is not oneself.
    fn peer_of(&self, description: &[u8]) -> Option<u64> {
        let state = proto::bytes(description, 110)?;
        let mut two: Vec<u64> = Vec::new();
        for (field, value) in proto::fields(state)? {
            match (field, value) {
                (6, proto::Value::Bytes(account)) => two.extend(proto::number(account, 1)),
                (7, proto::Value::Number(account)) => two.push(account),
                // All in one.
                (7, proto::Value::Bytes(packed)) => two.extend(proto::unpack(packed)),
                _ => {}
            }
        }
        two.into_iter().find(|&account| account != self.own && account != 0)
    }

    fn request(&self, channel: &Channel) -> Writer {
        Writer::new().bytes(2, &channel.id)
    }

    fn leave_channel(&self, rpc: &mut dyn Rpc, channel: &Channel) -> Result<(), Error> {
        let request = self.request(channel).message(3, handle(self.game));
        rpc.call(CHANNEL_SERVICE, channel::LEAVE, &request.finish()).map(|_| ())
    }

    /// The user wants to be in voice with `peer`: what to do now, if the
    /// channel is there already. `their_game` is the friend's launcher, if
    /// they are online.
    pub fn join(
        &mut self,
        rpc: &mut dyn Rpc,
        peer: u64,
        their_game: Option<EntityId>,
    ) -> Result<Option<Wish>, Error> {
        let state = self.peers.entry(peer).or_default();
        state.rung = None;
        if state.channel.is_some() {
            return self.enter(rpc, peer, their_game).map(Some);
        }
        state.wanted = true;
        let old = |account: u64| Writer::new().fixed32(1, account as u32);
        let options = Writer::new()
            .message(1, Writer::new().fixed32(2, APP).bytes(3, CHANNEL_TYPE.as_bytes()))
            .bytes(2, IDENTITY.as_bytes())
            .fixed32(3, LOCALE)
            .message(6, old(self.own))
            .message(6, old(peer))
            .number(7, self.own)
            .number(7, peer);
        let request = Writer::new().message(2, options).message(3, handle(self.game));
        // The server answers by telling of the channel.
        if let Err(error) = rpc.call(CHANNEL_SERVICE, channel::FIND_CHANNEL, &request.finish()) {
            self.peers.remove(&peer);
            return Err(error);
        }
        Ok(None)
    }

    /// Asks for the access, and invites the friend if they are not there.
    fn enter(
        &mut self,
        rpc: &mut dyn Rpc,
        peer: u64,
        their_game: Option<EntityId>,
    ) -> Result<Wish, Error> {
        let Some(state) = self.peers.get_mut(&peer) else { return Ok(Wish::Failed { peer }) };
        state.wanted = false;
        let present = state.present;
        let Some(channel) = state.channel.clone() else { return Ok(Wish::Failed { peer }) };
        let request = self.request(&channel).number(3, PROVIDER).message(4, handle(self.game));
        let answer = rpc.call(CHANNEL_SERVICE, channel::GET_JOIN_VOICE_TOKEN, &request.finish())?;
        let access = Access::read(&answer)?;
        if !present && let Some(game) = their_game {
            let game = id_and_region(game);
            let options =
                Writer::new().bytes(1, &channel.id).message(2, old_handle(game)).message(5, handle(game));
            let request = Writer::new().message(2, options).message(3, handle(self.game));
            // Already invited: the ring tells them all the same.
            let _ = rpc.call(CHANNEL_SERVICE, channel::SEND_INVITATION, &request.finish());
        }
        Ok(Wish::Join { peer, access })
    }

    fn set_own(&mut self, rpc: &mut dyn Rpc, peer: u64, side: Side) -> Result<(), Error> {
        let Some(state) = self.peers.get_mut(&peer) else { return Ok(()) };
        state.own = side;
        let Some(channel) = state.channel.clone() else { return Ok(()) };
        let blob = Writer::new().bytes(5, &side.write());
        let assignment = Writer::new()
            .message(1, old_handle(self.game))
            .message(2, attribute(VOICE_STATE, blob))
            .message(3, handle(self.game));
        let request = self.request(&channel).message(3, assignment).message(4, handle(self.game));
        rpc.call(CHANNEL_SERVICE, channel::SET_MEMBER_ATTRIBUTE, &request.finish()).map(|_| ())
    }

    /// The account is in the voice now: says so, and rings the friend if
    /// they are online and not in it.
    pub fn joined(
        &mut self,
        rpc: &mut dyn Rpc,
        peer: u64,
        muted: bool,
        online: bool,
        now: Instant,
        unix_micros: u64,
    ) -> Result<(), Error> {
        self.set_own(rpc, peer, Side { active: true, muted })?;
        let Some(state) = self.peers.get_mut(&peer) else { return Ok(()) };
        if online && !state.theirs.active {
            state.ringing = Some(Ringing { id: unix_micros, since: now, last: now });
            return ring(rpc, peer, unix_micros, true);
        }
        Ok(())
    }

    /// Tells the friend whether the own microphone is muted.
    pub fn mute(&mut self, rpc: &mut dyn Rpc, peer: u64, muted: bool) -> Result<(), Error> {
        self.set_own(rpc, peer, Side { active: true, muted })
    }

    /// "Cancel" while ringing: stops, and stays in voice.
    pub fn cancel_ring(&mut self, rpc: &mut dyn Rpc, peer: u64) -> Result<(), Error> {
        match self.peers.get_mut(&peer).and_then(|state| state.ringing.take()) {
            Some(ringing) => ring(rpc, peer, ringing.id, false),
            None => Ok(()),
        }
    }

    /// "Ignore": the friend's ring no longer shows.
    pub fn ignore(&mut self, peer: u64) {
        if let Some(state) = self.peers.get_mut(&peer) {
            state.rung = None;
        }
    }

    /// The user left the voice: says so, and leaves the channel with nobody
    /// in its voice.
    pub fn leave(&mut self, rpc: &mut dyn Rpc, peer: u64, _now: Instant) -> Result<(), Error> {
        let canceled = self.cancel_ring(rpc, peer);
        let was = self.peers.get(&peer).is_some_and(|state| state.own.active);
        let told = if was { self.set_own(rpc, peer, Side::default()) } else { Ok(()) };
        if let Some(state) = self.peers.get_mut(&peer) {
            state.wanted = false;
        }
        self.leave_if_quiet(rpc, peer)?;
        canceled.and(told)
    }

    fn leave_if_quiet(&mut self, rpc: &mut dyn Rpc, peer: u64) -> Result<(), Error> {
        let quiet = self.peers.get(&peer).is_some_and(|state| {
            !state.own.active && !state.theirs.active && !state.wanted
        });
        if !quiet {
            return Ok(());
        }
        match self.peers.remove(&peer).and_then(|state| state.channel) {
            Some(channel) => self.leave_channel(rpc, &channel),
            None => Ok(()),
        }
    }

    /// An invitation: to a call, it is accepted, as the official client
    /// does by itself; whether to join the voice is the user's choice.
    fn invited(&mut self, rpc: &mut dyn Rpc, invitation: &[u8]) {
        let description = proto::bytes(invitation, 4).unwrap_or_default();
        if !self.is_call(description) {
            return;
        }
        let (Some(id), Some(channel)) = (proto::number(invitation, 1), proto::bytes(description, 1))
        else {
            return;
        };
        let request = self.request(&Channel::read(channel)).fixed64(3, id).message(4, handle(self.game));
        if let Err(error) = rpc.call(CHANNEL_SERVICE, channel::ACCEPT_INVITATION, &request.finish()) {
            eprintln!("openbnet: a friend's voice channel was not entered ({error})");
        }
    }

    /// Reads who is in a channel and how their voice stands.
    fn subscribe(&mut self, rpc: &mut dyn Rpc, peer: u64, channel: &Channel) -> Result<(), Error> {
        let request = self.request(channel).message(3, handle(self.game));
        let answer = rpc.call(CHANNEL_SERVICE, channel::SUBSCRIBE, &request.finish())?;
        let found = proto::bytes(&answer, 1).unwrap_or_default();
        for member in proto::all_bytes(found, 6) {
            self.member(peer, member);
        }
        Ok(())
    }

    /// A member as the server describes them.
    fn member(&mut self, peer: u64, member: &[u8]) {
        let account = proto::number(member, 6);
        let game = proto::bytes(member, 7).and_then(|game| proto::number(game, 1));
        if account == Some(self.own) || game == Some(self.game.0) {
            return;
        }
        let Some(state) = self.peers.get_mut(&peer) else { return };
        state.present = true;
        state.theirs = Side::of_attributes(&proto::all_bytes(member, 5)).unwrap_or_default();
        if state.theirs.active {
            state.ringing = None;
        }
    }

    fn peer_in(&self, id: &[u8]) -> Option<u64> {
        let found = self.peers.iter().find(|(_, state)| {
            state.channel.as_ref().is_some_and(|channel| channel.is(id))
        });
        found.map(|(&peer, _)| peer)
    }

    /// Takes in a call from the server; `None` if it is not about calls.
    /// `their_game` tells a friend's launcher if they are online;
    /// `may_ring` who may call: friends.
    pub fn handle(
        &mut self,
        rpc: &mut dyn Rpc,
        call: &ServerCall,
        now: Instant,
        their_game: &dyn Fn(u64) -> Option<EntityId>,
        may_ring: &dyn Fn(u64) -> bool,
    ) -> Option<Vec<Wish>> {
        let body = call.body.as_slice();
        let mut wishes = Vec::new();
        match (call.service, call.method) {
            (MEMBERSHIP_LISTENER, membership_listener::CHANNEL_ADDED) => {
                let description = proto::bytes(body, 3)?;
                if !self.is_call(description) {
                    return None;
                }
                let channel = Channel::read(proto::bytes(description, 1)?);
                let Some(peer) = self.peer_of(description) else {
                    eprintln!("openbnet: a voice channel for two did not say who it is for");
                    return Some(wishes);
                };
                let state = self.peers.entry(peer).or_default();
                state.channel = Some(channel.clone());
                let wanted = state.wanted;
                if let Err(error) = self.subscribe(rpc, peer, &channel) {
                    eprintln!("openbnet: a friend's voice channel is not followed ({error})");
                }
                if wanted {
                    wishes.push(self.enter(rpc, peer, their_game(peer)).unwrap_or_else(|error| {
                        eprintln!("openbnet: voice with a friend could not be joined ({error})");
                        Wish::Failed { peer }
                    }));
                }
            }
            (MEMBERSHIP_LISTENER, membership_listener::CHANNEL_REMOVED) => {
                let peer = self.peer_in(proto::bytes(body, 4)?)?;
                self.peers.remove(&peer);
            }
            (MEMBERSHIP_LISTENER, membership_listener::INVITATION_ADDED) => {
                self.invited(rpc, proto::bytes(body, 3)?);
            }
            (CHANNEL_LISTENER, channel_listener::MEMBER_ADDED) => {
                let peer = self.peer_in(proto::bytes(body, 3)?)?;
                self.member(peer, proto::bytes(body, 4)?);
            }
            (CHANNEL_LISTENER, channel_listener::MEMBER_REMOVED) => {
                let peer = self.peer_in(proto::bytes(body, 3)?)?;
                let game = proto::bytes(body, 9).and_then(|game| proto::number(game, 1));
                if proto::number(body, 6) == Some(self.own) || game == Some(self.game.0) {
                    self.peers.remove(&peer);
                } else if let Some(state) = self.peers.get_mut(&peer) {
                    state.present = false;
                    state.theirs = Side::default();
                    state.rung = None;
                    let _ = self.leave_if_quiet(rpc, peer);
                }
            }
            (CHANNEL_LISTENER, channel_listener::MEMBER_ATTRIBUTE_CHANGED) => {
                let peer = self.peer_in(proto::bytes(body, 3)?)?;
                let assignment = proto::bytes(body, 4)?;
                // The newer name, or else the older.
                let who = proto::bytes(assignment, 3).or_else(|| proto::bytes(assignment, 1));
                let who = who.and_then(|who| proto::number(who, 1));
                let side = Side::of_attributes(&proto::all_bytes(assignment, 2));
                if who != Some(self.game.0)
                    && let (Some(side), Some(state)) = (side, self.peers.get_mut(&peer))
                {
                    state.present = true;
                    state.theirs = side;
                    if side.active {
                        state.ringing = None;
                    } else {
                        state.rung = None;
                        let _ = self.leave_if_quiet(rpc, peer);
                    }
                }
            }
            (NOTIFICATION_LISTENER, ON_NOTIFICATION) => {
                let rings = proto::all_bytes(body, 1);
                let rings = rings.into_iter().filter(|one| proto::string(one, 1) == Some(RING));
                for one in rings {
                    self.rung(one, now, may_ring);
                }
            }
            _ => return None,
        }
        Some(wishes)
    }

    fn rung(&mut self, ring: &[u8], now: Instant, may_ring: &dyn Fn(u64) -> bool) {
        let sender = proto::bytes(ring, 2).and_then(|sender| proto::number(sender, 1));
        let attributes = proto::all_bytes(ring, 4);
        let value = |name: &str| {
            let found = attributes.iter().find(|one| proto::string(one, 1) == Some(name));
            found.and_then(|one| proto::bytes(one, 2))
        };
        // A whole number, signed or not.
        let kind = value(RING_TYPE)
            .and_then(|value| proto::number(value, 2).or_else(|| proto::number(value, 6)));
        let payload = value(RING_PAYLOAD).and_then(|value| proto::bytes(value, 5));
        let (Some(sender), Some(CALL_REQUEST), Some(payload)) = (sender, kind, payload) else {
            eprintln!(
                "openbnet: a ring was not understood: sender {}, type {kind:?}, payload {}",
                sender.is_some(),
                payload.is_some()
            );
            return;
        };
        if sender == self.own || !may_ring(sender) {
            return;
        }
        let state = self.peers.entry(sender).or_default();
        let calls = proto::number(payload, 1) == Some(1);
        state.rung = (calls && !state.own.active).then_some(now);
    }

    /// What time brings: rings again, gives up ringing, and takes away the
    /// ring of someone who no longer does. For calling now and then.
    pub fn tick(&mut self, rpc: &mut dyn Rpc, now: Instant) {
        let mut again = Vec::new();
        for (&peer, state) in &mut self.peers {
            if state.rung.is_some_and(|last| now.duration_since(last) >= RING_LASTS) {
                state.rung = None;
            }
            let Some(ringing) = &mut state.ringing else { continue };
            if now.duration_since(ringing.since) >= RING_FOR {
                again.push((peer, ringing.id, false));
                state.ringing = None;
            } else if now.duration_since(ringing.last) >= RING_EVERY {
                ringing.last = now;
                again.push((peer, ringing.id, true));
            }
        }
        // Nothing left of those who only rang.
        self.peers.retain(|_, state| {
            state.channel.is_some() || state.wanted || state.rung.is_some() || state.own.active
        });
        for (peer, id, active) in again {
            if let Err(error) = ring(rpc, peer, id, active) {
                eprintln!("openbnet: the friend was not rung ({error})");
            }
        }
    }
}

/// Rings a friend, or takes it back.
fn ring(rpc: &mut dyn Rpc, peer: u64, id: u64, active: bool) -> Result<(), Error> {
    let payload = Writer::new().number(1, active.into()).number(2, id).finish();
    let options = Writer::new()
        .bytes(1, RING.as_bytes())
        .number(2, peer)
        .message(3, Writer::new().number(1, APP.into()))
        .message(4, attribute(RING_TYPE, Writer::new().number(2, CALL_REQUEST)))
        .message(4, attribute(RING_PAYLOAD, Writer::new().bytes(5, &payload)));
    let request = Writer::new().message(2, options).finish();
    rpc.call(NOTIFICATION_SERVICE, SEND_NOTIFICATION, &request).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    const OWN: u64 = 100;
    const PEER: u64 = 200;
    const OWN_GAME: EntityId = EntityId { high: 0x0200_0001_0041_7070, low: 11 };
    const PEER_GAME: EntityId = EntityId { high: 0x0200_0001_0041_7070, low: 22 };

    fn id() -> Writer {
        Writer::new().message(2, Writer::new().number(1, 5).number(2, 6)).fixed32(3, 77).number(4, 1)
    }

    fn description() -> Writer {
        let two = Writer::new().number(7, OWN).number(7, PEER);
        Writer::new()
            .message(1, id())
            .message(2, Writer::new().fixed32(2, APP).bytes(3, CHANNEL_TYPE.as_bytes()))
            .message(110, two)
    }

    fn call(service: u32, method: u32, body: Writer) -> ServerCall {
        ServerCall { service, method, body: body.finish() }
    }

    fn online(account: u64) -> Option<EntityId> {
        (account == PEER).then_some(PEER_GAME)
    }

    fn is_friend(account: u64) -> bool {
        account == PEER
    }

    fn token() -> Vec<u8> {
        let credentials =
            Writer::new().bytes(1, b".made.up.").bytes(2, b"secret").bytes(3, b"https://voice.example");
        Writer::new().bytes(1, b"sip:room@example").message(2, credentials).finish()
    }

    fn started() -> Calls {
        Calls::start(&mut FakeServer::default(), OWN, OWN_GAME).unwrap()
    }

    fn state(game: EntityId, side: Side) -> ServerCall {
        let blob = Writer::new().bytes(5, &side.write());
        let assignment =
            Writer::new().message(2, attribute(VOICE_STATE, blob)).message(3, handle(id_and_region(game)));
        call(
            CHANNEL_LISTENER,
            channel_listener::MEMBER_ATTRIBUTE_CHANGED,
            Writer::new().message(3, id()).message(4, assignment),
        )
    }

    fn ring_from(account: u64, active: bool) -> ServerCall {
        let payload = Writer::new().number(1, active.into()).number(2, 9).finish();
        let one = Writer::new()
            .bytes(1, RING.as_bytes())
            .message(2, Writer::new().number(1, account))
            .message(4, attribute(RING_TYPE, Writer::new().number(2, 1)))
            .message(4, attribute(RING_PAYLOAD, Writer::new().bytes(5, &payload)));
        call(NOTIFICATION_LISTENER, ON_NOTIFICATION, Writer::new().message(1, one))
    }

    fn methods(server: &FakeServer) -> Vec<(u32, u32)> {
        server.asked.iter().map(|(service, method, _)| (*service, *method)).collect()
    }

    /// The account in the voice of its channel with the friend, ringing.
    fn calling(now: Instant) -> Calls {
        let mut calls = started();
        assert_eq!(calls.join(&mut FakeServer::default(), PEER, online(PEER)).unwrap(), None);
        let added = call(
            MEMBERSHIP_LISTENER,
            membership_listener::CHANNEL_ADDED,
            Writer::new().message(3, description()),
        );
        let mut server = FakeServer::answering([Vec::new(), token()]);
        let wishes = calls.handle(&mut server, &added, now, &online, &is_friend).unwrap();
        assert!(matches!(&wishes[..], [Wish::Join { peer: PEER, .. }]));
        assert_eq!(
            methods(&server),
            [(CHANNEL_SERVICE, 10), (CHANNEL_SERVICE, 70), (CHANNEL_SERVICE, 50)]
        );
        calls.joined(&mut FakeServer::default(), PEER, false, true, now, 1234).unwrap();
        calls
    }

    #[test]
    fn a_call_rings_every_three_seconds_until_it_is_answered() {
        let now = Instant::now();
        let mut calls = calling(now);
        assert!(calls.shown()[&PEER].ringing);
        let mut server = FakeServer::default();
        calls.tick(&mut server, now + Duration::from_secs(1));
        assert!(server.asked.is_empty());
        calls.tick(&mut server, now + Duration::from_secs(3));
        assert_eq!(methods(&server), [(NOTIFICATION_SERVICE, 1)]);
        // Answered: their voice shows, and it rings no more.
        let joined = state(PEER_GAME, Side { active: true, muted: true });
        calls.handle(&mut server, &joined, now, &online, &is_friend).unwrap();
        let shown = calls.shown()[&PEER];
        assert_eq!((shown.ringing, shown.theirs.active, shown.theirs.muted), (false, true, true));
        calls.tick(&mut server, now + Duration::from_secs(9));
        assert_eq!(server.asked.len(), 1);
    }

    #[test]
    fn an_unanswered_call_gives_up_and_stays_in_voice() {
        let now = Instant::now();
        let mut calls = calling(now);
        let mut server = FakeServer::default();
        calls.tick(&mut server, now + RING_FOR);
        let ring = &server.asked[0].2;
        let options = proto::bytes(ring, 2).unwrap();
        let payload = proto::all_bytes(options, 4)[1];
        let payload = proto::bytes(proto::bytes(payload, 2).unwrap(), 5).unwrap();
        assert_eq!((proto::number(payload, 1), proto::number(payload, 2)), (Some(0), Some(1234)));
        let shown = calls.shown()[&PEER];
        assert!(shown.own.active && !shown.ringing);
    }

    #[test]
    fn leaving_leaves_the_channel_only_once_nobody_is_in_its_voice() {
        let now = Instant::now();
        let mut calls = calling(now);
        let there = state(PEER_GAME, Side { active: true, muted: false });
        calls.handle(&mut FakeServer::default(), &there, now, &online, &is_friend).unwrap();
        let mut server = FakeServer::default();
        calls.leave(&mut server, PEER, now).unwrap();
        assert_eq!(methods(&server), [(CHANNEL_SERVICE, 40)]);
        assert!(calls.shown()[&PEER].theirs.active);
        let gone = state(PEER_GAME, Side::default());
        calls.handle(&mut server, &gone, now, &online, &is_friend).unwrap();
        assert_eq!(methods(&server)[1], (CHANNEL_SERVICE, 31));
        assert!(calls.shown().is_empty());
    }

    #[test]
    fn a_friend_rings_until_they_stop_and_a_stranger_never_does() {
        let now = Instant::now();
        let mut calls = started();
        let mut server = FakeServer::default();
        calls.handle(&mut server, &ring_from(300, true), now, &online, &is_friend).unwrap();
        assert!(calls.shown().is_empty());
        calls.handle(&mut server, &ring_from(PEER, true), now, &online, &is_friend).unwrap();
        assert!(calls.shown()[&PEER].incoming);
        calls.handle(&mut server, &ring_from(PEER, false), now, &online, &is_friend).unwrap();
        assert!(calls.shown().is_empty());
        calls.handle(&mut server, &ring_from(PEER, true), now, &online, &is_friend).unwrap();
        calls.tick(&mut server, now + RING_LASTS);
        assert!(calls.shown().is_empty());
    }

    #[test]
    fn an_invitation_to_a_call_is_accepted_and_no_other() {
        let mut calls = started();
        let invitation = |description| {
            let invitation = Writer::new().fixed64(1, 8).message(4, description);
            call(MEMBERSHIP_LISTENER, 3, Writer::new().message(3, invitation))
        };
        let mut server = FakeServer::default();
        calls.handle(&mut server, &invitation(description()), Instant::now(), &online, &is_friend);
        assert_eq!(methods(&server), [(CHANNEL_SERVICE, 51)]);
        // The channel is named as it came.
        assert_eq!(proto::bytes(&server.asked[0].2, 2), Some(id().finish().as_slice()));
        let other = Writer::new().message(1, id());
        calls.handle(&mut server, &invitation(other), Instant::now(), &online, &is_friend);
        assert_eq!(server.asked.len(), 1);
    }

    #[test]
    fn the_voice_state_is_written_as_the_official_client_writes_it() {
        assert_eq!(Side::default().write(), [8, 0]);
        assert_eq!(Side { active: true, muted: false }.write(), [8, 1, 16, 0]);
        assert_eq!(Side { active: true, muted: true }.write(), [8, 1, 16, 1]);
    }

    #[test]
    fn a_channel_of_a_group_gives_access_and_is_told_of_it() {
        let mut server = FakeServer::answering([token()]);
        let found = access(&mut server, OWN, 7, 2).unwrap();
        assert_eq!(found.uri, "sip:room@example");
        assert!(!format!("{found:?}").contains("secret") && !format!("{found:?}").contains("room"));
        tell(&mut server, OWN, 7, 2, true, true).unwrap();
        assert_eq!(methods(&server), [(club::SERVICE, 108), (club::SERVICE, 36)]);
        let options = proto::bytes(&server.asked[1].2, 3).unwrap();
        let voice = proto::bytes(options, 1).unwrap();
        let read: Vec<_> = (1..=4).map(|field| proto::number(voice, field)).collect();
        assert_eq!(read, [Some(2), Some(1), Some(1), Some(1)]);
    }
}
