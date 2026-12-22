// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection to Blizzard's login server that the official client keeps
//! open while it runs, for friends, their status and the bell. It lives on
//! a thread of its own, since reading from it waits, and tells the app what
//! to show.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use openbnet_account::{Account, Error as AccountError, GameToken, LoginConnection};
use openbnet_social::notifications::{self, Id, Kind, Notifications};
use openbnet_social::presence::{
    self, FieldShape, FriendPresence, Game, OwnStatus, Presences, Status as Seen, program_code,
};
use openbnet_social::proto::EntityId;
use openbnet_social::resources::{self, ContentHandle};
use openbnet_social::session::{self, Social};

use crate::chat::{self, Group, Line, Room};
use openbnet_social::{block_list, club, friends, recent_players, report};
use crate::friends::{Friend, Presence, Status};
use crate::rich_presence;
use openbnet_social::{voice, whisper};

/// What the app shows of the connection.
#[derive(Debug, Clone)]
pub enum Update {
    /// What the server allows in groups and in chats of several friends.
    Limits(chat::Limits),
    /// The friends and the bell as they are now.
    Shown { friends: Vec<Friend>, notifications: Notifications },
    /// The server took the stored login.
    SignedIn,
    /// There is no connection for now, which says nothing about the login.
    /// Another is tried later.
    Unreachable,
    /// The stored login is no longer taken; the thread has ended.
    SignedOut,
    /// The account signed in somewhere else, which ended the connection; so
    /// has the thread.
    SignedInElsewhere,
    /// The conversations with friends: each friend, their BattleTag, and
    /// whether something in it is unread.
    Conversations(Vec<(u64, String, bool)>),
    /// Messages of a room: new ones, or its history when asked for.
    Lines { room: Room, lines: Vec<Line>, history: bool },
    /// What was read of a room, here or on another device.
    Read(Room),
    /// A message could not be sent.
    NotSent { room: Room, text: String },
    /// The account's groups, with their channels and members.
    Groups(Vec<Group>),
    /// Something new in a room that is not shown.
    Unread(Room),
    /// The avatar each account has chosen, by account: friends' and the
    /// account's own. Those without one are left out.
    Avatars(BTreeMap<u64, u32>),
    /// The server took this avatar as the account's.
    AvatarSet(u32),
    /// Where the texts are that say what friends do in a game.
    StatusTexts(rich_presence::File),
    /// The server refused something the user asked: what to tell them.
    Refused(String),
    /// The friend request to `target` went out, or was refused: with the
    /// server's code when it gave one.
    Invited { target: String, refused: Option<Option<u32>> },
    /// The friends of a friend, as `(account, BattleTag)`, or that the
    /// server would not say.
    FriendsOf { account: u64, friends: Option<Vec<(u64, String)>> },
    /// What "Add a Friend" suggests: friends of friends, and players
    /// recently played with. `None` for a list the server would not give.
    Suggestions { friends_of: Option<Vec<Suggested>>, recent: Option<Vec<Suggested>> },
    /// The players the account blocked, as `(account, BattleTag)`, or that
    /// the server would not say.
    BlockList(Option<Vec<(u64, String)>>),
    /// A player was taken off the block list, or the server refused.
    Unblocked { battle_tag: String, done: bool },
    /// A player was blocked (and taken off the friends list), or the
    /// server refused.
    Blocked { account: u64, done: bool },
    /// The friend requests the account sent that are not answered yet.
    SentRequests(Vec<SentRequest>),
    /// The report went to the publisher, or did not.
    Reported(bool),
    /// A group was made, or joined by a link: its id, or why not.
    GroupMade(Result<u64, String>),
    /// What a group's invite link is, or that it could not be had.
    InviteLink { group: u64, link: Option<chat::InviteLink> },
    /// Who a group invited and who has not answered yet.
    GroupPending { group: u64, accounts: Vec<u64> },
    /// Invitations to a group were sent: how many.
    GroupInvited(usize),
    /// The invitations to groups waiting for the account's answer, as
    /// they are now.
    GroupInvitations(Vec<chat::GroupInvitation>),
    /// A channel was made: the group and its id, or nothing if not.
    ChannelMade(Option<(u64, u64)>),
    /// Whether a change of a channel, or of the message of the day, was
    /// taken; the groups follow when it was.
    ChannelSaved(Result<(), Option<&'static str>>),
    /// Whether a channel was deleted; if not, maybe the server's reason.
    ChannelDeleted { group: u64, channel: u64, done: Result<(), Option<&'static str>> },
    MessageOfTheDaySaved(bool),
    /// What "Group Settings" lists of a group.
    GroupLists { group: u64, lists: chat::GroupLists },
    /// Members' suggestions waiting in a group, as they are now; empty
    /// where the account may not see them.
    GroupSuggestions { group: u64, suggestions: Vec<chat::Suggestion> },
    /// Whether the suggestions were sent; if not, what to say.
    Suggested(Result<(), String>),
    /// A leader's "Invite" or "Deny" of a suggestion was refused: what to
    /// say.
    SuggestionRefused(String),
    /// Whether a group's name and description were changed; the groups
    /// follow when they were.
    GroupProfileSaved(bool),
    /// Whether a member's role was changed; the groups follow.
    RoleSet(bool),
    /// Whether a group was ended; the groups follow when it was.
    GroupDeleted { group: u64, done: bool },
    /// The account's notification settings of a group, as the server
    /// told them.
    GroupNotifications { group: u64, settings: chat::Notifications },
    /// The account was mentioned in a channel, by `name` (a BattleTag).
    Mentioned { group: u64, channel: u64, name: String, text: String },
    /// A group's message of the day, as the server told it; empty when
    /// there is none.
    GroupMessage { group: u64, text: String },
    /// Whether "Notification Settings" were saved.
    NotificationsSaved { group: u64, settings: chat::Notifications, done: bool },
    /// Whether a change of "Privacy Settings" was taken; the groups follow.
    PrivacySaved(bool),
    /// The report of a group went to the publisher, or did not.
    GroupReported(bool),
    /// Whether another member was made the group's owner; the groups
    /// follow.
    OwnerAssigned { group: u64, done: bool },
    /// Whether the account left a group; the groups follow when it did.
    GroupLeft { group: u64, done: bool },
    /// Whether a member was removed or banned; if not, maybe the server's
    /// reason. The groups follow.
    MemberRemoved(Result<(), Option<&'static str>>),
    /// A moderator removed the account from a group, banning it if
    /// `banned`; the groups follow without it.
    RemovedFromGroup { group: u64, banned: bool },
    /// A chat of several friends was made and they were invited: its id,
    /// or what to say. The groups follow.
    ChatMade(Result<u64, String>),
    /// Friends were invited to a chat of several friends, or not: what to
    /// say. The groups follow.
    ChatInvited(Result<(), String>),
    /// What lets the account sign in to the voice service and join a room's
    /// voice, or what to say.
    VoiceAccess { room: Room, access: Result<(voice::Credentials, voice::Access), String> },
    /// How voice with friends stands, as it is now.
    Calls(BTreeMap<u64, voice::Call>),
    /// Members came or went, or joined or left voice, or muted themselves.
    MembersNow { group: u64, states: Vec<club::MemberNow> },
    /// The connection broke during voice with a friend, which the server
    /// ended with it.
    VoiceLost,
}

/// A friend request the account sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRequest {
    pub id: u64,
    /// The BattleTag or email address it went to.
    pub to: String,
    /// When, in seconds since the Unix epoch.
    pub created: Option<u64>,
    /// What it was sent from, as the official client says it, such as
    /// `desktop app`.
    pub from: Option<String>,
}

/// Someone "Add a Friend" suggests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggested {
    pub account: u64,
    /// With its number, `Name#1234`.
    pub battle_tag: String,
    /// The names of the user's friends who are also theirs.
    pub mutual: Vec<String>,
}

/// Where a token goes, or why there is none. Dropped without an answer while
/// there is no connection.
#[derive(Debug, Clone)]
pub struct TokenReply(Sender<Result<GameToken, String>>);

impl PartialEq for TokenReply {
    /// Every one is for a launch of its own.
    fn eq(&self, _: &TokenReply) -> bool {
        false
    }
}

/// How long one who needs a token waits for the connection, which may be busy.
const TOKEN_WAIT: Duration = Duration::from_secs(15);

/// Asks the open connection for a token for `program`. `None` if none is
/// open: then [`Account`] signs in for one. Waits.
pub fn game_token(link: &Sender<Request>, program: &str) -> Option<Result<GameToken, String>> {
    let (reply, answer) = std::sync::mpsc::channel();
    let program = program.to_owned();
    link.send(Request::GameToken { program, reply: TokenReply(reply) }).ok()?;
    match answer.recv_timeout(TOKEN_WAIT) {
        Ok(answer) => Some(answer),
        Err(RecvTimeoutError::Timeout) => Some(Err("no answer".to_owned())),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

/// What the app asks of the connection.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// A token for a game, or for a page of Battle.net: see [`game_token`].
    GameToken { program: String, reply: TokenReply },
    /// Show friends this status.
    Publish(Presence),
    /// Show friends this avatar as the account's: its number in the
    /// manifest.
    SetAvatar(u32),
    /// The bell was opened.
    Seen,
    /// A notification was taken off the bell.
    Dismiss(Id),
    /// "Clear all" of one kind, or of all if `None`.
    Clear(Option<Kind>),
    /// Puts this on the bell, or brings it up to date: a channel with
    /// messages not read, which only the window knows to tell of.
    Notify(notifications::Notification),
    /// Accept or decline this friend request.
    Answer { invitation: u64, accept: bool },
    /// Accepts or declines an invitation to a group.
    AnswerGroup { invitation: u64, accept: bool },
    /// The earlier messages of a room.
    History(Room),
    /// A group's channel is shown again, its messages already had: its
    /// new ones are asked for again, as only one channel of a group is
    /// subscribed to at a time.
    Watch { group: u64, channel: u64 },
    Send { room: Room, text: String },
    /// The room is open and seen.
    MarkRead(Room),
    /// Whether the user is writing in a room.
    Typing { room: Room, typing: bool },
    /// Something done to a friend, from the menu about them.
    Friend { account: u64, change: FriendChange },
    /// A friend request to a BattleTag or an email address.
    Invite { target: String, real_id: bool },
    /// Who is on a friend's friends list.
    FriendsOf { account: u64 },
    /// What "Add a Friend" suggests.
    Suggestions,
    /// Who the account blocked.
    BlockList,
    /// Blocks a player, from the menu on someone in a group: told back
    /// with `Update::Blocked`, so that the dialog can say it was done.
    Block { account: u64 },
    Unblock { account: u64, battle_tag: String },
    /// The friend requests the account sent.
    SentRequests,
    /// Takes back a friend request the account sent.
    Revoke(u64),
    /// Makes a group owned by the account.
    CreateGroup { name: String, description: String },
    /// Joins a group by its invite link or the code of it.
    JoinGroup(String),
    /// Invites friends to a group.
    InviteMany { group: u64, accounts: Vec<u64> },
    /// Suggests friends, each by account and BattleTag, to a group's
    /// leaders, with a note when there is only one.
    Suggest { group: u64, friends: Vec<(u64, String)>, note: String },
    /// A leader's "Invite" (`accept`) or "Deny" of a suggestion.
    AnswerSuggestion { group: u64, suggestion: u64, accept: bool },
    /// The group's invite link: one still good, or a new one.
    InviteLink(u64),
    /// A new invite link of a group, good for so many uses (`None`: no
    /// limit) and so many seconds (`None`: until it is ended).
    NewInviteLink { group: u64, uses: Option<u32>, lasts: Option<u64> },
    /// Who was invited to a group and has not answered.
    GroupPending(u64),
    /// What "Group Settings" lists: invitations, suggestions, bans, links.
    GroupLists(u64),
    /// Ends an invite link, then lists the group's again.
    RevokeLink { group: u64, ticket: String },
    /// Renames a group or changes its description; `None` leaves it be.
    SaveGroupProfile { group: u64, name: Option<String>, description: Option<String> },
    /// Gives a member the role `to` in place of `from`.
    SetRole { group: u64, account: u64, from: u32, to: u32 },
    /// "Remove from Group".
    Kick { group: u64, account: u64 },
    /// "Ban from Group", with what the one banning wrote.
    Ban { group: u64, account: u64, reason: String },
    /// "Remove Ban" of Members › Ban; the lists follow.
    Unban { group: u64, account: u64 },
    /// Ends a group the account owns.
    DeleteGroup(u64),
    /// Makes a channel in a group; `everyone` or only its leaders see it.
    CreateChannel { group: u64, name: String, description: String, everyone: bool },
    /// Changes a channel's name, description and who sees it.
    /// Changes a channel's settings; only what changed is in `change`.
    UpdateChannel { group: u64, channel: u64, change: club::StreamChange },
    DeleteChannel { group: u64, channel: u64 },
    /// Sets the group's message of the day; empty clears it.
    SetMessageOfTheDay { group: u64, text: String },
    /// Reports a player, and blocks and removes them if `block`.
    Report { account: u64, reason: report::Reason, text: String, block: bool },
    /// Saves the account's notification settings of a group.
    SaveNotifications { group: u64, settings: chat::Notifications },
    /// Changes "Privacy Settings" of a group; `None` leaves one be.
    SetPrivacy { group: u64, game: Option<bool>, whisper: Option<bool> },
    /// Reports a group.
    ReportGroup { group: u64, reason: report::Reason, text: String },
    /// Makes another member the owner of a group the account owns.
    AssignOwner { group: u64, account: u64 },
    /// Leaves a group.
    LeaveGroup(u64),
    /// Makes a chat of several friends with these friends.
    CreateChat { accounts: Vec<u64> },
    /// Invites friends to a chat of several friends.
    AddToChat { group: u64, accounts: Vec<u64> },
    /// "Remove from Chat" of someone invited to a chat who has not joined:
    /// takes the invitation back.
    RevokeChatInvite { group: u64, account: u64 },
    /// Follows calls of friends, or stops: voice chat was switched on or
    /// off.
    Voice(bool),
    /// Asks for what is needed to join a room's voice.
    JoinVoice(Room),
    /// The account is in a room's voice now, or muted itself there.
    InVoice { room: Room, muted: bool },
    LeaveVoice(Room),
    /// "Cancel" while a friend is rung.
    CancelRing(u64),
    /// "Ignore" when a friend rings.
    IgnoreRing(u64),
    Stop,
}

/// What the menu about a friend changes. The server then tells of the
/// change, and the friends list follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendChange {
    Note(String),
    Favorite(bool),
    InviteToGroup(u64),
    UpgradeToRealId,
    Remove,
    /// Blocks them, which also takes them off the friends list.
    Block,
}

/// Set to have the account fields that hold numbers counted on the error
/// output, once: to find the one with the avatar. So are the fields of game
/// accounts, for what friends do in their games: see [`print_rich_presence`].
pub const FIELDS_VARIABLE: &str = "OPENBNET_PRESENCE_FIELDS";
/// Set, every call of the server is told on standard error: which service,
/// which method, how long. Never what it holds.
pub const CALLS_VARIABLE: &str = "OPENBNET_TRACE_CALLS";

/// The service a call is of, by name when openbnet knows it.
fn service_name(service: u32) -> String {
    let known = [
        "bnet.protocol.friends.v2.client.FriendsListener",
        "bnet.protocol.presence.v1.PresenceListener",
        "bnet.protocol.presence.v2.client.PresenceListener",
        "bnet.protocol.whisper.v2.client.WhisperListener",
        "bnet.protocol.club.v1.membership.ClubMembershipListener",
        "bnet.protocol.club.v1.ClubListener",
        "bnet.protocol.notification.v2.client.NotificationListener",
        "bnet.protocol.connection.ConnectionService",
        "bnet.protocol.session.v2.client.SessionListener",
        "bnet.protocol.account.v2.client.AccountListener",
        "bnet.protocol.channel.v2.ChannelListener",
        "bnet.protocol.channel.v2.membership.ChannelMembershipListener",
    ];
    known
        .into_iter()
        .find(|name| openbnet_social::proto::service(name) == service)
        .map_or_else(|| format!("{service:#010x}"), str::to_owned)
}
/// How long after connecting they are counted: by then the server has told
/// the fields of every friend.
const FIELDS_AFTER: Duration = Duration::from_secs(20);
/// How long after connecting what friends do in words is asked for once
/// more, if the server refused it and did not say that the session exists.
const DOING_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// How long to wait before connecting again after the connection failed;
/// it doubles each time up to the last.
const RETRIES: [u64; 4] = [15, 60, 180, 600];

/// A connection that lasted this long was a good one: the next failure is
/// the first again.
const LASTED: Duration = Duration::from_secs(600);

/// Seconds to wait after `failures` failures in a row. `jitter`, 0 to 99,
/// adds up to a quarter, so that not everyone comes back at once after the
/// server was away.
fn retry_after(failures: usize, jitter: u64) -> u64 {
    let wait = RETRIES[failures.min(RETRIES.len() - 1)];
    wait + wait * jitter.min(99) / 400
}

fn jitter() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| u64::from(now.subsec_micros()) % 100)
}

