// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Notifications: what the client tells the user of, and how,
//! as the official client's page of that name (its `toastSettingsWidget`,
//! `SoundNotificationSettings` and `notificationAccordionsLayout`).
//!
//! One source of truth: every toast and sound openbnet raises for the
//! social side asks [`Settings::decide`] first. The menus of single groups
//! and chats (the bell of a channel, a group's "Notification Settings")
//! are not part of this: as in the official client they are the account's
//! settings of that group on the server (`ClubSettings` with a filter per
//! channel), and they decide only whether a group's message is worth
//! telling of at all ([`group_allows_mention`]); how it is told (toast,
//! sound) is then up to these settings.
//!
//! Defaults are those the official page shows after "Reset to Defaults".

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::friends::Friend;

/// Who a friend's coming online, going offline or starting a game is told
/// of. Rows with a checkbox use only [`Who::All`] (on) and [`Who::None`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    All,
    /// Official: `favorites_only`.
    Favorites,
    None,
}

impl Who {
    pub const CHOICES: [Who; 3] = [Who::All, Who::Favorites, Who::None];

    pub fn name(self) -> &'static str {
        match self {
            Who::All => t!("All"),
            Who::Favorites => t!("Favorites"),
            Who::None => t!("None"),
        }
    }

    pub fn on(self) -> bool {
        self != Who::None
    }

    /// Whether it applies to a friend, a favorite or not.
    pub fn allows(self, favorite: bool) -> bool {
        match self {
            Who::All => true,
            Who::Favorites => favorite,
            Who::None => false,
        }
    }

    pub fn of(on: bool) -> Who {
        if on { Who::All } else { Who::None }
    }
}

impl std::fmt::Display for Who {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Where toasts show. Official: `toastPositionComboBox`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Position {
    pub const ALL: [Position; 4] =
        [Position::TopLeft, Position::TopRight, Position::BottomLeft, Position::BottomRight];

    pub fn name(self) -> &'static str {
        match self {
            Position::TopLeft => t!("Top left of screen"),
            Position::TopRight => t!("Top right of screen"),
            Position::BottomLeft => t!("Bottom left of screen"),
            Position::BottomRight => t!("Bottom right of screen"),
        }
    }
}

impl std::fmt::Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The folds under "Notification Categories".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Friends,
    Chats,
    Voice,
    Mention,
}

impl Section {
    pub const ALL: [Section; 4] = [Section::Friends, Section::Chats, Section::Voice, Section::Mention];

    pub fn name(self) -> &'static str {
        match self {
            Section::Friends => t!("Friends"),
            Section::Chats => t!("Chats"),
            Section::Voice => t!("Voice Chat"),
            Section::Mention => "@mention",
        }
    }

    pub fn categories(self) -> impl Iterator<Item = Category> {
        Category::ALL.into_iter().filter(move |category| category.section() == self)
    }
}

/// What a cell of the TOAST or SOUND column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// Nothing: the row has no such column.
    Absent,
    Check,
    /// All, Favorites or None.
    Choice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Toast,
    Sound,
}

/// A row under "Notification Categories". The names in the comments are
/// the official client's notification types (`Notification::Type`) the row
/// stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Category {
    /// `FriendOnline`.
    FriendOnline,
    /// `FriendOffline`.
    FriendOffline,
    /// `FriendEnterGame`.
    FriendStartsGame,
    /// `FriendRequest`.
    FriendRequest,
    /// `ClubInvite`.
    GroupInvite,
    /// `WhisperInitiated`, `MultiChatInitiated`.
    NewChat,
    /// `WhisperIncomingMessage`.
    IncomingMessage,
    /// `WhisperIncomingMessageActive`, `MultiChatIncomingActive`.
    IncomingMessageActive,
    /// `WhisperOutgoingMessage`, `MultiChatOutgoingMessage`.
    OutgoingMessage,
    /// `WhisperUnreadMessage`, `MultiChatUnreadLogin`.
    UnreadOnLogin,
    /// `VoiceJoinLeave`.
    VoiceJoinLeave,
    /// `VoiceJoinLeaveOther`.
    VoiceOtherJoinLeave,
    /// `VoiceMuteToggles`.
    VoiceMuteToggles,
    /// `VoicePushToTalk`.
    VoicePushToTalk,
    /// `VoiceOneToOneCall`.
    WhisperVoice,
    /// `IncomingMention`.
    Mention,
}

