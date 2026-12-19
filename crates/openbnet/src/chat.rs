// SPDX-License-Identifier: GPL-3.0-or-later
//! What the "Chats and Groups" window shows: conversations with friends,
//! groups with their channels, and the messages of each, as the official
//! client has them in a window of its own.

use iced::window;

/// Where messages are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Room {
    /// The conversation with the friend with this account number.
    Whisper(u64),
    /// A channel of a group.
    Channel { group: u64, channel: u64 },
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Who wrote it: their account number and name without the number.
    pub author: u64,
    pub name: String,
    /// Written by the account itself.
    pub own: bool,
    pub text: String,
    /// In seconds since the Unix epoch.
    pub time: u64,
    /// Sent from here, and the server has not taken it yet.
    pub sending: bool,
    /// The GIFs among the previews the server attached.
    pub gifs: Vec<crate::giphy::Gif>,
}

/// A conversation with a friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub peer: u64,
    /// The friend's BattleTag.
    pub battle_tag: String,
    pub lines: Vec<Line>,
    pub unread: bool,
    /// Whether its history was asked for already.
    pub loaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: u64,
    pub name: String,
    pub description: String,
    /// Every member sees it; otherwise only leaders and moderators.
    pub everyone: bool,
    pub lines: Vec<Line>,
    pub unread: bool,
    pub loaded: bool,
    /// It has voice chat.
    pub voice: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub account: u64,
    /// The BattleTag without its number.
    pub name: String,
    /// The whole BattleTag, for a friend request.
    pub battle_tag: String,
    pub online: bool,
    /// Its best role: 1 owner, 2 leader, 3 moderator, 4 member.
    pub role: u32,
    /// The channel whose voice they are in, if any.
    pub voice: Option<openbnet_social::club::InVoice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: u64,
    pub name: String,
    /// The message of the day.
    pub message: Option<String>,
    pub description: String,
    pub channels: Vec<Channel>,
    pub members: Vec<Member>,
    /// The account's own best role in it, as [`Member::role`].
    pub role: u32,
    /// The account's own "Privacy Settings" of it.
    pub privacy: Privacy,
    /// A chat of several friends (the server's kind `multi-chat`), listed
    /// under CHATS: one channel, no roles. Its members are in the order
    /// they joined.
    pub multichat: bool,
    /// Friends invited to a chat of several friends who have not joined
    /// yet: the official client counts and lists them with the members.
    pub invited: Vec<Member>,
}

/// "Privacy Settings - <group>": what members who are not friends may do.
/// Both are allowed until the account says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Privacy {
    /// "See what game I'm playing".
    pub game: bool,
    /// "Whisper Me".
    pub whisper: bool,
}

impl Default for Privacy {
    fn default() -> Privacy {
        Privacy { game: true, whisper: true }
    }
}

/// What a channel notifies of, as the columns of "Notification Settings".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Notify {
    #[default]
    All,
    Mentions,
    Nothing,
}

impl Notify {
    pub const ALL: [Notify; 3] = [Notify::All, Notify::Mentions, Notify::Nothing];

    pub fn name(self) -> &'static str {
        match self {
            Notify::All => t!("All"),
            Notify::Mentions => t!("Mentions"),
            Notify::Nothing => t!("Nothing"),
        }
    }
}

/// The account's notification settings of a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notifications {
    /// "Enable notifications for this group".
    pub enabled: bool,
    /// Channels set to other than [`Notify::All`].
    pub channels: std::collections::BTreeMap<u64, Notify>,
    /// "Mobile Push Notifications", under the bell of a chat of several
    /// friends; `None` until the server says.
    pub push: Option<bool>,
}

impl Default for Notifications {
    fn default() -> Notifications {
        Notifications { enabled: true, channels: std::collections::BTreeMap::new(), push: None }
    }
}

impl Notifications {
    pub fn of(&self, channel: u64) -> Notify {
        self.channels.get(&channel).copied().unwrap_or_default()
    }

    /// These settings with `channel` set to `notify`, as a choice under the
    /// bell of a channel makes them: that channel only, whether or not the
    /// group notifies at all. "All" is kept too, so that the server is told
    /// to undo an earlier choice.
    pub fn with(&self, channel: u64, notify: Notify) -> Notifications {
        let mut changed = self.clone();
        changed.channels.insert(channel, notify);
        changed
    }

    /// Whether the bell of `channel` is struck through: the group notifies
    /// of nothing, or the channel does not.
    pub fn silent(&self, channel: u64) -> bool {
        !self.enabled || self.of(channel) == Notify::Nothing
    }
}

impl Group {
    pub fn online(&self) -> usize {
        self.members.iter().filter(|member| member.online).count()
    }

    pub fn unread(&self) -> bool {
        self.channels.iter().any(|channel| channel.unread)
    }

    /// Whether the account may run it: its owner or a leader.
    pub fn leads(&self) -> bool {
        self.role <= 2
    }

    /// Whether the account may invite, make links and make channels: also
    /// a moderator.
    pub fn moderates(&self) -> bool {
        self.role <= 3
    }

    /// Whether the account may only suggest whom to invite: a member, who
    /// may not invite.
    pub fn suggests(&self) -> bool {
        !self.moderates() && !self.multichat
    }

