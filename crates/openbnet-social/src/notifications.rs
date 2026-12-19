// SPDX-License-Identifier: GPL-3.0-or-later
//! The account's notifications: what the official client lists under the
//! bell at the top right, with a red number for those not seen yet.
//!
//! The official client keeps no list of them on any server. It builds the
//! list itself from what the login server tells it about other things, keeps
//! it in a table of its own, and forgets an item when the user dismisses it.
//! Of the kinds it knows (friend requests, whispers, voice calls, community
//! invitations, suggestions, mentions and messages), openbnet shows those
//! the official client shows today, communities being turned off in it:
//!
//! - friend requests waiting for an answer, from `FriendsService` (v2):
//!   [`GET_RECEIVED_INVITATIONS`] when signing in, then `FriendsListener`
//!   calls when one comes or goes;
//! - whisper conversations with a message not yet read, from
//!   `WhisperService` (v2): [`WHISPER_SUBSCRIBE`] answers with each
//!   conversation's last message and last read time, then `WhisperListener`
//!   calls when a whisper comes or is read on another device. The server
//!   refuses this to a connection that only signed in: see
//!   [`load_whispers`].
//!
//! How to drive it: [`load`] once signed in, [`Notifications::replace`]
//! with what it found, then [`from_server_call`] for each call the server
//! makes and [`Notifications::apply`] with what it gives. Opening the bell
//! is [`Notifications::mark_seen`]; dismissing one is
//! [`Notifications::dismiss`]. Both stay on this computer, as they do in the
//! official client: keep [`Notifications::marks`] to remember them.
//!
//! As in the official client, a conversation stays under the bell until the
//! user takes it off, with "View", "Dismiss" or "Clear all": reading it, here
//! or on another device, leaves it there. Since the server only tells which
//! conversations are unread, keep the list too and give it back with
//! [`Notifications::restore`] or [`Notifications::keep`].

use std::collections::BTreeMap;
use std::fmt;

use crate::Error;
use crate::proto::{self, Writer};
use crate::rpc::{Rpc, ServerCall};

/// `bnet.protocol.friends.v2.client.FriendsService`.
pub const FRIENDS_SERVICE: u32 = proto::service("bnet.protocol.friends.v2.client.FriendsService");
/// Asks to be told of changes to friends and friend requests.
pub const FRIENDS_SUBSCRIBE: u32 = 1;
/// The friend requests waiting for an answer, a page at a time.
pub const GET_RECEIVED_INVITATIONS: u32 = 4;
pub const ACCEPT_INVITATION: u32 = 9;
/// What the official client's "Decline" asks: the request goes away.
pub const IGNORE_INVITATION: u32 = 12;

/// `bnet.protocol.friends.v2.client.FriendsListener`: the server's calls.
pub const FRIENDS_LISTENER: u32 = proto::service("bnet.protocol.friends.v2.client.FriendsListener");
pub const ON_RECEIVED_INVITATION_ADDED: u32 = 3;
pub const ON_RECEIVED_INVITATION_REMOVED: u32 = 4;

/// `bnet.protocol.whisper.v2.client.WhisperService`.
pub const WHISPER_SERVICE: u32 = crate::whisper::SERVICE;
/// Asks to be told of whispers; answers with every conversation's state.
pub const WHISPER_SUBSCRIBE: u32 = crate::whisper::SUBSCRIBE;
/// Marks a conversation read up to now.
pub const ADVANCE_VIEW_TIME: u32 = crate::whisper::ADVANCE_VIEW_TIME;

/// `bnet.protocol.whisper.v2.client.WhisperListener`: the server's calls.
pub const WHISPER_LISTENER: u32 = crate::whisper::LISTENER;
pub const ON_WHISPER: u32 = crate::whisper::ON_WHISPER;
/// A conversation was read, on this or another device.
pub const ON_ADVANCE_VIEW_TIME: u32 = crate::whisper::ON_ADVANCE_VIEW_TIME;
/// A conversation was cleared.
pub const ON_ADVANCE_CLEAR_TIME: u32 = crate::whisper::ON_ADVANCE_CLEAR_TIME;

/// The most pages of friend requests read, should the server keep going.
const MAX_PAGES: usize = 20;

/// What a notification is about, which also says which icon it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    FriendRequest,
    Whisper,
    /// An invitation to join a group.
    GroupInvite,
    /// A channel of a group, or a chat of several friends, with messages
    /// not read: the official `ClubMessage` (and `MultichatMessage`).
    Channel,
}

impl Kind {
    /// Whether it is listed under CHATS, as the official
    /// `getChatNotifications` has whispers, chats of several friends and
    /// group channels; their "Clear all" (`DismissChats`) takes them all.
    pub fn is_chat(self) -> bool {
        matches!(self, Kind::Whisper | Kind::Channel)
    }
}