/// How fast requests go out: some at once, as opening a window needs, then
/// steadily. Those over it wait their turn; none is dropped.
struct Pace {
    left: f64,
    at: Instant,
}

impl Pace {
    const AT_ONCE: f64 = 12.0;
    const PER_SECOND: f64 = 3.0;

    fn new(now: Instant) -> Pace {
        Pace { left: Pace::AT_ONCE, at: now }
    }

    /// Whether one may go out now.
    fn is_ready(&mut self, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.at).as_secs_f64();
        self.left = (self.left + passed * Pace::PER_SECOND).min(Pace::AT_ONCE);
        self.at = now;
        self.left >= 1.0
    }

    fn spend(&mut self) {
        self.left -= 1.0;
    }
}

/// Starts the connection. Ends when told to stop, or when the login is no
/// longer taken. `kept` is the bell of an earlier run: what the user did
/// with it, and the conversations on it.
pub fn start(
    account: Account,
    presence: Presence,
    kept: Notifications,
) -> (Sender<Request>, UnboundedReceiver<Update>) {
    let (requests, received) = std::sync::mpsc::channel();
    let (updates, shown) = unbounded();
    let spawned = std::thread::Builder::new()
        .name("openbnet-social".to_owned())
        .spawn(move || run(&account, presence, kept, &received, &updates));
    if spawned.is_err() {
        // Without it, the panel says that friends are not connected.
        eprintln!("openbnet: the friends connection could not start");
    }
    (requests, shown)
}

fn run(
    account: &Account,
    mut presence: Presence,
    mut kept: Notifications,
    requests: &Receiver<Request>,
    updates: &UnboundedSender<Update>,
) {
    let mut failures = 0;
    let mut speaking = Speaking::default();
    loop {
        let ended = match account.login_connection() {
            Ok(mut connection) => {
                let _ = updates.unbounded_send(Update::SignedIn);
                let since = Instant::now();
                let ended =
                    follow(&mut connection, &mut presence, &mut kept, &mut speaking, requests, updates);
                let ended = match connection.goodbye() {
                    Some(session::SIGNED_IN_ELSEWHERE) => Ok(Ended::Replaced),
                    _ => ended,
                };
                // One that ends right after signing in counts as a failure:
                // else it would be tried every few seconds for good.
                if since.elapsed() >= LASTED {
                    failures = 0;
                }
                ended
            }
            Err(error) => Err(error),
        };
        match ended {
            // Switched off meanwhile: nothing was sent.
            Ok(Ended::Stopped) | Err(AccountError::ServicesOff) => return,
            Err(AccountError::SessionExpired) => {
                let _ = updates.unbounded_send(Update::SignedOut);
                return;
            }
            Ok(Ended::Replaced) => {
                let _ = updates.unbounded_send(Update::SignedInElsewhere);
                return;
            }
            Ok(Ended::Dropped) => eprintln!("openbnet: the connection ended; opening another"),
            Err(error) => {
                eprintln!("openbnet: no connection for now: {error}");
                let _ = updates.unbounded_send(Update::Unreachable);
            }
        }
        let wait = retry_after(failures, jitter());
        failures += 1;
        // Waits, but listens: the user may sign out meanwhile.
        for _ in 0..wait {
            match requests.recv_timeout(Duration::from_secs(1)) {
                Ok(Request::Stop) | Err(RecvTimeoutError::Disconnected) => {
                    return;
                }
                Ok(Request::Publish(chosen)) => presence = chosen,
                Ok(Request::Seen) => kept.mark_seen(),
                Ok(Request::Dismiss(id)) => kept.dismiss(id),
                Ok(Request::Clear(kind)) => kept.clear(kind),
                Ok(Request::Voice(on)) => speaking.on = on,
                Ok(Request::InVoice { room: room @ Room::Channel { .. }, muted }) => {
                    speaking.room = Some((room, muted));
                }
                Ok(Request::LeaveVoice(_)) => speaking.room = None,
                Ok(Request::JoinVoice(room)) => {
                    let access = Err(t!("Voice chat is not available right now.").to_owned());
                    let _ = updates.unbounded_send(Update::VoiceAccess { room, access });
                }
                Ok(Request::Notify(notification)) => {
                    kept.apply([notifications::Change::Added(notification)]);
                }
                Ok(_) | Err(_) => {}
            }
        }
    }
}

/// What the connection has to do with voice chat.
#[derive(Default)]
struct Speaking {
    /// Voice chat is switched on.
    on: bool,
    /// The room whose voice the account is in, and whether muted.
    room: Option<(Room, bool)>,
    /// Voice with friends, once the server took it.
    calls: Option<voice::Calls>,
    /// The group is to be told anew that the account is in voice, once it
    /// is subscribed to on this connection.
    untold: bool,
    shown: BTreeMap<u64, voice::Call>,
}

impl Speaking {
    /// Follows calls, if wanted and not yet done; `told` tells why not.
    fn follow(&mut self, connection: &mut LoginConnection, told: bool) {
        if !self.on || self.calls.is_some() {
            return;
        }
        let own = connection.account().unwrap_or(0);
        let games = connection.game_accounts();
        let game = games.iter().find(|(high, _)| *high as u32 == presence::LAUNCHER);
        let Some(&(high, low)) = game else { return };
        match voice::Calls::start(connection, own, EntityId { high, low }) {
            Ok(calls) => self.calls = Some(calls),
            Err(error) if told => eprintln!("openbnet: calls of friends are not followed: {error}"),
            Err(_) => {}
        }
    }

    /// A new connection: the server forgot what was said on the last one.
    fn again(&mut self, updates: &UnboundedSender<Update>) {
        self.calls = None;
        match self.room {
            Some((Room::Channel { .. }, _)) => self.untold = true,
            Some((Room::Whisper(_), _)) => {
                self.room = None;
                let _ = updates.unbounded_send(Update::VoiceLost);
            }
            None => {}
        }
        self.show(updates);
    }

    /// The groups are subscribed to: the one whose voice the account is in
    /// is told so, if this connection has not done it. The server refuses
    /// it earlier (11029, "not subscribed").
    fn groups_open(&mut self, connection: &mut LoginConnection) {
        if !std::mem::take(&mut self.untold) {
            return;
        }
        if let Some((Room::Channel { group, channel }, muted)) = self.room {
            let own = connection.account().unwrap_or(0);
            if let Err(error) = voice::tell(connection, own, group, channel, true, muted) {
                eprintln!("openbnet: the group was not told of the voice: {error}");
            }
        }
    }

    /// Tells the window how calls stand, if that changed.
    fn show(&mut self, updates: &UnboundedSender<Update>) {
        let now = self.calls.as_ref().map(voice::Calls::shown).unwrap_or_default();
        if now != self.shown {
            self.shown = now.clone();
            let _ = updates.unbounded_send(Update::Calls(now));
        }
    }