impl Category {
    pub const ALL: [Category; 16] = [
        Category::FriendOnline,
        Category::FriendOffline,
        Category::FriendStartsGame,
        Category::FriendRequest,
        Category::GroupInvite,
        Category::NewChat,
        Category::IncomingMessage,
        Category::IncomingMessageActive,
        Category::OutgoingMessage,
        Category::UnreadOnLogin,
        Category::VoiceJoinLeave,
        Category::VoiceOtherJoinLeave,
        Category::VoiceMuteToggles,
        Category::VoicePushToTalk,
        Category::WhisperVoice,
        Category::Mention,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::FriendOnline => t!("Friend comes online"),
            Category::FriendOffline => t!("Friend goes offline"),
            Category::FriendStartsGame => t!("Friend starts game"),
            Category::FriendRequest => t!("Incoming friend request"),
            Category::GroupInvite => t!("Incoming group invite"),
            Category::NewChat => t!("New chat"),
            Category::IncomingMessage => t!("Incoming message"),
            Category::IncomingMessageActive => t!("Incoming message in active window"),
            Category::OutgoingMessage => t!("Outgoing message"),
            Category::UnreadOnLogin => t!("Unread chat message on login"),
            Category::VoiceJoinLeave => t!("Join/leave voice chat"),
            Category::VoiceOtherJoinLeave => t!("Other player joins/leaves voice chat"),
            Category::VoiceMuteToggles => t!("Mute toggles"),
            Category::VoicePushToTalk => t!("Push to talk"),
            Category::WhisperVoice => t!("Incoming whisper voice chat"),
            Category::Mention => t!("Incoming @mention"),
        }
    }

    pub fn section(self) -> Section {
        use Category::*;
        match self {
            FriendOnline | FriendOffline | FriendStartsGame | FriendRequest | GroupInvite => {
                Section::Friends
            }
            NewChat | IncomingMessage | IncomingMessageActive | OutgoingMessage | UnreadOnLogin => {
                Section::Chats
            }
            VoiceJoinLeave | VoiceOtherJoinLeave | VoiceMuteToggles | VoicePushToTalk
            | WhisperVoice => Section::Voice,
            Mention => Section::Mention,
        }
    }

    /// What the row has under TOAST and SOUND, as the official page draws
    /// it.
    pub fn cell(self, column: Column) -> Cell {
        use Category::*;
        match (self, column) {
            (FriendOnline | FriendOffline | FriendStartsGame, _) => Cell::Choice,
            (
                IncomingMessageActive | OutgoingMessage | VoiceJoinLeave | VoiceOtherJoinLeave
                | VoiceMuteToggles | VoicePushToTalk,
                Column::Toast,
            ) => Cell::Absent,
            _ => Cell::Check,
        }
    }

    /// The official defaults, as "Reset to Defaults" leaves them.
    pub fn default_row(self) -> Row {
        use Category::*;
        let row = |toast, sound| Row { toast, sound };
        match self {
            FriendOnline | FriendStartsGame => row(Who::Favorites, Who::Favorites),
            FriendOffline => row(Who::None, Who::None),
            IncomingMessage => row(Who::None, Who::All),
            IncomingMessageActive | OutgoingMessage => row(Who::None, Who::None),
            VoiceJoinLeave | VoiceOtherJoinLeave | VoiceMuteToggles | VoicePushToTalk => {
                row(Who::None, Who::All)
            }
            FriendRequest | GroupInvite | NewChat | UnreadOnLogin | WhisperVoice | Mention => {
                row(Who::All, Who::All)
            }
        }
    }

    /// Whether "Mute sounds for friend notifications and chats when playing
    /// a Battle.net game" silences it.
    fn friend_or_chat(self) -> bool {
        matches!(self.section(), Section::Friends | Section::Chats | Section::Mention)
    }

    /// The sound, by its name in the freedesktop.org sound naming
    /// specification: openbnet ships no sounds of its own, and none of
    /// Blizzard's.
    pub fn sound_name(self) -> &'static str {
        use Category::*;
        match self {
            FriendOnline => "service-login",
            FriendOffline => "service-logout",
            FriendStartsGame | FriendRequest | GroupInvite => "dialog-information",
            NewChat | IncomingMessage | IncomingMessageActive | UnreadOnLogin | Mention => {
                "message-new-instant"
            }
            OutgoingMessage => "message-sent-instant",
            WhisperVoice => "phone-incoming-call",
            VoiceJoinLeave | VoiceOtherJoinLeave | VoiceMuteToggles | VoicePushToTalk => "bell",
        }
    }
}