    /// Everyone of a chat of several friends, as the official
    /// `getMultiChatMembers`: members in the order they joined, then
    /// those invited, the account itself last.
    pub fn chat_members(&self, own: Option<u64>) -> Vec<&Member> {
        let mut all: Vec<&Member> = self.members.iter().chain(&self.invited).collect();
        // Stable: the others keep their order.
        all.sort_by_key(|member| Some(member.account) == own);
        all
    }

    /// The name of a chat of several friends: the one it was given (its
    /// channel's, `getMultiChatNameNoFallback`), or everyone's names, as
    /// in its header (`multiChatNameFull`).
    pub fn chat_name(&self, own: Option<u64>) -> String {
        self.given_name().map_or_else(|| self.member_names(own).join(", "), str::to_owned)
    }

    /// As [`Group::chat_name`], shorter, for the list at the left
    /// (`multiChatNameCompact`): two names and how many more,
    /// "Pat, Lee, +1", once there are three.
    pub fn chat_compact_name(&self, own: Option<u64>) -> String {
        if let Some(name) = self.given_name() {
            return name.to_owned();
        }
        let names = self.member_names(own);
        if names.len() >= 3 {
            format!("{}, {}, +{}", names[0], names[1], names.len() - 2)
        } else {
            names.join(", ")
        }
    }

    /// How many a chat of several friends has, as "3 members" counts them:
    /// the account and those invited too.
    pub fn chat_count(&self) -> usize {
        self.members.len() + self.invited.len()
    }

    fn given_name(&self) -> Option<&str> {
        // A chat's name is its club's own, as seen on one renamed by the
        // official client; its channel is named "default".
        Some(self.name.trim()).filter(|name| !name.is_empty())
    }

    fn member_names(&self, own: Option<u64>) -> Vec<&str> {
        self.chat_members(own).into_iter().map(|member| member.name.as_str()).collect()
    }
}

/// "N members" under a chat of several friends in the list at the left
/// (`group.multichat.chatlist.desc`).
pub fn chat_count_words(count: usize) -> String {
    tn!(count, "1 member", "{count} members")
}

/// The most a chat of several friends holds; the server says
/// (`range_set.members.count.max`), and openbnet does not read it.
/// The most that texts and chats may hold, in characters and people. The
/// server's numbers are bytes, of which a character takes up to four: the
/// official client allows a quarter, and so does this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The name of a chat of several friends.
    pub chat_name: usize,
    /// The people in such a chat, the account counted.
    pub chat_members: usize,
    pub chat_message: usize,
    pub channel_name: usize,
    pub channel_message: usize,
}

impl Default for Limits {
    /// What the server said when last seen.
    fn default() -> Limits {
        Limits {
            chat_name: 50,
            chat_members: 25,
            chat_message: MAX_LENGTH,
            channel_name: 30,
            channel_message: MAX_LENGTH,
        }
    }
}

impl Limits {
    pub fn from_server(
        group: &openbnet_social::club::Limits,
        chat: &openbnet_social::club::Limits,
    ) -> Limits {
        let or = |said: Option<u64>, parts: u64, known: usize| {
            said.and_then(|most| usize::try_from(most / parts).ok())
                .filter(|most| *most > 0)
                .unwrap_or(known)
        };
        let known = Limits::default();
        Limits {
            chat_name: or(chat.name, 4, known.chat_name),
            chat_members: or(chat.members, 1, known.chat_members),
            chat_message: or(chat.message, 4, known.chat_message),
            channel_name: or(group.channel_name, 4, known.channel_name),
            channel_message: or(group.message, 4, known.channel_message),
        }
    }
}

/// The longest name of a group. Official: the name box's own `charLimit`.
pub const GROUP_NAME_LIMIT: usize = 50;
/// The longest description of a group or a channel. Official: `charLimit`.
pub const DESCRIPTION_LIMIT: usize = 500;
/// The longest Message of the Day. Official: `charLimit`.
pub const MOTD_LIMIT: usize = 300;
/// The shortest name of a channel, as the official client has it.
pub const CHANNEL_NAME_MIN: usize = 2;