/// What names a notification for as long as it is shown: the same thing
/// keeps the same id when it changes, such as a conversation getting
/// another message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Id {
    /// The friend request with this number.
    FriendRequest(u64),
    /// The conversation with the account with this number.
    Whisper(u64),
    /// The invitation to a group with this number.
    GroupInvite(u64),
    /// A channel with messages not read, by its group and itself: one
    /// notification a channel, as the official `club_message` names a club
    /// and a stream.
    Channel { group: u64, channel: u64 },
}

impl Id {
    pub fn kind(self) -> Kind {
        match self {
            Id::FriendRequest(_) => Kind::FriendRequest,
            Id::Whisper(_) => Kind::Whisper,
            Id::GroupInvite(_) => Kind::GroupInvite,
            Id::Channel { .. } => Kind::Channel,
        }
    }

    /// The id from what [`Id`]'s `Display` wrote, for ids kept in a file.
    pub fn parse(text: &str) -> Option<Id> {
        let (kind, number) = text.split_once(':')?;
        if kind == "channel" {
            let (group, channel) = number.split_once(':')?;
            return Some(Id::Channel { group: group.parse().ok()?, channel: channel.parse().ok()? });
        }
        let number = number.parse().ok()?;
        match kind {
            "friend-request" => Some(Id::FriendRequest(number)),
            "whisper" => Some(Id::Whisper(number)),
            "group-invite" => Some(Id::GroupInvite(number)),
            _ => None,
        }
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Id::FriendRequest(number) => write!(f, "friend-request:{number}"),
            Id::Whisper(number) => write!(f, "whisper:{number}"),
            Id::GroupInvite(number) => write!(f, "group-invite:{number}"),
            Id::Channel { group, channel } => write!(f, "channel:{group}:{channel}"),
        }
    }
}

/// What clicking a notification, or its buttons, does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Accept or decline: [`accept_friend_request`],
    /// [`decline_friend_request`].
    AnswerFriendRequest { invitation: u64 },
    /// Opens the conversation with this account.
    OpenWhisper { account: u64 },
    /// Accept or decline an invitation to a group.
    AnswerGroupInvite { invitation: u64 },
    /// Opens a channel of a group.
    OpenChannel { group: u64, channel: u64 },
}

/// One item under the bell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: Id,
    /// Who it is from: a BattleTag, or a real name for a Real ID request.
    pub title: String,
    /// A line to show under the title: the last whisper, or what the
    /// request is.
    pub text: String,
    /// When it happened, in seconds since 1970.
    pub time: u64,
    /// Whether the user saw it already: false ones make the red number.
    pub read: bool,
    /// How many whispers it stands for; 1 for a friend request, and at
    /// least 1 for a conversation read at sign-in, whose count is unknown.
    pub count: u32,
    /// Whether a friend request asks to be Real ID friends.
    pub real_id: bool,
}

impl Notification {
    pub fn kind(&self) -> Kind {
        self.id.kind()
    }

    pub fn action(&self) -> Action {
        match self.id {
            Id::FriendRequest(invitation) => Action::AnswerFriendRequest { invitation },
            Id::Whisper(account) => Action::OpenWhisper { account },
            Id::GroupInvite(invitation) => Action::AnswerGroupInvite { invitation },
            Id::Channel { group, channel } => Action::OpenChannel { group, channel },
        }
    }
}

/// A channel with messages not read, as the official client words it: the
/// group's name over "Unread messages in <channel>". `time` in seconds since
/// 1970, of the latest message.
pub fn from_channel(group: u64, channel: u64, group_name: &str, channel_name: &str, time: u64) -> Notification {
    Notification {
        id: Id::Channel { group, channel },
        title: group_name.to_owned(),
        text: channel_name.to_owned(),
        time,
        read: false,
        count: 1,
        real_id: false,
    }
}

/// An invitation to a group, as the official client words it: "Name
/// invited you to join the group:" over the group's name. `time` in seconds
/// since 1970.
pub fn from_group_invitation(invitation: &crate::club::Invitation, time: u64) -> Notification {
    let inviter = invitation.inviter_battle_tag.split('#').next().unwrap_or_default();
    Notification {
        id: Id::GroupInvite(invitation.id),
        title: format!("{inviter} invited you to join the group:"),
        text: invitation.club.name.clone(),
        time,
        read: false,
        count: 1,
        real_id: false,
    }
}

/// What a call from the server changes under the bell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A new notification, or more of one shown: for a whisper, its count
    /// adds to the one shown.
    Added(Notification),
    /// It is answered or gone: friend requests only.
    Removed(Id),
}

impl Change {
    /// What it is, without anything personal: for logs.
    pub fn describe(&self) -> String {
        match self {
            Change::Added(notification) => format!("added {:?}", notification.kind()),
            Change::Removed(id) => format!("removed {:?}", id.kind()),
        }
    }
}

const FRIEND_REQUEST_TEXT: &str = "Wants to be your friend";
const REAL_ID_REQUEST_TEXT: &str = "Wants to be your Real ID friend";
const WHISPER_TEXT: &str = "Sent you a message";

/// The `level` of a Real ID friend request; 1 is a BattleTag one.
const LEVEL_REAL_ID: u64 = 2;