/// The TOAST and SOUND of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub toast: Who,
    pub sound: Who,
}

impl Row {
    pub fn get(self, column: Column) -> Who {
        match column {
            Column::Toast => self.toast,
            Column::Sound => self.sound,
        }
    }
}

/// Settings › Notifications. Field names follow the official client's
/// `ClientSettings` keys where they are known (`ToastsEnabled`,
/// `HideToastsWhenPlaying`, `HideToastsWhenFSApp`, `SoundVolume`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "Show Battle.net notification count in taskbar".
    pub taskbar_count: bool,
    /// "Show Battle.net notification toasts".
    pub toasts: bool,
    pub position: Position,
    /// The monitor toasts show on: 0 the primary one.
    pub monitor: u32,
    /// "Hide toasts when playing a Battle.net game".
    pub hide_toasts_in_game: bool,
    /// "Hide toasts when using any app in full-screen mode".
    pub hide_toasts_full_screen: bool,
    /// "Play Battle.net notification sounds".
    pub sounds: bool,
    /// The slider under it, 0 to 100.
    pub volume: u8,
    /// "Mute sounds for friend notifications and chats when playing a
    /// Battle.net game".
    pub mute_in_game: bool,
    /// The rows changed from their defaults.
    pub rows: BTreeMap<Category, Row>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            taskbar_count: true,
            toasts: true,
            position: Position::BottomRight,
            monitor: 0,
            hide_toasts_in_game: true,
            hide_toasts_full_screen: true,
            sounds: true,
            volume: 100,
            mute_in_game: true,
            rows: BTreeMap::new(),
        }
    }
}

/// What to do for one event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Decision {
    pub toast: bool,
    pub sound: bool,
}

impl Decision {
    #[cfg(test)]
    pub fn any(self) -> bool {
        self.toast || self.sound
    }
}

impl Settings {
    pub fn row(&self, category: Category) -> Row {
        self.rows.get(&category).copied().unwrap_or_else(|| category.default_row())
    }

    /// Sets a cell; a row back at its defaults is forgotten.
    pub fn set(&mut self, category: Category, column: Column, who: Who) {
        if category.cell(column) == Cell::Absent {
            return;
        }
        let who = if category.cell(column) == Cell::Check { Who::of(who.on()) } else { who };
        let mut row = self.row(category);
        match column {
            Column::Toast => row.toast = who,
            Column::Sound => row.sound = who,
        }
        if row == category.default_row() {
            self.rows.remove(&category);
        } else {
            self.rows.insert(category, row);
        }
    }

    /// Whether `category` makes a toast and a sound: about a friend who is
    /// a favorite or not, while a Battle.net game is played or not.
    pub fn decide(&self, category: Category, favorite: bool, playing: bool) -> Decision {
        let row = self.row(category);
        let toast = self.toasts
            && category.cell(Column::Toast) != Cell::Absent
            && row.toast.allows(favorite)
            && !(self.hide_toasts_in_game && playing);
        let sound = self.sounds
            && self.volume > 0
            && category.cell(Column::Sound) != Cell::Absent
            && row.sound.allows(favorite)
            && !(self.mute_in_game && playing && category.friend_or_chat());
        Decision { toast, sound }
    }