/// The first `most` characters of `text`.
pub fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// A dialog over the Chats and Groups window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// "Create Group", or its tab "Join Group". The description is
    /// [`crate::app::App::dialog_text`].
    Create { joining: bool, name: String, link: String, busy: bool, error: Option<String> },
    /// "Invite Link" and "Direct Invite".
    Invite {
        group: u64,
        /// The tab "Invite Link" is shown.
        link_tab: bool,
        filter: String,
        chosen: std::collections::BTreeSet<u64>,
        /// Invited already and not answered yet; known once read.
        pending: std::collections::BTreeSet<u64>,
        link: InviteLink,
        /// "Link Options" is open.
        options: bool,
        /// "Expires After", by its place in [`LINK_LIVES`].
        life: usize,
        /// "Number of Uses", by its place in [`LINK_USES`].
        uses: usize,
        /// Which of the two lists is open.
        picking: Option<LinkPick>,
        busy: bool,
    },
    /// "Create Channel". The description is
    /// [`crate::app::App::dialog_text`].
    CreateChannel { group: u64, name: String, everyone: bool, picking: bool, busy: bool },
    /// "Start a Chat": friends to write to. One starts a conversation;
    /// several, a chat of several friends, as the official
    /// `create-whisper` does once multichats are on.
    StartChat { filter: String, chosen: std::collections::BTreeSet<u64>, busy: bool },
    /// "Add People": friends to add to a chat of several friends
    /// (`group`), or, from a conversation's header, to start one with the
    /// friend of the conversation (`with`), as the official
    /// `inviteCreateModal`.
    AddPeople {
        group: Option<u64>,
        with: Option<u64>,
        filter: String,
        chosen: std::collections::BTreeSet<u64>,
        busy: bool,
        error: Option<String>,
    },
    /// "Rename Chat": the name of a chat of several friends, which is its
    /// channel's; "Reset Name" takes it away.
    RenameChat { group: u64, channel: u64, name: String, busy: bool, error: Option<String> },
    /// "Leave Chat": asks first.
    LeaveChat { group: u64, busy: bool },
    /// "Suggest a Member to <group>": a member who may not invite picks
    /// friends to suggest to the leaders.
    Suggest {
        group: u64,
        filter: String,
        chosen: std::collections::BTreeSet<u64>,
        busy: bool,
        /// Why the server refused, shown at the top.
        error: Option<String>,
    },
    /// "Add a Note": what the leaders should know of the one friend
    /// suggested. The note is [`crate::app::App::dialog_text`].
    SuggestNote {
        group: u64,
        account: u64,
        /// Their BattleTag.
        name: String,
        busy: bool,
        error: Option<String>,
    },
    /// "Channel Settings - <name>". The description is
    /// [`crate::app::App::dialog_text`].
    ChannelSettings {
        group: u64,
        channel: u64,
        /// The name it has, for the title.
        was: String,
        name: String,
        everyone: bool,
        picking: bool,
        busy: bool,
        /// Why the server refused the last save, shown at the top.
        error: Option<String>,
    },
    /// An invitation to a group, opened from the list: who sent it, the
    /// group, and Accept, Decline and Report.
    Invitation { invitation: u64 },
    /// Asks before a channel is deleted.
    DeleteChannel {
        group: u64,
        channel: u64,
        name: String,
        busy: bool,
        /// Why the server refused, shown at the top.
        error: Option<String>,
    },
    /// "Message of the Day". The text is [`crate::app::App::dialog_text`].
    MessageOfTheDay { group: u64, busy: bool },
    /// "Group Settings". The description on "Profile" is
    /// [`crate::app::App::dialog_text`].
    GroupSettings(Box<GroupSettings>),
    /// Asks before a group is ended: `typed` must be "DELETE".
    DeleteGroup { group: u64, name: String, typed: String, busy: bool },
    /// "Notification Settings for <group>", as changed and not saved.
    Notifications { group: u64, settings: Notifications, busy: bool },
    /// "Privacy Settings - <group>": each change is saved as it is made;
    /// `saved` once the server took the last.
    Privacy { group: u64, saved: bool },
    /// "Report <group>". What is written is
    /// [`crate::app::App::dialog_text`].
    Report {
        group: u64,
        name: String,
        reason: Option<openbnet_social::report::Reason>,
        /// The list of reasons is open.
        picking: bool,
        sending: bool,
    },
    /// "Leave Group", for the owner: ownership must go to another first.
    LeaveOwner { group: u64 },
    /// "Transfer Ownership": the member chosen to own the group.
    TransferOwner { group: u64, filter: String, chosen: Option<u64>, busy: bool },
    /// "Leave Group": asks first.
    Leave { group: u64, name: String, busy: bool },
    /// "Leave and Delete Group?": the owner is the only member.
    LeaveAndDelete { group: u64, busy: bool },
    /// "Remove Group Member": asks before a member is removed. `name` is
    /// theirs with the real name of a Real ID friend.
    RemoveMember { group: u64, account: u64, name: String, busy: bool, error: Option<String> },
    /// "Ban <name>?": the reason is [`crate::app::App::dialog_text`].
    BanMember { group: u64, account: u64, name: String, busy: bool, error: Option<String> },
    /// "You've been removed" or "You've been banned": told when a
    /// moderator removed the account from the group named, or (`chat`) a
    /// member from a chat of several friends.
    Removed { group: String, banned: bool, chat: bool },
}

/// How much a ban's reason holds. Official: the ban dialog's
/// `BnRichTextarea` `charLimit: 200`.
pub const BAN_REASON_LIMIT: usize = 200;

/// Which person's menu is open in a group: right-clicked in the members
/// at the right (`line` `None`) or on a message (its place in the
/// channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemberMenu {
    pub group: u64,
    pub account: u64,
    pub line: Option<usize>,
}

/// An entry of the menu on a person in a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberEntry {
    /// "Join Voice Chat", on the account itself.
    JoinVoice,
    /// "View Profile", on the account itself.
    ViewProfile,
    StartChat,
    WishList,
    SendFriendRequest,
    InviteToGroup,
    /// One of "Leader", "Moderator", "Member"; checked when it is theirs.
    Role { role: u32, checked: bool },
    Remove,
    /// "Remove from Chat", in a chat of several friends: a member, or
    /// someone invited who has not joined.
    RemoveFromChat,
    Ban,
    Report,
    Block,
    /// "Unblock", in Block's place for someone already blocked; at once,
    /// as the official client.
    Unblock,
}

