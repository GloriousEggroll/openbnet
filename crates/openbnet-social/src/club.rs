// SPDX-License-Identifier: GPL-3.0-or-later
//! Battle.net groups: what the official client lists under "Chats and
//! Groups". The login server calls them clubs, their channels streams.
//!
//! Two services serve them. The membership service lists the groups the
//! account is in and the invitations it has; the club service serves one
//! group: its channels, members and messages. Each has a listener that the
//! server calls with changes. Every request to the club service names the
//! account making it, `own` here, the number the sign-in gave; the server
//! refuses it without.
//!
//! How to drive it, as the official client does:
//!
//! 1. [`subscribe`] once signed in (and after the session is opened): the
//!    groups, without their channels, and the invitations.
//! 2. [`open`] each group shown: subscribes to it, which the server answers
//!    with an [`Event::Subscribed`] call, and reads its channels with
//!    whether they have unread messages.
//! 3. When a channel is shown, [`subscribe_streams`] it, read [`history`],
//!    and [`mark_read`] it; [`unsubscribe_streams`] when it is left.
//! 4. Hand every call of the server to [`event`].
//!
//! Groups are of the kind [`GROUP`]; group conversations of several
//! friends, which the official client accepts invitations to by itself,
//! are of the kind [`MULTI_CHAT`].
//!
//! Services and methods are numbered as the client's own interface
//! definitions number them; see `docs/SOURCES.md`.

use crate::Error;
use crate::proto::{self, Writer};
use crate::rpc::{Rpc, ServerCall};

/// `bnet.protocol.club.v1.ClubMembershipService`: the groups of the account.
pub const MEMBERSHIP_SERVICE: u32 = proto::service("bnet.protocol.club.v1.ClubMembershipService");
/// `bnet.protocol.club.v1.ClubMembershipListener`: its changes.
pub const MEMBERSHIP_LISTENER: u32 =
    proto::service("bnet.protocol.club.v1.ClubMembershipListener");
/// `bnet.protocol.club.v1.ClubService`: one group, its channels and messages.
pub const SERVICE: u32 = proto::service("bnet.protocol.club.v1.ClubService");
/// `bnet.protocol.club.v1.ClubListener`: changes to groups subscribed to.
pub const LISTENER: u32 = proto::service("bnet.protocol.club.v1.ClubListener");

/// Methods of [`MEMBERSHIP_SERVICE`].
pub mod membership {
    /// Answers with every group and invitation, then reports changes.
    pub const SUBSCRIBE: u32 = 1;
    pub const UNSUBSCRIBE: u32 = 2;
    pub const GET_STATE: u32 = 3;
}

/// Methods of [`MEMBERSHIP_LISTENER`]. None is answered.
pub mod membership_listener {
    pub const CLUB_ADDED: u32 = 1;
    pub const CLUB_REMOVED: u32 = 2;
    pub const RECEIVED_INVITATION_ADDED: u32 = 3;
    pub const RECEIVED_INVITATION_REMOVED: u32 = 4;
    pub const SHARED_SETTINGS_CHANGED: u32 = 5;
    pub const STREAM_MENTION_ADDED: u32 = 6;
    pub const STREAM_MENTION_REMOVED: u32 = 7;
    pub const STREAM_MENTION_ADVANCE_VIEW_TIME: u32 = 8;
}

/// Methods of [`SERVICE`].
pub mod method {
    pub const SUBSCRIBE: u32 = 1;
    pub const UNSUBSCRIBE: u32 = 2;
    pub const CREATE: u32 = 3;
    pub const DESTROY: u32 = 4;
    pub const GET_DESCRIPTION: u32 = 5;
    pub const GET_CLUB_TYPE: u32 = 6;
    pub const UPDATE_CLUB_STATE: u32 = 7;
    /// Not seen on the wire: the request that follows UpdateClubState's in
    /// the definitions, so thought to be the method after it.
    pub const UPDATE_CLUB_SETTINGS: u32 = 8;
    pub const LEAVE: u32 = 31;
    pub const KICK: u32 = 32;
    pub const GET_MEMBERS: u32 = 34;
    /// Not seen on the wire: between GetMembers (34) and AssignRole (37)
    /// the definitions have UpdateMemberState then UpdateSubscriberState.
    pub const UPDATE_MEMBER_STATE: u32 = 35;
    pub const UPDATE_SUBSCRIBER_STATE: u32 = 36;
    pub const ASSIGN_ROLE: u32 = 37;
    pub const UNASSIGN_ROLE: u32 = 38;
    pub const SEND_INVITATION: u32 = 50;
    pub const ACCEPT_INVITATION: u32 = 51;
    pub const DECLINE_INVITATION: u32 = 52;
    pub const REVOKE_INVITATION: u32 = 53;
    pub const GET_INVITATIONS: u32 = 55;
    /// `SendSuggestion`, `AcceptSuggestion` and `DeclineSuggestion`:
    /// inferred, not seen. They follow `SendSuggestionRequest` and the rest
    /// in the order the requests are declared, as the invitations' 50 to 55
    /// do, up to `GetSuggestions` 64.
    pub const SEND_SUGGESTION: u32 = 60;
    pub const ACCEPT_SUGGESTION: u32 = 61;
    pub const DECLINE_SUGGESTION: u32 = 62;
    pub const GET_SUGGESTIONS: u32 = 64;
    pub const CREATE_TICKET: u32 = 70;
    pub const DESTROY_TICKET: u32 = 71;
    pub const REDEEM_TICKET: u32 = 72;
    pub const GET_TICKET: u32 = 73;
    pub const GET_TICKETS: u32 = 74;
    pub const ADD_BAN: u32 = 80;
    pub const REMOVE_BAN: u32 = 81;
    pub const GET_BANS: u32 = 83;
    pub const SUBSCRIBE_STREAM: u32 = 100;
    pub const UNSUBSCRIBE_STREAM: u32 = 101;
    pub const CREATE_STREAM: u32 = 102;
    pub const DESTROY_STREAM: u32 = 103;
    pub const UPDATE_STREAM_STATE: u32 = 106;
    pub const GET_STREAMS: u32 = 105;
    pub const GET_STREAM_VOICE_TOKEN: u32 = 108;
    pub const CREATE_MESSAGE: u32 = 150;
    pub const DESTROY_MESSAGE: u32 = 151;
    pub const EDIT_MESSAGE: u32 = 152;
    pub const SET_TYPING_INDICATOR: u32 = 154;
    pub const ADVANCE_STREAM_VIEW_TIME: u32 = 155;
    pub const GET_STREAM_HISTORY: u32 = 156;
}

/// Methods of [`LISTENER`]. None is answered.
pub mod listener {
    pub const SUBSCRIBE: u32 = 1;
    pub const UNSUBSCRIBE: u32 = 2;
    pub const STATE_CHANGED: u32 = 3;
    pub const SETTINGS_CHANGED: u32 = 4;
    pub const MEMBER_ADDED: u32 = 30;
    pub const MEMBER_REMOVED: u32 = 31;
    pub const MEMBER_STATE_CHANGED: u32 = 32;
    pub const SUBSCRIBER_STATE_CHANGED: u32 = 33;
    pub const MEMBER_ROLE_CHANGED: u32 = 34;
    pub const INVITATION_ADDED: u32 = 50;
    pub const INVITATION_REMOVED: u32 = 51;
    /// `OnSuggestionAdded` and `OnSuggestionRemoved`: inferred from the
    /// order of the notifications, after the invitations' 50 and 51.
    pub const SUGGESTION_ADDED: u32 = 60;
    pub const SUGGESTION_REMOVED: u32 = 61;
    pub const STREAM_ADDED: u32 = 100;
    pub const STREAM_REMOVED: u32 = 101;
    pub const STREAM_STATE_CHANGED: u32 = 102;
    pub const STREAM_MESSAGE_ADDED: u32 = 150;
    pub const STREAM_MESSAGE_UPDATED: u32 = 152;
    pub const STREAM_TYPING_INDICATOR: u32 = 153;
    pub const STREAM_UNREAD_INDICATOR: u32 = 154;
    pub const STREAM_ADVANCE_VIEW_TIME: u32 = 155;
}

/// What the server names a kind of club by: a program code and a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClubType {
    pub program: u32,
    pub name: &'static str,
}

/// The program code of the clubs of Battle.net itself.
const BATTLE_NET: u32 = u32::from_be_bytes(*b"\0\0BN");
/// The official client's groups.
pub const GROUP: ClubType = ClubType { program: BATTLE_NET, name: "group" };
/// Group conversations of several friends.
pub const MULTI_CHAT: ClubType = ClubType { program: BATTLE_NET, name: "multi-chat" };

impl ClubType {
    fn write(self) -> Writer {
        Writer::new().fixed32(1, self.program).bytes(2, self.name.as_bytes())
    }
}

/// What kind of club a club is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Group,
    MultiChat,
    /// Of a game, such as a World of Warcraft community: its program code
    /// and name.
    Other(u32, String),
}

impl Kind {
    fn read(message: &[u8]) -> Kind {
        let program = proto::number(message, 1).unwrap_or(0) as u32;
        let name = proto::string(message, 2).unwrap_or_default();
        match (program, name) {
            (BATTLE_NET, "group") => Kind::Group,
            (BATTLE_NET, "multi-chat") => Kind::MultiChat,
            _ => Kind::Other(program, name.to_owned()),
        }
    }
}

/// The roles in groups, by number. A member's role is the best it has.
pub mod role {
    pub const OWNER: u32 = 1;
    pub const LEADER: u32 = 2;
    pub const MODERATOR: u32 = 3;
    pub const MEMBER: u32 = 4;
}

/// A group the account is in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Club {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    pub description: String,
    /// The number of the picture chosen for it, of those the client has.
    pub avatar: Option<u32>,
    pub member_count: u32,
    /// The message of the day; known once opened, empty when there is none.
    pub broadcast: String,
    /// Whether a channel has messages not read; known once opened.
    pub unread: bool,
    /// Its channels, in the order to show them; read by [`open`].
    pub streams: Vec<Stream>,
}

impl Club {
    /// A `ClubDescription`: id 1, type 2, name 3, description 4, avatar 5,
    /// member count 8.
    fn from_description(message: &[u8]) -> Option<Club> {
        Some(Club {
            id: proto::number(message, 1)?,
            kind: Kind::read(proto::bytes(message, 2).unwrap_or_default()),
            name: text(message, 3),
            description: text(message, 4),
            avatar: proto::bytes(message, 5).and_then(|avatar| number32(avatar, 1)),
            member_count: number32(message, 8).unwrap_or(0),
            broadcast: String::new(),
            unread: false,
            streams: Vec::new(),
        })
    }

    /// A `Club`: id 1, type 2, name 4, description 5, broadcast 6 (its
    /// text 1), avatar 7, member count 10.
    fn from_club(message: &[u8]) -> Option<Club> {
        Some(Club {
            id: proto::number(message, 1)?,
            kind: Kind::read(proto::bytes(message, 2).unwrap_or_default()),
            name: text(message, 4),
            description: text(message, 5),
            avatar: proto::bytes(message, 7).and_then(|avatar| number32(avatar, 1)),
            member_count: number32(message, 10).unwrap_or(0),
            broadcast: proto::bytes(message, 6).map_or_else(String::new, |it| text(it, 1)),
            unread: false,
            streams: Vec::new(),
        })
    }
}

/// Whether, and how, a channel has voice. Every channel has text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Voice {
    #[default]
    None,
    PushToTalk,
    OpenMic,
}

impl Voice {
    fn read(level: Option<u64>) -> Voice {
        match level {
            Some(1) => Voice::PushToTalk,
            Some(2) => Voice::OpenMic,
            _ => Voice::None,
        }
    }
}

/// A channel of a group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stream {
    pub id: u64,
    pub name: String,
    /// The line shown under the name, if any.
    pub subject: String,
    pub voice: Voice,
    /// Every member sees it; otherwise only leaders and moderators.
    pub everyone: bool,
    /// When the account last read it and when its last message came, in
    /// the server's time.
    pub last_read: u64,
    pub last_message: u64,
}

impl Stream {
    /// Whether it has a message the account has not read.
    pub fn unread(&self) -> bool {
        self.last_message > self.last_read
    }

    /// A `Stream`: id 2, name 4, subject 5, who sees it 6 (roles 1),
    /// voice level 7.
    fn read(message: &[u8]) -> Option<Stream> {
        let roles = proto::bytes(message, 6).map(|access| numbers(access, 1)).unwrap_or_default();
        Some(Stream {
            id: proto::number(message, 2)?,
            name: text(message, 4),
            subject: text(message, 5),
            voice: Voice::read(proto::number(message, 7)),
            everyone: roles.is_empty() || roles.contains(&u64::from(role::MEMBER)),
            last_read: 0,
            last_message: 0,
        })
    }
}

/// A member of a group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Member {
    pub account: u64,
    pub battle_tag: String,
    /// The best of its roles: the lowest number, see [`role`].
    pub role: u32,
    /// Whether the member is signed in to something that has the group.
    pub active: bool,
    /// What members who are not their friends see of them: what they play
    /// ([`PRESENCE_RICH`]) or less.
    pub presence_level: Option<u32>,
    /// Whether members who are not their friends may whisper them:
    /// [`WHISPER_OPEN`] or restricted.
    pub whisper_level: Option<u32>,
    /// When it joined, in the server's time; 0 when not said. A chat of
    /// several friends names itself after its members in this order.
    pub join_time: u64,
    /// The channel whose voice they are in.
    pub voice: Option<InVoice>,
}

/// `PresenceLevel`: what a member shows of what they play. None 0,
/// basic 1, rich 2.
pub const PRESENCE_NONE: u32 = 0;
pub const PRESENCE_RICH: u32 = 2;
/// `WhisperLevel`: open 0, restricted 1.
pub const WHISPER_OPEN: u32 = 0;
pub const WHISPER_RESTRICTED: u32 = 1;