    /// The number for the taskbar, if it shows one.
    pub fn badge(&self, unread: usize) -> Option<usize> {
        (self.taskbar_count && unread > 0).then_some(unread)
    }
}

/// Whether a group's own settings (the bell of the channel, "Notification
/// Settings" of the group: the server's `ClubSettings`) let a mention in
/// `channel` be told of. "Mentions Only" and "All" do; "None", or the
/// group's notifications turned off, do not. Unknown settings are the
/// server's defaults: notifications on, every channel "All".
pub fn group_allows_mention(settings: Option<&crate::chat::Notifications>, channel: u64) -> bool {
    settings.is_none_or(|settings| !settings.silent(channel))
}

/// What changed among friends between two lists, as the rows of Friends
/// name it: those who came online, went offline, or started a game. Not
/// for the first list after signing in, which would name everyone.
pub fn friend_changes<'a>(before: &[Friend], now: &'a [Friend]) -> Vec<(Category, &'a Friend)> {
    let mut changes = Vec::new();
    for friend in now {
        let Some(was) = before.iter().find(|was| was.id == friend.id) else { continue };
        let (online, was_online) = (friend.status.is_online(), was.status.is_online());
        if online && !was_online {
            changes.push((Category::FriendOnline, friend));
        } else if !online && was_online {
            changes.push((Category::FriendOffline, friend));
        }
        let game_of = |friend: &Friend| friend.activity.clone().filter(|activity| activity != t!("Mobile"));
        // Coming online in a game is told as coming online.
        if online && was_online && let Some(game) = game_of(friend)
            && game_of(was).as_deref() != Some(game.as_str())
        {
            changes.push((Category::FriendStartsGame, friend));
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::friends::Status;

    #[test]
    fn defaults_are_those_of_the_official_page() {
        let settings = Settings::default();
        assert!(settings.toasts && settings.sounds && settings.taskbar_count);
        assert!(settings.hide_toasts_in_game && settings.hide_toasts_full_screen);
        assert!(settings.mute_in_game);
        assert_eq!((settings.position, settings.monitor, settings.volume), (Position::BottomRight, 0, 100));
        let row = |category| settings.row(category);
        assert_eq!(row(Category::FriendOnline), Row { toast: Who::Favorites, sound: Who::Favorites });
        assert_eq!(row(Category::FriendOffline), Row { toast: Who::None, sound: Who::None });
        assert_eq!(row(Category::IncomingMessage), Row { toast: Who::None, sound: Who::All });
        assert_eq!(row(Category::Mention), Row { toast: Who::All, sound: Who::All });
        // A missing file section is the defaults.
        let read: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(read, settings);
    }

    #[test]
    fn rows_have_the_columns_of_the_official_page() {
        let toasts: Vec<_> = Category::ALL
            .into_iter()
            .filter(|category| category.cell(Column::Toast) == Cell::Absent)
            .map(Category::label)
            .collect();
        assert_eq!(
            toasts,
            [
                "Incoming message in active window",
                "Outgoing message",
                "Join/leave voice chat",
                "Other player joins/leaves voice chat",
                "Mute toggles",
                "Push to talk",
            ]
        );
        assert!(Category::ALL.iter().all(|category| category.cell(Column::Sound) != Cell::Absent));
        let sections: Vec<usize> = Section::ALL.iter().map(|section| section.categories().count()).collect();
        assert_eq!(sections, [5, 5, 5, 1]);
    }

    #[test]
    fn a_cell_set_back_to_its_default_is_forgotten() {
        let mut settings = Settings::default();
        settings.set(Category::FriendOffline, Column::Toast, Who::Favorites);
        assert_eq!(settings.row(Category::FriendOffline).toast, Who::Favorites);
        // A checkbox is on or off.
        settings.set(Category::NewChat, Column::Sound, Who::Favorites);
        assert_eq!(settings.row(Category::NewChat).sound, Who::All);
        // No toast column: nothing to set.
        settings.set(Category::OutgoingMessage, Column::Toast, Who::All);
        assert_eq!(settings.row(Category::OutgoingMessage).toast, Who::None);
        settings.set(Category::FriendOffline, Column::Toast, Who::None);
        assert!(settings.rows.is_empty());

        settings.set(Category::Mention, Column::Toast, Who::None);
        let json = serde_json::to_string(&settings).unwrap();
        let again: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(again, settings);
    }

    #[test]
    fn the_global_switches_go_before_the_rows() {
        let mut settings = Settings::default();
        let both = Decision { toast: true, sound: true };
        assert_eq!(settings.decide(Category::FriendOnline, true, false), both);
        assert_eq!(settings.decide(Category::FriendOnline, false, false), Decision::default());
        assert_eq!(
            settings.decide(Category::IncomingMessage, false, false),
            Decision { toast: false, sound: true }
        );
        // While playing: no toasts, no sounds of friends and chats; voice
        // still sounds.
        assert_eq!(settings.decide(Category::Mention, false, true), Decision::default());
        assert!(settings.decide(Category::VoiceMuteToggles, false, true).sound);
        settings.hide_toasts_in_game = false;
        settings.mute_in_game = false;
        assert_eq!(settings.decide(Category::Mention, false, true), both);

        settings.toasts = false;
        assert_eq!(settings.decide(Category::Mention, false, false), Decision { toast: false, sound: true });
        settings.volume = 0;
        assert!(!settings.decide(Category::Mention, false, false).any());
        settings.volume = 40;
        settings.sounds = false;
        assert!(!settings.decide(Category::Mention, false, false).any());

        assert_eq!(settings.badge(3), Some(3));
        assert_eq!(settings.badge(0), None);
        settings.taskbar_count = false;
        assert_eq!(settings.badge(3), None);
    }

    #[test]
    fn a_groups_own_settings_decide_whether_a_mention_counts() {
        use crate::chat::{Notifications, Notify};
        assert!(group_allows_mention(None, 7));
        let mut group = Notifications::default();
        assert!(group_allows_mention(Some(&group), 7));
        group = group.with(7, Notify::Mentions);
        assert!(group_allows_mention(Some(&group), 7));
        group = group.with(7, Notify::Nothing);
        assert!(!group_allows_mention(Some(&group), 7));
        assert!(group_allows_mention(Some(&group), 8));
        group.enabled = false;
        assert!(!group_allows_mention(Some(&group), 8));
    }

    fn friend(id: &str, status: Status, activity: Option<&str>) -> Friend {
        Friend {
            id: id.to_owned(),
            battle_tag: format!("Pat{id}#1234"),
            status,
            activity: activity.map(str::to_owned),
            game: None,
            favorite: false,
            since: None,
            note: None,
            real_id: false,
            full_name: None,
        }
    }

    #[test]
    fn friends_coming_and_going_are_found() {
        let before = [
            friend("1", Status::Offline(None), None),
            friend("2", Status::Online, None),
            friend("3", Status::Online, Some("Mobile")),
            friend("4", Status::Online, Some("Diablo IV")),
        ];
        let now = [
            friend("1", Status::Online, Some("StarCraft II")),
            friend("2", Status::Offline(None), None),
            friend("3", Status::Online, Some("Diablo IV")),
            friend("4", Status::Online, Some("Diablo IV")),
            // New in the list: nothing to say.
            friend("5", Status::Online, Some("Diablo IV")),
        ];
        let found: Vec<(Category, &str)> =
            friend_changes(&before, &now).into_iter().map(|(c, f)| (c, f.id.as_str())).collect();
        assert_eq!(
            found,
            [
                (Category::FriendOnline, "1"),
                (Category::FriendOffline, "2"),
                (Category::FriendStartsGame, "3"),
            ]
        );
    }
}