/// The menu on a person in a group, as the official client builds it
/// (`showGroupContextMenu` of its social script); `None` is a line
/// between entries, never two together, first or last. `line` is whether
/// it was opened on a message rather than in the members.
pub fn member_menu(
    group: &Group,
    target: &Member,
    own: bool,
    friend: bool,
    line: bool,
    blocked: bool,
) -> Vec<Option<MemberEntry>> {
    let mut entries = Vec::new();
    if own {
        // "Join Voice Chat" is not offered on a message.
        if !line {
            entries.push(Some(MemberEntry::JoinVoice));
        }
        entries.push(None);
        entries.push(Some(MemberEntry::ViewProfile));
    } else {
        entries.push(Some(MemberEntry::StartChat));
        if friend {
            entries.push(Some(MemberEntry::WishList));
        } else {
            entries.push(Some(MemberEntry::SendFriendRequest));
        }
        entries.push(None);
        entries.push(Some(MemberEntry::InviteToGroup));
        entries.push(None);
        // A chat of several friends has no roles, nor bans.
        if !group.multichat && target.role != 1 && may_assign(group, target.role) {
            for role in [2, 3, 4] {
                entries.push(Some(MemberEntry::Role { role, checked: target.role == role }));
            }
        }
        entries.push(None);
        // In a chat of several friends anyone may remove anyone. Inferred:
        // the official client asks the server's privileges
        // (`canKickMember`), which openbnet does not read; its strings say
        // "A member removed you from {0}."
        if group.multichat {
            entries.push(Some(MemberEntry::RemoveFromChat));
        } else if may_kick(group, target.role) {
            entries.push(Some(MemberEntry::Remove));
            if may_ban(group, target.role) {
                entries.push(Some(MemberEntry::Ban));
            }
        }
        entries.push(None);
        entries.push(Some(MemberEntry::Report));
        entries.push(Some(if blocked { MemberEntry::Unblock } else { MemberEntry::Block }));
    }
    // The official menu drops the lines that would stand together or at
    // either end.
    let mut kept: Vec<Option<MemberEntry>> = Vec::new();
    for entry in entries {
        if entry.is_none() && kept.last().is_none_or(Option::is_none) {
            continue;
        }
        kept.push(entry);
    }
    if kept.last().is_some_and(Option::is_none) {
        kept.pop();
    }
    kept
}

/// Whether the account may remove a member whose role is `role`.
/// Inferred: the server tells each role's `kickable_roles`, which openbnet
/// does not read; Permissions gives "Remove Members" to leaders and
/// moderators, and the recording shows each removing only those below.
pub fn may_kick(group: &Group, role: u32) -> bool {
    group.moderates() && group.role < role
}

/// Whether the account may ban a member whose role is `role`: Permissions
/// gives "Ban/Un-ban Members" to leaders only (`can_add_ban`), and only
/// those it may remove.
pub fn may_ban(group: &Group, role: u32) -> bool {
    group.leads() && may_kick(group, role)
}

/// What "Delete Group" asks to be typed.
pub const DELETE_WORD: &str = "DELETE";

/// What "Save Changes" of Group Settings › Profile would change: the name,
/// the description, each `None` when it is as it was. An empty name is
/// not taken.
pub fn profile_changes(
    group: &Group,
    name: &str,
    description: &str,
) -> (Option<String>, Option<String>) {
    let name = name.trim();
    let description = description.trim();
    (
        (!name.is_empty() && name != group.name).then(|| name.to_owned()),
        (description != group.description.trim()).then(|| description.to_owned()),
    )
}

/// What "Channel Settings" would change of `channel`: only what differs
/// from what it has. An empty name is not taken.
pub fn channel_change(
    channel: &Channel,
    name: String,
    description: String,
    everyone: bool,
) -> openbnet_social::club::StreamChange {
    openbnet_social::club::StreamChange {
        name: (!name.is_empty() && name != channel.name).then_some(name),
        subject: (description != channel.description.trim()).then_some(description),
        everyone: (everyone != channel.everyone).then_some(everyone),
    }
}

/// Whether the account may change the role of a member whose role is
/// `role`: it leads, and stands above them.
pub fn may_assign(group: &Group, role: u32) -> bool {
    group.leads() && group.role < role
}

/// The open list of "Link Options".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPick {
    Expires,
    Uses,
}

/// "Expires After" of a new invite link, as the official client offers
/// it: how long, in seconds, or never.
pub const LINK_LIVES: [(&str, Option<u64>); 5] = [
    (mark!("10 Minutes"), Some(600)),
    (mark!("30 Minutes"), Some(1800)),
    (mark!("1 Hour"), Some(3600)),
    (mark!("1 Day"), Some(86_400)),
    (mark!("Never"), None),
];
/// What "Expires After" starts at: "1 Day".
pub const LINK_LIFE_DEFAULT: usize = 3;
/// "Number of Uses" of a new invite link, or no limit.
pub const LINK_USES: [(&str, Option<u32>); 5] = [
    (mark!("1 Use"), Some(1)),
    (mark!("10 Uses"), Some(10)),
    (mark!("50 Uses"), Some(50)),
    (mark!("100 Uses"), Some(100)),
    (mark!("Unlimited"), None),
];
/// What "Number of Uses" starts at: "50 Uses".
pub const LINK_USES_DEFAULT: usize = 2;

/// The pages of "Group Settings", down its left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Profile,
    Members,
    Permissions,
    InviteLinks,
}

/// The lists of "Members", down its left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemberList {
    #[default]
    All,
    Pending,
    Suggested,
    Ban,
}