    /// Does what the window asks about voice.
    fn ask(
        &mut self,
        connection: &mut LoginConnection,
        social: &Social,
        request: Request,
        updates: &UnboundedSender<Update>,
    ) {
        let own = connection.account().unwrap_or(0);
        let done = match request {
            Request::Voice(on) => {
                self.on = on;
                if on {
                    self.follow(connection, true);
                } else if let Some(mut calls) = self.calls.take() {
                    calls.stop(connection);
                }
                Ok(())
            }
            Request::JoinVoice(room @ Room::Channel { group, channel }) => {
                let found = voice::access(connection, own, group, channel);
                give_access(connection, room, found, updates);
                Ok(())
            }
            Request::JoinVoice(room @ Room::Whisper(peer)) => {
                self.follow(connection, true);
                let game = social.presences.launcher_of(peer);
                let joined = match &mut self.calls {
                    Some(calls) => calls.join(connection, peer, game),
                    None => Err(openbnet_social::Error::LoginServer("calls are not followed".to_owned())),
                };
                match joined {
                    Ok(wish) => wish.into_iter().for_each(|wish| carry_out(connection, wish, updates)),
                    Err(error) => give_access(connection, room, Err(error), updates),
                }
                Ok(())
            }
            Request::InVoice { room, muted } => {
                let new = self.room.map(|(room, _)| room) != Some(room);
                self.room = Some((room, muted));
                match (room, &mut self.calls) {
                    (Room::Channel { group, channel }, _) => {
                        voice::tell(connection, own, group, channel, true, muted)
                    }
                    (Room::Whisper(peer), Some(calls)) if new => {
                        let online = social.presences.launcher_of(peer).is_some();
                        let id = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |since| since.as_micros() as u64);
                        calls.joined(connection, peer, muted, online, Instant::now(), id)
                    }
                    (Room::Whisper(peer), Some(calls)) => calls.mute(connection, peer, muted),
                    (Room::Whisper(_), None) => Ok(()),
                }
            }
            Request::LeaveVoice(room) => {
                if self.room.is_some_and(|(now, _)| now == room) {
                    self.room = None;
                }
                match (room, &mut self.calls) {
                    (Room::Channel { group, channel }, _) => {
                        voice::tell(connection, own, group, channel, false, false)
                    }
                    (Room::Whisper(peer), Some(calls)) => {
                        calls.leave(connection, peer, Instant::now())
                    }
                    (Room::Whisper(_), None) => Ok(()),
                }
            }
            Request::CancelRing(peer) => match &mut self.calls {
                Some(calls) => calls.cancel_ring(connection, peer),
                None => Ok(()),
            },
            Request::IgnoreRing(peer) => {
                if let Some(calls) = &mut self.calls {
                    calls.ignore(peer);
                }
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = done {
            eprintln!("openbnet: the others were not told about the voice: {error}");
        }
        self.show(updates);
    }

    /// Takes in a call from the server, if it is about voice with friends.
    fn handle(
        &mut self,
        connection: &mut LoginConnection,
        social: &Social,
        call: &openbnet_social::rpc::ServerCall,
        updates: &UnboundedSender<Update>,
    ) {
        let Some(calls) = &mut self.calls else { return };
        let launcher = |account| social.presences.launcher_of(account);
        let is_friend =
            |account| social.friends.friends.iter().any(|friend| friend.account == account);
        let wishes = calls.handle(connection, call, Instant::now(), &launcher, &is_friend);
        for wish in wishes.into_iter().flatten() {
            carry_out(connection, wish, updates);
        }
        self.show(updates);
    }

    fn tick(&mut self, connection: &mut LoginConnection, updates: &UnboundedSender<Update>) {
        if let Some(calls) = &mut self.calls {
            calls.tick(connection, Instant::now());
            self.show(updates);
        }
    }
}

fn carry_out(connection: &mut LoginConnection, wish: voice::Wish, updates: &UnboundedSender<Update>) {
    match wish {
        voice::Wish::Join { peer, access } => {
            give_access(connection, Room::Whisper(peer), Ok(access), updates);
        }
        voice::Wish::Failed { peer } => {
            let access = Err(t!("Voice chat could not be joined.").to_owned());
            let _ = updates.unbounded_send(Update::VoiceAccess { room: Room::Whisper(peer), access });
        }
    }
}

/// Hands the window the access to a room's voice, with the login to the
/// voice service.
fn give_access(
    connection: &mut LoginConnection,
    room: Room,
    access: Result<voice::Access, openbnet_social::Error>,
    updates: &UnboundedSender<Update>,
) {
    let access = access.and_then(|access| Ok((voice::login(connection)?, access))).map_err(|error| {
        eprintln!("openbnet: no access to the voice: {error}");
        t!("Voice chat could not be joined.").to_owned()
    });
    let _ = updates.unbounded_send(Update::VoiceAccess { room, access });
}

enum Ended {
    Stopped,
    /// The server closed it, or stopped answering.
    Dropped,
    /// The account signed in somewhere else. Coming back would end that one,
    /// so it is left to the user, as in the official client.
    Replaced,
}

fn follow(
    connection: &mut LoginConnection,
    presence: &mut Presence,
    kept: &mut Notifications,
    speaking: &mut Speaking,
    requests: &Receiver<Request>,
    updates: &UnboundedSender<Update>,
) -> Result<Ended, AccountError> {
    // A client with a session counts as signed in: friends see it online,
    // not on the phone. Without one the rest still works.
    let games = connection.game_accounts().to_vec();
    if let Err(error) = session::open_session(connection, &games) {
        eprintln!("openbnet: no session, so friends may not see openbnet online: {error}");
    }
    // The session ended, though not by another sign-in: everything is
    // started anew, as groups and voice belong to the session.
    let mut lost = false;
    let mut social = Social::start(connection, kept.marks().collect::<Vec<_>>())?;
    // The server tells only of unread conversations; those read meanwhile
    // stay until the user takes them off.
    social.notifications.keep(kept);
    *kept = social.notifications.clone();
    let own = connection.account();
    // The account's own fields too, for its avatar.
    if let Some(own) = own
        && let Err(error) = presence::subscribe(connection, &[own])
    {
        eprintln!("openbnet: the account's own status is not followed: {error}");
    }
    let started = Instant::now();
    let mut text_files = TextFiles::new();
    let mut counted = std::env::var_os(FIELDS_VARIABLE).is_none();
    let tracing = std::env::var_os(CALLS_VARIABLE).is_some();
    // Online is what friends see of a client that just signed in.
    if *presence != Presence::Online
        && let Some(own) = own
    {
        publish(connection, own, *presence);
    }
    show(&social, updates);
    // Refused until the server says the session exists; then asked again.
    let mut whispers = subscribe_whispers(connection, updates);
    let mut group_invites = Vec::new();
    if whispers {
        group_invites = load_groups(connection, updates);
        show_group_invites(&mut social, &group_invites);
        *kept = social.notifications.clone();
        show(&social, updates);
    }
    // What friends do in their games, in words: wanted of the session too.
    let mut doing = follow_doing(connection, &mut social, own, false);
    // The launcher says of itself that it is in the app, as the official
    // one does; a game says what its player does by itself.
    let mut in_app = tell_in_app(connection, &games, false);
    speaking.again(updates);
    if whispers {
        speaking.groups_open(connection);
    }
    speaking.follow(connection, false);
    // Both asked once more a while later, should the session have come
    // unseen.
    let mut asked_again = false;
    let diagnosing = std::env::var_os(FIELDS_VARIABLE).is_some();
    let mut own_games = None;
    let mut pace = Pace::new(Instant::now());
    loop {
        // Those over the pace stay queued, in their order.
        while pace.is_ready(Instant::now()) {
            let request = requests.try_recv();
            if request.is_ok() {
                pace.spend();
            }
            match request {
                Ok(Request::Stop) | Err(TryRecvError::Disconnected) => return Ok(Ended::Stopped),
                Err(TryRecvError::Empty) => break,
                Ok(Request::Seen) => {
                    social.notifications.mark_seen();
                    *kept = social.notifications.clone();
                }
                Ok(Request::Dismiss(id)) => {
                    social.notifications.dismiss(id);
                    *kept = social.notifications.clone();
                }
                Ok(Request::Clear(kind)) => {
                    social.notifications.clear(kind);
                    *kept = social.notifications.clone();
                }
                Ok(Request::Notify(notification)) => {
                    social.notifications.apply([notifications::Change::Added(notification)]);
                    *kept = social.notifications.clone();
                    show(&social, updates);
                }
                Ok(Request::AnswerGroup { invitation, accept }) => {
                    let own = connection.account().unwrap_or(0);
                    if let Some(found) = group_invites.iter().find(|i| i.id == invitation) {
                        let answered = if accept {
                            club::accept_invitation(connection, own, found)
                        } else {
                            club::decline_invitation(connection, own, found)
                        };
                        if let Err(error) = answered {
                            eprintln!("openbnet: the group invitation was not answered ({error})");
                            let refused = t!("The group invitation could not be answered.").to_owned();
                            let _ = updates.unbounded_send(Update::Refused(refused));
                        }
                    }
                    group_invites.retain(|i| i.id != invitation);
                    send_group_invites(&group_invites, updates);
                    social.notifications.dismiss(Id::GroupInvite(invitation));
                    *kept = social.notifications.clone();
                    if accept {
                        group_invites = load_groups(connection, updates);
                    }
                }
                Ok(Request::Answer { invitation, accept }) => {
                    answer(connection, invitation, accept);
                    social.notifications.dismiss(Id::FriendRequest(invitation));
                    *kept = social.notifications.clone();
                }
                Ok(Request::Publish(chosen)) => {
                    *presence = chosen;
                    if let Some(own) = own {
                        publish(connection, own, chosen);
                    }
                }
                Ok(Request::SetAvatar(avatar)) => {
                    set_avatar(connection, &social, own, avatar, updates);
                }
                Ok(Request::Report { account, reason, text, block }) => {
                    let sent = submit_report(connection, account, reason, &text);
                    if sent
                        && block
                        && change_friend(connection, &mut social, account, &FriendChange::Block, updates)
                    {
                        show(&social, updates);
                    }
                    let _ = updates.unbounded_send(Update::Reported(sent));
                }
                Ok(Request::SentRequests) => {
                    let _ = updates.unbounded_send(sent_requests(connection, &social));
                }
                Ok(Request::Revoke(invitation)) => {
                    match friends::revoke(connection, invitation) {
                        Ok(()) => social.friends.invitations.retain(|i| i.id != invitation),
                        Err(error) => {
                            eprintln!("openbnet: the friend request was not taken back ({error})");
                            let refused = t!("The friend request could not be canceled.").to_owned();
                            let _ = updates.unbounded_send(Update::Refused(refused));
                        }
                    }
                    let _ = updates.unbounded_send(sent_requests(connection, &social));
                }
                Ok(Request::CreateGroup { name, description }) => {
                    let own = connection.account().unwrap_or(0);
                    let made = club::create(connection, own, &name, &description).map_err(|error| {
                        eprintln!("openbnet: the group was not made ({error})");
                        t!("The group could not be created.").to_owned()
                    });
                    if made.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let _ = updates.unbounded_send(Update::GroupMade(made));
                }
                Ok(Request::JoinGroup(text)) => {
                    let own = connection.account().unwrap_or(0);
                    let joined = match club::ticket_of_link(&text) {
                        None => Err(t!("That is not an invite link.").to_owned()),
                        Some(ticket) => club::ticket_club(connection, own, &ticket)
                            .and_then(|found| {
                                club::redeem_ticket(connection, own, &ticket).map(|()| found.id)
                            })
                            .map_err(|error| {
                                eprintln!("openbnet: the group was not joined ({error})");
                                t!("The group could not be joined.").to_owned()
                            }),
                    };
                    if joined.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let _ = updates.unbounded_send(Update::GroupMade(joined));
                }
                Ok(Request::InviteMany { group, accounts }) => {
                    let own = connection.account().unwrap_or(0);
                    let mut sent = 0;
                    for account in accounts {
                        match club::invite(connection, own, group, account) {
                            Ok(()) => sent += 1,
                            Err(error) => eprintln!("openbnet: an invitation was not sent ({error})"),
                        }
                    }
                    let _ = updates.unbounded_send(Update::GroupInvited(sent));
                }
                Ok(Request::InviteLink(group)) => {
                    let link = invite_link(connection, group);
                    let _ = updates.unbounded_send(Update::InviteLink { group, link });
                }
                Ok(Request::NewInviteLink { group, uses, lasts }) => {
                    let own = connection.account().unwrap_or(0);
                    let link = match club::create_ticket(connection, own, group, uses, lasts) {
                        Ok(ticket) => Some(shown_link(&ticket)),
                        Err(error) => {
                            eprintln!("openbnet: no new invite link ({error})");
                            None
                        }
                    };
                    let _ = updates.unbounded_send(Update::InviteLink { group, link });
                }
                Ok(Request::GroupLists(group)) => {
                    let lists = group_lists(connection, group);
                    let _ = updates.unbounded_send(Update::GroupLists { group, lists });
                    send_suggestions(connection, group, true, updates);
                }
                Ok(Request::Suggest { group, friends: chosen, note }) => {
                    let own = connection.account().unwrap_or(0);
                    let mut refused = None;
                    for (account, battle_tag) in &chosen {
                        if let Err(error) = club::suggest(connection, own, group, *account, &note) {
                            eprintln!("openbnet: a suggestion was not sent ({error})");
                            let code = friends::refusal_code(&error);
                            // As the official "Add a Note" says it of one.
                            let words = match code {
                                Some(11003) if chosen.len() == 1 => t!("{name} is already a member of this group.", name = short_name(battle_tag)),
                                _ => refusal_words(&error)
                                    .unwrap_or(t!("The suggestion could not be sent."))
                                    .to_owned(),
                            };
                            refused.get_or_insert(words);
                        }
                    }
                    let _ = updates.unbounded_send(Update::Suggested(refused.map_or(Ok(()), Err)));
                }
                Ok(Request::AnswerSuggestion { group, suggestion, accept }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = if accept {
                        club::accept_suggestion(connection, own, group, suggestion)
                    } else {
                        club::decline_suggestion(connection, own, group, suggestion)
                    };
                    if let Err(error) = &done {
                        eprintln!("openbnet: the suggestion was not answered ({error})");
                        let words = refusal_words(error)
                            .unwrap_or(t!("The suggestion could not be answered."))
                            .to_owned();
                        let _ = updates.unbounded_send(Update::SuggestionRefused(words));
                    }
                    // An invitation taken up joins Pending.
                    let lists = group_lists(connection, group);
                    let _ = updates.unbounded_send(Update::GroupLists { group, lists });
                    send_suggestions(connection, group, true, updates);
                }
                Ok(Request::RevokeLink { group, ticket }) => {
                    let own = connection.account().unwrap_or(0);
                    if let Err(error) = club::destroy_ticket(connection, own, group, &ticket) {
                        eprintln!("openbnet: the invite link was not ended ({error})");
                        let refused = t!("The invite link could not be removed.").to_owned();
                        let _ = updates.unbounded_send(Update::Refused(refused));
                    }
                    let lists = group_lists(connection, group);
                    let _ = updates.unbounded_send(Update::GroupLists { group, lists });
                }
                Ok(Request::SaveGroupProfile { group, name, description }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::update_profile(
                        connection,
                        own,
                        group,
                        name.as_deref(),
                        description.as_deref(),
                    );
                    if let Err(error) = &done {
                        eprintln!("openbnet: the group was not changed ({error})");
                    }
                    if done.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let _ = updates.unbounded_send(Update::GroupProfileSaved(done.is_ok()));
                }
                Ok(Request::SaveNotifications { group, settings }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::update_settings(connection, own, group, &club_settings(&settings));
                    if let Err(error) = &done {
                        eprintln!("openbnet: the notification settings were not saved ({error})");
                    }
                    let done = done.is_ok();
                    let _ = updates.unbounded_send(Update::NotificationsSaved { group, settings, done });
                }
                Ok(Request::SetPrivacy { group, game, whisper }) => {
                    let own = connection.account().unwrap_or(0);
                    let presence = game.map(|on| if on { club::PRESENCE_RICH } else { club::PRESENCE_NONE });
                    let whisper =
                        whisper.map(|on| if on { club::WHISPER_OPEN } else { club::WHISPER_RESTRICTED });
                    let done = club::set_privacy(connection, own, group, presence, whisper);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the privacy settings were not saved ({error})");
                    }
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::PrivacySaved(done.is_ok()));
                }
                Ok(Request::ReportGroup { group, reason, text }) => {
                    let sent = submit_group_report(connection, group, reason, &text);
                    let _ = updates.unbounded_send(Update::GroupReported(sent));
                }
                Ok(Request::AssignOwner { group, account }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::assign_role(connection, own, group, account, club::role::OWNER);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the owner was not changed ({error})");
                    }
                    group_invites = load_groups(connection, updates);
                    let done = done.is_ok();
                    let _ = updates.unbounded_send(Update::OwnerAssigned { group, done });
                }
                Ok(Request::LeaveGroup(group)) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::leave(connection, own, group);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the group was not left ({error})");
                    }
                    if done.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let done = done.is_ok();
                    let _ = updates.unbounded_send(Update::GroupLeft { group, done });
                }
                Ok(Request::CreateChat { accounts }) => {
                    let made = create_chat(connection, &accounts).map_err(|error| {
                        eprintln!("openbnet: the chat was not made ({error})");
                        chat_refusal(&error)
                    });
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::ChatMade(made));
                }
                Ok(Request::AddToChat { group, accounts }) => {
                    let own = connection.account().unwrap_or(0);
                    let mut done = Ok(());
                    for account in accounts {
                        if let Err(error) = club::invite(connection, own, group, account) {
                            eprintln!("openbnet: a chat invitation was not sent ({error})");
                            done = Err(chat_refusal(&error));
                        }
                    }
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::ChatInvited(done));
                }
                Ok(Request::RevokeChatInvite { group, account }) => {
                    let own = connection.account().unwrap_or(0);
                    let sent = club::invitations(connection, own, group).unwrap_or_default();
                    let done = match sent.iter().find(|sent| sent.invitee == account) {
                        Some(found) => club::revoke_invitation(connection, own, group, found.id),
                        None => Ok(()),
                    };
                    if let Err(error) = &done {
                        eprintln!("openbnet: the chat invitation was not taken back ({error})");
                    }
                    let done = done.map_err(|error| refusal_words(&error));
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::MemberRemoved(done));
                }
                Ok(Request::SetRole { group, account, from, to }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = set_role(connection, own, group, account, from, to);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the role was not changed ({error})");
                    }
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::RoleSet(done.is_ok()));
                }
                Ok(Request::Kick { group, account }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::kick(connection, own, group, account);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the member was not removed ({error})");
                    }
                    let done = done.map_err(|error| refusal_words(&error));
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::MemberRemoved(done));
                }
                Ok(Request::Ban { group, account, reason }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::add_ban(connection, own, group, account, &reason);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the member was not banned ({error})");
                    }
                    let done = done.map_err(|error| refusal_words(&error));
                    group_invites = load_groups(connection, updates);
                    let _ = updates.unbounded_send(Update::MemberRemoved(done));
                }
                Ok(Request::Unban { group, account }) => {
                    let own = connection.account().unwrap_or(0);
                    if let Err(error) = club::remove_ban(connection, own, group, account) {
                        eprintln!("openbnet: the ban was not lifted ({error})");
                        let words = refusal_words(&error).unwrap_or(t!("The ban could not be removed."));
                        let _ = updates.unbounded_send(Update::Refused(words.to_owned()));
                    }
                    let lists = group_lists(connection, group);
                    let _ = updates.unbounded_send(Update::GroupLists { group, lists });
                }
                Ok(Request::DeleteGroup(group)) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::destroy(connection, own, group);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the group was not deleted ({error})");
                    }
                    if done.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let done = done.is_ok();
                    let _ = updates.unbounded_send(Update::GroupDeleted { group, done });
                }
                Ok(Request::GroupPending(group)) => {
                    let own = connection.account().unwrap_or(0);
                    let accounts = club::invitations(connection, own, group)
                        .map(|found| found.into_iter().map(|i| i.invitee).collect())
                        .unwrap_or_default();
                    let _ = updates.unbounded_send(Update::GroupPending { group, accounts });
                }
                Ok(Request::CreateChannel { group, name, description, everyone }) => {
                    let own = connection.account().unwrap_or(0);
                    let made = club::create_stream(connection, own, group, &name, &description, everyone);
                    let made = match made {
                        Ok(channel) => {
                            group_invites = load_groups(connection, updates);
                            Some((group, channel))
                        }
                        Err(error) => {
                            eprintln!("openbnet: the channel was not made ({error})");
                            None
                        }
                    };
                    let _ = updates.unbounded_send(Update::ChannelMade(made));
                }
                Ok(Request::UpdateChannel { group, channel, change }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::update_stream(connection, own, group, channel, &change);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the channel was not changed ({error})");
                    }
                    if done.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let done = done.map_err(|error| refusal_words(&error));
                    let _ = updates.unbounded_send(Update::ChannelSaved(done));
                }
                Ok(Request::DeleteChannel { group, channel }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::destroy_stream(connection, own, group, channel);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the channel was not deleted ({error})");
                    }
                    if done.is_ok() {
                        group_invites = load_groups(connection, updates);
                    }
                    let done = done.map_err(|error| refusal_words(&error));
                    let _ = updates.unbounded_send(Update::ChannelDeleted { group, channel, done });
                }
                Ok(Request::SetMessageOfTheDay { group, text }) => {
                    let own = connection.account().unwrap_or(0);
                    let done = club::set_message_of_the_day(connection, own, group, &text);
                    if let Err(error) = &done {
                        eprintln!("openbnet: the message of the day was not set ({error})");
                    }
                    if done.is_ok() {
                        group_invites = load_groups(connection, updates);
                        let _ = updates.unbounded_send(Update::GroupMessage { group, text });
                    }
                    let _ = updates.unbounded_send(Update::MessageOfTheDaySaved(done.is_ok()));
                }
                Ok(Request::GameToken { program, reply }) => match connection.game_token(&program) {
                    Ok(token) => {
                        let _ = reply.0.send(Ok(token));
                    }
                    Err(error) => {
                        eprintln!("openbnet: no login for {program} from the open connection: {error}");
                        if connection.is_open() {
                            let _ = reply.0.send(Err(error.to_string()));
                        }
                    }
                },
                Ok(Request::Suggestions) => {
                    let update = suggestions(connection, &social.friends.friends);
                    let _ = updates.unbounded_send(update);
                }
                Ok(Request::Friend { account, change }) => {
                    if change_friend(connection, &mut social, account, &change, updates) {
                        show(&social, updates);
                    }
                }
                Ok(Request::Block { account }) => {
                    let done = block(connection, account);
                    match &done {
                        Ok(()) => {
                            // Off the friends list too, as "Block Player" says.
                            social.friends.friends.retain(|friend| friend.account != account);
                            let _ = presence::unsubscribe(connection, &[account]);
                            show(&social, updates);
                        }
                        Err(error) => eprintln!("openbnet: the player was not blocked ({error})"),
                    }
                    let _ = updates.unbounded_send(Update::Blocked { account, done: done.is_ok() });
                }
                Ok(
                    request @ (Request::Voice(_)
                    | Request::JoinVoice(_)
                    | Request::InVoice { .. }
                    | Request::LeaveVoice(_)
                    | Request::CancelRing(_)
                    | Request::IgnoreRing(_)),
                ) => speaking.ask(connection, &social, request, updates),
                Ok(request) => ask(connection, request, updates),
            }
        }
        if (!doing || !in_app) && !asked_again && started.elapsed() >= DOING_AGAIN_AFTER {
            asked_again = true;
            doing = doing || follow_doing(connection, &mut social, own, true);
            in_app = in_app || tell_in_app(connection, &games, true);
            speaking.follow(connection, true);
        }
        speaking.tick(connection, updates);
        if !counted && started.elapsed() >= FIELDS_AFTER {
            counted = true;
            let followed = if doing { "followed" } else { "not followed" };
            eprintln!("openbnet: what friends do in their games, in words, is {followed}");
            let told = if in_app { "told" } else { "not told" };
            eprintln!("openbnet: that the account's own launcher is in the app was {told}");
            print_rich_presence(connection, &social.presences, &text_files, own);
            print_field_counts(&social.presences);
        }
        // Short, so that a status chosen meanwhile goes out at once.
        match connection.next_call_within(Duration::from_millis(200))? {
            Some(call) if let Some(status) = session::session_ended(&call) => {
                eprintln!("openbnet: the session ended with status {status}");
                if status == session::SIGNED_IN_ELSEWHERE {
                    return Ok(Ended::Replaced);
                }
                lost = true;
            }
            Some(call)
                if (!whispers || !doing || !in_app) && whisper::is_session_created(&call) =>
            {
                speaking.follow(connection, false);
                if !whispers {
                    whispers = subscribe_whispers(connection, updates);
                    if whispers {
                        group_invites = load_groups(connection, updates);
                        speaking.groups_open(connection);
                        show_group_invites(&mut social, &group_invites);
                        *kept = social.notifications.clone();
                        show(&social, updates);
                    }
                }
                if !doing {
                    doing = follow_doing(connection, &mut social, own, true);
                }
                if !in_app {
                    in_app = tell_in_app(connection, &games, true);
                }
            }
            Some(call) => {
                if tracing {
                    let name = service_name(call.service);
                    eprintln!("openbnet: call {name} {} ({} bytes)", call.method, call.body.len());
                }
                speaking.handle(connection, &social, &call, updates);
                // To learn how the server marks who is in voice.
                for [joined, active, microphone] in club::voice_marks(&call) {
                    let mark = |mark: Option<u64>| mark.map_or("-".to_owned(), |mark| mark.to_string());
                    eprintln!(
                        "openbnet: a member's voice: joined {}, active {}, microphone {}",
                        mark(joined),
                        mark(active),
                        mark(microphone)
                    );
                }
                // Whispers are for the window, and for the bell too.
                if let Some(event) = whisper::event(&call) {
                    whisper_event(event, updates);
                }
                if let Some(event) = club::event(&call)
                    && club_event(connection, event, &mut group_invites, updates)
                {
                    show_group_invites(&mut social, &group_invites);
                    *kept = social.notifications.clone();
                    show(&social, updates);
                }
                if social.handle(connection, &call, now())? {
                    *kept = social.notifications.clone();
                    show(&social, updates);
                    find_texts(connection, &social.presences, &mut text_files, updates);
                    if diagnosing && let Some(own) = own {
                        let games = own_games_told(&social.presences, own);
                        if own_games.as_ref() != Some(&games) {
                            eprintln!("openbnet: the account's own games now: {games}");
                            own_games = Some(games);
                        }
                    }
                }
            }
            None if !connection.is_open() => return Ok(Ended::Dropped),
            None if std::mem::take(&mut lost) => {
                if may_return() {
                    return Ok(Ended::Dropped);
                }
            }
            None => {}
        }
    }
}