fn text(message: &[u8], field: u32) -> String {
    proto::string(message, field).unwrap_or_default().to_owned()
}

/// A `ReceivedInvitation`: id 1, inviter 2 (a `UserDescription`: account 1,
/// BattleTag 2, full name 3), level 4, creation time in seconds 7.
fn friend_request(invitation: &[u8]) -> Option<Notification> {
    let id = proto::number(invitation, 1)?;
    let inviter = proto::bytes(invitation, 2).unwrap_or_default();
    let real_id = proto::number(invitation, 4) == Some(LEVEL_REAL_ID);
    let battle_tag = text(inviter, 2);
    let full_name = text(inviter, 3);
    let title = if real_id && !full_name.is_empty() { full_name } else { battle_tag };
    let text = if real_id { REAL_ID_REQUEST_TEXT } else { FRIEND_REQUEST_TEXT };
    Some(Notification {
        id: Id::FriendRequest(id),
        title,
        text: text.to_owned(),
        time: proto::number(invitation, 7).unwrap_or(0),
        read: false,
        count: 1,
        real_id,
    })
}

/// The notification of a received friend request the friends list already
/// read, so that the list is not asked for twice. `None` for a sent one.
pub fn from_invitation(invitation: &crate::friends::Invitation) -> Option<Notification> {
    use crate::friends::{Direction, Level};
    if invitation.direction != Direction::Received {
        return None;
    }
    let real_id = invitation.level == Level::RealId;
    let title = match &invitation.full_name {
        Some(name) if real_id => name.clone(),
        _ => invitation.name.clone(),
    };
    let text = if real_id { REAL_ID_REQUEST_TEXT } else { FRIEND_REQUEST_TEXT };
    Some(Notification {
        id: Id::FriendRequest(invitation.id),
        title,
        text: text.to_owned(),
        time: invitation.created.unwrap_or(0),
        read: false,
        count: 1,
        real_id,
    })
}

/// Whisper times are in microseconds since 1970.
fn seconds(microseconds: u64) -> u64 {
    microseconds / 1_000_000
}

/// A `WhisperView` from the answer to [`WHISPER_SUBSCRIBE`]: the other
/// account 1, a `ViewMarker` 2 (last read time 1, last message time 2),
/// BattleTag 3. A notification if a message came after the last read.
fn unread_conversation(view: &[u8]) -> Option<Notification> {
    let account = proto::number(view, 1)?;
    let marker = proto::bytes(view, 2)?;
    let read = proto::number(marker, 1).unwrap_or(0);
    let last = proto::number(marker, 2)?;
    (last > read).then(|| Notification {
        id: Id::Whisper(account),
        title: text(view, 3),
        text: WHISPER_TEXT.to_owned(),
        time: seconds(last),
        read: false,
        count: 1,
        real_id: false,
    })
}

/// The notifications to show now: friend requests waiting and whisper
/// conversations with something unread, newest first. Also asks the server
/// to report changes to both, which then come as [`ServerCall`]s.
///
/// Friend requests are needed; whispers are left out if the server refuses
/// them, as it does a connection that only signed in (see
/// [`load_whispers`]).
///
/// Only reads: nothing is marked read or answered.
pub fn load(rpc: &mut dyn Rpc) -> Result<Vec<Notification>, Error> {
    let mut found = load_friend_requests(rpc)?;
    found.extend(load_whispers(rpc).unwrap_or_default());
    found.sort_by(|a, b| b.time.cmp(&a.time).then(a.id.cmp(&b.id)));
    Ok(found)
}

/// The friend requests waiting for an answer, and asks to be told of new
/// ones. Works on a connection that has just signed in.
pub fn load_friend_requests(rpc: &mut dyn Rpc) -> Result<Vec<Notification>, Error> {
    rpc.call(FRIENDS_SERVICE, FRIENDS_SUBSCRIBE, &[])?;
    let mut found = Vec::new();
    let mut continuation = None;
    for _ in 0..MAX_PAGES {
        let request = match continuation {
            Some(from) => Writer::new().number(1, from).finish(),
            None => Vec::new(),
        };
        let page = rpc.call(FRIENDS_SERVICE, GET_RECEIVED_INVITATIONS, &request)?;
        let invitations = proto::all_bytes(&page, 1);
        let more = !invitations.is_empty();
        found.extend(invitations.into_iter().filter_map(friend_request));
        match proto::number(&page, 2) {
            Some(next) if more && next != 0 && Some(next) != continuation => {
                continuation = Some(next);
            }
            _ => break,
        }
    }
    Ok(found)
}

/// The whisper conversations with something unread, and asks to be told
/// of new whispers. The server refuses this (code 3) until the session is
/// created: see [`crate::whisper::is_session_created`].
pub fn load_whispers(rpc: &mut dyn Rpc) -> Result<Vec<Notification>, Error> {
    let answer = rpc.call(WHISPER_SERVICE, WHISPER_SUBSCRIBE, &[])?;
    Ok(proto::all_bytes(&answer, 1).into_iter().filter_map(unread_conversation).collect())
}