/// "Group Settings" of a group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GroupSettings {
    pub group: u64,
    pub section: Section,
    pub list: MemberList,
    /// "Name" sorted from Z to A.
    pub descending: bool,
    /// The name on "Profile", as typed.
    pub name: String,
    /// The member whose role list is open.
    pub picking_role: Option<u64>,
    /// What the server was asked for and has not answered.
    pub busy: bool,
    /// Read from the server once the dialog opens; `None` until then.
    pub lists: Option<GroupLists>,
}

/// What "Group Settings" reads from the server, not kept with the group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GroupLists {
    /// Invited and not answered: their names.
    pub pending: Vec<String>,
    /// Banned, the latest first, as the official client sorts them.
    pub banned: Vec<BanRow>,
    pub links: Vec<LinkRow>,
}

/// An account banned from a group, as Members › Ban lists it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BanRow {
    pub account: u64,
    /// The BattleTag without its number.
    pub name: String,
    /// What the one who banned them wrote; may be empty.
    pub reason: String,
}

/// An invite link of a group, as "Invite Links" lists it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinkRow {
    /// The code at the end of the link.
    pub id: String,
    /// The channel it opens on, when it names one.
    pub channel: Option<u64>,
    pub creator: String,
    pub url: String,
    /// In seconds since the Unix epoch; `None` for never.
    pub expires: Option<u64>,
    pub uses: u32,
    /// `None` for no limit.
    pub allowed: Option<u32>,
}

/// The group's invite link, as the dialog has it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum InviteLink {
    #[default]
    Loading,
    Ready {
        url: String,
        /// In seconds since the Unix epoch.
        expires: Option<u64>,
        uses_left: Option<u32>,
    },
    Failed,
}

/// The window and all it shows.
#[derive(Debug, Default)]
pub struct Chats {
    /// What the server allows.
    pub limits: Limits,
    /// The rooms whose people were told that the account is typing.
    pub typing: std::collections::BTreeSet<Room>,
    pub window: Option<window::Id>,
    pub maximized: bool,
    /// The list at the left shows names, not only pictures.
    pub expanded: bool,
    pub open: Option<Room>,
    pub conversations: Vec<Conversation>,
    pub groups: Vec<Group>,
    /// What is typed and not sent yet, for each room.
    pub drafts: std::collections::BTreeMap<Room, String>,
    /// Conversations open in windows of their own.
    pub popouts: Vec<Popout>,
    /// The room whose emoji list is open.
    pub emoji: Option<Room>,
    pub picker: Picker,
    pub dialog: Option<Dialog>,
    /// The channel whose menu is open, by its group and itself.
    pub channel_menu: Option<(u64, u64)>,
    /// The group whose menu, under its name, is open.
    pub group_menu: Option<u64>,
    /// The person in a group whose menu is open.
    pub member_menu: Option<MemberMenu>,
    /// The friend dialog or the report open was asked for from the menu
    /// on a person in a group: it shows over this window, not the main
    /// one.
    pub person_dialogs: bool,
    /// The channel whose bell, at the top right, has its notification
    /// choices open, by its group and itself.
    pub bell_menu: Option<(u64, u64)>,
    /// The account's notification settings of each group, as the server
    /// last told them.
    pub notifications: std::collections::BTreeMap<u64, Notifications>,
    /// The members at the right show only pictures; open by default.
    pub members_folded: bool,
    /// The invitations to groups not answered yet, listed under GROUPS.
    pub invitations: Vec<GroupInvitation>,
    /// Members' suggestions waiting in each group the account leads.
    pub suggestions: std::collections::BTreeMap<u64, Vec<Suggestion>>,
    /// The group whose invitation was accepted here: opened once it is
    /// among the groups, as the official client goes to it.
    pub joining: Option<u64>,
    /// The list of GIFs, above the box to write in of its room.
    pub gif: Option<crate::giphy::Picker>,
    /// The GIF chosen for each room, not sent yet.
    pub gif_drafts: std::collections::BTreeMap<Room, crate::giphy::Attached>,
    /// The GIFs under messages that the user hid.
    pub hidden_previews: std::collections::BTreeSet<crate::giphy::Preview>,
    /// What went wrong, shown above a room's box for a while.
    pub chat_error: Option<(Room, String)>,
    /// The GIF shown large over the window.
    pub lightbox: Option<crate::giphy::Gif>,
}

/// An invitation to a group, waiting for the account's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupInvitation {
    pub id: u64,
    pub group: u64,
    pub name: String,
    pub description: String,
    pub members: u32,
    /// Who sent it: their BattleTag; empty when not said.
    pub inviter: String,
    /// The group's leaders' BattleTags.
    pub leaders: Vec<String>,
    /// The member who suggested the account, when a leader took up their
    /// suggestion: their BattleTag; empty otherwise.
    pub suggester: String,
}

/// A member's suggestion that a group invite someone, waiting for a
/// leader's "Invite" or "Deny".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub id: u64,
    /// Who was suggested: their account and BattleTag.
    pub account: u64,
    pub battle_tag: String,
    /// Who suggested them: their account and BattleTag.
    pub by: u64,
    pub by_battle_tag: String,
    /// What they wrote for the leaders; may be empty.
    pub note: String,
}