/// Follows what friends do in their games, in words. The server refuses it
/// until it has said that the session exists; `told` then tells why not.
/// Without it a game's name stands in the list, as before.
fn follow_doing(
    connection: &mut LoginConnection,
    social: &mut Social,
    own: Option<u64>,
    told: bool,
) -> bool {
    match social.follow_texts(connection, own) {
        Ok(followed) => followed,
        Err(error) => {
            if told {
                eprintln!("openbnet: what friends do in their games is not followed: {error}");
            }
            false
        }
    }
}

/// Says of the client's own game account, one of `games`, that it is in
/// the launcher. Whether the server took it; `told` tells why not. Without
/// it friends see the account online all the same.
fn tell_in_app(connection: &mut LoginConnection, games: &[(u64, u64)], told: bool) -> bool {
    let own = games.iter().find(|(high, _)| *high as u32 == presence::LAUNCHER);
    let Some(&(high, low)) = own else {
        return false;
    };
    match presence::publish_in_app(connection, EntityId { high, low }) {
        Ok(()) => true,
        Err(error) => {
            if told {
                eprintln!("openbnet: that the launcher is in the app was not told: {error}");
            }
            false
        }
    }
}

/// The games the account's own game accounts are in, and how long what
/// each says it does is: for seeing that a game started here tells friends
/// of itself. Not what it says.
fn own_games_told(presences: &Presences, own: u64) -> String {
    let games = presences.get(own).map(|presence| presence.games).unwrap_or_default();
    if games.is_empty() {
        return "none".to_owned();
    }
    let told = games.iter().map(|game| {
        let name = program_code(game.program);
        match &game.doing {
            Some(text) => {
                let (length, spaces) = (text.chars().count(), text.matches(' ').count());
                format!("{name}, a text of {length} with {spaces} spaces")
            }
            None => format!("{name}, no text"),
        }
    });
    told.collect::<Vec<_>>().join("; ")
}