/// What `call` changes under the bell, `None` if it is about something
/// else. `now` is the time in seconds since 1970, given to whispers, which
/// come without one.
pub fn from_server_call(call: &ServerCall, now: u64) -> Option<Vec<Change>> {
    let body = &call.body;
    match (call.service, call.method) {
        (FRIENDS_LISTENER, ON_RECEIVED_INVITATION_ADDED) => Some(
            proto::all_bytes(body, 2)
                .into_iter()
                .filter_map(friend_request)
                .map(Change::Added)
                .collect(),
        ),
        (FRIENDS_LISTENER, ON_RECEIVED_INVITATION_REMOVED) => Some(
            proto::all_bytes(body, 2)
                .into_iter()
                .filter_map(|removed| proto::number(removed, 1))
                .map(|id| Change::Removed(Id::FriendRequest(id)))
                .collect(),
        ),
        (WHISPER_LISTENER, ON_WHISPER) => Some(whisper(body, now).into_iter().collect()),
        // Read or cleared, here or elsewhere: the official client leaves the
        // conversation under the bell until the user takes it off.
        (WHISPER_LISTENER, ON_ADVANCE_VIEW_TIME | ON_ADVANCE_CLEAR_TIME) => Some(Vec::new()),
        _ => None,
    }
}

/// A `WhisperNotification`: the subscriber 1, the `Whisper` 2 (sender 2,
/// content 5), the other side's BattleTag 3. Whispers the account sent
/// itself make none.
fn whisper(body: &[u8], now: u64) -> Option<Change> {
    let message = proto::bytes(body, 2)?;
    let sender = proto::number(message, 2)?;
    if proto::number(body, 1) == Some(sender) {
        return None;
    }
    let content = text(message, 5);
    Some(Change::Added(Notification {
        id: Id::Whisper(sender),
        title: text(body, 3),
        text: if content.is_empty() { WHISPER_TEXT.to_owned() } else { content },
        time: now,
        read: false,
        count: 1,
        real_id: false,
    }))
}

/// What the user did with one notification, kept on this computer: it
/// counts as seen, or stays dismissed, up to a time, so that something
/// newer under the same id shows again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mark {
    /// Seen up to this time, in seconds since 1970.
    pub seen: u64,
    /// Dismissed up to this time.
    pub dismissed: u64,
}

/// The bell: the notifications shown, newest first, and what the user did
/// with them.
#[derive(Debug, Clone, Default)]
pub struct Notifications {
    shown: Vec<Notification>,
    marks: BTreeMap<Id, Mark>,
}

impl Notifications {
    pub fn new() -> Notifications {
        Notifications::default()
    }

    /// With the seen and dismissed marks kept from an earlier run.
    pub fn with_marks(marks: impl IntoIterator<Item = (Id, Mark)>) -> Notifications {
        Notifications { shown: Vec::new(), marks: marks.into_iter().collect() }
    }