/// What a group's leaders see above its channels while members'
/// suggestions wait, as the official client words it: the one member who
/// made them, or "Members" when several did.
pub fn suggestions_banner(suggestions: &[Suggestion]) -> Option<String> {
    let first = suggestions.first()?;
    let one = suggestions.iter().all(|it| it.by == first.by && it.by_battle_tag == first.by_battle_tag);
    if !one {
        return Some(t!("Members have recommended invites for your review").to_owned());
    }
    let who = first.by_battle_tag.split('#').next().unwrap_or_default();
    Some(if suggestions.len() == 1 {
        t!("{name} has recommended a group invite for your review", name = who)
    } else {
        t!("{name} has recommended group invites for your review", name = who)
    })
}

/// The most a suggestion's note may hold, as the official "Add a Note"
/// counts it.
pub const NOTE_LIMIT: usize = 100;

/// The emoji list's state, as the official client keeps it between uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picker {
    pub search: String,
    /// How far down the list is scrolled, in pixels.
    pub scrolled: f32,
    /// 0 for none, 1 to 5 from light to dark.
    pub tone: u8,
    /// The skin tones are shown to choose from.
    pub choosing_tone: bool,
    /// The emoji sent last, newest first.
    pub recent: Vec<String>,
}

impl Picker {
    /// Remembers `emoji` as used, first among the recent ones.
    pub fn used(&mut self, emoji: &str) {
        self.recent.retain(|old| old != emoji);
        self.recent.insert(0, emoji.to_owned());
        self.recent.truncate(18);
    }
}

/// A conversation with one friend in a window of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Popout {
    pub window: window::Id,
    pub peer: u64,
    pub maximized: bool,
}

impl Chats {
    /// Whether `room` is on the screen: open in the chat window, or in a
    /// window of its own.
    pub fn shows(&self, room: Room) -> bool {
        let main = self.open == Some(room) && self.window.is_some();
        main || matches!(room, Room::Whisper(peer) if self.popout(peer).is_some())
    }

    pub fn popout(&self, peer: u64) -> Option<&Popout> {
        self.popouts.iter().find(|popout| popout.peer == peer)
    }

    pub fn popout_of(&self, window: window::Id) -> Option<&Popout> {
        self.popouts.iter().find(|popout| popout.window == window)
    }

    pub fn conversation(&self, peer: u64) -> Option<&Conversation> {
        self.conversations.iter().find(|conversation| conversation.peer == peer)
    }

    /// The conversation with `peer`, begun if there was none.
    pub fn conversation_mut(&mut self, peer: u64, battle_tag: &str) -> &mut Conversation {
        let at = match self.conversations.iter().position(|c| c.peer == peer) {
            Some(at) => at,
            None => {
                self.conversations.push(Conversation {
                    peer,
                    battle_tag: battle_tag.to_owned(),
                    lines: Vec::new(),
                    unread: false,
                    loaded: false,
                });
                self.conversations.len() - 1
            }
        };
        &mut self.conversations[at]
    }

    pub fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    fn channel_mut(&mut self, group: u64, channel: u64) -> Option<&mut Channel> {
        let group = self.groups.iter_mut().find(|found| found.id == group)?;
        group.channels.iter_mut().find(|found| found.id == channel)
    }

    /// The messages of `room`.
    pub fn lines(&self, room: Room) -> &[Line] {
        match room {
            Room::Whisper(peer) => self.conversation(peer).map_or(&[], |c| &c.lines),
            Room::Channel { group, channel } => self
                .group(group)
                .and_then(|group| group.channels.iter().find(|found| found.id == channel))
                .map_or(&[], |channel| &channel.lines),
        }
    }

    fn lines_mut(&mut self, room: Room) -> Option<&mut Vec<Line>> {
        match room {
            Room::Whisper(peer) => self
                .conversations
                .iter_mut()
                .find(|conversation| conversation.peer == peer)
                .map(|conversation| &mut conversation.lines),
            Room::Channel { group, channel } => {
                self.channel_mut(group, channel).map(|channel| &mut channel.lines)
            }
        }
    }

    /// Adds a message where it belongs by time. One sent from here that the
    /// server now tells of takes the place of the one waiting.
    pub fn add(&mut self, room: Room, line: Line) {
        let shown = self.shows(room);
        let Some(lines) = self.lines_mut(room) else { return };
        // The same message again, as when the server attaches its previews
        // later: it takes the place of the one shown.
        if let Some(old) = lines.iter_mut().find(|old| {
            !old.sending && old.author == line.author && old.time == line.time && old.text == line.text
        }) {
            *old = line;
            return;
        }
        if line.own
            && let Some(at) =
                lines.iter().position(|old| old.sending && old.own && old.text == line.text)
        {
            lines.remove(at);
        }
        let own = line.own;
        let at = lines.partition_point(|old| old.time <= line.time);
        lines.insert(at, line);
        if !own && !shown {
            self.set_unread(room, true);
        }
    }

    /// Takes in the history of `room`, older messages than those shown.
    pub fn add_history(&mut self, room: Room, history: Vec<Line>) {
        match room {
            Room::Whisper(peer) => {
                if let Some(c) = self.conversations.iter_mut().find(|c| c.peer == peer) {
                    c.loaded = true;
                }
            }
            Room::Channel { group, channel } => {
                if let Some(channel) = self.channel_mut(group, channel) {
                    channel.loaded = true;
                }
            }
        }
        for line in history {
            let known = self
                .lines(room)
                .iter()
                .any(|old| old.time == line.time && old.author == line.author && old.text == line.text);
            if !known {
                self.add(room, Line { sending: false, ..line });
            }
        }
    }