impl Member {
    /// A `Member`: id 1, BattleTag 2, roles 3, join time 5, presence
    /// level 6, whisper level 8, active 50, voice 51.
    fn read(message: &[u8]) -> Option<Member> {
        let id = proto::bytes(message, 1)?;
        let best = numbers(message, 3).into_iter().min();
        Some(Member {
            account: member_account(id)?,
            battle_tag: text(message, 2),
            role: best.map_or(role::MEMBER, |role| role as u32),
            active: proto::number(message, 50) == Some(1),
            presence_level: number32(message, 6),
            whisper_level: number32(message, 8),
            join_time: proto::number(message, 5).unwrap_or(0),
            voice: proto::bytes(message, 51).and_then(InVoice::read),
        })
    }
}

/// `StreamNotificationFilter`: what of a channel is kept from the
/// account. Filtering nothing means being told of every message.
pub mod filter {
    /// "All": nothing is filtered.
    pub const NONE: u32 = 0;
    /// "Mentions": only messages that mention the account.
    pub const MENTION: u32 = 1;
    /// "Nothing": every message is filtered.
    pub const ALL: u32 = 2;
}

/// The account's own notification settings of a group: a `ClubSettings`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    /// Channels and their [`filter`]; a channel not listed is
    /// [`filter::NONE`], as the official client takes it.
    pub streams: Vec<(u64, u32)>,
    /// "Enable notifications for this group". Thought, not seen on the
    /// wire, to be `stream_notification_filter_all` (2) left unset: a
    /// group whose settings were never changed has it unset, and the
    /// official client shows it enabled.
    pub enabled: bool,
    /// "Mobile Push Notifications", which the bell of a chat of several
    /// friends offers: `push_notification_filter_all` (4) left unset or
    /// false. `None` when the server did not say; then it is not written
    /// either, so that a group's is never changed by openbnet. Inferred,
    /// not seen on the wire: the official script sends
    /// `push_notifications_enabled` and the definitions have only this
    /// field for it.
    pub push: Option<bool>,
}

impl Settings {
    /// A `ClubSettings`: streams 1 (`StreamSettings`: stream 1, filter 2),
    /// filter all 2, push filter all 4.
    fn read(message: &[u8]) -> Settings {
        let streams = proto::all_bytes(message, 1)
            .into_iter()
            .filter_map(|stream| {
                Some((proto::number(stream, 1)?, number32(stream, 2).unwrap_or(filter::NONE)))
            })
            .collect();
        Settings {
            streams,
            enabled: proto::number(message, 2).unwrap_or(0) == 0,
            push: proto::number(message, 4).map(|all| all == 0),
        }
    }

    fn stream(id: u64, filter: u32) -> Writer {
        Writer::new().number(1, id).number(2, u64::from(filter))
    }

    fn write(&self) -> Writer {
        let mut settings = Writer::new();
        for &(id, filter) in &self.streams {
            settings = settings.message(1, Settings::stream(id, filter));
        }
        settings = settings.number(2, u64::from(!self.enabled));
        match self.push {
            Some(push) => settings.number(4, u64::from(!push)),
            None => settings,
        }
    }
}

/// What names a message in its channel: the server's two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct MessageId {
    pub epoch: u64,
    pub position: u64,
}

impl MessageId {
    fn read(message: &[u8]) -> MessageId {
        MessageId {
            epoch: proto::number(message, 1).unwrap_or(0),
            position: proto::number(message, 2).unwrap_or(0),
        }
    }
}

/// A message in a channel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub id: MessageId,
    pub author: u64,
    pub battle_tag: String,
    /// What it says now: the last of its versions.
    pub text: String,
    /// When it was sent, in the server's time: the first number of its id,
    /// which is thought, not yet seen, to be a time.
    pub time: u64,
    pub edited: bool,
    /// Whether it was deleted: then it has no text.
    pub destroyed: bool,
    /// Whether the account wrote it.
    pub own: bool,
    /// The link previews the server attached to its last version.
    pub embeds: Vec<crate::embed::Embed>,
}

impl Message {
    /// A `StreamMessage`: id 3, author 4 (a member description: id 1,
    /// BattleTag 2), versions 6 (content 5, embeds 6, edit time 8),
    /// destroyed 16.
    fn read(message: &[u8], own: u64) -> Option<Message> {
        let id = MessageId::read(proto::bytes(message, 3)?);
        let author = proto::bytes(message, 4).unwrap_or_default();
        let account = proto::bytes(author, 1).and_then(member_account).unwrap_or(0);
        let versions = proto::all_bytes(message, 6);
        let last = versions.last().copied().unwrap_or_default();
        Some(Message {
            id,
            author: account,
            battle_tag: text(author, 2),
            text: text(last, 5),
            time: id.epoch,
            edited: versions.len() > 1 || proto::number(last, 8).is_some_and(|time| time != 0),
            destroyed: proto::number(message, 16) == Some(1),
            own: account != 0 && account == own,
            embeds: crate::embed::Embed::all(last, 6),
        })
    }
}

/// An invitation to a group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Invitation {
    pub id: u64,
    /// The group, as much as an invitation tells: no channels.
    pub club: Club,
    pub inviter: u64,
    pub inviter_battle_tag: String,
    /// The group's leaders' BattleTags, as the invitation lists them.
    pub leaders: Vec<String>,
    /// In the server's time; 0 when not said.
    pub time: u64,
    /// When a member suggested the account and a leader sent it: the
    /// member's BattleTag. Empty otherwise.
    pub suggester_battle_tag: String,
}

impl Invitation {
    /// A `ClubInvitation`: id 1 (fixed64), inviter 2, club 4 (its leaders
    /// 9, each with a BattleTag 2), creation time 7, suggester 9.
    fn read(message: &[u8]) -> Option<Invitation> {
        let inviter = proto::bytes(message, 2).unwrap_or_default();
        let club = proto::bytes(message, 4)?;
        Some(Invitation {
            suggester_battle_tag: described(proto::bytes(message, 9)).1,
            id: proto::number(message, 1)?,
            club: Club::from_description(club)?,
            leaders: proto::all_bytes(club, 9).into_iter().map(|leader| text(leader, 2)).collect(),
            inviter: proto::bytes(inviter, 1).and_then(member_account).unwrap_or(0),
            inviter_battle_tag: text(inviter, 2),
            time: proto::number(message, 7).unwrap_or(0),
        })
    }
}

/// Why the account is no longer in a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Left,
    Kicked,
    Banned,
    /// The group is gone: its owner or the service ended it.
    Destroyed,
    Other(u64),
}

impl Removal {
    fn read(reason: u64) -> Removal {
        match reason {
            1 => Removal::Left,
            2 => Removal::Kicked,
            3 => Removal::Banned,
            5 | 6 => Removal::Destroyed,
            other => Removal::Other(other),
        }
    }
}

/// The groups of the account and its invitations to more.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Membership {
    /// In the order the account put them in, if it did.
    pub clubs: Vec<Club>,
    pub invitations: Vec<Invitation>,
}

/// A member in the voice of a channel: a `MemberVoiceState`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InVoice {
    /// Who they are in the voice service.
    pub id: String,
    pub stream: u64,
    /// They muted themselves.
    pub muted: bool,
}

impl InVoice {
    /// Id 1, channel 2, joined 3, microphone 4, active 5; `None` for one not
    /// in voice. One who left can still be told of as joined, so both marks
    /// count.
    fn read(state: &[u8]) -> Option<InVoice> {
        let marked = |field| proto::number(state, field) == Some(1);
        (marked(3) && marked(5)).then(|| InVoice {
            id: text(state, 1),
            stream: proto::number(state, 2).unwrap_or(0),
            muted: proto::number(state, 4).is_some_and(|microphone| microphone != 0),
        })
    }
}

/// How a call of the server marks the voice of members, for finding out what
/// the marks mean: joined, active and the microphone, and not whose.
pub fn voice_marks(call: &ServerCall) -> Vec<[Option<u64>; 3]> {
    if (call.service, call.method) != (LISTENER, listener::SUBSCRIBER_STATE_CHANGED) {
        return Vec::new();
    }
    let states = proto::all_bytes(&call.body, 4).into_iter();
    states
        .filter_map(|state| proto::bytes(state, 3))
        .map(|voice| [3, 5, 4].map(|field| proto::number(voice, field)))
        .collect()
}

/// What the server told of a member: whether they are online, and in
/// voice. `None` for what it left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberNow {
    pub account: u64,
    pub active: Option<bool>,
    pub voice: Option<Option<InVoice>>,
}

impl MemberNow {
    /// A `SubscriberStateAssignment`: member 1, active 2, voice 3.
    fn read(assignment: &[u8]) -> Option<MemberNow> {
        Some(MemberNow {
            account: proto::bytes(assignment, 1).and_then(member_account)?,
            active: proto::number(assignment, 2).map(|active| active != 0),
            voice: proto::bytes(assignment, 3).map(InVoice::read),
        })
    }
}

/// A change the server told of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The account is in a new group: show it and [`open`] it.
    ClubAdded(Club),
    /// The account is no longer in the group.
    ClubRemoved { club: u64, reason: Removal },
    InvitationAdded(Invitation),
    /// The invitation was answered, revoked or ran out.
    InvitationRemoved(u64),
    /// A member suggested someone be invited; told to those who may see
    /// suggestions.
    SuggestionAdded { club: u64, suggestion: SentInvitation },
    /// Members came or went, or joined or left the voice of a channel, or
    /// muted themselves.
    StatesChanged { club: u64, states: Vec<MemberNow> },
    /// A suggestion was taken up, declined, canceled or ran out.
    SuggestionRemoved { club: u64, suggestion: u64 },
    /// What follows [`open`]: the group as it is, the account's role in it,
    /// whether it has unread messages, and the account's notification
    /// settings of it when the server sent them.
    Subscribed { club: Club, role: u32, settings: Option<Settings> },
    /// The account's notification settings of the group changed.
    SettingsChanged { club: u64, settings: Settings },
    /// The server ended the subscription to the group.
    Unsubscribed(u64),
    /// Its name, description or message of the day changed: the new ones,
    /// when they did. A message of the day taken away comes as an empty one.
    ClubChanged {
        club: u64,
        name: Option<String>,
        description: Option<String>,
        broadcast: Option<String>,
    },
    MembersAdded { club: u64, members: Vec<Member> },
    MembersRemoved { club: u64, accounts: Vec<u64> },
    /// Members whose role changed: their accounts and new roles.
    RolesChanged { club: u64, roles: Vec<(u64, u32)> },
    StreamAdded { club: u64, stream: Stream },
    StreamRemoved { club: u64, stream: u64 },
    /// Its name or subject changed: the new ones, when they did.
    StreamChanged { club: u64, stream: u64, name: Option<String>, subject: Option<String> },
    /// A new message in a channel subscribed to with
    /// [`subscribe_streams`].
    MessageAdded { club: u64, stream: u64, message: Message },
    /// A message was edited or deleted: it as it is now.
    MessageUpdated { club: u64, stream: u64, message: Message },
    /// A member started or stopped typing in a channel.
    Typing { club: u64, stream: u64, account: u64, typing: bool },
    /// A channel of a group opened got a message, at `time`: for channels
    /// not subscribed to, the unread mark.
    Unread { club: u64, stream: u64, time: u64 },
    /// Channels were read, here or on another device, up to the time
    /// given with each.
    Read { club: u64, streams: Vec<(u64, u64)> },
    /// The account was mentioned in a channel: who by and what they wrote,
    /// when the mention carries the message.
    Mentioned { club: u64, stream: u64, author: u64, battle_tag: String, text: String },
}