    /// What the user did, to keep for the next run.
    pub fn marks(&self) -> impl Iterator<Item = (Id, Mark)> + '_ {
        self.marks.iter().map(|(id, mark)| (*id, *mark))
    }

    /// The notifications to show, newest first.
    pub fn list(&self) -> &[Notification] {
        &self.shown
    }

    /// The red number on the bell: those not seen yet.
    pub fn unread_count(&self) -> usize {
        unread_count(&self.shown)
    }

    /// Shows `loaded`, from [`load`], in place of what was shown. The marks
    /// of what is not loaded go, but those of what was dismissed stay, so
    /// that it does not come back.
    pub fn replace(&mut self, loaded: Vec<Notification>) {
        self.shown.clear();
        let ids: Vec<Id> = loaded.iter().map(|loaded| loaded.id).collect();
        for notification in loaded {
            self.add(notification);
        }
        self.marks.retain(|id, _| ids.contains(id));
    }

    /// Shows again the conversations and channels of `kept`, from
    /// [`Notifications::list`] of an earlier run, that are not shown: the
    /// server no longer tells of those that were read, but they stay until
    /// the user takes them off. Their marks must be there already, as from
    /// [`Notifications::with_marks`]. Friend requests and invitations are
    /// left to the server.
    pub fn restore(&mut self, kept: impl IntoIterator<Item = Notification>) {
        for notification in kept {
            let shown = self.shown.iter().any(|shown| shown.id == notification.id);
            if notification.kind().is_chat() && !shown {
                self.add(notification);
            }
        }
    }

    /// [`Notifications::restore`] with what `earlier` showed, and what the
    /// user did with it: for a connection made again.
    pub fn keep(&mut self, earlier: &Notifications) {
        for notification in &earlier.shown {
            if let Some(mark) = earlier.marks.get(&notification.id) {
                self.merge_mark(notification.id, *mark);
            }
        }
        self.restore(earlier.shown.iter().cloned());
    }

    /// Takes in what the user did elsewhere, such as in a copy of this one
    /// that was sent before it was told: what is dismissed there goes, what
    /// is seen there is seen.
    pub fn merge_marks(&mut self, marks: impl IntoIterator<Item = (Id, Mark)>) {
        for (id, mark) in marks {
            self.merge_mark(id, mark);
        }
        let marks = &self.marks;
        self.shown.retain(|shown| {
            let mark = marks.get(&shown.id).copied().unwrap_or_default();
            mark.dismissed == 0 || shown.time > mark.dismissed
        });
        for shown in &mut self.shown {
            let mark = marks.get(&shown.id).copied().unwrap_or_default();
            shown.read |= mark.seen != 0 && shown.time <= mark.seen;
        }
    }

    fn merge_mark(&mut self, id: Id, mark: Mark) {
        let kept = self.marks.entry(id).or_default();
        kept.seen = kept.seen.max(mark.seen);
        kept.dismissed = kept.dismissed.max(mark.dismissed);
    }

    pub fn apply(&mut self, changes: impl IntoIterator<Item = Change>) {
        for change in changes {
            match change {
                Change::Added(notification) => self.add(notification),
                Change::Removed(id) => self.shown.retain(|shown| shown.id != id),
            }
        }
    }

    fn add(&mut self, mut notification: Notification) {
        if let Some(at) = self.shown.iter().position(|shown| shown.id == notification.id) {
            let old = self.shown.remove(at);
            if notification.kind() == Kind::Whisper {
                notification.count = old.count.saturating_add(notification.count);
                notification.time = notification.time.max(old.time);
            }
        }
        let mark = self.marks.get(&notification.id).copied().unwrap_or_default();
        if notification.time <= mark.dismissed && mark.dismissed != 0 {
            return;
        }
        notification.read = notification.time <= mark.seen && mark.seen != 0;
        let at = self.shown.partition_point(|shown| shown.time >= notification.time);
        self.shown.insert(at, notification);
    }

    /// The user opened the bell: everything shown counts as seen.
    pub fn mark_seen(&mut self) {
        for notification in &mut self.shown {
            notification.read = true;
            let mark = self.marks.entry(notification.id).or_default();
            mark.seen = mark.seen.max(notification.time.max(1));
        }
    }

    /// Takes `id` off the bell until something newer comes under it. Only
    /// here: a friend request stays waiting, a conversation unread.
    pub fn dismiss(&mut self, id: Id) {
        if let Some(at) = self.shown.iter().position(|shown| shown.id == id) {
            let time = self.shown.remove(at).time;
            let mark = self.marks.entry(id).or_default();
            mark.dismissed = mark.dismissed.max(time.max(1));
        }
    }

    /// Dismisses everything of `kind`, or everything if `None`: the
    /// official client's "clear" of requests, chats or all. A kind listed
    /// under CHATS clears all of CHATS ([`Kind::is_chat`]).
    pub fn clear(&mut self, kind: Option<Kind>) {
        let same = |shown: Kind, kind: Kind| shown == kind || (shown.is_chat() && kind.is_chat());
        let ids: Vec<Id> = self
            .shown
            .iter()
            .filter(|shown| kind.is_none_or(|kind| same(shown.kind(), kind)))
            .map(|shown| shown.id)
            .collect();
        for id in ids {
            self.dismiss(id);
        }
    }
}

/// The red number for `notifications`: those not seen yet.
pub fn unread_count(notifications: &[Notification]) -> usize {
    notifications.iter().filter(|notification| !notification.read).count()
}

/// Marks a whisper conversation read on the server, as opening it in the
/// official client does; the server then tells every device. It stays
/// under the bell all the same. Friend requests have nothing to mark: this
/// does nothing for them.
pub fn mark_read(rpc: &mut dyn Rpc, id: Id) -> Result<(), Error> {
    match id {
        Id::Whisper(account) => {
            let request = Writer::new().number(1, account).finish();
            rpc.call(WHISPER_SERVICE, ADVANCE_VIEW_TIME, &request).map(|_| ())
        }
        Id::FriendRequest(_) | Id::GroupInvite(_) | Id::Channel { .. } => Ok(()),
    }
}

/// Accepts the friend request `invitation`, at the level it asked for.
pub fn accept_friend_request(rpc: &mut dyn Rpc, invitation: u64) -> Result<(), Error> {
    let request = Writer::new().number(1, invitation).finish();
    rpc.call(FRIENDS_SERVICE, ACCEPT_INVITATION, &request).map(|_| ())
}