    pub fn set_unread(&mut self, room: Room, unread: bool) {
        match room {
            Room::Whisper(peer) => {
                if let Some(c) = self.conversations.iter_mut().find(|c| c.peer == peer) {
                    c.unread = unread;
                }
            }
            Room::Channel { group, channel } => {
                if let Some(channel) = self.channel_mut(group, channel) {
                    channel.unread = unread;
                }
            }
        }
    }

    /// Whether the history of `room` is still to be asked for.
    pub fn needs_history(&self, room: Room) -> bool {
        match room {
            Room::Whisper(peer) => self.conversation(peer).is_some_and(|c| !c.loaded),
            Room::Channel { group, channel } => self
                .group(group)
                .and_then(|group| group.channels.iter().find(|found| found.id == channel))
                .is_some_and(|channel| !channel.loaded),
        }
    }

    /// Whether anything is unread. The official client shows nothing for
    /// it on the button; the tests ask.
    #[cfg(test)]
    pub fn unread(&self) -> bool {
        self.conversations.iter().any(|c| c.unread) || self.groups.iter().any(Group::unread)
    }

    /// The longest message that may be sent to `room`.
    pub fn longest(&self, room: Room) -> usize {
        match room {
            Room::Whisper(_) => MAX_LENGTH,
            Room::Channel { group, .. } if self.group(group).is_some_and(|g| g.multichat) => {
                self.limits.chat_message
            }
            Room::Channel { .. } => self.limits.channel_message,
        }
    }

    pub fn draft(&self, room: Room) -> &str {
        self.drafts.get(&room).map_or("", String::as_str)
    }

    /// The account and everything shown went away.
    pub fn clear(&mut self) {
        let (window, expanded, limits) = (self.window, self.expanded, self.limits);
        let popouts = std::mem::take(&mut self.popouts);
        *self = Chats { window, expanded, limits, popouts, ..Chats::default() };
    }
}

/// Messages to friends longer than this are cut before they are sent, and
/// others where the server does not say how long they may be.
pub const MAX_LENGTH: usize = 2000;