/// Accepts or declines a friend request. The server then says that it is
/// gone, and if accepted, that there is a friend more.
fn answer(connection: &mut LoginConnection, invitation: u64, accept: bool) {
    let answered = if accept {
        notifications::accept_friend_request(connection, invitation)
    } else {
        notifications::decline_friend_request(connection, invitation)
    };
    if let Err(error) = answered {
        eprintln!("openbnet: the friend request was not answered: {error}");
    }
}

/// Follows the conversations with friends. Whether the server took it.
fn subscribe_whispers(
    connection: &mut LoginConnection,
    updates: &UnboundedSender<Update>,
) -> bool {
    match whisper::subscribe(connection) {
        Ok(conversations) => {
            let shown = conversations
                .into_iter()
                .map(|c| (c.peer, c.battle_tag.clone(), c.unread()))
                .collect();
            let _ = updates.unbounded_send(Update::Conversations(shown));
            true
        }
        Err(_) => false,
    }
}

/// A message as the window shows it; the app gives it its writer's name.
fn line(message: &whisper::Message) -> Line {
    Line {
        author: message.from,
        name: String::new(),
        own: message.own,
        text: message.text.clone(),
        time: message.time / 1_000_000,
        sending: false,
        gifs: crate::giphy::from_embeds(&message.embeds),
    }
}

fn whisper_event(event: whisper::Event, updates: &UnboundedSender<Update>) {
    let update = match event {
        whisper::Event::Message { message, battle_tag } => {
            let room = Room::Whisper(message.peer);
            if let Some(tag) = battle_tag {
                let shown = vec![(message.peer, tag, !message.own)];
                let _ = updates.unbounded_send(Update::Conversations(shown));
            }
            Update::Lines { room, lines: vec![line(&message)], history: false }
        }
        whisper::Event::Updated(message) => {
            let room = Room::Whisper(message.peer);
            Update::Lines { room, lines: vec![line(&message)], history: false }
        }
        whisper::Event::Read { peer, .. } => Update::Read(Room::Whisper(peer)),
        whisper::Event::Cleared { .. } | whisper::Event::Typing { .. } => return,
    };
    let _ = updates.unbounded_send(update);
}

/// Does what the chat window asks.
/// Friends of the user's friends who are not theirs yet, from each friend's
/// list as the official client gathers them, and the players the user
/// recently played with.
fn suggestions(connection: &mut LoginConnection, mine: &[friends::Friend]) -> Update {
    let own = connection.account().unwrap_or(0);
    let known = |account: u64| account == own || mine.iter().any(|f| f.account == account);
    let mut found: BTreeMap<u64, Suggested> = BTreeMap::new();
    let mut read_any = mine.is_empty();
    for friend in mine {
        let theirs = match friends::view_friends(connection, friend.account) {
            Ok(theirs) => theirs,
            Err(error) => {
                eprintln!("openbnet: a friend's friends could not be read ({error})");
                continue;
            }
        };
        read_any = true;
        let name = friend.battle_tag.split('#').next().unwrap_or_default().to_owned();
        for them in theirs.into_iter().filter(|them| !known(them.account)) {
            let entry = found.entry(them.account).or_insert_with(|| Suggested {
                account: them.account,
                battle_tag: them.battle_tag.clone(),
                mutual: Vec::new(),
            });
            entry.mutual.push(name.clone());
        }
    }
    let recent = match recent_players::recent_players(connection) {
        Ok(players) => Some(
            players
                .into_iter()
                .filter(|player| !known(player.account))
                .filter_map(|player| {
                    // Named by the game, or else by a friend's list.
                    let tag = player.battle_tag.or_else(|| {
                        found.get(&player.account).map(|them| them.battle_tag.clone())
                    })?;
                    let mutual = found
                        .get(&player.account)
                        .map(|them| them.mutual.clone())
                        .unwrap_or_default();
                    Some(Suggested { account: player.account, battle_tag: tag, mutual })
                })
                .collect(),
        ),
        Err(error) => {
            eprintln!("openbnet: the players recently played with could not be read ({error})");
            None
        }
    };
    let mut friends_of: Vec<Suggested> = found.into_values().collect();
    // By name, as the official client lists them.
    friends_of.sort_by_key(|them| them.battle_tag.to_lowercase());
    Update::Suggestions { friends_of: read_any.then_some(friends_of), recent }
}

/// Set, a report is only told on the error output, and not sent: to try
/// the report dialog without reporting anyone.
pub const REPORT_DRY_RUN: &str = "OPENBNET_REPORT_DRY_RUN";

/// Reports a player; whether it went.
fn submit_report(
    connection: &mut LoginConnection,
    account: u64,
    reason: report::Reason,
    text: &str,
) -> bool {
    if std::env::var_os(REPORT_DRY_RUN).is_some() {
        let size = report::request(account, reason, text).len();
        eprintln!(
            "openbnet: report not sent ({REPORT_DRY_RUN}): player {account}, {}, {} characters \
             written, {size} bytes",
            reason.name(),
            text.trim().chars().count(),
        );
        return true;
    }
    match report::submit(connection, account, reason, text) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("openbnet: the report was not sent ({error})");
            false
        }
    }
}

/// Reports a group; whether it went. [`REPORT_DRY_RUN`] keeps it from
/// being sent, as it does a player's.
fn submit_group_report(
    connection: &mut LoginConnection,
    group: u64,
    reason: report::Reason,
    text: &str,
) -> bool {
    if std::env::var_os(REPORT_DRY_RUN).is_some() {
        let size = report::club_request(group, reason, text).len();
        eprintln!(
            "openbnet: report not sent ({REPORT_DRY_RUN}): group {group}, {}, {} characters \
             written, {size} bytes",
            reason.name(),
            text.trim().chars().count(),
        );
        return true;
    }
    match report::submit_club(connection, group, reason, text) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("openbnet: the report was not sent ({error})");
            false
        }
    }
}

/// The server's notification settings as the dialog has them.
pub fn notifications(settings: &club::Settings) -> chat::Notifications {
    let channels = settings
        .streams
        .iter()
        .filter_map(|&(channel, filter)| {
            let notify = match filter {
                club::filter::MENTION => chat::Notify::Mentions,
                club::filter::ALL => chat::Notify::Nothing,
                _ => return None,
            };
            Some((channel, notify))
        })
        .collect();
    chat::Notifications { enabled: settings.enabled, channels, push: settings.push }
}

/// The dialog's notification settings as the server has them.
pub fn club_settings(settings: &chat::Notifications) -> club::Settings {
    let streams = settings
        .channels
        .iter()
        .map(|(&channel, notify)| {
            let filter = match notify {
                chat::Notify::All => club::filter::NONE,
                chat::Notify::Mentions => club::filter::MENTION,
                chat::Notify::Nothing => club::filter::ALL,
            };
            (channel, filter)
        })
        .collect();
    club::Settings { streams, enabled: settings.enabled, push: settings.push }
}

/// Subscribes to the block list first, which the server may want before a
/// change: once that is done, the account stays subscribed.
fn block_list_subscribed(
    connection: &mut LoginConnection,
) -> Result<Vec<block_list::Blocked>, AccountError> {
    let subscribed = block_list::subscribe(connection);
    if let Err(error) = &subscribed {
        eprintln!("openbnet: the block list was not subscribed to ({error})");
    }
    subscribed
}

/// Blocks a friend and takes them off the friends list. Should the server
/// refuse to block a friend, they are removed first and blocked then.
fn block(connection: &mut LoginConnection, account: u64) -> Result<(), AccountError> {
    let _ = block_list_subscribed(connection);
    match block_list::block(connection, account) {
        Ok(()) => {
            // The server may already have done so.
            if let Err(error) = friends::remove(connection, account) {
                eprintln!("openbnet: the blocked friend was not removed ({error})");
            }
            Ok(())
        }
        Err(first) => {
            eprintln!("openbnet: blocking was refused ({first}); removing the friend first");
            friends::remove(connection, account)?;
            block_list::block(connection, account)
        }
    }
}

/// The friend requests the account sent that are not answered yet, as the
/// server has them now; those known here if it does not say.
fn sent_requests(connection: &mut LoginConnection, social: &Social) -> Update {
    let known = || {
        let sent = social.friends.invitations.iter();
        sent.filter(|i| i.direction == friends::Direction::Sent).cloned().collect()
    };
    let sent: Vec<friends::Invitation> = match friends::sent_invitations(connection) {
        Ok(sent) => sent,
        Err(error) => {
            eprintln!("openbnet: the friend requests sent could not be read ({error})");
            known()
        }
    };
    let from = |program: Option<u32>| {
        let code = presence::program_code(program?);
        Some(match code.as_str() {
            "App" => t!("desktop app").to_owned(),
            "BSAp" => t!("mobile app").to_owned(),
            _ => return None,
        })
    };
    Update::SentRequests(
        sent.into_iter()
            .map(|i| SentRequest {
                id: i.id,
                to: i.name,
                created: i.created,
                from: from(i.program),
            })
            .collect(),
    )
}