/// What a call from the server says about groups, if it is a call of one
/// of the two listeners. `None` for every other call.
pub fn event(call: &ServerCall) -> Option<Event> {
    let body = call.body.as_slice();
    if call.service == MEMBERSHIP_LISTENER {
        return membership_event(call.method, body);
    }
    if call.service != LISTENER {
        return None;
    }
    // Field 1 is the account the call is for, so the reader's own; 3 the
    // group; 4, in calls about a channel, the channel.
    let own = proto::bytes(body, 1).and_then(member_account).unwrap_or(0);
    let club = proto::number(body, 3)?;
    let stream = proto::number(body, 4).unwrap_or(0);
    let all = |field| proto::all_bytes(body, field).into_iter();
    let event = match call.method {
        listener::SUBSCRIBE => {
            let mut found = Club::from_club(proto::bytes(body, 4)?)?;
            // The group's view 5: its marker 2, last read 1, last message 2.
            let view = proto::bytes(body, 5).and_then(|view| proto::bytes(view, 2));
            let view = view.unwrap_or_default();
            let last_read = proto::number(view, 1).unwrap_or(0);
            found.unread = proto::number(view, 2).unwrap_or(0) > last_read;
            let member = proto::bytes(body, 11).and_then(Member::read);
            Event::Subscribed {
                club: found,
                role: member.map_or(role::MEMBER, |m| m.role),
                // The settings 10.
                settings: proto::bytes(body, 10).map(Settings::read),
            }
        }
        listener::SETTINGS_CHANGED => {
            // The assignment 4: its settings 2. One with only the channels
            // (1) is not read, as it does not say whether notifications
            // are enabled.
            let assignment = proto::bytes(body, 4)?;
            Event::SettingsChanged { club, settings: Settings::read(proto::bytes(assignment, 2)?) }
        }
        listener::UNSUBSCRIBE => Event::Unsubscribed(club),
        listener::SUBSCRIBER_STATE_CHANGED => {
            Event::StatesChanged { club, states: all(4).filter_map(MemberNow::read).collect() }
        }
        listener::STATE_CHANGED => {
            let change = proto::bytes(body, 5).unwrap_or_default();
            Event::ClubChanged {
                club,
                name: proto::string(change, 3).map(str::to_owned),
                description: proto::string(change, 4).map(str::to_owned),
                // The broadcast 5: its text 1.
                broadcast: proto::bytes(change, 5).map(|it| text(it, 1)),
            }
        }
        listener::MEMBER_ADDED => {
            Event::MembersAdded { club, members: all(4).filter_map(Member::read).collect() }
        }
        listener::MEMBER_REMOVED => {
            Event::MembersRemoved {
            club,
            accounts: all(4)
                .filter_map(|removed| proto::bytes(removed, 1).and_then(member_account))
                .collect(),
        }
        }
        listener::MEMBER_ROLE_CHANGED => Event::RolesChanged {
            club,
            roles: all(4)
                .filter_map(|change| {
                    let account = proto::bytes(change, 1).and_then(member_account)?;
                    let best = numbers(change, 2).into_iter().min()?;
                    Some((account, best as u32))
                })
                .collect(),
        },
        listener::STREAM_ADDED => {
            Event::StreamAdded { club, stream: Stream::read(proto::bytes(body, 4)?)? }
        }
        listener::STREAM_REMOVED => Event::StreamRemoved { club, stream },
        // The suggestion 4; or, removed, its id 4 (fixed64).
        listener::SUGGESTION_ADDED => Event::SuggestionAdded {
            club,
            suggestion: SentInvitation::read_suggestion(proto::bytes(body, 4)?)?,
        },
        listener::SUGGESTION_REMOVED => {
            Event::SuggestionRemoved { club, suggestion: proto::number(body, 4)? }
        }
        listener::STREAM_STATE_CHANGED => {
            let change = proto::bytes(body, 5).unwrap_or_default();
            Event::StreamChanged {
                club,
                stream,
                name: proto::string(change, 3).map(str::to_owned),
                subject: proto::string(change, 4).map(str::to_owned),
            }
        }
        listener::STREAM_MESSAGE_ADDED => Event::MessageAdded {
            club,
            stream,
            message: Message::read(proto::bytes(body, 5)?, own)?,
        },
        listener::STREAM_MESSAGE_UPDATED => Event::MessageUpdated {
            club,
            stream,
            message: Message::read(proto::bytes(body, 5)?, own)?,
        },
        listener::STREAM_TYPING_INDICATOR => {
            // The first only: one member at a time is what is expected.
            let indicator = proto::bytes(body, 5)?;
            Event::Typing {
                club,
                stream,
                account: proto::bytes(indicator, 1).and_then(member_account)?,
                // Started 0, stopped 1.
                typing: proto::number(indicator, 2).unwrap_or(0) == 0,
            }
        }
        listener::STREAM_UNREAD_INDICATOR => {
            let at = proto::bytes(body, 4)?;
            Event::Unread {
                club,
                stream: proto::number(at, 1)?,
                time: proto::number(at, 2).unwrap_or(0),
            }
        }
        listener::STREAM_ADVANCE_VIEW_TIME => Event::Read {
            club,
            streams: all(4)
                .filter_map(|view| {
                    Some((proto::number(view, 1)?, proto::number(view, 2).unwrap_or(0)))
                })
                .collect(),
        },
        _ => return None,
    };
    Some(event)
}

fn membership_event(method: u32, body: &[u8]) -> Option<Event> {
    let event = match method {
        membership_listener::CLUB_ADDED => {
            // A membership description: the member 1, the group 2.
            let membership = proto::bytes(body, 3)?;
            Event::ClubAdded(Club::from_description(proto::bytes(membership, 2)?)?)
        }
        membership_listener::CLUB_REMOVED => {
            eprintln!(
                "openbnet: ban debug: ClubRemoved fields [{}] reason {}",
                shape(body),
                proto::number(body, 5).unwrap_or(0)
            );
            Event::ClubRemoved {
            club: proto::number(body, 4)?,
            reason: Removal::read(proto::number(body, 5).unwrap_or(0)),
        }
        }
        membership_listener::RECEIVED_INVITATION_ADDED => {
            Event::InvitationAdded(Invitation::read(proto::bytes(body, 3)?)?)
        }
        membership_listener::RECEIVED_INVITATION_REMOVED => {
            Event::InvitationRemoved(proto::number(body, 3)?)
        }
        membership_listener::STREAM_MENTION_ADDED => mentioned(body)?,
        _ => return None,
    };
    Some(event)
}

/// The groups of the account and its invitations, and asks the server to
/// call [`MEMBERSHIP_LISTENER`] with changes.
pub fn subscribe(rpc: &mut dyn Rpc) -> Result<Membership, Error> {
    let answer = rpc.call(MEMBERSHIP_SERVICE, membership::SUBSCRIBE, &[])?;
    // The state 1: memberships 1 (member 1, group 2), invitations 2, shared
    // settings 3 (the order of the groups 1, its ids 1).
    let state = proto::bytes(&answer, 1).unwrap_or_default();
    let mut clubs: Vec<Club> = proto::all_bytes(state, 1)
        .into_iter()
        .filter_map(|membership| Club::from_description(proto::bytes(membership, 2)?))
        .collect();
    let order = proto::bytes(state, 3).and_then(|settings| proto::bytes(settings, 1));
    let order = order.map(|order| numbers(order, 1)).unwrap_or_default();
    clubs.sort_by_key(|club| order.iter().position(|&id| id == club.id).unwrap_or(usize::MAX));
    let invitations = proto::all_bytes(state, 2).into_iter().filter_map(Invitation::read);
    Ok(Membership { clubs, invitations: invitations.collect() })
}

/// Stops the membership calls.
pub fn unsubscribe(rpc: &mut dyn Rpc) -> Result<(), Error> {
    rpc.call(MEMBERSHIP_SERVICE, membership::UNSUBSCRIBE, &[]).map(|_| ())
}

/// The account making a request, as every club request starts: a
/// `MemberId` with the account in field 3.
fn agent(own: u64) -> Writer {
    Writer::new().message(1, Writer::new().number(3, own))
}

fn about(own: u64, club: u64) -> Writer {
    agent(own).number(2, club)
}

/// No group has more; stops a server that never says "the end".
const MAX_PAGES: usize = 50;