/// Declines the friend request `invitation`.
pub fn decline_friend_request(rpc: &mut dyn Rpc, invitation: u64) -> Result<(), Error> {
    let request = Writer::new().number(1, invitation).finish();
    rpc.call(FRIENDS_SERVICE, IGNORE_INVITATION, &request).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    fn invitation(id: u64, tag: &str, level: u64, time: u64) -> Writer {
        let inviter = Writer::new().number(1, 77).bytes(2, tag.as_bytes()).bytes(3, b"Pat Doe");
        Writer::new().number(1, id).message(2, inviter).number(4, level).number(7, time)
    }

    fn view(account: u64, tag: &str, read: u64, last: u64) -> Writer {
        let marker = Writer::new().number(1, read).number(2, last);
        Writer::new().number(1, account).message(2, marker).bytes(3, tag.as_bytes())
    }

    fn call(service: u32, method: u32, body: Writer) -> ServerCall {
        ServerCall { service, method, body: body.finish() }
    }

    fn notification(id: Id, time: u64) -> Notification {
        Notification {
            id,
            title: "Someone#1234".into(),
            text: String::new(),
            time,
            read: false,
            count: 1,
            real_id: false,
        }
    }

    /// A whisper and an older friend request.
    fn two() -> Vec<Notification> {
        vec![notification(Id::Whisper(2), 20), notification(Id::FriendRequest(1), 10)]
    }

    #[test]
    fn services_have_the_numbers_of_their_names() {
        let name = "bnet.protocol.friends.v2.client.FriendsService";
        assert_eq!(FRIENDS_SERVICE, proto::service(name));
        assert_ne!(FRIENDS_SERVICE, FRIENDS_LISTENER);
        assert_ne!(WHISPER_SERVICE, WHISPER_LISTENER);
    }

    #[test]
    fn loading_reads_friend_requests_and_unread_conversations() {
        let page = Writer::new()
            .message(1, invitation(5, "Friend#1111", 1, 1_700_000_100))
            .message(1, invitation(6, "Other#2222", LEVEL_REAL_ID, 1_700_000_300));
        let views = Writer::new()
            .message(1, view(40, "Chatty#3333", 1_700_000_000_000_000, 1_700_000_200_000_000))
            .message(1, view(41, "Quiet#4444", 1_700_000_500_000_000, 1_700_000_400_000_000));
        let mut server = FakeServer::answering([Vec::new(), page.finish(), views.finish()]);
        let found = load(&mut server).unwrap();

        let ids: Vec<Id> = found.iter().map(|n| n.id).collect();
        assert_eq!(ids, [Id::FriendRequest(6), Id::Whisper(40), Id::FriendRequest(5)]);
        assert_eq!(found[0].title, "Pat Doe", "a Real ID request shows the real name");
        assert!(found[0].real_id);
        assert_eq!(found[1].title, "Chatty#3333");
        assert_eq!(found[1].time, 1_700_000_200);
        assert_eq!(found[2].title, "Friend#1111");
        assert_eq!(found[2].text, FRIEND_REQUEST_TEXT);
        assert_eq!(unread_count(&found), 3);

        let asked: Vec<(u32, u32)> = server.asked.iter().map(|(s, m, _)| (*s, *m)).collect();
        assert_eq!(
            asked,
            [
                (FRIENDS_SERVICE, FRIENDS_SUBSCRIBE),
                (FRIENDS_SERVICE, GET_RECEIVED_INVITATIONS),
                (WHISPER_SERVICE, WHISPER_SUBSCRIBE),
            ]
        );
    }

    #[test]
    fn friend_requests_are_read_page_after_page() {
        let first = Writer::new().message(1, invitation(1, "A#1", 1, 10)).number(2, 99);
        let second = Writer::new().message(1, invitation(2, "B#2", 1, 20));
        let answers = [Vec::new(), first.finish(), second.finish(), Vec::new()];
        let mut server = FakeServer::answering(answers);
        let found = load(&mut server).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(server.asked[2].2, Writer::new().number(1, 99).finish());
    }

    #[test]
    fn refused_whispers_still_leave_the_friend_requests() {
        let page = Writer::new().message(1, invitation(5, "Friend#1111", 1, 10));
        let mut server = FakeServer::answering([Vec::new(), page.finish()]);
        server.answers.push_back(Err(Error::LoginServer("refused with code 3".into())));
        let found = load(&mut server).unwrap();
        assert_eq!(found.iter().map(|n| n.id).collect::<Vec<_>>(), [Id::FriendRequest(5)]);
    }

    #[test]
    fn a_refused_load_is_an_error() {
        let mut server = FakeServer::default();
        server.answers.push_back(Err(Error::LoginServer("refused with code 3".into())));
        assert!(load(&mut server).is_err());
    }

    #[test]
    fn friend_requests_come_and_go_with_the_server_calls() {
        let added = Writer::new().number(1, 9).message(2, invitation(5, "New#5555", 1, 50));
        let changes =
            from_server_call(&call(FRIENDS_LISTENER, ON_RECEIVED_INVITATION_ADDED, added), 0);
        let changes = changes.unwrap();
        assert!(matches!(&changes[..], [Change::Added(n)] if n.id == Id::FriendRequest(5)));

        let assignment = Writer::new().number(1, 5).number(2, 0);
        let removed = Writer::new().number(1, 9).message(2, assignment);
        let changes =
            from_server_call(&call(FRIENDS_LISTENER, ON_RECEIVED_INVITATION_REMOVED, removed), 0);
        assert_eq!(changes, Some(vec![Change::Removed(Id::FriendRequest(5))]));
    }

    #[test]
    fn whispers_from_others_add_up_and_reading_leaves_them() {
        let message = Writer::new().number(2, 40).number(3, 9).bytes(5, b"hello there");
        let body = Writer::new().number(1, 9).message(2, message).bytes(3, b"Chatty#3333");
        let incoming = call(WHISPER_LISTENER, ON_WHISPER, body);
        let mut bell = Notifications::new();
        bell.apply(from_server_call(&incoming, 100).unwrap());
        bell.apply(from_server_call(&incoming, 120).unwrap());
        assert_eq!(bell.list().len(), 1);
        assert_eq!(bell.list()[0].count, 2);
        assert_eq!(bell.list()[0].time, 120);
        assert_eq!(bell.list()[0].text, "hello there");

        let read = Writer::new().number(1, 9).number(2, 40).number(3, 5);
        let read = call(WHISPER_LISTENER, ON_ADVANCE_VIEW_TIME, read);
        let changes = from_server_call(&read, 0).unwrap();
        assert!(changes.is_empty(), "only View, Dismiss and Clear all take it off");
        bell.apply(changes);
        assert_eq!(bell.list().len(), 1);
        let cleared = Writer::new().number(1, 9).number(2, 40);
        let cleared = call(WHISPER_LISTENER, ON_ADVANCE_CLEAR_TIME, cleared);
        assert_eq!(from_server_call(&cleared, 0), Some(Vec::new()));
    }

    #[test]
    fn the_number_stays_until_view_dismiss_or_clear_all() {
        let mut bell = Notifications::new();
        bell.replace(two());
        bell.mark_seen();
        assert_eq!((bell.list().len(), bell.unread_count()), (2, 0), "seen, still listed");
        bell.dismiss(Id::Whisper(2));
        assert_eq!(bell.list().len(), 1);
        bell.clear(Some(Kind::FriendRequest));
        assert!(bell.list().is_empty());
    }

    #[test]
    fn dismissed_ones_stay_dismissed_when_loaded_again() {
        let mut bell = Notifications::new();
        bell.replace(two());
        bell.dismiss(Id::Whisper(2));
        bell.replace(two());
        assert_eq!(bell.list().len(), 1);
        assert!(bell.marks().any(|(id, mark)| id == Id::Whisper(2) && mark.dismissed == 20));
    }

    #[test]
    fn conversations_read_meanwhile_come_back_as_they_were() {
        let mut earlier = Notifications::new();
        earlier.replace(two());
        earlier.mark_seen();

        // The server tells of the friend request only: the chat was read.
        let mut next = Notifications::with_marks(earlier.marks());
        next.replace(vec![notification(Id::FriendRequest(1), 10)]);
        next.keep(&earlier);
        let ids: Vec<Id> = next.list().iter().map(|n| n.id).collect();
        assert_eq!(ids, [Id::Whisper(2), Id::FriendRequest(1)]);
        assert_eq!(next.unread_count(), 0, "seen before, so not red");

        // From what was saved: friend requests are the server's to tell.
        let mut saved = Notifications::with_marks(earlier.marks());
        saved.restore(earlier.list().iter().cloned());
        assert_eq!(saved.list().iter().map(|n| n.id).collect::<Vec<_>>(), [Id::Whisper(2)]);
        assert_eq!(saved.unread_count(), 0);
    }

    #[test]
    fn marks_from_elsewhere_dismiss_and_see() {
        let mut mine = Notifications::new();
        mine.replace(two());
        mine.dismiss(Id::Whisper(2));
        mine.mark_seen();
        // A copy made before it was told of either.
        let mut theirs = Notifications::new();
        theirs.replace(two());
        theirs.merge_marks(mine.marks());
        assert_eq!(theirs.list().len(), 1);
        assert_eq!(theirs.unread_count(), 0);
    }

    #[test]
    fn whispers_the_account_sent_itself_make_no_notification() {
        let message = Writer::new().number(2, 9).number(3, 40).bytes(5, b"hi");
        let body = Writer::new().number(1, 9).message(2, message);
        let changes = from_server_call(&call(WHISPER_LISTENER, ON_WHISPER, body), 100);
        assert_eq!(changes, Some(Vec::new()));
    }

    #[test]
    fn other_calls_are_not_notifications() {
        assert_eq!(from_server_call(&call(FRIENDS_LISTENER, 1, Writer::new()), 0), None);
        assert_eq!(from_server_call(&call(proto::service("x"), 3, Writer::new()), 0), None);
    }

    #[test]
    fn opening_the_bell_makes_everything_seen_until_something_newer_comes() {
        let mut bell = Notifications::new();
        bell.replace(vec![notification(Id::FriendRequest(1), 10)]);
        assert_eq!(bell.unread_count(), 1);
        bell.mark_seen();
        assert_eq!(bell.unread_count(), 0);

        bell.apply([Change::Added(notification(Id::Whisper(2), 20))]);
        assert_eq!(bell.unread_count(), 1);
        assert_eq!(bell.list()[0].id, Id::Whisper(2), "newest first");
    }

    #[test]
    fn dismissed_ones_stay_away_until_something_newer_comes() {
        let mut bell = Notifications::new();
        bell.replace(two());
        bell.dismiss(Id::Whisper(2));
        assert_eq!(bell.list().len(), 1);

        bell.replace(vec![notification(Id::Whisper(2), 20)]);
        assert!(bell.list().is_empty(), "the same whisper, loaded again");
        bell.apply([Change::Added(notification(Id::Whisper(2), 30))]);
        assert_eq!(bell.list().len(), 1, "a newer whisper");
    }

    #[test]
    fn clearing_a_kind_leaves_the_others() {
        let mut bell = Notifications::new();
        bell.replace(two());
        bell.clear(Some(Kind::FriendRequest));
        assert_eq!(bell.list().iter().map(|n| n.id).collect::<Vec<_>>(), [Id::Whisper(2)]);
        bell.clear(None);
        assert!(bell.list().is_empty());
    }

    #[test]
    fn marks_carry_over_to_the_next_run() {
        let mut bell = Notifications::new();
        bell.replace(two());
        bell.mark_seen();
        bell.dismiss(Id::FriendRequest(1));
        let kept: Vec<(String, Mark)> =
            bell.marks().map(|(id, mark)| (id.to_string(), mark)).collect();

        let marks = kept.iter().map(|(id, mark)| (Id::parse(id).unwrap(), *mark));
        let mut next = Notifications::with_marks(marks);
        next.replace(two());
        assert_eq!(next.list().len(), 1);
        assert!(next.list()[0].read);
    }

    #[test]
    fn ids_read_back_from_text() {
        for id in [Id::FriendRequest(5), Id::Whisper(u64::MAX)] {
            assert_eq!(Id::parse(&id.to_string()), Some(id));
        }
        assert_eq!(Id::parse("mention:3"), None);
        assert_eq!(Id::parse("whisper:x"), None);
    }

    #[test]
    fn actions_follow_the_kind() {
        let request = notification(Id::FriendRequest(5), 1);
        assert_eq!(request.action(), Action::AnswerFriendRequest { invitation: 5 });
        assert_eq!(notification(Id::Whisper(7), 1).action(), Action::OpenWhisper { account: 7 });
    }

    #[test]
    fn marking_read_and_answering_ask_the_server() {
        let mut server = FakeServer::default();
        mark_read(&mut server, Id::Whisper(40)).unwrap();
        mark_read(&mut server, Id::FriendRequest(5)).unwrap();
        accept_friend_request(&mut server, 5).unwrap();
        decline_friend_request(&mut server, 6).unwrap();
        let one = |n| Writer::new().number(1, n).finish();
        assert_eq!(
            server.asked,
            [
                (WHISPER_SERVICE, ADVANCE_VIEW_TIME, one(40)),
                (FRIENDS_SERVICE, ACCEPT_INVITATION, one(5)),
                (FRIENDS_SERVICE, IGNORE_INVITATION, one(6)),
            ]
        );
    }

    #[test]
    fn a_channel_has_one_notification_listed_with_chats_and_kept() {
        let id = Id::Channel { group: 5, channel: 6 };
        assert_eq!(id.to_string(), "channel:5:6");
        assert_eq!(Id::parse("channel:5:6"), Some(id));
        assert_eq!(Id::parse("channel:5"), None);
        assert_eq!(id.kind(), Kind::Channel);
        assert!(Kind::Channel.is_chat() && Kind::Whisper.is_chat() && !Kind::GroupInvite.is_chat());
        assert_eq!(from_channel(5, 6, "Raiders", "General", 30).action(), Action::OpenChannel {
            group: 5,
            channel: 6
        });

        let mut bell = Notifications::new();
        bell.replace(two());
        bell.apply([Change::Added(from_channel(5, 6, "Raiders", "General", 30))]);
        // Another message: the same notification, newer, still one.
        bell.apply([Change::Added(from_channel(5, 6, "Raiders", "General", 40))]);
        let channels: Vec<_> = bell.list().iter().filter(|shown| shown.id == id).collect();
        assert_eq!(channels.len(), 1);
        assert_eq!((channels[0].time, channels[0].text.as_str()), (40, "General"));
        assert_eq!(bell.list()[0].id, id, "newest first");

        // Dismissed, it stays off until a newer message.
        bell.dismiss(id);
        bell.apply([Change::Added(from_channel(5, 6, "Raiders", "General", 40))]);
        assert!(bell.list().iter().all(|shown| shown.id != id));
        bell.apply([Change::Added(from_channel(5, 6, "Raiders", "General", 50))]);
        assert!(bell.list().iter().any(|shown| shown.id == id));

        // Kept for a connection made again, as conversations are.
        let mut next = Notifications::with_marks(bell.marks());
        next.replace(vec![notification(Id::FriendRequest(1), 10)]);
        next.keep(&bell);
        assert!(next.list().iter().any(|shown| shown.id == id));

        // CHATS' "Clear all" takes whispers and channels, not requests.
        next.clear(Some(Kind::Whisper));
        let left: Vec<Id> = next.list().iter().map(|shown| shown.id).collect();
        assert_eq!(left, [Id::FriendRequest(1)]);
    }
}