fn ask(connection: &mut LoginConnection, request: Request, updates: &UnboundedSender<Update>) {
    let update = match request {
        Request::BlockList => {
            let found = block_list_subscribed(connection)
                .or_else(|_| block_list::blocked(connection));
            if let Err(error) = &found {
                eprintln!("openbnet: the block list could not be read ({error})");
            }
            Update::BlockList(found.ok().map(|found| {
                found.into_iter().map(|them| (them.account, them.battle_tag)).collect()
            }))
        }
        Request::Unblock { account, battle_tag } => {
            let _ = block_list_subscribed(connection);
            let done = block_list::unblock(connection, account);
            if let Err(error) = &done {
                eprintln!("openbnet: the player was not unblocked ({error})");
            }
            Update::Unblocked { battle_tag, done: done.is_ok() }
        }
        Request::History(room @ Room::Whisper(peer)) => {
            let lines = match whisper::history(connection, peer, 0, None) {
                Ok(history) => history.messages.iter().map(line).collect(),
                Err(error) => {
                    eprintln!("openbnet: no chat history: {error}");
                    Vec::new()
                }
            };
            Update::Lines { room, lines, history: true }
        }
        Request::Send { room: room @ Room::Whisper(peer), text } => {
            match whisper::send(connection, peer, &text) {
                Ok(message) => {
                    Update::Lines { room, lines: vec![line(&message)], history: false }
                }
                Err(error) => {
                    eprintln!("openbnet: the message was not sent: {error}");
                    Update::NotSent { room, text }
                }
            }
        }
        Request::MarkRead(Room::Whisper(peer)) => {
            if let Err(error) = whisper::mark_read(connection, peer) {
                eprintln!("openbnet: the chat was not marked read: {error}");
            }
            return;
        }
        Request::Typing { room: Room::Whisper(peer), typing } => {
            let _ = whisper::set_typing(connection, peer, typing);
            return;
        }
        Request::History(room @ Room::Channel { group, channel }) => {
            let own = connection.account().unwrap_or(0);
            let _ = club::subscribe_streams(connection, own, group, &[channel]);
            let lines = match club::history(connection, own, group, channel, None, 50) {
                Ok(history) => history.messages.iter().map(club_line).collect(),
                Err(error) => {
                    eprintln!("openbnet: no channel history: {error}");
                    Vec::new()
                }
            };
            Update::Lines { room, lines, history: true }
        }
        Request::Send { room: room @ Room::Channel { group, channel }, text } => {
            let own = connection.account().unwrap_or(0);
            let mut sent = club::send(connection, own, group, channel, &text);
            // 11029: the channel is not subscribed to, as happens once
            // another channel of the group was opened (a subscription to
            // one replaces the last). Subscribed again, it is sent again.
            if matches!(&sent, Err(error) if friends::refusal_code(error) == Some(NOT_SUBSCRIBED)) {
                let _ = club::subscribe_streams(connection, own, group, &[channel]);
                sent = club::send(connection, own, group, channel, &text);
            }
            match sent {
                Ok(Some(message)) => {
                    Update::Lines { room, lines: vec![club_line(&message)], history: false }
                }
                // Taken, without the server's copy: it comes as a call.
                Ok(None) => return,
                Err(error) => {
                    eprintln!("openbnet: the message was not sent: {error}");
                    Update::NotSent { room, text }
                }
            }
        }
        Request::MarkRead(Room::Channel { group, channel }) => {
            let own = connection.account().unwrap_or(0);
            if let Err(error) = club::mark_read(connection, own, group, &[channel]) {
                eprintln!("openbnet: the channel was not marked read: {error}");
            }
            return;
        }
        Request::Watch { group, channel } => {
            let own = connection.account().unwrap_or(0);
            if let Err(error) = club::subscribe_streams(connection, own, group, &[channel]) {
                eprintln!("openbnet: the channel's new messages were not asked for: {error}");
            }
            return;
        }
        Request::Typing { room: Room::Channel { group, channel }, typing } => {
            let own = connection.account().unwrap_or(0);
            let _ = club::set_typing(connection, own, group, channel, typing);
            return;
        }
        Request::Invite { target, real_id } => {
            let refused = friends::send_invitation(connection, &target, real_id).err();
            if let Some(error) = &refused {
                eprintln!("openbnet: the friend request was refused ({error})");
            }
            Update::Invited { target, refused: refused.map(|e| friends::refusal_code(&e)) }
        }
        Request::FriendsOf { account } => {
            let found = friends::view_friends(connection, account);
            if let Err(error) = &found {
                eprintln!("openbnet: a friend's friends could not be read ({error})");
            }
            let friends = found.ok().map(|found| {
                found.into_iter().map(|friend| (friend.account, friend.battle_tag)).collect()
            });
            Update::FriendsOf { account, friends }
        }
        _ => return,
    };
    let _ = updates.unbounded_send(update);
}

/// Asks the server for a change to a friend. The server tells the other
/// clients of the account of it, but not this one, which changes its list
/// itself once the server agrees. Whether the list changed.
fn change_friend(
    connection: &mut LoginConnection,
    social: &mut Social,
    account: u64,
    change: &FriendChange,
    updates: &UnboundedSender<Update>,
) -> bool {
    let done = match change {
        FriendChange::Note(note) => friends::set_note(connection, account, note),
        FriendChange::Favorite(on) => friends::set_favorite(connection, account, *on),
        FriendChange::InviteToGroup(group) => {
            let own = connection.account().unwrap_or(0);
            club::invite(connection, own, *group, account)
        }
        FriendChange::UpgradeToRealId => friends::upgrade_to_real_id(connection, account),
        FriendChange::Remove => friends::remove(connection, account),
        FriendChange::Block => block(connection, account),
    };
    if let Err(error) = done {
        eprintln!("openbnet: {} ({error})", refusal(change));
        let _ = updates.unbounded_send(Update::Refused(refusal(change)));
        // What was shown at once goes back.
        return matches!(change, FriendChange::Favorite(_));
    }
    let list = &mut social.friends.friends;
    match change {
        FriendChange::Remove | FriendChange::Block => {
            list.retain(|friend| friend.account != account);
            let _ = presence::unsubscribe(connection, &[account]);
            true
        }
        FriendChange::Note(note) => {
            let found = list.iter_mut().find(|friend| friend.account == account);
            if let Some(friend) = found {
                friend.note = (!note.is_empty()).then(|| note.clone());
            }
            true
        }
        FriendChange::Favorite(on) => {
            let found = list.iter_mut().find(|friend| friend.account == account);
            if let Some(friend) = found {
                friend.favorite = *on;
            }
            true
        }
        FriendChange::InviteToGroup(_) | FriendChange::UpgradeToRealId => false,
    }
}

/// What the user is told when the server refuses a change to a friend.
fn refusal(change: &FriendChange) -> String {
    match change {
        FriendChange::Note(_) => t!("The friend note could not be saved."),
        FriendChange::Favorite(_) => t!("The favorites could not be changed."),
        FriendChange::InviteToGroup(_) => t!("The invitation to the group could not be sent."),
        FriendChange::UpgradeToRealId => t!("The Real ID friend request could not be sent."),
        FriendChange::Remove => t!("The friend could not be removed."),
        FriendChange::Block => t!("The player could not be blocked."),
    }
    .to_owned()
}

/// A time of the server in seconds: it gives some in micro- or
/// milliseconds.
fn seconds(time: u64) -> u64 {
    match time {
        time if time > 100_000_000_000_000 => time / 1_000_000,
        time if time > 100_000_000_000 => time / 1_000,
        time => time,
    }
}

fn club_line(message: &club::Message) -> Line {
    Line {
        author: message.author,
        name: message.battle_tag.split('#').next().unwrap_or_default().to_owned(),
        own: message.own,
        text: message.text.clone(),
        time: seconds(message.time),
        sending: false,
        gifs: crate::giphy::from_embeds(&message.embeds),
    }
}

/// How many may join by a new invite link, and for how long, as the
/// official client makes them.
const LINK_USES: u32 = 50;
const LINK_LIFE: u64 = 24 * 3600;

/// A group's invite link: the newest of the account's still good, or a new
/// one.
fn invite_link(connection: &mut LoginConnection, group: u64) -> Option<chat::InviteLink> {
    let own = connection.account().unwrap_or(0);
    let now = crate::app::unix_now();
    let good = |ticket: &club::Ticket| {
        ticket.creator == own
            && ticket.expires.is_none_or(|at| at > now + 60)
            && (ticket.allowed_uses == 0 || ticket.uses < ticket.allowed_uses)
    };
    let kept = club::tickets(connection, own, group)
        .unwrap_or_default()
        .into_iter()
        .filter(good)
        .max_by_key(|ticket| ticket.created.unwrap_or(0));
    let ticket = match kept {
        Some(ticket) => ticket,
        None => {
            match club::create_ticket(connection, own, group, Some(LINK_USES), Some(LINK_LIFE)) {
                Ok(ticket) => ticket,
                Err(error) => {
                    eprintln!("openbnet: no invite link ({error})");
                    return None;
                }
            }
        }
    };
    Some(shown_link(&ticket))
}

/// An invite link as the dialog shows it.
fn shown_link(ticket: &club::Ticket) -> chat::InviteLink {
    chat::InviteLink::Ready {
        url: club::ticket_link(&ticket.id),
        expires: ticket.expires,
        uses_left: (ticket.allowed_uses > 0)
            .then(|| ticket.allowed_uses.saturating_sub(ticket.uses)),
    }
}

/// A BattleTag without its number.
fn short_name(battle_tag: &str) -> String {
    battle_tag.split('#').next().unwrap_or_default().to_owned()
}

/// What "Group Settings" lists of a group; a list the server would not
/// give is empty.
fn group_lists(connection: &mut LoginConnection, group: u64) -> chat::GroupLists {
    let own = connection.account().unwrap_or(0);
    let pending = club::invitations(connection, own, group).unwrap_or_default();
    let banned = club::bans(connection, own, group).unwrap_or_default();
    let mut links = club::tickets(connection, own, group).unwrap_or_default();
    links.sort_by_key(|ticket| std::cmp::Reverse(ticket.created.unwrap_or(0)));
    chat::GroupLists {
        pending: pending.iter().map(|sent| short_name(&sent.invitee_battle_tag)).collect(),
        banned: {
            // The latest first, as the official client sorts them.
            let mut banned = banned;
            banned.sort_by_key(|ban| std::cmp::Reverse(ban.time));
            banned
                .iter()
                .map(|ban| chat::BanRow {
                    account: ban.account,
                    name: short_name(&ban.battle_tag),
                    reason: ban.reason.clone(),
                })
                .collect()
        },
        links: links
            .iter()
            .map(|ticket| chat::LinkRow {
                id: ticket.id.clone(),
                channel: ticket.stream,
                creator: short_name(&ticket.creator_battle_tag),
                url: club::ticket_link(&ticket.id),
                expires: ticket.expires,
                uses: ticket.uses,
                allowed: (ticket.allowed_uses > 0).then_some(ticket.allowed_uses),
            })
            .collect(),
    }
}

/// Tells the window a group's suggestions: read from the server when the
/// account `may` see them, as its leaders do; none otherwise. A list the
/// server would not give is none.
fn send_suggestions(
    connection: &mut LoginConnection,
    group: u64,
    may: bool,
    updates: &UnboundedSender<Update>,
) {
    let own = connection.account().unwrap_or(0);
    let found = if may { club::suggestions(connection, own, group).unwrap_or_default() } else { Vec::new() };
    let suggestions = found
        .into_iter()
        .map(|sent| chat::Suggestion {
            id: sent.id,
            account: sent.invitee,
            battle_tag: sent.invitee_battle_tag,
            by: sent.inviter,
            by_battle_tag: sent.inviter_battle_tag,
            note: sent.note,
        })
        .collect();
    let _ = updates.unbounded_send(Update::GroupSuggestions { group, suggestions });
}

/// Gives a member the role `to` in place of `from`: the new one first,
/// then the old one taken. A member's role of member is thought to stay
/// with the others, so assigning it again may be refused; that is let be.
fn set_role(
    connection: &mut LoginConnection,
    own: u64,
    group: u64,
    account: u64,
    from: u32,
    to: u32,
) -> Result<(), openbnet_social::Error> {
    if from == to {
        return Ok(());
    }
    match club::assign_role(connection, own, group, account, to) {
        Ok(()) => {}
        Err(_) if to == club::role::MEMBER => {}
        Err(error) => return Err(error),
    }
    if from == club::role::MEMBER {
        return Ok(());
    }
    club::unassign_role(connection, own, group, account, from)
}