/// Subscribes to a group, so that the server calls [`LISTENER`] with its
/// changes, beginning with [`Event::Subscribed`], and reads its channels.
pub fn open(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<Stream>, Error> {
    rpc.call(SERVICE, method::SUBSCRIBE, &about(own, club).finish())?;
    streams(rpc, own, club)
}

/// Stops the calls about a group.
pub fn close(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<(), Error> {
    rpc.call(SERVICE, method::UNSUBSCRIBE, &about(own, club).finish()).map(|_| ())
}

/// The channels of a group, with when each was read and last written to.
pub fn streams(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<Stream>, Error> {
    let mut streams = Vec::new();
    let mut continuation = None;
    for _ in 0..MAX_PAGES {
        let mut request = about(own, club);
        if let Some(next) = continuation {
            request = request.number(3, next);
        }
        // Streams 1, views 2 (stream 2, marker 3: read 1, last message 2),
        // the next page 3.
        let answer = rpc.call(SERVICE, method::GET_STREAMS, &request.finish())?;
        let mut page: Vec<Stream> =
            proto::all_bytes(&answer, 1).into_iter().filter_map(Stream::read).collect();
        for view in proto::all_bytes(&answer, 2) {
            let id = proto::number(view, 2);
            let marker = proto::bytes(view, 3).unwrap_or_default();
            if let Some(stream) = page.iter_mut().find(|stream| Some(stream.id) == id) {
                stream.last_read = proto::number(marker, 1).unwrap_or(0);
                stream.last_message = proto::number(marker, 2).unwrap_or(0);
            }
        }
        streams.append(&mut page);
        continuation = proto::number(&answer, 3).filter(|&next| next != 0);
        if continuation.is_none() {
            break;
        }
    }
    Ok(streams)
}

/// The members of a group.
pub fn members(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<Member>, Error> {
    let mut members = Vec::new();
    let mut continuation = None;
    for _ in 0..MAX_PAGES {
        let mut request = about(own, club);
        if let Some(next) = continuation {
            request = request.number(4, next);
        }
        let answer = rpc.call(SERVICE, method::GET_MEMBERS, &request.finish())?;
        members.extend(proto::all_bytes(&answer, 1).into_iter().filter_map(Member::read));
        continuation = proto::number(&answer, 2).filter(|&next| next != 0);
        if continuation.is_none() {
            break;
        }
    }
    Ok(members)
}

fn stream_request(own: u64, club: u64, streams: &[u64]) -> Vec<u8> {
    streams.iter().fold(about(own, club), |request, &id| request.number(3, id)).finish()
}

/// Asks to be called with [`Event::MessageAdded`] and the like for these
/// channels: those shown.
pub fn subscribe_streams(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    streams: &[u64],
) -> Result<(), Error> {
    let request = stream_request(own, club, streams);
    rpc.call(SERVICE, method::SUBSCRIBE_STREAM, &request).map(|_| ())
}

pub fn unsubscribe_streams(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    streams: &[u64],
) -> Result<(), Error> {
    let request = stream_request(own, club, streams);
    rpc.call(SERVICE, method::UNSUBSCRIBE_STREAM, &request).map(|_| ())
}

/// A page of a channel's messages.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    /// Oldest first.
    pub messages: Vec<Message>,
    /// What to give [`history`] as `before` for the page of older ones;
    /// `None` when there are no more.
    pub older: Option<u64>,
}

/// Up to `count` of a channel's messages, newest first as asked: the last
/// ones, or with `before` the [`History::older`] of a page, the ones
/// before it.
pub fn history(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    stream: u64,
    before: Option<u64>,
    count: u32,
) -> Result<History, Error> {
    // Options: from 1, how many 3, order 4 (newest first is 0).
    let mut options = Writer::new();
    if let Some(before) = before {
        options = options.number(1, before);
    }
    options = options.number(3, u64::from(count)).number(4, 0);
    let request = about(own, club).number(3, stream).message(4, options).finish();
    let answer = rpc.call(SERVICE, method::GET_STREAM_HISTORY, &request)?;
    let read = |message: &[u8]| Message::read(message, own);
    let mut messages: Vec<Message> =
        proto::all_bytes(&answer, 1).into_iter().filter_map(read).collect();
    messages.sort_by_key(|message| message.id);
    let older = proto::number(&answer, 2).filter(|&next| next != 0);
    Ok(History { messages, older })
}

/// Sends a message to a channel; the server's copy of it, when it gives
/// one.
pub fn send(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    stream: u64,
    text: &str,
) -> Result<Option<Message>, Error> {
    let options = Writer::new().bytes(2, text.as_bytes());
    let request = about(own, club).number(3, stream).message(4, options).finish();
    let answer = rpc.call(SERVICE, method::CREATE_MESSAGE, &request)?;
    Ok(proto::bytes(&answer, 1).and_then(|message| Message::read(message, own)))
}

/// Marks channels of a group read up to now, on every device.
pub fn mark_read(rpc: &mut dyn Rpc, own: u64, club: u64, streams: &[u64]) -> Result<(), Error> {
    let request = streams.iter().fold(about(own, club), |request, &id| request.number(4, id));
    rpc.call(SERVICE, method::ADVANCE_STREAM_VIEW_TIME, &request.finish()).map(|_| ())
}

/// Says that the account started or stopped typing in a channel.
pub fn set_typing(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    stream: u64,
    typing: bool,
) -> Result<(), Error> {
    let indicator = if typing { 0 } else { 1 };
    let request = about(own, club).number(3, stream).number(4, indicator).finish();
    rpc.call(SERVICE, method::SET_TYPING_INDICATOR, &request).map(|_| ())
}

fn answer_invitation(
    rpc: &mut dyn Rpc,
    method: u32,
    own: u64,
    invitation: &Invitation,
) -> Result<(), Error> {
    let request = about(own, invitation.club.id).fixed64(3, invitation.id).finish();
    rpc.call(SERVICE, method, &request).map(|_| ())
}

/// Joins the group: the server then calls with [`Event::ClubAdded`].
pub fn accept_invitation(
    rpc: &mut dyn Rpc,
    own: u64,
    invitation: &Invitation,
) -> Result<(), Error> {
    answer_invitation(rpc, method::ACCEPT_INVITATION, own, invitation)
}

pub fn decline_invitation(
    rpc: &mut dyn Rpc,
    own: u64,
    invitation: &Invitation,
) -> Result<(), Error> {
    answer_invitation(rpc, method::DECLINE_INVITATION, own, invitation)
}

/// The picture and first channel the official client gives a new group.
const NEW_AVATAR: u64 = 1;
const FIRST_STREAM: &str = "General";
/// Joined by invitation or link: what the official client makes.
const OPEN_TICKET: u64 = 2;
const OPEN_MIC: u64 = 2;

/// Makes a group owned by the account, as the official client does: with a
/// channel "General" that every member sees and that has voice. The new
/// group's id.
pub fn create(rpc: &mut dyn Rpc, own: u64, name: &str, description: &str) -> Result<u64, Error> {
    let member = Writer::new().message(1, Writer::new().number(3, own));
    // Every member sees "General": left out, the server picks who does.
    let stream = Writer::new()
        .bytes(2, FIRST_STREAM.as_bytes())
        .message(4, access(true))
        .number(5, OPEN_MIC);
    let options = Writer::new()
        .message(1, GROUP.write())
        .bytes(3, name.as_bytes())
        .bytes(4, description.as_bytes())
        .message(5, Writer::new().number(1, NEW_AVATAR))
        .number(6, OPEN_TICKET)
        .message(10, member)
        .message(11, stream);
    let request = agent(own).message(2, options).finish();
    let answer = rpc.call(SERVICE, method::CREATE, &request)?;
    proto::number(&answer, 1)
        .ok_or_else(|| Error::LoginServer("the new group's id was not given".into()))
}

/// The most that the server allows in a kind of club. `None`: not said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Limits {
    /// In bytes, as all lengths here.
    pub name: Option<u64>,
    pub members: Option<u64>,
    pub channel_name: Option<u64>,
    pub message: Option<u64>,
}

/// Asks what the server allows in clubs of `kind` (`GetClubType`).
pub fn limits(rpc: &mut dyn Rpc, own: u64, kind: ClubType) -> Result<Limits, Error> {
    let request = agent(own).message(2, kind.write()).finish();
    Ok(Limits::read(&rpc.call(SERVICE, method::GET_CLUB_TYPE, &request)?))
}

impl Limits {
    /// Reads a `GetClubTypeResponse`: `range_set` 3 with `name_range` 2,
    /// `member` 25 (`count` 1) and `stream` 26 (`name_range` 3,
    /// `message_range` 5), each a range of `min` 1 and `max` 2.
    fn read(answer: &[u8]) -> Limits {
        let ranges = proto::bytes(answer, 3).unwrap_or_default();
        let member = proto::bytes(ranges, 25).unwrap_or_default();
        let stream = proto::bytes(ranges, 26).unwrap_or_default();
        let most = |message, field| {
            proto::bytes(message, field)
                .and_then(|range| proto::number(range, 2))
                .filter(|most| *most > 0)
        };
        Limits {
            name: most(ranges, 2),
            members: most(member, 1),
            channel_name: most(stream, 3),
            message: most(stream, 5),
        }
    }
}

/// The name of the channel a chat of several friends is made with.
const MULTI_CHAT_STREAM: &str = "default";

/// Makes a chat of several friends, of the kind [`MULTI_CHAT`], with the
/// account its only member: the friends are then invited with [`invite`],
/// and accept by themselves, as the official client does. The new chat's
/// id.
///
/// Learned from the server, as the official client's request is not seen:
/// no name is given (a chat's name is its club's own, empty until someone
/// renames it), and its one channel, which it must have, is made with it.
/// The server allows a chat exactly one channel and one role, 1
/// (`GetClubType`), as the official client's chats show.
pub fn create_multichat(rpc: &mut dyn Rpc, own: u64) -> Result<u64, Error> {
    let member = Writer::new().message(1, Writer::new().number(3, own));
    // Without a channel the server refuses (7, invalid arguments). One made
    // by the official client is named "default", as seen on one: so is
    // this one, every member seeing it.
    // A chat has one role, 1, and no others (`GetClubType`): its channel is
    // open to that one; naming a group's other roles is refused (11012).
    let only = Writer::new().bytes(1, &packed(&[role::OWNER]));
    let stream = Writer::new().bytes(2, MULTI_CHAT_STREAM.as_bytes()).message(4, only);
    let options =
        Writer::new().message(1, MULTI_CHAT.write()).message(10, member).message(11, stream);
    let request = agent(own).message(2, options).finish();
    let answer = rpc.call(SERVICE, method::CREATE, &request)?;
    proto::number(&answer, 1)
        .ok_or_else(|| Error::LoginServer("the new chat's id was not given".into()))
}

/// The channel of a chat of several friends: the one it has, or, when the
/// server made it without one, a new one without a name that every member
/// sees. Whether that is ever needed is not known: see
/// [`create_multichat`]. Also whether one had to be made.
pub fn ensure_stream(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<(u64, bool), Error> {
    if let Some(first) = streams(rpc, own, club)?.first() {
        return Ok((first.id, false));
    }
    create_stream(rpc, own, club, "", "", true).map(|id| (id, true))
}

/// Invites the owner of `account`, a friend, to a group.
pub fn invite(rpc: &mut dyn Rpc, own: u64, club: u64, account: u64) -> Result<(), Error> {
    let options = Writer::new().message(1, Writer::new().number(3, account));
    let request = about(own, club).message(3, options).finish();
    rpc.call(SERVICE, method::SEND_INVITATION, &request).map(|_| ())
}

/// Leaves a group.
pub fn leave(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<(), Error> {
    rpc.call(SERVICE, method::LEAVE, &about(own, club).finish()).map(|_| ())
}

/// Saves the account's notification settings of a group. The method id
/// is thought, not seen: see [`method::UPDATE_CLUB_SETTINGS`].
pub fn update_settings(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    settings: &Settings,
) -> Result<(), Error> {
    rpc.call(SERVICE, method::UPDATE_CLUB_SETTINGS, &settings_request(own, club, settings))
        .map(|_| ())
}

/// An `UpdateClubSettingsRequest`: options 3, a `ClubSettingsOptions` with
/// the channels 1 and the settings 2. Which of the two the server reads
/// is not known, so both say the same.
fn settings_request(own: u64, club: u64, settings: &Settings) -> Vec<u8> {
    let mut options = Writer::new();
    for &(id, filter) in &settings.streams {
        options = options.message(1, Settings::stream(id, filter));
    }
    let options = options.message(2, settings.write());
    about(own, club).message(3, options).finish()
}

/// Changes what members who are not the account's friends may see and do:
/// its presence level, see [`PRESENCE_RICH`], and whisper level, see
/// [`WHISPER_OPEN`]; `None` leaves one be. The method id is inferred, not
/// seen: see [`method::UPDATE_MEMBER_STATE`].
pub fn set_privacy(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    presence_level: Option<u32>,
    whisper_level: Option<u32>,
) -> Result<(), Error> {
    rpc.call(SERVICE, method::UPDATE_MEMBER_STATE, &privacy_request(own, club, presence_level, whisper_level))
        .map(|_| ())
}

/// An `UpdateMemberStateRequest`: the member 3, the account itself; options
/// 5, a `MemberStateOptions` with presence level 2 and whisper level 4.
fn privacy_request(
    own: u64,
    club: u64,
    presence_level: Option<u32>,
    whisper_level: Option<u32>,
) -> Vec<u8> {
    let mut options = Writer::new();
    if let Some(level) = presence_level {
        options = options.number(2, u64::from(level));
    }
    if let Some(level) = whisper_level {
        options = options.number(4, u64::from(level));
    }
    about(own, club).message(3, member(own)).message(5, options).finish()
}

/// Ends a group the account owns, for every member.
pub fn destroy(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<(), Error> {
    rpc.call(SERVICE, method::DESTROY, &about(own, club).finish()).map(|_| ())
}

/// Every item of a list the server gives in pages: the request names the
/// next page in field 3, the answer has the items in 1 and the next page
/// in 2.
fn pages<T>(
    rpc: &mut dyn Rpc,
    method: u32,
    own: u64,
    club: u64,
    read: impl Fn(&[u8]) -> Option<T>,
) -> Result<Vec<T>, Error> {
    let mut found = Vec::new();
    let mut continuation = None;
    for _ in 0..MAX_PAGES {
        let mut request = about(own, club);
        if let Some(next) = continuation {
            request = request.number(3, next);
        }
        let answer = rpc.call(SERVICE, method, &request.finish())?;
        found.extend(proto::all_bytes(&answer, 1).into_iter().filter_map(&read));
        continuation = proto::number(&answer, 2).filter(|&next| next != 0);
        if continuation.is_none() {
            break;
        }
    }
    Ok(found)
}

/// A member named in a request: a `MemberId` with the account in field 3.
fn member(account: u64) -> Writer {
    Writer::new().number(3, account)
}

/// Numbers packed together in one field, as the definitions ask for roles.
fn packed(values: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for &value in values {
        let mut value = u64::from(value);
        while value >= 0x80 {
            bytes.push(value as u8 | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
    }
    bytes
}

/// A `StreamMentionAddedNotification`. Inferred, not seen on the wire: the
/// `StreamMention` is thought to be field 3 (after the deprecated agent 1
/// and the agent 2, as the invitation of `ReceivedInvitationAdded`), and
/// its fields to follow the order of the definitions: the group 1, the
/// channel 2, the message's id 3, the author 4 (a `MemberDescription`),
/// destroyed 5, the mention's id 6, the member 7 and the message 8.
fn mentioned(body: &[u8]) -> Option<Event> {
    let mention = [3, 2]
        .into_iter()
        .filter_map(|field| proto::bytes(body, field))
        .find(|mention| proto::number(mention, 1).is_some() && proto::number(mention, 2).is_some());
    // TEMPORARY: until a mention was seen, its shape, without anything
    // personal.
    eprintln!(
        "openbnet: notify debug: StreamMentionAdded fields [{}] mention [{}] author [{}] message [{}]",
        shape(body),
        mention.map(shape).unwrap_or_default(),
        mention.and_then(|mention| proto::bytes(mention, 4)).map(shape).unwrap_or_default(),
        mention.and_then(|mention| proto::bytes(mention, 8)).map(shape).unwrap_or_default(),
    );
    let mention = mention?;
    let (author, battle_tag) = described(proto::bytes(mention, 4));
    let text = proto::bytes(mention, 8)
        .and_then(|message| Message::read(message, 0))
        .map(|message| message.text)
        .unwrap_or_default();
    Some(Event::Mentioned {
        club: proto::number(mention, 1)?,
        stream: proto::number(mention, 2)?,
        author,
        battle_tag,
        text,
    })
}

/// The account and BattleTag of a `MemberDescription`: id 1, BattleTag 2.
fn described(message: Option<&[u8]>) -> (u64, String) {
    let message = message.unwrap_or_default();
    (proto::bytes(message, 1).and_then(member_account).unwrap_or(0), text(message, 2))
}

/// A time of the server in Unix seconds: it gives some in micro- or
/// milliseconds.
fn seconds(time: u64) -> u64 {
    match time {
        time if time > 100_000_000_000_000 => time / 1_000_000,
        time if time > 100_000_000_000 => time / 1_000,
        time => time,
    }
}

/// Now, in microseconds since 1970.
fn now_micros() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| u64::try_from(now.as_micros()).unwrap_or(u64::MAX))
}

/// An invite link to a group: what the server calls a ticket.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ticket {
    /// The code at the end of the link; see [`ticket_link`].
    pub id: String,
    pub creator: u64,
    pub creator_battle_tag: String,
    /// The channel it opens on, when it names one.
    pub stream: Option<u64>,
    /// How many have joined with it, and how many may.
    pub uses: u32,
    pub allowed_uses: u32,
    /// In Unix seconds; `None` when it does not run out.
    pub expires: Option<u64>,
    pub created: Option<u64>,
}

impl Ticket {
    /// A `ClubTicket`: id 1, creator 2, slot 4 (channel 2), uses 6,
    /// allowed uses 7, creation time 8, expiration time 9.
    fn read(message: &[u8]) -> Option<Ticket> {
        let (creator, creator_battle_tag) = described(proto::bytes(message, 2));
        let slot = proto::bytes(message, 4).unwrap_or_default();
        let time = |field| proto::number(message, field).filter(|&time| time != 0).map(seconds);
        Some(Ticket {
            id: proto::string(message, 1).filter(|id| !id.is_empty())?.to_owned(),
            creator,
            creator_battle_tag,
            stream: proto::number(slot, 2).filter(|&stream| stream != 0),
            uses: number32(message, 6).unwrap_or(0),
            allowed_uses: number32(message, 7).unwrap_or(0),
            expires: time(9),
            created: time(8),
        })
    }
}

/// What the official client offers for a new link: 50 uses in 24 hours.
pub const TICKET_USES: u32 = 50;
pub const TICKET_SECONDS: u64 = 24 * 60 * 60;

/// Makes an invite link to a group, good for `allowed_uses` joins (`None`
/// for no limit) and, with `lasts_seconds`, for that long (`None`: until
/// it is ended).
pub fn create_ticket(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    allowed_uses: Option<u32>,
    lasts_seconds: Option<u64>,
) -> Result<Ticket, Error> {
    // Options: allowed uses 3, expiration time 4, thought to be in
    // microseconds since 1970 as the server's other times are. Left out,
    // each is thought to mean no limit, as a ticket read with 0 uses
    // allowed or no expiration time has none.
    let mut options = Writer::new();
    if let Some(uses) = allowed_uses {
        options = options.number(3, u64::from(uses));
    }
    if let Some(lasts) = lasts_seconds {
        options = options.number(4, now_micros().saturating_add(lasts.saturating_mul(1_000_000)));
    }
    let request = about(own, club).message(3, options).finish();
    let answer = rpc.call(SERVICE, method::CREATE_TICKET, &request)?;
    proto::bytes(&answer, 1)
        .and_then(Ticket::read)
        .ok_or_else(|| Error::LoginServer("the new invite link was not given".into()))
}

/// The invite links of a group that are still good.
pub fn tickets(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<Ticket>, Error> {
    pages(rpc, method::GET_TICKETS, own, club, Ticket::read)
}

/// Ends an invite link.
pub fn destroy_ticket(rpc: &mut dyn Rpc, own: u64, club: u64, ticket: &str) -> Result<(), Error> {
    let request = about(own, club).bytes(3, ticket.as_bytes()).finish();
    rpc.call(SERVICE, method::DESTROY_TICKET, &request).map(|_| ())
}

/// The group an invite link leads to, as much as the link tells: no
/// channels.
pub fn ticket_club(rpc: &mut dyn Rpc, own: u64, ticket: &str) -> Result<Club, Error> {
    let request = agent(own).bytes(3, ticket.as_bytes()).finish();
    let answer = rpc.call(SERVICE, method::GET_TICKET, &request)?;
    // The ticket 1, its group 3.
    proto::bytes(&answer, 1)
        .and_then(|ticket| proto::bytes(ticket, 3))
        .and_then(Club::from_description)
        .ok_or_else(|| Error::LoginServer("the invite link's group was not given".into()))
}

/// Joins a group by an invite link: the server then calls with
/// [`Event::ClubAdded`].
pub fn redeem_ticket(rpc: &mut dyn Rpc, own: u64, ticket: &str) -> Result<(), Error> {
    let request = agent(own).bytes(3, ticket.as_bytes()).finish();
    rpc.call(SERVICE, method::REDEEM_TICKET, &request).map(|_| ())
}

/// The link the official client shares for an invite link's code.
pub fn ticket_link(id: &str) -> String {
    format!("https://launch.battle.net/invite/{id}")
}

/// The sites whose `/invite/` links the official client opens.
const TICKET_SITES: [&str; 5] =
    ["blizzard.com", "battle.net", "blizzardgames.cn", "battlenet.com.cn", "blizzard.net"];

/// The code of an invite link pasted: the whole link, or the code alone.
pub fn ticket_of_link(text: &str) -> Option<String> {
    let text = text.trim();
    let code = |code: &str| {
        let ok = !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric());
        ok.then(|| code.to_owned())
    };
    let Some(rest) = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")) else {
        return code(text);
    };
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let known = TICKET_SITES.iter().any(|site| {
        host == *site || host.strip_suffix(site).is_some_and(|sub| sub.ends_with('.'))
    });
    let path = path.strip_prefix("invite/").filter(|_| known)?;
    code(path.split(['/', '?', '#']).next().unwrap_or_default())

}

/// Makes a channel in a group, with voice as the official client gives
/// its channels. With `everyone` false only leaders and moderators (and
/// the owner) see it. The new channel's id.
pub fn create_stream(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    name: &str,
    subject: &str,
    everyone: bool,
) -> Result<u64, Error> {
    // Options: name 2, subject 3, who sees it 4 (roles 1), voice 5.
    let mut options = Writer::new().bytes(2, name.as_bytes()).bytes(3, subject.as_bytes());
    if !everyone {
        let roles = [role::OWNER, role::LEADER, role::MODERATOR];
        options = options.message(4, Writer::new().bytes(1, &packed(&roles)));
    }
    options = options.number(5, OPEN_MIC);
    let request = about(own, club).message(3, options).finish();
    let answer = rpc.call(SERVICE, method::CREATE_STREAM, &request)?;
    // The group 1, the channel 2.
    proto::number(&answer, 2)
        .ok_or_else(|| Error::LoginServer("the new channel's id was not given".into()))
}

/// Who sees a channel: every role, or all but members.
fn access(everyone: bool) -> Writer {
    let roles: &[u32] = if everyone {
        &[role::OWNER, role::LEADER, role::MODERATOR, role::MEMBER]
    } else {
        &[role::OWNER, role::LEADER, role::MODERATOR]
    };
    Writer::new().bytes(1, &packed(roles))
}

/// What the official client says when the server refuses a request about
/// a group with `code`, for the codes it has words for.
pub fn refusal_words(code: u32) -> Option<&'static str> {
    Some(match code {
        3 => "This group is currently full.",
        11001 => "This group no longer exists.",
        11003 => "A player you attempted to invite is already a member of this group.",
        11008 | 11015 | 11171 => {
            "This invite is no longer valid. It may have expired or been deleted."
        }
        11010 => "This person already has a pending invite to this group.",
        11014 => "You don\u{2019}t have permission to invite to this group.",
        11017 => "You\u{2019}re already in the maximum number of groups.",
        11040 => "You already suggested this person to this group.",
        11101 => "Sorry, there was an error with your channel name.",
        11102 => "This is the only channel in this group, so it can\u{2019}t be deleted.",
        11152 => "User has been banned from this group and can\u{2019}t join.",
        11155 => "Ban limit reached. Remove an existing ban first.",
        11170 => "The invite link limit has been reached. Revoke an active invite link first.",
        11172 => "This link or code has reached the maximum number of uses.",
        _ => return None,
    })
}

/// What a channel's settings change to; `None` leaves that one as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamChange {
    pub name: Option<String>,
    pub subject: Option<String>,
    /// Whether every member sees it, rather than leaders and moderators.
    pub everyone: Option<bool>,
}

/// Renames a channel, changes its description or who sees it. Only what
/// changes is sent: the server refuses a channel's own name given again as
/// a new one (11101, an error with the channel's name).
pub fn update_stream(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    stream: u64,
    change: &StreamChange,
) -> Result<(), Error> {
    // Options: name 2, subject 3, who sees it 4.
    let mut options = Writer::new();
    if let Some(name) = &change.name {
        options = options.bytes(2, name.as_bytes());
    }
    if let Some(subject) = &change.subject {
        options = options.bytes(3, subject.as_bytes());
    }
    if let Some(everyone) = change.everyone {
        options = options.message(4, access(everyone));
    }
    let request = about(own, club).number(3, stream).message(5, options).finish();
    rpc.call(SERVICE, method::UPDATE_STREAM_STATE, &request).map(|_| ())
}

/// Deletes a channel and everything said in it.
pub fn destroy_stream(rpc: &mut dyn Rpc, own: u64, club: u64, stream: u64) -> Result<(), Error> {
    let request = about(own, club).number(3, stream).finish();
    rpc.call(SERVICE, method::DESTROY_STREAM, &request).map(|_| ())
}

fn update_club(rpc: &mut dyn Rpc, own: u64, club: u64, options: Writer) -> Result<(), Error> {
    let request = about(own, club).message(3, options).finish();
    rpc.call(SERVICE, method::UPDATE_CLUB_STATE, &request).map(|_| ())
}

/// Renames a group or changes its description; `None` leaves it be.
pub fn update_profile(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    name: Option<&str>,
    description: Option<&str>,
) -> Result<(), Error> {
    // Options: name 2, description 3.
    let mut options = Writer::new();
    if let Some(name) = name {
        options = options.bytes(2, name.as_bytes());
    }
    if let Some(description) = description {
        options = options.bytes(3, description.as_bytes());
    }
    update_club(rpc, own, club, options)
}

/// Sets the message of the day of a group; empty clears it.
pub fn set_message_of_the_day(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    text: &str,
) -> Result<(), Error> {
    // Options: broadcast 4 (its text 1).
    let options = Writer::new().message(4, Writer::new().bytes(1, text.as_bytes()));
    update_club(rpc, own, club, options)
}

/// Removes a member from a group; they may join again.
pub fn kick(rpc: &mut dyn Rpc, own: u64, club: u64, account: u64) -> Result<(), Error> {
    let request = about(own, club).message(3, member(account)).finish();
    rpc.call(SERVICE, method::KICK, &request).map(|_| ())
}

fn role_request(own: u64, club: u64, account: u64, role: u32) -> Vec<u8> {
    // Options: the member 1, roles 2.
    let options = Writer::new().message(1, member(account)).bytes(2, &packed(&[role]));
    about(own, club).message(3, options).finish()
}

/// Gives a member a role, see [`role`].
pub fn assign_role(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    account: u64,
    role: u32,
) -> Result<(), Error> {
    let request = role_request(own, club, account, role);
    rpc.call(SERVICE, method::ASSIGN_ROLE, &request).map(|_| ())
}

/// Takes a role from a member.
pub fn unassign_role(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    account: u64,
    role: u32,
) -> Result<(), Error> {
    let request = role_request(own, club, account, role);
    rpc.call(SERVICE, method::UNASSIGN_ROLE, &request).map(|_| ())
}

/// An invitation a group sent that is not yet answered, or a member's
/// suggestion to invite someone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SentInvitation {
    pub id: u64,
    pub invitee: u64,
    pub invitee_battle_tag: String,
    /// Who sent it, or for a suggestion who suggested it.
    pub inviter: u64,
    pub inviter_battle_tag: String,
    /// In Unix seconds; 0 when not said.
    pub time: u64,
    /// What the member who suggested it wrote for the leaders; empty when
    /// nothing.
    pub note: String,
}