/// The text to send of what was typed: `None` if there is nothing to send.
pub fn to_send(draft: &str, most: usize) -> Option<String> {
    let text = draft.trim();
    (!text.is_empty()).then(|| cut(text, most))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menus the official client showed on a person in a group, as
    /// the owner, a moderator and a member, on others and on itself.
    #[test]
    fn limits_are_a_quarter_of_the_server_s_bytes() {
        let said = |name, members, channel_name, message| openbnet_social::club::Limits {
            name: Some(name),
            members: Some(members),
            channel_name: Some(channel_name),
            message: Some(message),
        };
        let limits = Limits::from_server(&said(200, 800, 128, 4096), &said(160, 25, 120, 2048));
        assert_eq!((limits.chat_name, limits.chat_members, limits.chat_message), (40, 25, 512));
        assert_eq!((limits.channel_name, limits.channel_message), (32, 1024));
        let silent = openbnet_social::club::Limits::default();
        assert_eq!(Limits::from_server(&silent, &silent), Limits::default());
        assert_eq!(cut("äöü", 2), "äö");
    }

    #[test]
    fn the_menu_on_a_person_follows_both_roles() {
        use MemberEntry::*;
        let group = |role| Group {
            id: 5,
            name: "test".into(),
            message: None,
            description: String::new(),
            channels: Vec::new(),
            members: Vec::new(),
            role,
            privacy: Privacy::default(),
            multichat: false,
            invited: Vec::new(),
        };
        let member = |role| Member {
            account: 1,
            name: "Pat".into(),
            battle_tag: "Pat#1234".into(),
            online: true,
            role,
            voice: None,
        };
        let role = |role, checked| Some(Role { role, checked });
        assert_eq!(
            member_menu(&group(1), &member(4), false, true, false, false),
            vec![
                Some(StartChat),
                Some(WishList),
                None,
                Some(InviteToGroup),
                None,
                role(2, false),
                role(3, false),
                role(4, true),
                None,
                Some(Remove),
                Some(Ban),
                None,
                Some(Report),
                Some(Block),
            ]
        );
        // A moderator removes members, and bans no one.
        assert_eq!(
            member_menu(&group(3), &member(4), false, true, false, false),
            vec![
                Some(StartChat),
                Some(WishList),
                None,
                Some(InviteToGroup),
                None,
                Some(Remove),
                None,
                Some(Report),
                Some(Block),
            ]
        );
        // A member, on the owner; not a friend.
        assert_eq!(
            member_menu(&group(4), &member(1), false, false, false, false),
            vec![
                Some(StartChat),
                Some(SendFriendRequest),
                None,
                Some(InviteToGroup),
                None,
                Some(Report),
                Some(Block),
            ]
        );
        // On itself; on a message, without voice.
        assert_eq!(
            member_menu(&group(1), &member(1), true, false, false, false),
            vec![Some(JoinVoice), None, Some(ViewProfile)]
        );
        assert_eq!(member_menu(&group(1), &member(1), true, false, true, false), vec![Some(ViewProfile)]);
        // No one removes those at or above them.
        assert!(!may_kick(&group(3), 3) && !may_kick(&group(2), 1) && may_kick(&group(2), 3));
        assert!(!may_ban(&group(3), 4) && may_ban(&group(2), 4));
    }

    #[test]
    fn channel_settings_send_only_what_changed() {
        let channel = Channel {
            id: 1,
            name: "General".into(),
            description: String::new(),
            everyone: true,
            lines: Vec::new(),
            unread: false,
            loaded: false,
            voice: true,
        };
        let change = channel_change(&channel, "General".into(), "Plans".into(), true);
        assert_eq!(change.name, None);
        assert_eq!(change.subject.as_deref(), Some("Plans"));
        assert_eq!(change.everyone, None);
        let renamed = channel_change(&channel, "Raids".into(), channel.description.clone(), false);
        assert_eq!(renamed.name.as_deref(), Some("Raids"));
        assert_eq!(renamed.subject, None);
        assert_eq!(renamed.everyone, Some(false));
    }

    fn line(author: u64, text: &str, time: u64, own: bool) -> Line {
        Line { author, name: "Pat".into(), own, text: text.into(), time, sending: false, gifs: Vec::new() }
    }

    fn group(role: u32) -> Group {
        Group {
            id: 5,
            name: "Example".into(),
            message: None,
            description: "About it".into(),
            channels: Vec::new(),
            members: Vec::new(),
            role,
            privacy: Privacy::default(),
            multichat: false,
            invited: Vec::new(),
        }
    }

    #[test]
    fn only_what_was_changed_is_saved() {
        let found = group(1);
        assert_eq!(profile_changes(&found, " Example ", "About it\n"), (None, None));
        assert_eq!(profile_changes(&found, "Renamed", "About it"), (Some("Renamed".into()), None));
        assert_eq!(profile_changes(&found, "", "New"), (None, Some("New".into())));
    }

    #[test]
    fn leaders_assign_the_roles_below_their_own() {
        assert!(may_assign(&group(1), 2));
        assert!(may_assign(&group(2), 3));
        assert!(!may_assign(&group(2), 2), "not another leader");
        assert!(!may_assign(&group(2), 1), "never the owner");
        assert!(!may_assign(&group(3), 4), "moderators assign none");
    }

    #[test]
    fn link_options_start_as_the_official_client_has_them() {
        assert_eq!(LINK_LIVES[LINK_LIFE_DEFAULT], ("1 Day", Some(86_400)));
        assert_eq!(LINK_USES[LINK_USES_DEFAULT], ("50 Uses", Some(50)));
        assert_eq!(LINK_LIVES[4].1, None);
        assert_eq!(LINK_USES[4].1, None);
    }

    #[test]
    fn messages_go_by_time_and_unseen_ones_are_unread() {
        let mut chats = Chats::default();
        chats.conversation_mut(7, "Pat#1");
        chats.add(Room::Whisper(7), line(7, "second", 20, false));
        chats.add(Room::Whisper(7), line(7, "first", 10, false));
        let texts: Vec<&str> =
            chats.lines(Room::Whisper(7)).iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["first", "second"]);
        assert!(chats.unread());
    }

    #[test]
    fn a_sent_message_replaces_the_one_waiting_for_the_server() {
        let mut chats = Chats::default();
        chats.conversation_mut(7, "Pat#1");
        chats.add(Room::Whisper(7), Line { sending: true, ..line(1, "hi", 5, true) });
        chats.add(Room::Whisper(7), line(1, "hi", 6, true));
        let lines = chats.lines(Room::Whisper(7));
        assert_eq!(lines.len(), 1);
        assert!(!lines[0].sending);
        assert!(!chats.unread(), "own messages are not unread");
    }

    #[test]
    fn history_does_not_repeat_what_is_shown() {
        let mut chats = Chats::default();
        chats.conversation_mut(7, "Pat#1");
        chats.add(Room::Whisper(7), line(7, "new", 20, false));
        chats.add_history(Room::Whisper(7), vec![line(7, "old", 10, false), line(7, "new", 20, false)]);
        assert_eq!(chats.lines(Room::Whisper(7)).len(), 2);
        assert!(!chats.needs_history(Room::Whisper(7)));
    }

    #[test]
    fn only_something_is_sent() {
        assert_eq!(to_send("  hi  ", MAX_LENGTH).as_deref(), Some("hi"));
        assert_eq!(to_send(" \n ", MAX_LENGTH), None);
        assert_eq!(to_send(&"x".repeat(5000), MAX_LENGTH).map(|text| text.len()), Some(MAX_LENGTH));
    }

    #[test]
    fn the_suggestions_banner_names_the_one_member_or_says_members() {
        let suggestion = |id, by, tag: &str| Suggestion {
            id,
            account: 50 + id,
            battle_tag: format!("Friend#{id}"),
            by,
            by_battle_tag: tag.to_owned(),
            note: String::new(),
        };
        assert_eq!(suggestions_banner(&[]), None);
        let one = [suggestion(1, 7, "Pat#1234")];
        assert_eq!(
            suggestions_banner(&one).as_deref(),
            Some("Pat has recommended a group invite for your review")
        );
        let two = [suggestion(1, 7, "Pat#1234"), suggestion(2, 7, "Pat#1234")];
        assert_eq!(
            suggestions_banner(&two).as_deref(),
            Some("Pat has recommended group invites for your review")
        );
        let others = [suggestion(1, 7, "Pat#1234"), suggestion(2, 8, "Example#1")];
        assert_eq!(
            suggestions_banner(&others).as_deref(),
            Some("Members have recommended invites for your review")
        );
    }
}