/// The account's groups, each with its channels and members; the
/// invitations to groups waiting for an answer.
fn load_groups(
    connection: &mut LoginConnection,
    updates: &UnboundedSender<Update>,
) -> Vec<club::Invitation> {
    let own = connection.account().unwrap_or(0);
    let mut membership = match club::subscribe(connection) {
        Ok(membership) => membership,
        Err(error) => {
            eprintln!("openbnet: no groups: {error}");
            send_group_invites(&[], updates);
            return Vec::new();
        }
    };
    accept_chats(connection, &mut membership.invitations);
    send_limits(connection, updates);
    let mut groups = Vec::new();
    // Chats of several friends are clubs too, of the kind `multi-chat`:
    // listed under CHATS. Those of games (communities) are not shown.
    let shown = |found: &club::Club| matches!(found.kind, club::Kind::Group | club::Kind::MultiChat);
    for found in membership.clubs.into_iter().filter(shown) {
        let multichat = found.kind == club::Kind::MultiChat;
        let streams = club::open(connection, own, found.id).unwrap_or_default();
        let mut members = club::members(connection, own, found.id).unwrap_or_default();
        // A chat is named after its members in the order they joined.
        members.sort_by_key(|member| member.join_time);
        // Those invited and not joined yet count with its members, as the
        // official `getMultiChatClubMembers` has them.
        let invited = if multichat {
            let pending = club::invitations(connection, own, found.id).unwrap_or_default();
            pending
                .into_iter()
                .filter(|sent| !members.iter().any(|member| member.account == sent.invitee))
                .map(|sent| chat::Member {
                    account: sent.invitee,
                    name: short_name(&sent.invitee_battle_tag),
                    battle_tag: sent.invitee_battle_tag,
                    online: false,
                    role: club::role::MEMBER,
                    voice: None,
                })
                .collect()
        } else {
            Vec::new()
        };
        groups.push(Group {
            multichat,
            invited,
            id: found.id,
            name: found.name,
            message: Some(found.broadcast).filter(|text| !text.is_empty()),
            description: found.description,
            role: members
                .iter()
                .find(|member| member.account == own)
                .map_or(club::role::MEMBER, |member| member.role),
            privacy: members.iter().find(|member| member.account == own).map_or_else(
                chat::Privacy::default,
                |member| chat::Privacy {
                    // Unset is as the official client starts: both allowed.
                    game: member.presence_level.is_none_or(|level| level == club::PRESENCE_RICH),
                    whisper: member.whisper_level.is_none_or(|level| level == club::WHISPER_OPEN),
                },
            ),
            channels: streams
                .iter()
                .map(|stream| chat::Channel {
                    id: stream.id,
                    name: stream.name.clone(),
                    description: stream.subject.clone(),
                    everyone: stream.everyone,
                    lines: Vec::new(),
                    unread: stream.unread(),
                    loaded: false,
                    voice: stream.voice != club::Voice::None,
                })
                .collect(),
            members: members
                .into_iter()
                .map(|member| chat::Member {
                    account: member.account,
                    name: member.battle_tag.split('#').next().unwrap_or_default().to_owned(),
                    battle_tag: member.battle_tag.clone(),
                    online: member.active,
                    role: member.role,
                    voice: member.voice,
                })
                .collect(),
        });
    }
    // Those who run a group, moderators too ("Manage Pending Invites"), see
    // what members suggest, as the official client reads it when a group is
    // set up.
    let led: Vec<(u64, bool)> = groups.iter().map(|group| (group.id, group.moderates())).collect();
    let _ = updates.unbounded_send(Update::Groups(groups));
    for (group, leads) in led {
        send_suggestions(connection, group, leads, updates);
    }
    send_group_invites(&membership.invitations, updates);
    membership.invitations
}

/// Asks the server for its limits, as the official client does, so that
/// nothing is sent that it would refuse. What it does not say keeps
/// [`chat::Limits`]'s default.
fn send_limits(connection: &mut LoginConnection, updates: &UnboundedSender<Update>) {
    let own = connection.account().unwrap_or(0);
    let mut of = |kind| match club::limits(connection, own, kind) {
        Ok(limits) => limits,
        Err(error) => {
            eprintln!("openbnet: the limits of chats were not told: {error}");
            club::Limits::default()
        }
    };
    let limits = chat::Limits::from_server(&of(club::GROUP), &of(club::MULTI_CHAT));
    let _ = updates.unbounded_send(Update::Limits(limits));
}

/// The server's refusal of a message to a channel not subscribed to.
const NOT_SUBSCRIBED: u32 = 11029;

/// Makes a chat of several friends and invites them; its id. See
/// [`club::create_multichat`] for what is inferred.
fn create_chat(connection: &mut LoginConnection, accounts: &[u64]) -> Result<u64, openbnet_social::Error> {
    let own = connection.account().unwrap_or(0);
    // Made with its one channel: a chat has exactly one.
    let made = club::create_multichat(connection, own)?;
    for &account in accounts {
        club::invite(connection, own, made, account)?;
    }
    Ok(made)
}

/// What to say when a chat of several friends could not be made or
/// joined, as the official client words it.
fn chat_refusal(error: &openbnet_social::Error) -> String {
    match friends::refusal_code(error) {
        // `group.error.join.multichat.tooMany`.
        Some(11017) => t!("You’re in the maximum number of chats. Close one and try again.").to_owned(),
        Some(code) => club::refusal_words(code).map(crate::tr::text).unwrap_or(t!("Something went wrong. Please try again.")).to_owned(),
        None => t!("Something went wrong. Please try again.").to_owned(),
    }
}


/// Accepts the invitations to chats of several friends and takes them out
/// of `invites`, as the official client does by itself ("Received a
/// multi-chat club invitation, automatically accepting it."). The server
/// then tells of the new club.
fn accept_chats(connection: &mut LoginConnection, invites: &mut Vec<club::Invitation>) {
    let own = connection.account().unwrap_or(0);
    invites.retain(|invite| {
        if invite.club.kind != club::Kind::MultiChat {
            return true;
        }
        if let Err(error) = club::accept_invitation(connection, own, invite) {
            eprintln!("openbnet: a chat invitation was not accepted ({error})");
        }
        false
    });
}

/// Tells the window the invitations to groups, for the list at its left.
fn send_group_invites(invites: &[club::Invitation], updates: &UnboundedSender<Update>) {
    let shown = invites
        .iter()
        .map(|invite| chat::GroupInvitation {
            id: invite.id,
            group: invite.club.id,
            name: invite.club.name.clone(),
            description: invite.club.description.clone(),
            members: invite.club.member_count,
            inviter: invite.inviter_battle_tag.clone(),
            leaders: invite.leaders.clone(),
            suggester: invite.suggester_battle_tag.clone(),
        })
        .collect();
    let _ = updates.unbounded_send(Update::GroupInvitations(shown));
}

/// Puts the invitations to groups under the bell, and takes off those
/// answered or gone.
fn show_group_invites(social: &mut Social, invites: &[club::Invitation]) {
    let gone: Vec<Id> = social
        .notifications
        .list()
        .iter()
        .filter_map(|shown| match shown.id {
            Id::GroupInvite(id) if !invites.iter().any(|i| i.id == id) => Some(shown.id),
            _ => None,
        })
        .collect();
    let changes = gone.into_iter().map(notifications::Change::Removed).chain(invites.iter().map(
        |invite| {
            let time = if invite.time == 0 { crate::app::unix_now() } else { seconds(invite.time) };
            notifications::Change::Added(notifications::from_group_invitation(invite, time))
        },
    ));
    social.notifications.apply(changes.collect::<Vec<_>>());
}

/// What a call about groups changes; whether the invitations to groups
/// did.
fn club_event(
    connection: &mut LoginConnection,
    event: club::Event,
    invites: &mut Vec<club::Invitation>,
    updates: &UnboundedSender<Update>,
) -> bool {
    let update = match event {
        club::Event::MessageAdded { club, stream, message }
        | club::Event::MessageUpdated { club, stream, message } => {
            let room = Room::Channel { group: club, channel: stream };
            Update::Lines { room, lines: vec![club_line(&message)], history: false }
        }
        club::Event::Unread { club, stream, .. } => {
            Update::Unread(Room::Channel { group: club, channel: stream })
        }
        club::Event::Read { club, streams } => {
            for (stream, _) in streams {
                let room = Room::Channel { group: club, channel: stream };
                let _ = updates.unbounded_send(Update::Read(room));
            }
            return false;
        }
        club::Event::InvitationAdded(invite) if invite.club.kind == club::Kind::MultiChat => {
            accept_chats(connection, &mut vec![invite]);
            return false;
        }
        club::Event::InvitationAdded(invite) => {
            invites.retain(|i| i.id != invite.id);
            invites.push(invite);
            send_group_invites(invites, updates);
            return true;
        }
        club::Event::InvitationRemoved(id) => {
            invites.retain(|i| i.id != id);
            send_group_invites(invites, updates);
            return true;
        }
        club::Event::Subscribed { club: found, settings, .. } => {
            // The group's list leaves its message of the day out; this has it.
            let group = found.id;
            let _ = updates.unbounded_send(Update::GroupMessage { group, text: found.broadcast });
            let Some(settings) = settings else { return false };
            Update::GroupNotifications { group, settings: notifications(&settings) }
        }
        club::Event::SettingsChanged { club, settings } => {
            Update::GroupNotifications { group: club, settings: notifications(&settings) }
        }
        club::Event::Typing { .. } => return false,
        club::Event::StatesChanged { club, states } => Update::MembersNow { group: club, states },
        club::Event::Mentioned { club, stream, battle_tag, text, .. } => {
            Update::Mentioned { group: club, channel: stream, name: battle_tag, text }
        }
        // Removed by a moderator: told first, then the groups without it.
        club::Event::ClubRemoved { club, reason: reason @ (club::Removal::Kicked | club::Removal::Banned) } => {
            let banned = reason == club::Removal::Banned;
            let _ = updates.unbounded_send(Update::RemovedFromGroup { group: club, banned });
            *invites = load_groups(connection, updates);
            return true;
        }
        // Told only to those who may see suggestions.
        club::Event::SuggestionAdded { club, .. } | club::Event::SuggestionRemoved { club, .. } => {
            send_suggestions(connection, club, true, updates);
            return false;
        }
        club::Event::ClubChanged { club, broadcast, .. } => {
            *invites = load_groups(connection, updates);
            if let Some(text) = broadcast {
                let _ = updates.unbounded_send(Update::GroupMessage { group: club, text });
            }
            return true;
        }
        // Groups, channels or members changed: read them again.
        _ => {
            *invites = load_groups(connection, updates);
            return true;
        }
    };
    let _ = updates.unbounded_send(update);
    false
}

/// When openbnet opened its session again last. The server ends one for other
/// reasons than another sign-in too; should it go on doing so, openbnet does
/// without for a while.
static RECLAIMED: std::sync::Mutex<Vec<Instant>> = std::sync::Mutex::new(Vec::new());
const RECLAIM_WINDOW: Duration = Duration::from_secs(600);
const RECLAIMS: usize = 2;

/// Whether to come back after the session ended, unless that happened too
/// often lately: something else may want it as much.
fn may_return() -> bool {
    let mut reclaimed = RECLAIMED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    reclaimed.retain(|at| at.elapsed() < RECLAIM_WINDOW);
    if reclaimed.len() >= RECLAIMS {
        eprintln!("openbnet: the session ended too often; doing without for now");
        return false;
    }
    reclaimed.push(Instant::now());
    true
}

/// Shows friends `presence`. A refusal leaves the connection as it is; a
/// connection that failed shows at the next read.
fn publish(connection: &mut LoginConnection, own: u64, presence: Presence) {
    if let Err(error) = Social::publish(connection, own, own_status(presence), now()) {
        eprintln!("openbnet: the status was not set: {error}");
    }
}

/// Shows friends `avatar` as the account's, or tells the user it could not.
fn set_avatar(
    connection: &mut LoginConnection,
    social: &Social,
    own: Option<u64>,
    avatar: u32,
    updates: &UnboundedSender<Update>,
) {
    let set = match own {
        Some(own) => social.publish_avatar(connection, own, avatar),
        None => Err(AccountError::LoginServer("the account's number is not known".to_owned())),
    };
    match set {
        Ok(()) => {
            // How it went out, for when friends do not see it: no numbers.
            let kind = social.presences.avatar_kind();
            let how = if kind == Some(presence::UNSIGNED) { "unsigned" } else { "signed" };
            eprintln!("openbnet: the avatar was set, as an {how} number");
            let _ = updates.unbounded_send(Update::AvatarSet(avatar));
        }
        Err(error) => {
            eprintln!("openbnet: the avatar was not set: {error}");
            let refused = t!("The avatar could not be changed.").to_owned();
            let _ = updates.unbounded_send(Update::Refused(refused));
        }
    }
}