impl SentInvitation {
    /// A `ClubInvitation`: id 1 (fixed64), inviter 2, invitee 3, creation
    /// time 7.
    fn read(message: &[u8]) -> Option<SentInvitation> {
        let (invitee, invitee_battle_tag) = described(proto::bytes(message, 3));
        Some(SentInvitation {
            id: proto::number(message, 1)?,
            invitee,
            invitee_battle_tag,
            inviter: described(proto::bytes(message, 2)).0,
            inviter_battle_tag: described(proto::bytes(message, 2)).1,
            time: seconds(proto::number(message, 7).unwrap_or(0)),
            note: String::new(),
        })
    }

    /// A `ClubSuggestion`: id 1 (fixed64), suggester 3, suggestee 4, its
    /// attributes 6 (the note among them), creation time 7.
    fn read_suggestion(message: &[u8]) -> Option<SentInvitation> {
        let (invitee, invitee_battle_tag) = described(proto::bytes(message, 4));
        let (inviter, inviter_battle_tag) = described(proto::bytes(message, 3));
        Some(SentInvitation {
            id: proto::number(message, 1)?,
            invitee,
            invitee_battle_tag,
            inviter,
            inviter_battle_tag,
            time: seconds(proto::number(message, 7).unwrap_or(0)),
            note: note_of(&proto::all_bytes(message, 6)),
        })
    }
}

/// The name of the attribute that holds a suggestion's note, as the
/// official client writes it (seen on a suggestion it made).
const NOTE_ATTRIBUTE: &str = "NOTE";

/// The note among a suggestion's attributes (`Attribute`: name 1, value 2,
/// a `Variant` whose text is 4): the one named [`NOTE_ATTRIBUTE`], or else
/// the first that is text, as the name is not certain.
fn note_of(attributes: &[&[u8]]) -> String {
    let texts: Vec<(&str, &str)> = attributes
        .iter()
        .filter_map(|attribute| {
            let value = proto::string(proto::bytes(attribute, 2)?, 4)?;
            Some((proto::string(attribute, 1).unwrap_or_default(), value))
        })
        .collect();
    texts
        .iter()
        .find(|(name, _)| *name == NOTE_ATTRIBUTE)
        .or_else(|| texts.first())
        .map(|(_, value)| (*value).to_owned())
        .unwrap_or_default()
}

/// The invitations a group sent that are not yet answered.
pub fn invitations(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<SentInvitation>, Error> {
    pages(rpc, method::GET_INVITATIONS, own, club, SentInvitation::read)
}

/// Takes back an invitation the group sent.
pub fn revoke_invitation(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    invitation: u64,
) -> Result<(), Error> {
    let request = about(own, club).fixed64(3, invitation).finish();
    rpc.call(SERVICE, method::REVOKE_INVITATION, &request).map(|_| ())
}

/// Members' suggestions of whom to invite, waiting for a leader.
pub fn suggestions(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<SentInvitation>, Error> {
    pages(rpc, method::GET_SUGGESTIONS, own, club, SentInvitation::read_suggestion)
}

/// Suggests that a group invite the owner of `account`, a friend, with a
/// note for its leaders; an empty note is left out, as the official client
/// leaves it out when several are suggested at once.
pub fn suggest(rpc: &mut dyn Rpc, own: u64, club: u64, account: u64, note: &str) -> Result<(), Error> {
    // `SendSuggestionOptions`: the target 1, its attributes 3.
    let mut options = Writer::new().message(1, Writer::new().number(3, account));
    if !note.is_empty() {
        let value = Writer::new().bytes(4, note.as_bytes());
        let attribute = Writer::new().bytes(1, NOTE_ATTRIBUTE.as_bytes()).message(2, value);
        options = options.message(3, attribute);
    }
    let request = about(own, club).message(3, options).finish();
    rpc.call(SERVICE, method::SEND_SUGGESTION, &request).map(|_| ())
}

/// A leader's "Invite" of a suggestion: the server sends the invitation.
pub fn accept_suggestion(rpc: &mut dyn Rpc, own: u64, club: u64, suggestion: u64) -> Result<(), Error> {
    let request = about(own, club).fixed64(3, suggestion).finish();
    rpc.call(SERVICE, method::ACCEPT_SUGGESTION, &request).map(|_| ())
}

/// A leader's "Deny" of a suggestion.
pub fn decline_suggestion(rpc: &mut dyn Rpc, own: u64, club: u64, suggestion: u64) -> Result<(), Error> {
    let request = about(own, club).fixed64(3, suggestion).finish();
    rpc.call(SERVICE, method::DECLINE_SUGGESTION, &request).map(|_| ())
}

/// An account banned from a group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ban {
    pub account: u64,
    pub battle_tag: String,
    pub reason: String,
    /// In Unix seconds; 0 when not said.
    pub time: u64,
}

impl Ban {
    /// A `ClubBan`: the member 1, BattleTag 2, reason 5, creation time 6.
    fn read(message: &[u8]) -> Option<Ban> {
        Some(Ban {
            account: proto::bytes(message, 1).and_then(member_account)?,
            battle_tag: text(message, 2),
            reason: text(message, 5),
            time: seconds(proto::number(message, 6).unwrap_or(0)),
        })
    }
}

/// The accounts banned from a group.
pub fn bans(rpc: &mut dyn Rpc, own: u64, club: u64) -> Result<Vec<Ban>, Error> {
    pages(rpc, method::GET_BANS, own, club, Ban::read)
}

/// Bans an account from a group, removing it if it is in it.
pub fn add_ban(
    rpc: &mut dyn Rpc,
    own: u64,
    club: u64,
    account: u64,
    reason: &str,
) -> Result<(), Error> {
    // Options: the member 1, reason 3.
    let options = Writer::new().message(1, member(account)).bytes(3, reason.as_bytes());
    let request = about(own, club).message(3, options).finish();
    rpc.call(SERVICE, method::ADD_BAN, &request).map(|_| ())
}

/// TEMPORARY, to learn where the server keeps a ban's reason: the shape
/// of a message, its field numbers and whether each is a number or bytes,
/// never what they hold.
fn shape(message: &[u8]) -> String {
    let fields = proto::fields(message).unwrap_or_default();
    let shown: Vec<String> = fields
        .iter()
        .map(|(id, value)| match value {
            proto::Value::Number(_) => format!("{id}:number"),
            proto::Value::Bytes(_) => format!("{id}:bytes"),
        })
        .collect();
    shown.join(" ")
}

/// Lifts a ban.
pub fn remove_ban(rpc: &mut dyn Rpc, own: u64, club: u64, account: u64) -> Result<(), Error> {
    let request = about(own, club).message(3, member(account)).finish();
    rpc.call(SERVICE, method::REMOVE_BAN, &request).map(|_| ())
}

fn text(message: &[u8], field: u32) -> String {
    proto::string(message, field).unwrap_or_default().to_owned()
}

fn number32(message: &[u8], field: u32) -> Option<u32> {
    proto::number(message, field).and_then(|number| u32::try_from(number).ok())
}

/// The account of a `MemberId`: field 3.
fn member_account(id: &[u8]) -> Option<u64> {
    proto::number(id, 3).filter(|&account| account != 0)
}

/// Every number in a repeated field, whether the server packed them or not.
fn numbers(message: &[u8], field: u32) -> Vec<u64> {
    let mut found = Vec::new();
    for (id, value) in proto::fields(message).unwrap_or_default() {
        if id != field {
            continue;
        }
        match value {
            proto::Value::Number(number) => found.push(number),
            proto::Value::Bytes(mut packed) => {
                while let Some(number) = take_varint(&mut packed) {
                    found.push(number);
                }
            }
        }
    }
    found
}

fn take_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    const OWN: u64 = 500;

    fn member_id(account: u64) -> Writer {
        Writer::new().number(3, account)
    }

    fn description(id: u64, name: &str) -> Writer {
        Writer::new()
            .number(1, id)
            .message(2, GROUP.write())
            .bytes(3, name.as_bytes())
            .bytes(4, b"for raids")
            .message(5, Writer::new().number(1, 3))
            .number(8, 4)
    }

    fn author(account: u64, tag: &str) -> Writer {
        Writer::new().message(1, member_id(account)).bytes(2, tag.as_bytes())
    }

    fn message(epoch: u64, account: u64, text: &str) -> Writer {
        Writer::new()
            .message(3, Writer::new().number(1, epoch).number(2, 1))
            .message(4, author(account, "Someone#1234"))
            .message(6, Writer::new().bytes(5, text.as_bytes()))
    }

    fn call(service: u32, method: u32, body: Writer) -> ServerCall {
        ServerCall { service, method, body: body.finish() }
    }

    /// The account a request was made as.
    fn agent_of(body: &[u8]) -> Option<u64> {
        proto::bytes(body, 1).and_then(member_account)
    }

    #[test]
    fn the_server_s_limits_are_read() {
        let range = |most| Writer::new().number(1, 1).number(2, most);
        let stream = Writer::new().message(1, range(1)).message(3, range(120)).message(5, range(8000));
        let ranges = Writer::new()
            .message(2, range(200))
            .message(25, Writer::new().message(1, range(25)))
            .message(26, stream);
        let limits = Limits::read(&Writer::new().message(3, ranges).finish());
        assert_eq!(
            limits,
            Limits {
                name: Some(200),
                members: Some(25),
                channel_name: Some(120),
                message: Some(8000)
            }
        );
        assert_eq!(Limits::read(&[]), Limits::default());
    }

    #[test]
    fn services_are_hashed_from_the_names_the_client_uses() {
        assert_eq!(SERVICE, proto::service("bnet.protocol.club.v1.ClubService"));
        assert_ne!(SERVICE, MEMBERSHIP_SERVICE);
        assert_eq!(GROUP.program, 0x424e, "the program code BN");
    }

    #[test]
    fn subscribing_lists_groups_in_the_accounts_order_and_invitations() {
        let membership = |club| Writer::new().message(1, member_id(OWN)).message(2, club);
        let invitation = Writer::new()
            .fixed64(1, 77)
            .message(2, author(9, "Inviter#1111"))
            .message(4, description(30, "Invited"))
            .number(7, 1234);
        let order = Writer::new().message(1, Writer::new().number(1, 20).number(1, 10));
        let state = Writer::new()
            .message(1, membership(description(10, "First")))
            .message(1, membership(description(20, "Second")))
            .message(2, invitation)
            .message(3, order);
        let mut server = FakeServer::answering([Writer::new().message(1, state).finish()]);
        let found = subscribe(&mut server).unwrap();
        let names: Vec<_> = found.clubs.iter().map(|club| club.name.as_str()).collect();
        assert_eq!(names, ["Second", "First"]);
        let first = &found.clubs[1];
        let shown = (first.kind.clone(), first.avatar, first.member_count);
        assert_eq!(shown, (Kind::Group, Some(3), 4));
        assert_eq!(first.description, "for raids");
        let invitation = &found.invitations[0];
        assert_eq!((invitation.id, invitation.club.id, invitation.inviter), (77, 30, 9));
        assert_eq!(invitation.inviter_battle_tag, "Inviter#1111");
        assert_eq!(server.asked[0].0, MEMBERSHIP_SERVICE);
    }

    #[test]
    fn no_groups_is_an_empty_membership() {
        let answer = Writer::new().message(1, Writer::new().message(4, Writer::new()));
        let mut server = FakeServer::answering([answer.finish()]);
        assert_eq!(subscribe(&mut server).unwrap(), Membership::default());
    }

    #[test]
    fn opening_a_group_subscribes_then_reads_its_channels_with_unread_marks() {
        let stream = |id, name: &str| {
            Writer::new().number(1, 10).number(2, id).bytes(4, name.as_bytes()).number(7, 2)
        };
        let view = |id, read, last| {
            let marker = Writer::new().number(1, read).number(2, last);
            Writer::new().number(1, 10).number(2, id).message(3, marker)
        };
        let page = Writer::new()
            .message(1, stream(1, "General"))
            .message(1, stream(2, "Raids"))
            .message(2, view(1, 50, 40))
            .message(2, view(2, 50, 60));
        let mut server = FakeServer::answering([Vec::new(), page.finish()]);
        let streams = open(&mut server, OWN, 10).unwrap();
        assert_eq!(streams.len(), 2);
        assert_eq!((streams[0].name.as_str(), streams[0].voice), ("General", Voice::OpenMic));
        assert!(!streams[0].unread() && streams[1].unread());
        let methods: Vec<_> = server.asked.iter().map(|(s, m, _)| (*s, *m)).collect();
        assert_eq!(methods, [(SERVICE, method::SUBSCRIBE), (SERVICE, method::GET_STREAMS)]);
        for (_, _, body) in &server.asked {
            assert_eq!(agent_of(body), Some(OWN), "every request names the account");
            assert_eq!(proto::number(body, 2), Some(10));
        }
    }

    #[test]
    fn members_are_read_with_their_best_role_from_every_page() {
        let member = |account, roles: &[u8]| {
            Writer::new().message(1, member_id(account)).bytes(2, b"Pat#1").bytes(3, roles)
        };
        let first = Writer::new().message(1, member(1, &[4, 1])).number(2, 8);
        let second = Writer::new().message(1, Writer::new().message(1, member_id(2)).number(3, 4));
        let mut server = FakeServer::answering([first.finish(), second.finish()]);
        let found = members(&mut server, OWN, 10).unwrap();
        assert_eq!((found[0].account, found[0].role), (1, role::OWNER));
        assert_eq!((found[1].account, found[1].role), (2, role::MEMBER));
        assert_eq!(proto::number(&server.asked[1].2, 4), Some(8), "the next page asked");
    }

    #[test]
    fn history_comes_oldest_first_with_own_messages_marked() {
        let answer = Writer::new()
            .message(1, message(300, 9, "later"))
            .message(1, message(200, OWN, "earlier"))
            .number(2, 199);
        let mut server = FakeServer::answering([answer.finish()]);
        let page = history(&mut server, OWN, 10, 1, None, 25).unwrap();
        let texts: Vec<_> = page.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["earlier", "later"]);
        assert!(page.messages[0].own && !page.messages[1].own);
        assert_eq!(page.messages[1].battle_tag, "Someone#1234");
        assert_eq!(page.older, Some(199));
        let body = &server.asked[0].2;
        assert_eq!(proto::number(body, 3), Some(1), "the channel");
        let options = proto::bytes(body, 4).unwrap();
        assert_eq!((proto::number(options, 1), proto::number(options, 3)), (None, Some(25)));
    }

    #[test]
    fn an_edited_message_shows_its_last_version() {
        let edited = message(1, 9, "first").message(6, Writer::new().bytes(5, b"second"));
        let read = Message::read(&edited.finish(), OWN).unwrap();
        assert_eq!(read.text, "second");
        assert!(read.edited && !read.destroyed);
        assert!(read.embeds.is_empty());
    }

    #[test]
    fn a_message_keeps_the_previews_of_its_last_version() {
        let url = "https://media.example/gif.webp";
        let preview = crate::embed::tests::giphy(url, "https://media.example/s.gif", 200, 100);
        let version = Writer::new().bytes(5, url.as_bytes()).message(6, preview);
        let with = Writer::new()
            .message(3, Writer::new().number(1, 1).number(2, 2))
            .message(6, version);
        let read = Message::read(&with.finish(), OWN).unwrap();
        assert_eq!(read.text, url);
        assert_eq!(read.embeds.len(), 1);
        assert_eq!(read.embeds[0].thumbnail.as_ref().unwrap().width, 200);
    }

    #[test]
    fn sending_writes_the_text_into_the_channel() {
        let answer = Writer::new().message(1, message(5, OWN, "hello"));
        let mut server = FakeServer::answering([answer.finish()]);
        let sent = send(&mut server, OWN, 10, 1, "hello").unwrap().unwrap();
        assert!(sent.own);
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SERVICE, method::CREATE_MESSAGE));
        let options = proto::bytes(body, 4).unwrap();
        assert_eq!(proto::string(options, 2), Some("hello"));
    }

    #[test]
    fn marking_read_names_each_channel() {
        let mut server = FakeServer::default();
        mark_read(&mut server, OWN, 10, &[1, 2]).unwrap();
        let fields = proto::fields(&server.asked[0].2).unwrap();
        let streams: Vec<_> = fields.iter().filter(|(field, _)| *field == 4).collect();
        assert_eq!(streams.len(), 2);
    }

    #[test]
    fn answering_an_invitation_names_the_group_and_the_invitation() {
        let club = Club { id: 30, ..Club::default() };
        let invitation = Invitation { id: 77, club, ..Invitation::default() };
        let mut server = FakeServer::default();
        accept_invitation(&mut server, OWN, &invitation).unwrap();
        decline_invitation(&mut server, OWN, &invitation).unwrap();
        let (_, accept, body) = &server.asked[0];
        assert_eq!(*accept, method::ACCEPT_INVITATION);
        assert_eq!((proto::number(body, 2), proto::number(body, 3)), (Some(30), Some(77)));
        assert_eq!(server.asked[1].1, method::DECLINE_INVITATION);
    }

    #[test]
    fn a_new_group_is_made_as_the_official_client_makes_one() {
        let mut server = FakeServer::answering([Writer::new().number(1, 42).finish()]);
        assert_eq!(create(&mut server, OWN, "Raiders", "").unwrap(), 42);
        let options = proto::bytes(&server.asked[0].2, 2).unwrap();
        let kind = proto::bytes(options, 1).unwrap();
        assert_eq!(Kind::read(kind), Kind::Group);
        assert_eq!(proto::string(options, 3), Some("Raiders"));
        assert_eq!(proto::number(options, 6), Some(OPEN_TICKET));
        let owner = proto::bytes(options, 10).and_then(|m| proto::bytes(m, 1)).unwrap();
        assert_eq!(member_account(owner), Some(OWN));
        let stream = proto::bytes(options, 11).unwrap();
        assert_eq!(proto::string(stream, 2), Some("General"));
        let roles = proto::bytes(stream, 4).map(|access| numbers(access, 1)).unwrap();
        assert_eq!(roles, [1, 2, 3, 4], "every member sees General");
        assert!(create(&mut FakeServer::default(), OWN, "No id", "").is_err());
    }

    #[test]
    fn inviting_names_the_friends_account() {
        let mut server = FakeServer::default();
        invite(&mut server, OWN, 10, 9).unwrap();
        let options = proto::bytes(&server.asked[0].2, 3).unwrap();
        assert_eq!(proto::bytes(options, 1).and_then(member_account), Some(9));
    }

    #[test]
    fn a_new_message_is_an_event_marked_own_by_the_calls_account() {
        let body = Writer::new()
            .message(1, member_id(OWN))
            .number(3, 10)
            .number(4, 1)
            .message(5, message(7, OWN, "hi"));
        let found = event(&call(LISTENER, listener::STREAM_MESSAGE_ADDED, body)).unwrap();
        let Event::MessageAdded { club, stream, message } = found else { panic!("{found:?}") };
        assert_eq!((club, stream, message.text.as_str(), message.own), (10, 1, "hi", true));
    }

    #[test]
    fn being_subscribed_tells_the_role_and_whether_anything_is_unread() {
        let club = Writer::new().number(1, 10).message(2, GROUP.write()).bytes(4, b"Raiders");
        let view = Writer::new().number(1, 10).message(2, Writer::new().number(1, 5).number(2, 9));
        let me = Writer::new().message(1, member_id(OWN)).number(3, 2);
        let body = Writer::new().number(3, 10).message(4, club).message(5, view).message(11, me);
        let found = event(&call(LISTENER, listener::SUBSCRIBE, body)).unwrap();
        let Event::Subscribed { club, role, .. } = found else { panic!("{found:?}") };
        assert_eq!((club.name.as_str(), club.unread, role), ("Raiders", true, role::LEADER));
    }

    #[test]
    fn membership_changes_are_events() {
        let new = description(10, "New");
        let membership = Writer::new().message(1, member_id(OWN)).message(2, new);
        let added = Writer::new().message(3, membership);
        let added = event(&call(MEMBERSHIP_LISTENER, membership_listener::CLUB_ADDED, added));
        assert!(matches!(added, Some(Event::ClubAdded(club)) if club.name == "New"));
        let removed = Writer::new().number(4, 10).number(5, 5);
        let method = membership_listener::CLUB_REMOVED;
        let removed = event(&call(MEMBERSHIP_LISTENER, method, removed));
        assert_eq!(removed, Some(Event::ClubRemoved { club: 10, reason: Removal::Destroyed }));
        let gone = Writer::new().fixed64(3, 77);
        let method = membership_listener::RECEIVED_INVITATION_REMOVED;
        let gone = event(&call(MEMBERSHIP_LISTENER, method, gone));
        assert_eq!(gone, Some(Event::InvitationRemoved(77)));
    }

    #[test]
    fn a_mention_names_its_channel_and_author() {
        let content = Writer::new().bytes(5, b"hi @Someone");
        let id = Writer::new().number(1, 1_700_000_000).number(2, 3);
        let message = Writer::new().message(3, id).message(6, content);
        let mention = Writer::new()
            .number(1, 10)
            .number(2, 4)
            .message(4, author(8, "Pat#1234"))
            .message(8, message);
        let added = Writer::new().message(3, mention);
        let method = membership_listener::STREAM_MENTION_ADDED;
        let found = event(&call(MEMBERSHIP_LISTENER, method, added));
        let Some(Event::Mentioned { club, stream, battle_tag, text, .. }) = found else {
            panic!("no mention: {found:?}")
        };
        assert_eq!((club, stream, battle_tag.as_str()), (10, 4, "Pat#1234"));
        assert_eq!(text, "hi @Someone");
        // Without the parts thought to be there, nothing.
        assert_eq!(event(&call(MEMBERSHIP_LISTENER, method, Writer::new())), None);
    }

    #[test]
    fn an_invitation_names_the_groups_leaders() {
        let leader = |tag: &str| Writer::new().message(1, member_id(9)).bytes(2, tag.as_bytes());
        let club = description(10, "Raiders").message(9, leader("Pat#1234")).message(9, leader("Lee#5678"));
        let invitation = Writer::new().fixed64(1, 77).message(4, club);
        let added = Writer::new().message(3, invitation);
        let method = membership_listener::RECEIVED_INVITATION_ADDED;
        let Some(Event::InvitationAdded(found)) = event(&call(MEMBERSHIP_LISTENER, method, added)) else {
            panic!("no invitation")
        };
        assert_eq!(found.leaders, ["Pat#1234", "Lee#5678"]);
    }

    #[test]
    fn an_invitation_from_a_suggestion_names_who_suggested_it() {
        let club = description(10, "Raiders");
        let invitation = Writer::new()
            .fixed64(1, 77)
            .message(2, author(8, "Pat#1234"))
            .message(4, club)
            .message(9, author(7, "Someone#1234"));
        let added = Writer::new().message(3, invitation);
        let method = membership_listener::RECEIVED_INVITATION_ADDED;
        let Some(Event::InvitationAdded(found)) = event(&call(MEMBERSHIP_LISTENER, method, added)) else {
            panic!("no invitation")
        };
        assert_eq!(found.suggester_battle_tag, "Someone#1234");
        assert_eq!(found.inviter_battle_tag, "Pat#1234");
    }

    fn note(name: &str, value: &str) -> Writer {
        Writer::new().bytes(1, name.as_bytes()).message(2, Writer::new().bytes(4, value.as_bytes()))
    }

    #[test]
    fn a_suggestion_has_its_note_and_who_made_it() {
        let suggestion = Writer::new()
            .fixed64(1, 5)
            .message(3, author(8, "Member#1"))
            .message(4, author(9, "Friend#2222"))
            .message(6, note("other", "not this one"))
            .message(6, note(NOTE_ATTRIBUTE, "Plays every night"));
        let added = Writer::new().number(3, 10).message(4, suggestion);
        let found = event(&call(LISTENER, listener::SUGGESTION_ADDED, added));
        let Some(Event::SuggestionAdded { club: 10, suggestion }) = found else {
            panic!("no suggestion: {found:?}")
        };
        assert_eq!(suggestion.note, "Plays every night");
        assert_eq!(suggestion.inviter_battle_tag, "Member#1");
        assert_eq!((suggestion.id, suggestion.invitee), (5, 9));
        // A note under another name is still read.
        assert_eq!(note_of(&[&note("text", "Hello").finish()]), "Hello");
        let removed = Writer::new().number(3, 10).fixed64(4, 5);
        let removed = event(&call(LISTENER, listener::SUGGESTION_REMOVED, removed));
        assert_eq!(removed, Some(Event::SuggestionRemoved { club: 10, suggestion: 5 }));
    }

    #[test]
    fn a_suggestion_is_sent_with_its_note_and_answered() {
        let mut server = FakeServer::default();
        suggest(&mut server, OWN, 10, 9, "Plays every night").unwrap();
        let (method, body) = only_request(&server);
        assert_eq!(method, method::SEND_SUGGESTION);
        assert_eq!((agent_of(body), proto::number(body, 2)), (Some(OWN), Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        assert_eq!(proto::bytes(options, 1).and_then(member_account), Some(9));
        assert_eq!(note_of(&proto::all_bytes(options, 3)), "Plays every night");
        assert_eq!(proto::string(proto::bytes(options, 3).unwrap(), 1), Some(NOTE_ATTRIBUTE));

        let mut server = FakeServer::default();
        suggest(&mut server, OWN, 10, 9, "").unwrap();
        let (_, body) = only_request(&server);
        assert!(proto::bytes(proto::bytes(body, 3).unwrap(), 3).is_none(), "no empty note");

        for accept in [true, false] {
            let mut server = FakeServer::default();
            if accept {
                accept_suggestion(&mut server, OWN, 10, 0xFEED_0000_0000_0005).unwrap();
            } else {
                decline_suggestion(&mut server, OWN, 10, 0xFEED_0000_0000_0005).unwrap();
            }
            let (method, body) = only_request(&server);
            let wanted = if accept { method::ACCEPT_SUGGESTION } else { method::DECLINE_SUGGESTION };
            assert_eq!(method, wanted);
            assert!(body.ends_with(&Writer::new().fixed64(3, 0xFEED_0000_0000_0005).finish()));
        }
    }

    #[test]
    fn channel_reads_unread_marks_and_typing_are_events() {
        let read = Writer::new()
            .number(3, 10)
            .message(4, Writer::new().number(1, 1).number(2, 99))
            .message(4, Writer::new().number(1, 2).number(2, 98));
        let read = event(&call(LISTENER, listener::STREAM_ADVANCE_VIEW_TIME, read));
        assert_eq!(read, Some(Event::Read { club: 10, streams: vec![(1, 99), (2, 98)] }));
        let at = Writer::new().number(1, 2).number(2, 5);
        let unread = Writer::new().number(3, 10).message(4, at);
        let unread = event(&call(LISTENER, listener::STREAM_UNREAD_INDICATOR, unread));
        assert_eq!(unread, Some(Event::Unread { club: 10, stream: 2, time: 5 }));
        let typing = Writer::new()
            .number(3, 10)
            .number(4, 1)
            .message(5, Writer::new().message(1, member_id(9)).number(2, 1));
        let typing = event(&call(LISTENER, listener::STREAM_TYPING_INDICATOR, typing));
        assert_eq!(typing, Some(Event::Typing { club: 10, stream: 1, account: 9, typing: false }));
    }

    #[test]
    fn a_new_message_of_the_day_is_part_of_the_change() {
        let change = Writer::new().message(5, Writer::new().bytes(1, b"Raid at 8"));
        let body = Writer::new().number(3, 10).message(5, change);
        let changed = event(&call(LISTENER, listener::STATE_CHANGED, body));
        let expected =
            Event::ClubChanged { club: 10, name: None, description: None, broadcast: Some("Raid at 8".into()) };
        assert_eq!(changed, Some(expected));
        let renamed = Writer::new().number(3, 10).message(5, Writer::new().bytes(3, b"Raiders"));
        let Some(Event::ClubChanged { broadcast, .. }) =
            event(&call(LISTENER, listener::STATE_CHANGED, renamed))
        else {
            panic!()
        };
        assert_eq!(broadcast, None);
    }

    #[test]
    fn refusals_have_the_official_words() {
        assert_eq!(
            refusal_words(11102),
            Some("This is the only channel in this group, so it can\u{2019}t be deleted.")
        );
        assert_eq!(refusal_words(11101), Some("Sorry, there was an error with your channel name."));
        assert_eq!(refusal_words(12345), None);
    }

    #[test]
    fn a_channel_change_sends_only_what_changed() {
        let mut server = FakeServer::answering([Vec::new()]);
        let change = StreamChange { subject: Some("Plans".into()), ..StreamChange::default() };
        update_stream(&mut server, OWN, 10, 3, &change).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!(method, method::UPDATE_STREAM_STATE);
        assert_eq!(proto::number(body, 3), Some(3));
        let options = proto::bytes(body, 5).unwrap();
        assert_eq!(proto::string(options, 2), None);
        assert_eq!(proto::string(options, 3), Some("Plans"));
        assert_eq!(proto::bytes(options, 4), None);
    }

    /// The first request asked: its method and body, after checking it
    /// went to the club service as the account.
    fn only_request(server: &FakeServer) -> (u32, &[u8]) {
        let (service, method, body) = &server.asked[0];
        assert_eq!(*service, SERVICE);
        assert_eq!(agent_of(body), Some(OWN));
        (*method, body)
    }

    fn ticket(id: &str) -> Writer {
        Writer::new()
            .bytes(1, id.as_bytes())
            .message(2, author(9, "Maker#1111"))
            .message(3, description(10, "Raiders"))
            .message(4, Writer::new().number(1, 4).number(2, 3))
            .number(6, 2)
            .number(7, 50)
            .number(8, 1_797_000_000_000_000)
            .number(9, 1_797_086_400_000_000)
    }

    #[test]
    fn a_ticket_is_read_with_its_times_in_seconds() {
        let read = Ticket::read(&ticket("AbC123").finish()).unwrap();
        let expected = Ticket {
            id: "AbC123".into(),
            creator: 9,
            creator_battle_tag: "Maker#1111".into(),
            stream: Some(3),
            uses: 2,
            allowed_uses: 50,
            expires: Some(1_797_086_400),
            created: Some(1_797_000_000),
        };
        assert_eq!(read, expected);
        let lasting = Ticket::read(&Writer::new().bytes(1, b"X").finish()).unwrap();
        assert_eq!((lasting.expires, lasting.stream), (None, None));
    }

    #[test]
    fn creating_a_ticket_asks_for_its_uses_and_end() {
        let answer = Writer::new().message(1, ticket("AbC123")).finish();
        let mut server = FakeServer::answering([answer]);
        let before = now_micros();
        let made = create_ticket(&mut server, OWN, 10, Some(TICKET_USES), Some(TICKET_SECONDS)).unwrap();
        assert_eq!(made.id, "AbC123");
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::CREATE_TICKET, Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        assert_eq!(proto::number(options, 3), Some(50));
        let end = proto::number(options, 4).unwrap();
        assert!(end >= before + TICKET_SECONDS * 1_000_000 && end < before + 90_000_000_000);
        let mut server = FakeServer::default();
        assert!(create_ticket(&mut server, OWN, 10, Some(5), None).is_err(), "no ticket given");
        assert_eq!(proto::number(proto::bytes(&server.asked[0].2, 3).unwrap(), 4), None);
        // Unlimited: no allowed uses at all.
        let mut server = FakeServer::default();
        assert!(create_ticket(&mut server, OWN, 10, None, None).is_err());
        let options = proto::bytes(&server.asked[0].2, 3).unwrap_or_default();
        assert_eq!(proto::number(options, 3), None);
    }

    #[test]
    fn tickets_are_read_from_every_page() {
        let first = Writer::new().message(1, ticket("One")).number(2, 7).finish();
        let second = Writer::new().message(1, ticket("Two")).finish();
        let mut server = FakeServer::answering([first, second]);
        let found = tickets(&mut server, OWN, 10).unwrap();
        let ids: Vec<_> = found.iter().map(|ticket| ticket.id.as_str()).collect();
        assert_eq!(ids, ["One", "Two"]);
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 3)), (method::GET_TICKETS, None));
        assert_eq!(proto::number(&server.asked[1].2, 3), Some(7), "the next page asked");
    }

    #[test]
    fn destroying_a_ticket_names_the_group_and_the_code() {
        let mut server = FakeServer::default();
        destroy_ticket(&mut server, OWN, 10, "AbC123").unwrap();
        let (method, body) = only_request(&server);
        assert_eq!(method, method::DESTROY_TICKET);
        assert_eq!((proto::number(body, 2), proto::string(body, 3)), (Some(10), Some("AbC123")));
    }

    #[test]
    fn a_tickets_group_is_read_without_naming_one() {
        let answer = Writer::new().message(1, ticket("AbC123")).finish();
        let mut server = FakeServer::answering([answer]);
        let club = ticket_club(&mut server, OWN, "AbC123").unwrap();
        let shown = (club.id, club.name.as_str(), club.member_count, club.avatar);
        assert_eq!(shown, (10, "Raiders", 4, Some(3)));
        assert_eq!(club.description, "for raids");
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::GET_TICKET, None));
        assert_eq!(proto::string(body, 3), Some("AbC123"));
        assert!(ticket_club(&mut FakeServer::default(), OWN, "AbC123").is_err());
    }

    #[test]
    fn redeeming_a_ticket_sends_its_code() {
        let mut server = FakeServer::default();
        redeem_ticket(&mut server, OWN, "AbC123").unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::string(body, 3)), (method::REDEEM_TICKET, Some("AbC123")));
    }

    #[test]
    fn ticket_links_are_made_and_read_back() {
        let link = ticket_link("AbC123");
        assert_eq!(link, "https://launch.battle.net/invite/AbC123");
        assert_eq!(ticket_of_link(&link).as_deref(), Some("AbC123"));
        assert_eq!(ticket_of_link("  AbC123 \n").as_deref(), Some("AbC123"));
        let cn = "https://blizzardgames.cn/invite/Xy9?ref=1";
        assert_eq!(ticket_of_link(cn).as_deref(), Some("Xy9"));
        let sub = "https://www.battle.net/invite/Xy9/";
        assert_eq!(ticket_of_link(sub).as_deref(), Some("Xy9"));
        assert_eq!(ticket_of_link("https://example.com/invite/Xy9"), None);
        assert_eq!(ticket_of_link("https://notblizzard.com/invite/Xy9"), None);
        assert_eq!(ticket_of_link("https://blizzard.com/other/Xy9"), None);
        assert_eq!(ticket_of_link("not a code"), None);
        assert_eq!(ticket_of_link(""), None);
    }

    #[test]
    fn a_new_channel_has_voice_and_may_be_for_leaders_only() {
        let answer = || Writer::new().number(1, 10).number(2, 77).finish();
        let mut server = FakeServer::answering([answer(), answer()]);
        assert_eq!(create_stream(&mut server, OWN, 10, "Raids", "Tuesdays", true).unwrap(), 77);
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::CREATE_STREAM, Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        let named = (proto::string(options, 2), proto::string(options, 3));
        assert_eq!(named, (Some("Raids"), Some("Tuesdays")));
        assert_eq!(proto::number(options, 5), Some(OPEN_MIC));
        assert_eq!(proto::bytes(options, 4), None, "everyone sees it");
        create_stream(&mut server, OWN, 10, "Officers", "", false).unwrap();
        let options = proto::bytes(&server.asked[1].2, 3).unwrap();
        let access = proto::bytes(options, 4).unwrap();
        let roles = [role::OWNER, role::LEADER, role::MODERATOR].map(u64::from);
        assert_eq!(numbers(access, 1), roles);
        assert!(create_stream(&mut FakeServer::default(), OWN, 10, "X", "", true).is_err());
    }

    #[test]
    fn the_profile_changes_only_what_is_given() {
        let mut server = FakeServer::default();
        update_profile(&mut server, OWN, 10, Some("New name"), None).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::UPDATE_CLUB_STATE, Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        let named = (proto::string(options, 2), proto::string(options, 3));
        assert_eq!(named, (Some("New name"), None));
        update_profile(&mut server, OWN, 10, None, Some("")).unwrap();
        let options = proto::bytes(&server.asked[1].2, 3).unwrap();
        assert_eq!((proto::string(options, 2), proto::string(options, 3)), (None, Some("")));
    }

    #[test]
    fn the_message_of_the_day_is_set_and_read_with_the_group() {
        let mut server = FakeServer::default();
        set_message_of_the_day(&mut server, OWN, 10, "Raid at 8").unwrap();
        let (method, body) = only_request(&server);
        assert_eq!(method, method::UPDATE_CLUB_STATE);
        let broadcast = proto::bytes(body, 3).and_then(|options| proto::bytes(options, 4));
        assert_eq!(broadcast.and_then(|broadcast| proto::string(broadcast, 1)), Some("Raid at 8"));
        let club = Writer::new()
            .number(1, 10)
            .bytes(4, b"Raiders")
            .message(6, Writer::new().bytes(1, b"Raid at 8").message(2, author(9, "A#1")));
        assert_eq!(Club::from_club(&club.finish()).unwrap().broadcast, "Raid at 8");
    }

    #[test]
    fn kicking_names_the_member() {
        let mut server = FakeServer::default();
        kick(&mut server, OWN, 10, 9).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::KICK, Some(10)));
        assert_eq!(proto::bytes(body, 3).and_then(member_account), Some(9));
    }

    #[test]
    fn roles_are_given_and_taken_by_member_and_number() {
        let mut server = FakeServer::default();
        assign_role(&mut server, OWN, 10, 9, role::MODERATOR).unwrap();
        unassign_role(&mut server, OWN, 10, 9, role::LEADER).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::ASSIGN_ROLE, Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        assert_eq!(proto::bytes(options, 1).and_then(member_account), Some(9));
        assert_eq!(numbers(options, 2), [3]);
        let (_, unassign, body) = &server.asked[1];
        assert_eq!(*unassign, method::UNASSIGN_ROLE);
        assert_eq!(numbers(proto::bytes(body, 3).unwrap(), 2), [2]);
    }

    #[test]
    fn sent_invitations_are_read_and_revoked_by_their_fixed_id() {
        let invitation = Writer::new()
            .fixed64(1, 0xFEED_0000_0000_0001)
            .message(2, author(OWN, "Me#1"))
            .message(3, author(9, "Friend#2222"))
            .message(4, description(10, "Raiders"))
            .number(7, 1_797_000_000_000_000);
        let first = Writer::new().message(1, invitation).number(2, 4).finish();
        let mut server = FakeServer::answering([first, Vec::new()]);
        let found = invitations(&mut server, OWN, 10).unwrap();
        let expected = SentInvitation {
            id: 0xFEED_0000_0000_0001,
            invitee: 9,
            invitee_battle_tag: "Friend#2222".into(),
            inviter: OWN,
            inviter_battle_tag: "Me#1".into(),
            time: 1_797_000_000,
            note: String::new(),
        };
        assert_eq!(found, [expected]);
        let (method, _) = only_request(&server);
        assert_eq!(method, method::GET_INVITATIONS);
        assert_eq!(proto::number(&server.asked[1].2, 3), Some(4), "the next page asked");
        let mut server = FakeServer::default();
        revoke_invitation(&mut server, OWN, 10, 0xFEED_0000_0000_0001).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!(method, method::REVOKE_INVITATION);
        let fixed = Writer::new().fixed64(3, 0xFEED_0000_0000_0001).finish();
        assert!(body.ends_with(&fixed), "the id is a fixed64");
    }

    #[test]
    fn suggestions_name_who_is_suggested_and_by_whom() {
        let suggestion = Writer::new()
            .fixed64(1, 5)
            .number(2, 10)
            .message(3, author(8, "Member#1"))
            .message(4, author(9, "Friend#2222"))
            .number(7, 1_797_000_000);
        let answer = Writer::new().message(1, suggestion).finish();
        let mut server = FakeServer::answering([answer]);
        let found = suggestions(&mut server, OWN, 10).unwrap();
        let shown = (found[0].id, found[0].invitee, found[0].inviter, found[0].time);
        assert_eq!(shown, (5, 9, 8, 1_797_000_000));
        assert_eq!(found[0].invitee_battle_tag, "Friend#2222");
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::GET_SUGGESTIONS, Some(10)));
    }

    #[test]
    fn bans_are_listed_added_and_lifted() {
        let ban = Writer::new()
            .message(1, member_id(9))
            .bytes(2, b"Troll#6666")
            .message(3, author(OWN, "Me#1"))
            .bytes(5, b"spam")
            .number(6, 1_797_000_000_000);
        let mut server = FakeServer::answering([Writer::new().message(1, ban).finish()]);
        let found = bans(&mut server, OWN, 10).unwrap();
        let expected = Ban {
            account: 9,
            battle_tag: "Troll#6666".into(),
            reason: "spam".into(),
            time: 1_797_000_000,
        };
        assert_eq!(found, [expected]);
        assert_eq!(only_request(&server).0, method::GET_BANS);

        let mut server = FakeServer::default();
        add_ban(&mut server, OWN, 10, 9, "spam").unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::ADD_BAN, Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        assert_eq!(proto::bytes(options, 1).and_then(member_account), Some(9));
        assert_eq!(proto::string(options, 3), Some("spam"));

        let mut server = FakeServer::default();
        remove_ban(&mut server, OWN, 10, 9).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!(method, method::REMOVE_BAN);
        assert_eq!(proto::bytes(body, 3).and_then(member_account), Some(9));
    }

    #[test]
    fn calls_of_other_services_are_no_events() {
        assert_eq!(event(&call(1, 1, Writer::new().number(3, 10))), None);
        assert_eq!(event(&call(LISTENER, 999, Writer::new().number(3, 10))), None);
    }

    #[test]
    fn notification_settings_are_read_from_being_subscribed_and_changes() {
        let general = Writer::new().number(1, 1).number(2, u64::from(filter::MENTION));
        let quiet = Writer::new().number(1, 2).number(2, u64::from(filter::ALL));
        let settings = Writer::new().message(1, general).message(1, quiet);
        let club = Writer::new().number(1, 10).message(2, GROUP.write()).bytes(4, b"Raiders");
        let body = Writer::new().number(3, 10).message(4, club).message(10, settings);
        let found = event(&call(LISTENER, listener::SUBSCRIBE, body)).unwrap();
        let Event::Subscribed { settings, .. } = found else { panic!("{found:?}") };
        let settings = settings.unwrap();
        assert_eq!(settings.streams, [(1, filter::MENTION), (2, filter::ALL)]);
        // Never turned off: enabled.
        assert!(settings.enabled);
        let off = Writer::new().number(2, 1);
        let body = Writer::new().number(3, 10).message(4, Writer::new().message(2, off));
        let found = event(&call(LISTENER, listener::SETTINGS_CHANGED, body));
        let expected = Settings { streams: Vec::new(), enabled: false, push: None };
        assert_eq!(found, Some(Event::SettingsChanged { club: 10, settings: expected }));
    }

    #[test]
    fn notification_settings_are_saved_as_channels_and_settings() {
        let mut server = FakeServer::default();
        let settings = Settings { streams: vec![(1, filter::NONE), (2, filter::ALL)], enabled: false, push: None };
        update_settings(&mut server, OWN, 10, &settings).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, agent_of(body), proto::number(body, 2)), (method::UPDATE_CLUB_SETTINGS, Some(OWN), Some(10)));
        let options = proto::bytes(body, 3).unwrap();
        assert_eq!(proto::all_bytes(options, 1).len(), 2);
        let saved = Settings::read(proto::bytes(options, 2).unwrap());
        assert_eq!(saved, settings);
    }

    #[test]
    fn privacy_is_the_account_s_own_member_state() {
        let mut server = FakeServer::default();
        set_privacy(&mut server, OWN, 10, None, Some(WHISPER_OPEN)).unwrap();
        let (method, body) = only_request(&server);
        assert_eq!((method, proto::number(body, 2)), (method::UPDATE_MEMBER_STATE, Some(10)));
        assert_eq!(proto::bytes(body, 3).and_then(member_account), Some(OWN));
        let options = proto::bytes(body, 5).unwrap();
        // Open is 0, and still written.
        assert_eq!((proto::number(options, 2), proto::number(options, 4)), (None, Some(0)));
        let member = Writer::new()
            .message(1, member_id(9))
            .number(6, u64::from(PRESENCE_RICH))
            .number(8, u64::from(WHISPER_RESTRICTED))
            .finish();
        let read = Member::read(&member).unwrap();
        assert_eq!((read.presence_level, read.whisper_level), (Some(2), Some(1)));
    }

    #[test]
    fn a_chat_of_several_friends_is_made_with_its_channel_and_invites_them_after() {
        let mut server = FakeServer::answering([Writer::new().number(1, 43).finish()]);
        assert_eq!(create_multichat(&mut server, OWN).unwrap(), 43);
        let (method, body) = only_request(&server);
        assert_eq!((method, agent_of(body)), (method::CREATE, Some(OWN)));
        let options = proto::bytes(body, 2).unwrap();
        assert_eq!(Kind::read(proto::bytes(options, 1).unwrap()), Kind::MultiChat);
        assert_eq!(proto::bytes(options, 3), None, "no name: it is named after its members");
        let stream = proto::bytes(options, 11).expect("a channel is asked for");
        assert_eq!(proto::string(stream, 2), Some(MULTI_CHAT_STREAM));
        let access = proto::bytes(stream, 4).unwrap();
        assert_eq!(proto::bytes(access, 1), Some(&packed(&[role::OWNER])[..]), "only the chat's one role");
        let member = proto::bytes(options, 10).and_then(|m| proto::bytes(m, 1)).unwrap();
        assert_eq!(member_account(member), Some(OWN));
    }

    #[test]
    fn a_chat_without_a_channel_gets_one_without_a_name() {
        let had = Writer::new().message(1, Writer::new().number(1, 43).number(2, 7));
        let mut server = FakeServer::answering([had.finish()]);
        assert_eq!(ensure_stream(&mut server, OWN, 43).unwrap(), (7, false));
        let made = Writer::new().number(1, 43).number(2, 8);
        let mut server = FakeServer::answering([Vec::new(), made.finish()]);
        assert_eq!(ensure_stream(&mut server, OWN, 43).unwrap(), (8, true));
        let options = proto::bytes(&server.asked[1].2, 3).unwrap();
        assert_eq!((server.asked[1].1, proto::string(options, 2)), (method::CREATE_STREAM, Some("")));
    }

    #[test]
    fn chats_of_several_friends_are_told_apart_from_groups() {
        let chat = Writer::new().number(1, 11).message(2, MULTI_CHAT.write()).number(8, 3);
        let membership = Writer::new().message(1, member_id(OWN)).message(2, chat);
        let state = Writer::new().message(1, membership);
        let mut server = FakeServer::answering([Writer::new().message(1, state).finish()]);
        let found = subscribe(&mut server).unwrap();
        assert_eq!((found.clubs[0].kind.clone(), found.clubs[0].member_count), (Kind::MultiChat, 3));
        let game = Writer::new().fixed32(1, 0x576f57).bytes(2, b"community");
        assert_eq!(Kind::read(&game.finish()), Kind::Other(0x576f57, "community".to_owned()));
    }

    #[test]
    fn members_tell_when_they_joined() {
        let member = Writer::new().message(1, member_id(9)).bytes(2, b"Pat#1234").number(5, 1_700_000);
        assert_eq!(Member::read(&member.finish()).unwrap().join_time, 1_700_000);
    }

    #[test]
    fn mobile_push_notifications_are_read_and_written_only_when_known() {
        let off = Writer::new().number(4, 1).finish();
        assert_eq!(Settings::read(&off).push, Some(false));
        assert_eq!(Settings::read(&Writer::new().number(4, 0).finish()).push, Some(true));
        assert_eq!(Settings::read(&[]).push, None);
        let unknown = Settings { streams: Vec::new(), enabled: true, push: None }.write().finish();
        assert_eq!(proto::number(&unknown, 4), None, "a group's is left as it is");
        let on = Settings { streams: Vec::new(), enabled: true, push: Some(true) }.write().finish();
        assert_eq!(proto::number(&on, 4), Some(0));
    }

    #[test]
    fn one_who_left_voice_may_still_be_marked_as_joined() {
        let state = |joined, active| {
            let voice = Writer::new().bytes(1, b"who").number(2, 3).number(3, joined);
            voice.number(5, active).finish()
        };
        assert_eq!(InVoice::read(&state(1, 1)).map(|voice| voice.stream), Some(3));
        assert_eq!(InVoice::read(&state(1, 0)), None);
        assert_eq!(InVoice::read(&state(0, 0)), None);
    }
}