fn show(social: &Social, updates: &UnboundedSender<Update>) {
    let friends = social
        .friends
        .friends
        .iter()
        .map(|friend| {
            let seen = social.presences.get(friend.account);
            let (status, activity, game) = shown(seen.as_ref());
            Friend {
                id: friend.account.to_string(),
                battle_tag: friend.battle_tag.clone(),
                status,
                activity,
                game,
                favorite: friend.favorite,
                since: friend.since,
                note: friend.note.clone(),
                real_id: friend.level == openbnet_social::friends::Level::RealId,
                full_name: friend.full_name.clone().filter(|name| !name.trim().is_empty()),
            }
        })
        .collect();
    let notifications = social.notifications.clone();
    let _ = updates.unbounded_send(Update::Shown { friends, notifications });
    let _ = updates.unbounded_send(Update::Avatars(social.presences.avatars()));
}

/// Counts the account fields that hold whole numbers, for finding the
/// avatar's. Only counts: nothing about whose they are, nor their numbers.
fn print_field_counts(presences: &Presences) {
    let range = presence::AVATAR_NUMBERS;
    eprintln!("openbnet: account fields (BN, group 1) that hold whole numbers:");
    for count in presences.field_counts() {
        eprintln!(
            "openbnet:   field {}: {} accounts, {} of them with a number in {}..={}",
            count.field,
            count.accounts,
            count.avatar_like,
            range.start(),
            range.end(),
        );
    }
    let field = presences.avatar_field();
    let how = if presence::key::AVATAR.is_some() { "set" } else { "guessed" };
    match field {
        Some(field) => eprintln!("openbnet: the avatar field: {field} ({how})"),
        None => eprintln!("openbnet: no avatar field: none fits on its own"),
    }
    match presences.avatar_kind() {
        Some(presence::UNSIGNED) => eprintln!("openbnet: avatars are held as unsigned numbers"),
        Some(_) => eprintln!("openbnet: avatars are held as signed numbers"),
        None => eprintln!("openbnet: no avatar seen yet"),
    }
}

/// The files with the texts of rich presences that the server was asked
/// about, by program and stream; `None` where it named none.
type TextFiles = BTreeMap<(u32, u32), Option<ContentHandle>>;

/// Asks the server where the texts of the rich presences in use are, once
/// for each program's file, in the language openbnet is shown in, and tells
/// the app. A refusal leaves that game's name in the list.
fn find_texts(
    connection: &mut LoginConnection,
    presences: &Presences,
    asked: &mut TextFiles,
    updates: &UnboundedSender<Update>,
) {
    for (program, stream) in presences.rich_presence_streams() {
        if asked.contains_key(&(program, stream)) {
            continue;
        }
        let language = resources::language(openbnet_core::locale::current().code);
        let other = language.is_some_and(|language| language != resources::ENGLISH);
        let found = match resources::content_handle(connection, program, stream, language) {
            // A language the program has no texts in: English then.
            Ok(None) | Err(_) if other => {
                resources::content_handle(connection, program, stream, None)
            }
            found => found,
        };
        let name = program_code(program);
        let handle = found.unwrap_or_else(|error| {
            eprintln!("openbnet: where the status texts of {name} are was not told: {error}");
            None
        });
        if let Some(handle) = &handle {
            match rich_presence::File::new(program, stream, handle) {
                Ok(file) => {
                    let _ = updates.unbounded_send(Update::StatusTexts(file));
                }
                Err(why) => eprintln!("openbnet: the status texts of {name} are not used: {why}"),
            }
        }
        asked.insert((program, stream), handle);
    }
}

/// Tells how the fields of game accounts are used, which rich presences are
/// in use and where the server says their texts are, how many game accounts
/// say what they do in words, and what the second presence service has of
/// the account's own: its shape beside a friend's on the official client
/// shows what that client tells and openbnet does not. Nothing about whose
/// they are, nor what the fields hold: of a text only how long it is. The
/// files are the same for everyone.
fn print_rich_presence(
    connection: &mut LoginConnection,
    presences: &Presences,
    files: &TextFiles,
    own: Option<u64>,
) {
    eprintln!("openbnet: fields of game accounts:");
    for ((program, group, field), used) in presences.game_fields() {
        eprintln!(
            "openbnet:   {} {group} {field}: set {} times, kinds {:?}, {} with a space, \
             message fields {:?}",
            program_code(*program),
            used.set,
            used.kinds,
            used.spaced,
            used.inner,
        );
    }
    let playing = presences.playing_shapes();
    eprintln!("openbnet: games of friends, each with the fields it set: {}", playing.len());
    for (number, state) in playing.iter().enumerate() {
        let program = state.program.map_or_else(String::new, program_code);
        eprintln!("openbnet:   game {} is {program}, {} fields", number + 1, state.fields.len());
        state.fields.iter().for_each(|shape| eprintln!("openbnet:     {}", told(shape)));
    }
    eprintln!("openbnet: files with rich presence texts: {}", files.len());
    for ((program, stream), file) in files {
        let name = program_code(*program);
        match file {
            Some(file) => eprintln!(
                "openbnet:   {name} {stream:#x}: region {}, usage {}, hash {}, at {}",
                program_code(file.region),
                program_code(file.usage),
                hex::encode(&file.hash),
                file.url.as_deref().unwrap_or("no address"),
            ),
            None => eprintln!("openbnet:   {name} {stream:#x}: no file"),
        }
    }
    eprintln!("openbnet: rich presences in use:");
    for (key, count) in presences.rich_presences() {
        let name = program_code(key.program);
        eprintln!("openbnet:   {name} {:#x} text {}: {count} game accounts", key.stream, key.id);
    }
    let doing = presences.doing_shapes();
    eprintln!(
        "openbnet: game accounts that say what they do in words: {}, {} of them a game of a \
         friend's that shows; {} friends are in a game",
        doing.len(),
        presences.doing_shown(),
        presences.playing().len(),
    );
    for (program, length, spaces) in doing {
        let name = program_code(program);
        eprintln!("openbnet:   {name}: a text of {length} with {spaces} spaces");
    }
    if let Some(own) = own {
        eprintln!("openbnet: the account's own, from the second presence service:");
        match presence::query_v2_shapes(connection, own, &[]) {
            Ok(states) => {
                for state in &states {
                    let whose = state.program.map_or_else(|| "the account".to_owned(), program_code);
                    eprintln!("openbnet:   of {whose}: {} fields", state.fields.len());
                    state.fields.iter().for_each(|shape| eprintln!("openbnet:     {}", told(shape)));
                }
            }
            Err(error) => eprintln!("openbnet:   refused: {error}"),
        }
    }
}

/// A field's shape in words.
fn told(shape: &FieldShape) -> String {
    let name = program_code(shape.program);
    let mut told = format!("{name} {} {}: kinds {:?}", shape.group, shape.field, shape.kinds);
    if let Some((length, spaces)) = shape.text {
        told += &format!(", a text of {length} with {spaces} spaces");
    }
    if !shape.inner.is_empty() {
        told += &format!(", fields inside {:?}", shape.inner);
    }
    told
}

/// A friend's status, what they do and the game they do it in, as the list
/// shows them.
fn shown(presence: Option<&FriendPresence>) -> (Status, Option<String>, Option<Game>) {
    let Some(presence) = presence else {
        return (Status::Offline(None), None, None);
    };
    let status = match presence.status {
        Seen::Online => Status::Online,
        Seen::Away(since) => Status::Away(since),
        Seen::Busy => Status::Busy,
        Seen::Offline(seen) => Status::Offline(seen),
    };
    let game = presence.games.first().cloned();
    let name = game.as_ref().map(|game| game_name(game.program));
    let activity = name.or_else(|| presence.mobile.then(|| t!("Mobile").to_owned()));
    (status, activity, game)
}

/// The name of the game with this program code, such as `WoW`.
fn game_name(program: u32) -> String {
    match openbnet_account::title_for_title_id(program) {
        Some(title) => title.name.to_owned(),
        None => program_code(program),
    }
}

fn own_status(presence: Presence) -> OwnStatus {
    match presence {
        Presence::Online => OwnStatus::Online,
        Presence::Away => OwnStatus::Away,
        Presence::Busy => OwnStatus::Busy,
        Presence::AppearOffline => OwnStatus::AppearOffline,
    }
}

fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openbnet_social::presence::Game;

    #[test]
    fn friends_show_what_they_play_or_that_they_are_on_the_phone() {
        let wow = u32::from_be_bytes(*b"\0WoW");
        let playing = FriendPresence {
            status: Seen::Away(Some(5)),
            games: vec![Game { program: wow, rich_presence: None, doing: None }],
            mobile: false,
        };
        let (status, activity, game) = shown(Some(&playing));
        assert_eq!(game, Some(Game { program: wow, rich_presence: None, doing: None }));
        assert_eq!(status, Status::Away(Some(5)));
        assert_eq!(activity.as_deref(), Some("World of Warcraft"));
        let phone = FriendPresence { status: Seen::Online, games: Vec::new(), mobile: true };
        assert_eq!(shown(Some(&phone)).1.as_deref(), Some("Mobile"));
        assert_eq!(shown(None), (Status::Offline(None), None, None), "nothing told yet");
    }

    #[test]
    fn retries_wait_longer_each_time() {
        let waits: Vec<u64> = (0..6).map(|failures| retry_after(failures, 0)).collect();
        assert_eq!(waits, [15, 60, 180, 600, 600, 600]);
        assert!((0..100).all(|jitter| (600..=750).contains(&retry_after(9, jitter))));
    }

    #[test]
    fn requests_go_out_at_a_steady_pace() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        let mut sent = |at: Duration| {
            let mut count = 0;
            while pace.is_ready(start + at) {
                pace.spend();
                count += 1;
            }
            count
        };
        assert_eq!(sent(Duration::ZERO), 12, "a few at once");
        assert_eq!(sent(Duration::from_millis(100)), 0);
        assert_eq!(sent(Duration::from_millis(2100)), 6, "three a second");
        assert_eq!(sent(Duration::from_secs(600)), 12, "never more saved up");
    }

    #[test]
    fn notification_columns_are_the_server_s_filters() {
        let server = club::Settings {
            streams: vec![(1, club::filter::NONE), (2, club::filter::MENTION), (3, club::filter::ALL)],
            enabled: false,
            push: Some(false),
        };
        let shown = notifications(&server);
        assert!(!shown.enabled);
        assert_eq!(shown.push, Some(false), "a chat's push notifications go along");
        // "All" is the default, kept out.
        assert_eq!(shown.of(1), chat::Notify::All);
        assert_eq!((shown.of(2), shown.of(3)), (chat::Notify::Mentions, chat::Notify::Nothing));
        assert_eq!(club_settings(&shown).streams, [(2, club::filter::MENTION), (3, club::filter::ALL)]);
    }
}

/// The official words for a group request the server refused, if it gave a
/// code the official client has words for.
fn refusal_words(error: &openbnet_social::Error) -> Option<&'static str> {
    friends::refusal_code(error).and_then(club::refusal_words).map(crate::tr::text)
}

#[cfg(test)]
mod game_token_tests {
    use super::*;

    #[test]
    fn a_game_s_login_comes_over_the_open_connection() {
        let (link, requests) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let Ok(Request::GameToken { program, reply }) = requests.recv() else { panic!() };
            assert_eq!(program, "Fen");
            reply.0.send(Ok(GameToken::parse("US-0123456789abcdef").unwrap())).unwrap();
            let Ok(Request::GameToken { reply, .. }) = requests.recv() else { panic!() };
            reply.0.send(Err("refused".to_owned())).unwrap();
            // The third is dropped unanswered, as while reconnecting.
            drop(requests.recv());
        });
        assert!(matches!(game_token(&link, "Fen"), Some(Ok(_))));
        assert_eq!(game_token(&link, "Fen"), Some(Err("refused".to_owned())));
        assert_eq!(game_token(&link, "Fen"), None);
        server.join().unwrap();
        // The thread has ended.
        assert_eq!(game_token(&link, "Fen"), None);
    }
}
