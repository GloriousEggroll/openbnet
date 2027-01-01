// SPDX-License-Identifier: GPL-3.0-or-later
//! Launcher state and its update logic.

pub mod calling;
pub mod downloading;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::futures::{SinkExt, StreamExt};
use iced::futures::channel::mpsc;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::{Event as Input, Size, Subscription, Task, keyboard, window};
use openbnet_account::{Account, GameToken, Library, License, Profile, Rating, ShopCard};
use openbnet_content::{
    self as content, Code, Content, Edition, Home, HomeCard, ImageRef, Link, Presentation, Target,
};
use openbnet_core::catalog::{self, TITLES, Title, Variant};
use openbnet_core::classic::{self, CdKey, Classic};
use openbnet_core::install::{Languages, Readiness, Unfinished};
use openbnet_core::product_config::Pack;
use openbnet_core::ribbit::Region;
use openbnet_core::transport::HttpTransport;
use openbnet_runner::login;
use openbnet_runner::proton::{self, Proton};

use crate::backend::{self, LaunchRequest, Presentations, SavedAccount};
use crate::downloads::{Downloads, Kind, Outcome as Ended, Saved, Stage};
use crate::events;
use crate::friends;
use crate::chat;
use crate::link;
use crate::look::{self, Layout};
use openbnet_social::notifications;
use crate::frame::Edge;
use crate::handoff::{self, Found, Handoff, Login};
use crate::home::{self, HomeState, Heroes};
use crate::installer::{self, Dialog, Facts, Place};
use crate::media::{Gallery, Key, Picture, Slot};
use crate::model::{
    self, AccountError, AccountState, Action, Event, Flow, Installed, Launching, Live, Located,
    Press, Primary, Status, Surface, Tone, Window,
};
use crate::news::{self, Carousel, Fetch, More, News, PageState, Turn};
use crate::notify::{self, Notice, Outcome};
use crate::settings::{self, OnClose, OnLaunch, Settings, StartPage};
use crate::parent;
use crate::shelf::{self, Collection, Player, Shelf, Sort};
use crate::slides::Leaving;
use crate::strip::{self, Step};
use crate::theme;
use crate::updates::{self, Queue};
use crate::web::{self, Then, Web, WebEvent};
use crate::web_transport::WebTransport;
use openbnet_pane::Wish;

/// Where openbnet keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    pub settings: PathBuf,
    pub data_dir: PathBuf,
    /// Everything in it can be fetched again.
    pub cache_dir: PathBuf,
}

impl Paths {
    pub fn discover() -> Paths {
        match directories::ProjectDirs::from("", "", "openbnet") {
            Some(dirs) => Paths {
                settings: dirs.config_dir().join(settings::FILE_NAME),
                data_dir: dirs.data_dir().to_path_buf(),
                cache_dir: dirs.cache_dir().to_path_buf(),
            },
            None => {
                // No home directory: still start, but keep files out of the
                // working directory.
                let base = std::env::temp_dir().join("openbnet");
                eprintln!("openbnet: no home directory found; using {}", base.display());
                Paths {
                    settings: base.join(settings::FILE_NAME),
                    data_dir: base.join("data"),
                    cache_dir: base.join("cache"),
                }
            }
        }
    }
}

/// What the login server said when asked for the login of a game the account
/// has only through Xbox Game Pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamePass {
    Asking,
    /// It gave one: the account may play the game.
    Given,
    /// It refused: the account may not, at least not now.
    Refused,
    /// No answer, for this reason.
    NotKnown(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Library,
    /// That of the game in [`App::title`].
    Game,
    Web(WebPage),
}

/// The publisher's web pages with a tab of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebPage {
    /// Shown as [`Page::Home`]; openbnet's own stands in for it.
    Home,
    Shop,
    /// One that is there for a time, such as that of an event.
    Promotion(&'static events::Event),
    /// The shop's page, at this address, of a game that the account does not
    /// have. Shown as [`Page::Game`], in the place of the news.
    Game(&'static str),
    /// A page about the account, signed in, as the official client shows
    /// those of its account menu.
    Account(AccountPage),
}

/// The pages of the account menu that show in the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountPage {
    RedeemCode,
    Gifts,
}

impl AccountPage {
    /// Where the official client asks for it: Blizzard's redirection service
    /// knows the page for each region.
    fn nydus_path(self) -> &'static str {
        match self {
            AccountPage::RedeemCode => "account/claim-code",
            AccountPage::Gifts => "inventory/ui",
        }
    }

    /// The page for an account of `region`.
    pub fn url(self, region: Region) -> String {
        format!(
            "https://nydus.battle.net/App/{}/client/{}?targetRegion={}",
            openbnet_core::locale::current().code,
            self.nydus_path(),
            region.code().to_uppercase()
        )
    }
}

/// How long the start waits for the login server at most. After that the
/// client opens without its answer.
const LOGIN_WAIT: Duration = Duration::from_secs(15);

/// The account's overview: where a page about the account starts before its
/// region is known.
const OVERVIEW: &str = "https://account.blizzard.com/overview";

/// The address that Blizzard's redirection service has for `path` (the
/// official client's `nydus://` addresses) for an account of `region`.
pub fn nydus_url(path: &str, region: Region) -> String {
    format!(
        "https://nydus.battle.net/App/{}/{path}?targetRegion={}",
        openbnet_core::locale::current().code,
        region.code().to_uppercase()
    )
}

/// The menu's "Mobile App": `nydus://client/mobile`, in the browser.
pub const MOBILE_APP: &str = "client/mobile";
/// The menu's "BlizzCon": `nydus://client/blizzcon`, in the client.
pub const BLIZZCON: &str = "client/blizzcon";

/// The home page in `language`, such as `en-us`. Kept for good: there are
/// only as many as languages.
fn home_url(language: &'static str) -> &'static str {
    static URLS: std::sync::Mutex<BTreeMap<&str, &str>> = std::sync::Mutex::new(BTreeMap::new());
    let mut urls = URLS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    urls.entry(language).or_insert_with(|| {
        format!("https://content-ui.battle.net/{language}/phoenix/homepage").leak()
    })
}

impl WebPage {
    pub fn name(self) -> &'static str {
        match self {
            WebPage::Home => t!("Home"),
            WebPage::Shop => t!("Shop"),
            WebPage::Promotion(event) => &event.name,
            WebPage::Game(_) => t!("Shop"),
            WebPage::Account(_) => t!("Account"),
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            WebPage::Shop => "https://shop.battle.net/",
            WebPage::Home => home_url(openbnet_core::locale::current().dashed),
            WebPage::Promotion(event) => &event.url,
            WebPage::Game(url) => url,
            // Without the region: see `App::first_page`.
            WebPage::Account(_) => OVERVIEW,
        }
    }

    pub fn page(self) -> Page {
        match self {
            WebPage::Home => Page::Home,
            WebPage::Game(_) => Page::Game,
            _ => Page::Web(self),
        }
    }
}

/// The dropdown that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// openbnet's own, under its icon.
    App,
    Version,
    License,
    /// A list in the settings.
    Setting(SettingList),
    /// Region and "Locate the game", next to the Play button.
    Options,
    /// Links that do not fit above the page.
    Links,
    /// The picture to scan for the version for phones. A dialog.
    Phone,
    /// "Add a favorite", at the end of the favorites bar.
    AddFavorite,
    /// On a right click on the icon of this title in the favorites bar.
    Favorite(&'static str),
    /// Order of the library.
    Sort,
    /// The panels at the right end of the top bar.
    Downloads,
    WhatsNew,
    Notifications,
    /// Under the account's name, at the top of the friends panel.
    Account,
    /// "Friend Settings", next to "Add a Friend".
    FriendSettings,
    /// Languages, in the dialog about installing.
    Language,
    /// The same in "Modify Install", where there are two.
    ModifyText,
    ModifySpeech,
}

/// The card about a friend, and where the pointer is: it stays while the
/// pointer is over the friend or the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendCard {
    pub id: String,
    pub row: bool,
    pub card: bool,
}

/// The menu about a friend: from a right click on them, or from "…" on the
/// card about them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendMenu {
    pub id: String,
    /// Opened from the card, which stays while it is open.
    pub card: bool,
    /// The menu of an entry, open beside it.
    pub sub: Option<FriendSub>,
}

/// The entries of the menu about a friend that have menus of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendSub {
    View,
    Manage,
}

/// What an entry of the menu about a friend does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendDo {
    StartChat,
    InviteToGroup,
    SetNote,
    Favorite(bool),
    UpgradeToRealId,
    Remove,
    /// View › Profile.
    ViewProfile,
    /// View › Friends.
    ViewFriends,
    /// View › Wish List.
    WishList,
    /// Manage › Block...: asks first.
    Block,
    /// Manage › Report...
    Report,
}

/// "Report …": why, what the user writes, and whether to block them too.
/// What is written is kept apart, in [`App::report_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDialog {
    pub account: u64,
    pub name: String,
    pub reason: Option<openbnet_social::report::Reason>,
    /// The list of reasons is open.
    pub picking: bool,
    /// "Block and Remove from friends list".
    pub block: bool,
    /// Sent, and not answered yet.
    pub sending: bool,
}

/// A page of the settings, down their left side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPage {
    #[default]
    App,
    Downloads,
    GameSettings,
    FriendsChat,
    VoiceChat,
    Notifications,
    /// What openbnet means for the account; not in the official client.
    Safety,
    /// The privacy policy; not in the official client.
    Privacy,
    About,
}

/// The lists to choose from under Settings › App and › Game Settings; those
/// of a game by its title or its product.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingList {
    Layout,
    Size,
    Language,
    OnLaunch,
    OnClose,
    StartPage,
    Proton(&'static str),
    Text(&'static str),
    Speech(&'static str),
}

/// A change under Settings › App.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientOption {
    Layout(Layout),
    Language(&'static str),
    OnLaunch(OnLaunch),
    Countdown(bool),
    OnClose(OnClose),
    ResetDismissed,
    Autostart(bool),
    AutostartHidden(bool),
    StartPage(StartPage),
    SeveralInstances(bool),
    /// "INTERFACE SIZE", in percent.
    Size(u16),
    /// Switching it on asks first, see [`Message::ConfirmServices`].
    OnlineServices(bool),
}

/// An installed game under Settings › Game Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledGame {
    pub product: &'static str,
    pub title: &'static Title,
    pub name: String,
    pub root: PathBuf,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 9] = [
        SettingsPage::App,
        SettingsPage::Downloads,
        SettingsPage::GameSettings,
        SettingsPage::FriendsChat,
        SettingsPage::VoiceChat,
        SettingsPage::Notifications,
        SettingsPage::Safety,
        SettingsPage::Privacy,
        SettingsPage::About,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SettingsPage::App => t!("App"),
            SettingsPage::Downloads => t!("Downloads"),
            SettingsPage::GameSettings => t!("Game Settings"),
            SettingsPage::FriendsChat => t!("Friends & Chat"),
            SettingsPage::VoiceChat => t!("Voice Chat"),
            SettingsPage::Notifications => t!("Notifications"),
            SettingsPage::Safety => t!("Safety"),
            SettingsPage::Privacy => t!("Privacy"),
            SettingsPage::About => t!("About"),
        }
    }
}

/// A choice under Settings › Friends & Chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialOption {
    HideRealId,
    HideOffline,
    /// Of those offline, all of them rather than those gone 30 days.
    HideOfflineAll,
    Flash,
    FilterLanguage,
    ShareTyping,
    ShowMedia,
    AutoPopout,
    HidePopoutsInGame,
}

/// A checkbox under Settings › Notifications › Global Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyOption {
    TaskbarCount,
    Toasts,
    HideToastsInGame,
    HideToastsFullScreen,
    Sounds,
    MuteInGame,
}

/// A small list over the settings: the block list, or the friend requests
/// sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListDialog {
    pub kind: ListKind,
    /// `(id, name)`; `None` while it loads, `Some(None)` if it could not be.
    pub items: Option<Option<Vec<(u64, String)>>>,
    pub selected: Option<u64>,
    /// What came of the last change, along the bottom.
    pub notice: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Blocked,
}

/// The "Sent Friend Requests" window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRequests {
    pub window: window::Id,
    /// `None` until the connection tells.
    pub items: Option<Vec<link::SentRequest>>,
}

/// Account pages the "Friend Settings" menu opens in the browser, signed in.
pub const PRIVACY_PAGE: &str = "https://account.battle.net/privacy";
pub const CONNECTIONS_PAGE: &str = "https://account.battle.net/connections";

/// A profile window, as the official client opens from View › Profile and
/// from "My Profile".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileWindow {
    pub window: window::Id,
    /// The friend's id; `None` for the account's own.
    pub friend: Option<String>,
    /// The friend note being written, when its pencil was pressed.
    pub note: Option<String>,
    /// "…" is open.
    pub menu: bool,
    /// The friend's own friends, `(account, BattleTag)`, for "Mutual
    /// Friends": those of them the user has too. `None` while asked or
    /// when the server would not say; the section shows only once known.
    pub their_friends: Option<Vec<(u64, String)>>,
}

impl ProfileWindow {
    pub fn new(window: window::Id, friend: Option<String>) -> ProfileWindow {
        ProfileWindow { window, friend, note: None, menu: false, their_friends: None }
    }
}

/// The "Friends of …" window: who is on a friend's friends list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendsOf {
    pub window: window::Id,
    /// The friend's id and name.
    pub friend: String,
    pub name: String,
    /// `(account, BattleTag)`; `None` while asked, `Some(None)` when the
    /// server would not say.
    pub friends: Option<Option<Vec<(u64, String)>>>,
    pub filter: String,
    /// "Show mutual friends": also those who are the user's friends too.
    pub mutual: bool,
    /// Those sent a request from here, and the BattleTags not answered yet.
    pub sent: Vec<u64>,
    pub pending: Vec<String>,
}

/// "Select an Avatar", the window for choosing the account's avatar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarPicker {
    pub window: window::Id,
    /// The game whose avatars alone show, by its product code.
    pub game: Option<String>,
    /// What the filter offers: every game, then each game.
    pub games: Vec<AvatarGame>,
}

/// A game in the filter of "Select an Avatar".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarGame {
    /// Its product code, as the manifest has it.
    pub code: String,
    pub name: String,
}

impl std::fmt::Display for AvatarGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// The "Add a Friend" window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddFriend {
    pub window: window::Id,
    /// The BattleTag or email address written so far.
    pub target: String,
    /// "Send Request" was pressed: the request waits for "Send".
    pub confirming: bool,
    /// "Share my real name": a Real ID request.
    pub share_name: bool,
    /// Sent and not answered yet.
    pub sending: bool,
    /// What came of the last request, at the bottom.
    pub result: Option<AddFriendResult>,
    /// What filters the suggested friends.
    pub filter: String,
    /// Which lists of suggested friends are open: friends of friends, and
    /// players recently played with.
    pub open: [bool; 2],
    /// The suggested friends, once the server gave them.
    pub suggestions: Option<Suggestions>,
    /// Those sent a request from the lists, and those not answered yet.
    pub sent: Vec<u64>,
    pub pending: Vec<String>,
}

/// What "Add a Friend" suggests; `None` for a list that could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestions {
    pub friends_of: Option<Vec<link::Suggested>>,
    pub recent: Option<Vec<link::Suggested>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddFriendResult {
    Sent(String),
    /// Why not, as the official client words it.
    Refused(String),
}

/// A dialog about a friend, over the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FriendDialog {
    /// "Set Friend Note...", with what is written so far.
    Note { id: String, name: String, note: String },
    /// "Invite to Group...": the groups to choose from.
    Invite { id: String, name: String },
    /// "Add a Note", for a group the account may only suggest to: what its
    /// leaders should know of the friend. Sent with "Suggest".
    SuggestNote { id: String, name: String, group: u64, note: String, busy: bool, error: Option<String> },
    /// "Remove Friend": asks first.
    Remove { id: String, name: String },
    /// "Block Player": asks first.
    Block { id: String, name: String },
    /// "Block Player" from the menu on someone in a group, as the official
    /// `BlockPlayerModal`: asks, waits on the server (`busy`), then says
    /// "Player successfully blocked." (`done`) and closes itself after
    /// three seconds; or says why not under the question.
    BlockMember { account: u64, name: String, busy: bool, done: bool, error: Option<String> },
}

/// Names a row of cards, to scroll it.
/// The row of "Recommended on Sale" on the home page; the others count
/// from 0.
pub const SALE_ROW: usize = 1000;

pub fn row_id(row: usize) -> String {
    format!("row-{row}")
}

/// Numbers of the rows on a game's page: the offers, then those of videos.
/// The home page has the ones before.
pub const GAME_ROWS: usize = 100;

/// Names what a game's page scrolls.
pub const NEWS_ID: &str = "news";

/// A notice that openbnet shows itself because the desktop did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub id: u64,
    pub notice: Notice,
}

/// How long after a visit to the shop the account is looked at once more, in
/// seconds: an order can take a moment.
const SECOND_LOOK: u64 = 90;

/// How often clicks have the shop asked about the same game, in seconds.
const GAME_EVERY: u64 = 10;

/// How often clicks have the library fetched, in seconds.
const LIBRARY_EVERY: u64 = 60;

/// How long a toast stays.
fn toast_time(tone: Tone) -> Duration {
    Duration::from_secs(match tone {
        Tone::Warning | Tone::Error => 15,
        Tone::Normal | Tone::Good => 7,
    })
}

/// A sign-in to a game that the user asked to play.
struct GameSignIn {
    product: &'static str,
    /// Its entry in `launching`.
    key: String,
    handoff: Handoff,
    license: License,
    helper: PathBuf,
    cancel: Arc<AtomicBool>,
    /// Its window is open, or about to be.
    open: bool,
}

#[derive(Debug, Clone)]
pub enum LaunchEvent {
    /// The programs of this start of the game, for stopping it.
    Folder(openbnet_runner::running::Programs),
    Started,
    /// Nothing was started, so there is no log to point at.
    Failed(String),
    /// The game did not accept its login. Comes before `Exited`.
    Refused(Handoff),
    Exited(Result<i32, String>),
}

#[derive(Debug, Clone)]
pub enum Message {
    ShowPage(Page),
    /// Chosen under the account's name.
    SetPresence(friends::Presence),
    /// A page about the account, in the client.
    OpenAccountPage(AccountPage),
    /// A page of Battle.net in the user's browser, signed in as the account.
    OpenSignedIn(&'static str),
    /// "BlizzCon" in the menu: the event's page, in the client.
    OpenBlizzCon,
    /// "Take Tour" in the menu, and the buttons of its cards.
    Tour(crate::tour::Action),
    Setup(crate::setup::Event),
    /// The address for that, or the page's own when there is none.
    SignedInAddress(String),
    /// The profile as saved, after the library was fetched.
    ProfileRead(Option<openbnet_account::Profile>),
    CopyBattleTag,
    /// Folds the friends panel away, or brings it back.
    ToggleSocial,
    /// Folds the bar at the left to its icons, or opens it.
    ToggleSide,
    FoldGroup(friends::Group),
    FriendFilter(String),
    /// The pointer came over or left a friend (`row`) or the card about them.
    FriendHover {
        id: String,
        row: bool,
        over: bool,
    },
    /// Closes the card about a friend unless the pointer came back.
    FriendCardTimeout(String),
    /// What the connection to the login server has to show.
    Social(link::Update),
    /// Takes a notification off the bell.
    DismissNotification(notifications::Id),
    /// "View" on a notification: opens what it is about and takes it off.
    ViewNotification(notifications::Id),
    /// "Accept" or "Decline" on a friend request.
    AnswerFriendRequest { invitation: u64, accept: bool },
    AnswerGroupInvite { invitation: u64, accept: bool },
    /// An invitation to a group in the Chats and Groups list: shows it,
    /// with Accept and Decline.
    OpenGroupInvitation(u64),
    /// "Clear all" of one kind, or of all if `None`.
    ClearNotifications(Option<notifications::Kind>),
    /// Opens or closes the "…" menu of a notification.
    NotificationMore(Option<notifications::Id>),
    /// "Group Notification Settings" in the "…" menu of a channel's
    /// notification: that group's Notification Settings, over the Chats
    /// and Groups window.
    BellGroupSettings(u64),
    /// Opens the window of chats and groups, or brings it forward.
    OpenChats,
    /// Opens the conversation with the friend with this id.
    StartChat(String),
    /// Opens "Select an Avatar", or brings it forward.
    OpenAvatarPicker,
    /// Shows only the avatars of this game, or with `None` all.
    AvatarFilter(Option<String>),
    /// Makes this avatar the account's, and closes the window.
    ChooseAvatar(u32),
    /// Opens the "Add a Friend" window, or brings it forward.
    OpenAddFriend,
    AddFriendTarget(String),
    /// "Send Request": asks to confirm first, as the official client.
    AddFriendRequest,
    AddFriendShareName(bool),
    /// "Send" on the confirmation.
    AddFriendSend,
    AddFriendCancel,
    AddFriendFilter(String),
    /// Opens or closes a list of suggested friends.
    AddFriendList(usize),
    /// "Add" by someone suggested.
    AddFriendAdd(u64),
    /// A friend's profile, or with `None` the account's own.
    OpenProfile(Option<String>),
    ProfileMenu(bool),
    /// Starts, changes or with `None` drops the note being written.
    ProfileNote(Option<String>),
    ProfileNoteSave,
    FriendsOfFilter(String),
    FriendsOfMutual(bool),
    /// Sends a friend request to someone on the list.
    FriendsOfAdd(u64),
    /// Opens the menu about a friend; `card` when from the card about them.
    OpenFriendMenu { id: String, card: bool },
    CloseFriendMenu,
    /// Opens the menu of an entry of the menu about a friend, or closes it.
    FriendSubmenu(Option<FriendSub>),
    /// An entry of the menu about a friend was chosen.
    FriendDo(String, FriendDo),
    /// The note being written in "Set Friend Note...".
    FriendNoteEdited(String),
    /// The friend dialog's main button: save the note or remove the friend.
    ConfirmFriendDialog,
    /// Invites the friend of the dialog to this group.
    InviteFriendTo(u64),
    CloseFriendDialog,
    OpenRoom(chat::Room),
    ToggleChatRail,
    ChatDraft(chat::Room, String),
    SendChat(chat::Room),
    ResizeChats(Edge),
    /// The undocked friends list's window.
    ResizeFriends(Edge),
    ResizeSentRequests(Edge),
    /// Takes a conversation off the chat list; a new message brings it back.
    CloseChat(u64),
    /// openbnet was started again: the running one shows itself, and starts
    /// the game of a desktop icon.
    ShowAgain(Option<String>),
    /// Opens the conversation with this friend in a window of its own.
    PopOutChat(u64),
    ResizePopout(u64, Edge),
    /// Shows or hides the emoji to put in a message.
    ToggleEmoji(chat::Room),
    /// Puts an emoji at the end of what is typed.
    PickEmoji(chat::Room, String),
    /// GIFs: the list to choose from, and those in the conversation.
    Gif(crate::giphy::Event),
    EmojiSearch(String),
    EmojiScrolled(f32),
    /// Scrolls the emoji list to a group, or to the recent ones with `None`.
    EmojiGroup(Option<usize>),
    ToggleTones,
    PickTone(u8),
    SelectTitle(&'static str),
    ShowCollection(Collection),
    Search(String),
    SelectSort(Sort),
    /// Lists only the games not owned, or all again.
    OnlyNotOwned(bool),
    /// Lists only the games included with Xbox Game Pass, or all again.
    OnlyGamePass(bool),
    /// Makes a title a favorite, or no longer one.
    ToggleFavorite(&'static str),
    /// Puts a favorite before another, or at the end.
    MoveFavorite {
        id: &'static str,
        before: Option<&'static str>,
    },
    /// Shows or hides the favorites that do not fit the bar.
    ToggleBar,
    /// Shows a version of a game on the tab it belongs to.
    SelectVersion(&'static str),
    /// Shows the editor that came with the game, see [`model::Editor`], as
    /// the version whose Play starts it.
    SelectEditor(&'static str),
    /// Where to play the game showing.
    SelectRegion(Region),
    /// Opens the list of regions in the menu next to Play, or closes it.
    RegionSubmenu(bool),
    /// By `License::key`.
    SelectLicense(String),
    /// Opens a dropdown, or closes it when it is open.
    ToggleMenu(Menu),
    CloseMenu,
    /// The links above a game's page: icons only, or with words.
    ToggleIconLinks,
    /// What a card, a banner button or a link does.
    Follow(Target),
    /// A link in the account safety guide, as it is written there.
    SafetyLink(String),
    /// The publisher's page showing, in the browser.
    WebInBrowser,
    /// From the pane with this number; see [`Web`].
    Web(u64, WebEvent),
    ReloadWeb,
    /// An entry of the list that the page has open, or none.
    ChooseOnPage(Option<usize>),
    /// Back or forward, at the top: in the web page showing, or to the next
    /// installed game.
    Go(Step),
    /// Whether the window can show web pages, which needs a GPU.
    Shaders(bool),
    UrlOpened(Result<(), String>),
    Turn(Turn),
    /// The banner before the one showing is gone.
    BannerArrived,
    RetryNews,
    /// "Retry" where the games of the account would be.
    RetryLibrary,
    /// The banner of the home page.
    TurnHero(Turn),
    /// The time of the slide with this index is over.
    HeroOver(usize),
    /// A slide has pushed out the one before.
    HeroArrived,
    /// The pointer came to the tile of this slide, or left it.
    HoverHero(usize, bool),
    /// An arrow beside a row of the home page: scroll it to here.
    ScrollRow(usize, f32),
    /// A row of the home page was scrolled to here.
    RowScrolled(usize, f32),
    RetryHome,
    /// From the disk cache; `None` without one.
    HomeCached(Option<Home>),
    /// Items of the sale, for a home page that came before the catalog.
    SaleLoaded(Vec<HomeCard>),
    HomeLoaded(Result<Home, String>),
    /// From the disk cache.
    WhatsNewCached(Option<Vec<HomeCard>>),
    WhatsNewLoaded(Result<Vec<HomeCard>, String>),
    RetryWhatsNew,
    ClearWhatsNew,
    /// What is wrong with a game, by the address asked.
    RatingLoaded { url: String, result: Result<Option<Rating>, String> },
    AlertLoaded { address: String, result: Result<Option<String>, String> },
    /// From the disk cache; `None` without one.
    CatalogCached(Option<Arc<Presentations>>),
    CatalogLoaded {
        region: Region,
        result: Result<Arc<Presentations>, String>,
    },
    PageCached {
        content_id: String,
        page: Option<content::Page>,
    },
    /// The shop's page of a game with a CD key; `cached`: from the disk.
    ShopProductLoaded {
        product: &'static str,
        result: Result<content::Product, String>,
        cached: bool,
    },
    PageLoaded {
        content_id: String,
        result: Result<content::Page, String>,
    },
    /// The offers on a page as the account sees them.
    ShopCardsLoaded {
        asked: u64,
        result: Result<HashMap<String, ShopCard>, backend::ShopError>,
    },
    /// "Load More" below the articles.
    LoadMoreNews,
    MoreNewsLoaded {
        content_id: String,
        asked: u64,
        result: Result<content::Feed, String>,
    },
    /// How far a game's page is scrolled.
    NewsScrolled(f32),
    /// Back to the top of a game's page.
    NewsToTop,
    /// The avatar manifest: which picture each avatar is.
    AvatarManifest(Result<std::sync::Arc<crate::avatars::Manifest>, String>),
    AvatarLoaded {
        id: u32,
        result: Result<iced::widget::image::Handle, String>,
    },
    /// The texts that say what friends do in a game: one program's file.
    StatusTexts {
        file: crate::rich_presence::File,
        result: Result<std::sync::Arc<crate::rich_presence::Table>, String>,
    },
    PictureLoaded {
        key: Key,
        result: Result<Picture, String>,
    },
    LiveLoaded {
        product: String,
        region: Region,
        /// `None`: the region does not have the product.
        result: Result<Option<String>, String>,
    },
    Locate,
    /// `None` when the folder dialog was cancelled.
    Located {
        product: String,
        result: Option<Result<Located, String>>,
    },
    InstallsChecked(Vec<(String, Installed)>),
    /// Download the installer of a classic game anew, which may be in
    /// another language.
    InstallAfresh(&'static str),
    /// The account's CD key for it, if it has one that can be read.
    KeyFound { product: &'static str, key: Option<CdKey> },
    /// Else the user is asked: typed, given, or not now.
    KeyTyped(String),
    UseKey,
    CloseKey,
    /// Such a game was unpacked.
    SetUp { product: &'static str, result: Result<Installed, String> },
    /// Starts a product, which need not be the one showing.
    Play(&'static str),
    /// Leaves signing in to the game's own login screen.
    PlayWithoutLogin(&'static str),
    /// Ends the game that runs.
    Stop(&'static str),
    /// Whether games can be signed in at all.
    HelperChecked(bool),
    /// What there is for signing a game in that is about to start.
    LoginFound(&'static str, Handoff, License, Found),
    /// What the login server said about the game of a title in Game Pass.
    GamePassChecked(&'static str, GamePass),
    CancelGameSignIn,
    GameSignedIn(Result<GameToken, AccountError>),
    /// "Update" on a product.
    Update(&'static str),
    /// "Install" on a product: asks where to, and in which language.
    Install(&'static str),
    InstallFacts {
        product: &'static str,
        result: Result<Facts, String>,
    },
    ChooseFolder,
    /// `None` when the folder dialog was cancelled.
    FolderChosen(Option<PathBuf>),
    PlaceChecked(PathBuf, Place),
    SelectLocale(String),
    CloseInstall,
    StartInstall,
    /// Ticks or unticks an optional part, in the dialog that is open.
    ChoosePack(usize, bool),
    PackSizes {
        product: &'static str,
        sizes: Option<Vec<u64>>,
    },
    /// What the files of a game to be installed take.
    GameSize(&'static str, Option<u64>),
    /// "Modify Install" of an installed game.
    Modify(&'static str),
    ModifyLanguages(Languages),
    CloseModify,
    StartModify,
    /// Asks about taking a game off the list.
    AskRemove(&'static str),
    DeleteFiles(bool),
    CloseRemove,
    Remove,
    /// Its files are deleted. Whether something is left in the folder.
    Removed {
        product: &'static str,
        root: PathBuf,
        result: Result<bool, String>,
    },
    PauseDownload(&'static str),
    ResumeDownload(&'static str),
    /// Moves a waiting one up in the queue.
    MoveDownloadUp(&'static str),
    /// Takes a product out of the queue.
    CancelDownload(&'static str),
    /// The button in the download manager: takes a waiting one out of the
    /// queue, and asks first about the one that is running.
    RemoveDownload(&'static str),
    /// The answer to that question.
    ConfirmRemoveDownload(bool),
    PauseDownloads,
    /// "Start all": updates everything, and goes on with what was paused.
    StartDownloads,
    /// Time to look at the queue again.
    TurnDownloads,
    /// An install or update is done, and this is what is there.
    Downloaded(Saved, Installed),
    Launch {
        product: String,
        event: LaunchEvent,
    },
    UmuResolved(Result<String, String>),
    /// What the window draws on; see [`crate::display`].
    DisplayProbed(Result<crate::display::DisplayInfo, String>),
    /// Which renderer iced has settled on, among other things.
    RendererKnown(iced::system::Information),
    Notified(Outcome),
    CloseToast(u64),
    OpenLog(PathBuf),
    LogOpened(Result<(), String>),
    OpenSettings,
    CloseSettings,
    ShowSettingsPage(SettingsPage),
    SocialOption(SocialOption, bool),
    /// "Reset to Defaults" of the page shown.
    ResetSettings,
    /// On Settings › Voice Chat.
    Voice(crate::voice::Event),
    /// About voice chat itself.
    Call(calling::Event),
    /// The answer to "Are you sure you want to reset your Notifications
    /// Settings back to their default values?": Reset or Cancel.
    ConfirmReset(bool),
    /// The answer to what switching Battle.net's services on means.
    ConfirmServices(bool),
    /// Connects again after the account signed in somewhere else, which
    /// ends that one's connection.
    GoOnline,
    /// Leaves the account to where it signed in.
    StayOffline,
    /// Settings › Notifications.
    NotifyOption(NotifyOption, bool),
    NotifyPosition(crate::alerts::Position),
    NotifyMonitor(u32),
    NotifyVolume(u8),
    NotifyCell(crate::alerts::Category, crate::alerts::Column, crate::alerts::Who),
    /// Opens or folds a section of "Notification Categories".
    NotifyFold(crate::alerts::Section),
    /// "Collapse All", or "Expand All" when all are folded.
    NotifyFoldAll,
    /// "Changes saved" has been shown long enough.
    SavedShown(u64),
    /// Opens Settings › Notifications, with a section open.
    OpenNotifySettings(Option<crate::alerts::Section>),
    OpenList(ListKind),
    OpenSentRequests,
    /// Chats and Groups: "Create a Group" and "+" by GROUPS.
    NewGroup,
    /// Its tab "Join Group", or "Create Group".
    GroupTab(bool),
    GroupName(String),
    GroupLink(String),
    /// What is written in a dialog's description box.
    DialogEdit(iced::widget::text_editor::Action),
    SubmitGroup,
    /// "Start a Chat" and "+" by CHATS.
    NewChat,
    ChatFilter(String),
    /// "Invite some friends" and the button by the channel's name.
    InviteMembers(u64),
    InviteTab(bool),
    InviteFilter(String),
    InviteToggle(u64),
    SendInvites,
    /// "Suggest to Group", and the Add People button of a member who may
    /// not invite: "Suggest a Member to <group>".
    SuggestMembers(u64),
    SuggestFilter(String),
    SuggestToggle(u64),
    /// "Suggest" of "Suggest a Member": one friend goes on to "Add a
    /// Note"; several are suggested at once.
    SendSuggestions,
    /// "Suggest" of "Add a Note".
    SubmitSuggestNote,
    /// "Invite" or "Deny" of a suggestion, in Group Settings › Members ›
    /// Suggested.
    AnswerSuggestion { suggestion: u64, accept: bool },
    /// The banner of members' suggestions above the channels: Group
    /// Settings › Members › Suggested.
    ReviewSuggestions(u64),
    /// A group of the friend's "Invite to Group" the account may only
    /// suggest to.
    SuggestFriendTo(u64),
    CopyInviteLink,
    LinkOptions(bool),
    /// Opens or closes a list of "Link Options".
    LinkPicking(Option<chat::LinkPick>),
    /// "Expires After" and "Number of Uses", by place in their lists.
    LinkLife(usize),
    LinkUses(usize),
    /// "Generate New Link".
    GenerateLink,
    /// "Manage Links": Group Settings › Invite Links.
    ManageLinks,
    /// "Create channels" and "+" by CHANNELS.
    NewChannel(u64),
    ChannelName(String),
    ChannelEveryone(bool),
    ChannelPicking(bool),
    SubmitChannel,
    CloseChatDialog,
    /// The arrow under the members: their names, or only pictures.
    ToggleMembers,
    /// Each second, while a time counts down.
    Redraw,
    /// "Group Settings" of a group.
    OpenGroupSettings(u64),
    /// A page of Group Settings, from its left.
    SettingsSection(chat::Section),
    /// A list of Group Settings › Members.
    SettingsList(chat::MemberList),
    /// "Name" over the members: A to Z, or back.
    SortMembers,
    /// The name on Group Settings › Profile.
    GroupSettingsName(String),
    /// "Save Changes" and "Undo Changes" of Group Settings › Profile.
    SaveGroupProfile,
    UndoGroupProfile,
    /// Opens the role list of a member, or closes it.
    PickRole(Option<u64>),
    /// Gives a member a role.
    SetRole(u64, u32),
    /// Opens the menu on a person in a group, or closes it.
    MemberMenu(Option<chat::MemberMenu>),
    /// An entry of the menu on a person in a group.
    MemberDo(chat::MemberMenu, chat::MemberEntry),
    /// "Remove" of "Remove Group Member".
    ConfirmRemoveMember,
    /// "Player successfully blocked." has been shown long enough.
    BlockShown(u64),
    /// "Ban" of "Ban <name>?".
    ConfirmBanMember,
    /// "Remove Ban" of Group Settings › Members › Ban.
    Unban(u64),
    /// The cross by an invite link: ends it.
    RevokeLink(String),
    /// "Delete Group": asks first.
    AskDeleteGroup,
    DeleteGroupTyped(String),
    DeleteGroup,
    /// The name of a group, with its arrow: opens its menu; `None` closes
    /// it.
    GroupMenu(Option<u64>),
    /// "Notification Settings" of a group, from its menu or "Manage group
    /// notifications" under the bell.
    OpenNotifications(u64),
    /// The bell of a channel, by its group and itself: opens what it
    /// notifies of; `None` closes it.
    BellMenu(Option<(u64, u64)>),
    /// A choice under the bell of a channel: saved at once.
    BellNotify(u64, u64, chat::Notify),
    /// "Enable notifications for this group".
    NotificationsEnabled(bool),
    /// What a channel notifies of; with `None`, every channel: the
    /// headings of the columns.
    ChannelNotify(Option<u64>, chat::Notify),
    SaveNotifications,
    /// "Privacy Settings" of a group.
    OpenPrivacy(u64),
    /// "See what game I'm playing".
    PrivacyGame(bool),
    /// "Whisper Me".
    PrivacyWhisper(bool),
    /// "Report Group".
    ReportGroup(u64),
    GroupReportPicking(bool),
    GroupReportReason(openbnet_social::report::Reason),
    SendGroupReport,
    /// "Leave Group": asks first, or has the owner give the group away;
    /// "Leave Chat" of a chat of several friends.
    LeaveGroup(u64),
    /// "Start a Chat": a friend chosen, or no longer.
    StartChatToggle(u64),
    /// "Start Chat" of "Start a Chat": a conversation with one friend, a
    /// chat of several friends with more.
    StartChosen,
    /// "Add People" of a chat of several friends.
    AddPeopleTo(u64),
    /// "Add People" of a conversation: a new chat with its friend and
    /// others.
    AddPeopleWith(u64),
    AddPeopleFilter(String),
    AddPeopleToggle(u64),
    /// "Add N".
    SendAddPeople,
    /// "Rename Chat" of a chat of several friends.
    RenameChat(u64),
    ChatNameEdit(String),
    /// "Save" of "Rename Chat", or with `true` its "Reset Name".
    SaveChatName(bool),
    /// "Mobile Push Notifications" under the bell of a chat of several
    /// friends.
    PushNotify(u64),
    /// "Transfer Ownership" of the owner's "Leave Group".
    TransferOwnership,
    TransferFilter(String),
    TransferChoose(u64),
    /// "Assign Owner".
    AssignOwner,
    /// "Leave", and "Leave and Delete".
    ConfirmLeave,
    /// A right click on a channel, by its group and itself; `None` closes
    /// the menu.
    ChannelMenu(Option<(u64, u64)>),
    /// "Clear All Notifications" of a channel.
    ClearChannel(u64, u64),
    /// "Channel Settings" of a channel.
    EditChannel(u64, u64),
    SaveChannel,
    /// "Delete Channel": asks first.
    AskDeleteChannel(u64, u64),
    DeleteChannel,
    /// "Click to add a Message of the Day", or the message, of a group.
    EditMessageOfTheDay(u64),
    SaveMessageOfTheDay,
    ReportPicking(bool),
    ReportReason(openbnet_social::report::Reason),
    ReportEdit(iced::widget::text_editor::Action),
    ReportBlock(bool),
    SendReport,
    CloseReport,
    CancelSentRequest(u64),
    /// "Friend & Chat Settings".
    OpenFriendSettings,
    /// Settings › App, where Battle.net's services are switched on.
    OpenAppSettings,
    UndockFriends,
    DockFriends,
    ListSelect(u64),
    /// "Unblock", or "Cancel Request".
    ListAct,
    CloseList,
    /// The Escape key, where no menu took it.
    Escape,
    ProtonsFound(Vec<Proton>),
    /// The latest release of GE-Proton, or why it could not be found.
    LatestProton(Result<crate::ge_proton::Release, String>),
    /// That release, by name, was downloaded and installed, or why not.
    ProtonInstalled(String, Result<PathBuf, String>),
    SelectProton(Option<String>),
    /// For the game whose page is shown.
    OverrideProton(&'static str, Option<String>),
    LaunchOptions(&'static str, String),
    /// "Additional command line arguments" of the title, on or off.
    UseLaunchOptions(&'static str, bool),
    ClientOption(ClientOption),
    Downloading(downloading::Event),
    /// Settings › Downloads, from the download manager.
    OpenDownloadSettings,
    /// Folds the game's section under Settings › Game Settings, or opens it.
    ToggleGameSettings(&'static str),
    /// "Expand All" and "Collapse All".
    AllGameSettings(bool),
    /// Opens the settings at the game of this product.
    OpenGameSettings(&'static str),
    GameLanguages(String, backend::GameLanguages),
    /// Changes an installed game's languages, which downloads what is new.
    SetLanguages(&'static str, Languages),
    /// "Use a Different Folder".
    LocateProduct(&'static str),
    /// From the icon in the system tray.
    Tray(crate::tray::Event),
    /// Whether the desktop shows such icons.
    TrayChecked(bool),
    /// The countdown before closing for a game: a second has passed, or
    /// the user wants the client to stay.
    ClosingTick,
    StayOpen,
    /// Saves the launch options, unless they were edited again since: the
    /// number is that of the edit.
    SaveLaunchOptions(u64),
    AccountLoaded(Result<SavedAccount, String>),
    /// Whether the site still accepts the saved session.
    SessionChecked(Result<(), AccountError>),
    /// The ring in the login window turns a little further.
    Spin,
    SignInFinished {
        surface: Surface,
        result: Result<Profile, AccountError>,
    },
    /// "Sign in with your browser" in the login window.
    UseBrowser,
    CancelSignIn,
    /// "Try again" in the login window.
    Retry,
    /// "Quit" in the login window, "Exit" in the menu.
    Quit,
    /// "Sign in" in the client, after the session ended, and in the login
    /// window, where it could not be checked.
    SignInAgain,
    /// The login server took too long to say whether it takes the login.
    LoginWaited,
    LibraryRefreshed(Result<Library, AccountError>),
    SignOut,
    SessionDeleted(Result<(), String>),
    /// The session was used, so that it does not lapse.
    Renewed(Result<(), AccountError>),
    DragWindow(Window),
    CloseWindow(Window),
    Minimize(Window),
    ToggleMaximize(Window),
    /// The pointer pulls at an edge of the client window.
    Resize(Edge),
    ResizeNotes(Edge),
    /// News of the pane in the window with patch notes.
    Notes(window::Id, WebEvent),
    ReloadNotes,
    NotesInBrowser,
    /// A window has another size, so it may be maximised or no longer.
    Resized(window::Id, Size),
    Maximized(window::Id, bool),
    /// One of openbnet's windows has the keyboard again.
    Focused,
    /// One of openbnet's windows is gone, closed by the user or by openbnet.
    WindowClosed(window::Id),
    /// The desktop asks a window to close.
    CloseRequested(window::Id),
    /// Once a minute: "updated 5 minutes ago" keeps up, and what is due
    /// runs.
    Tick,
}

/// Tells of a file of status texts, for finding out how those with a place
/// for a value are filled: see `link::FIELDS_VARIABLE`. They are Blizzard's
/// public texts, about nobody.
fn print_status_texts(file: &crate::rich_presence::File, table: &crate::rich_presence::Table) {
    let name = openbnet_social::presence::program_code(file.program);
    let open = crate::rich_presence::Texts::with_places(table);
    eprintln!(
        "openbnet: status texts of {name} {:#x}: {} texts, {} with a place for a value",
        file.stream,
        table.len(),
        open.len(),
    );
    for (id, text) in open.into_iter().take(12) {
        eprintln!("openbnet:   text {id}: {text}");
    }
}

/// Seconds since the Unix epoch.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub struct App {
    pub settings: Settings,
    /// openbnet's windows, as they were opened and are now.
    shapes: HashMap<window::Id, Shape>,
    pub paths: Paths,
    pub(crate) transport: HttpTransport,
    /// For pictures, news and pages.
    pub(crate) web_transport: WebTransport,
    /// The GIFs in memory, for the chats.
    pub gifs: crate::giphy::Store,
    pub page: Page,
    /// Every game there is.
    pub shelf: Shelf,
    /// The game whose page showed last.
    pub title: &'static Title,
    /// What the library shows.
    pub collection: Collection,
    pub search: String,
    /// The favorites that do not fit the bar show below it.
    pub bar_open: bool,
    pub web: Web,
    /// `None` until there has been a window to find out with.
    pub shaders: Option<bool>,
    /// The user was told why links into the shop open in the browser.
    told_no_pane: bool,
    /// Live builds by (product, region).
    pub live: HashMap<(String, Region), Live>,
    pub installs: HashMap<String, Installed>,
    /// What each game is doing, by product. A game with several game
    /// accounts, such as World of Warcraft, can also run on another one at
    /// the same time, in the same prefix: that one is under
    /// `<product>/<license key>`, see [`App::instance`].
    pub launching: HashMap<String, Launching>,
    /// The game account the game under its product plays on.
    first_license: HashMap<String, String>,
    /// The game whose editor its version menu has chosen, see
    /// [`App::shows_editor`].
    editor_shown: Option<&'static str>,
    /// The programs of each start of a game that runs, by its key in
    /// [`App::launching`].
    game_programs: HashMap<String, openbnet_runner::running::Programs>,
    /// Oldest first.
    pub toasts: Vec<Toast>,
    /// What is wrong with the games, by address.
    alerts: HashMap<String, news::Alert>,
    /// By the address of the game's page in the shop.
    ratings: HashMap<String, news::RatingState>,
    /// What the publisher announces, also what the user cleared.
    announcements: Vec<HomeCard>,
    pub news_fetch: Fetch,
    pub downloads: Downloads,
    /// The dialog about installing, if it is open.
    pub install: Option<Dialog>,
    pub key_dialog: Option<installer::KeyDialog>,
    /// The running download that the user asked to cancel and remove.
    pub removing_download: Option<&'static str>,
    pub modify: Option<installer::ModifyDialog>,
    pub remove: Option<installer::RemoveDialog>,
    next_toast: u64,
    /// `None` until resolved.
    pub umu: Option<Result<String, String>>,
    /// `None` until probed; see [`crate::display`].
    pub display: Option<crate::display::DisplayInfo>,
    /// The renderer in use and what it draws with, as iced reports them, such
    /// as `Vulkan` and the GPU's name, or `tiny-skia` and `CPU`. `None` until
    /// the About page has asked.
    pub renderer: Option<(String, String)>,
    /// A folder dialog is open.
    pub locating: bool,
    /// What the login server said when asked for the login of a game the
    /// account has only through Xbox Game Pass, if anything, by title id.
    pub game_pass: BTreeMap<&'static str, GamePass>,
    /// Which window shows and what runs; see [`Flow`].
    pub flow: Flow,
    /// Steps the ring in the login window has turned.
    pub spins: u32,
    /// The account signed in, or last signed in. `None` after logging out.
    pub account: Option<AccountState>,
    store: Account,
    /// Whether openbnet has the program that signs games in.
    pub has_helper: Option<bool>,
    /// The game the user is asked to sign in to before it starts.
    game_sign_in: Option<GameSignIn>,
    /// Play was pressed before the library, which says how to sign in to the
    /// game, was there.
    play_later: Option<&'static str>,
    /// To be started when the download in its folder has stopped, and whether
    /// it is to be signed in.
    play_after: Option<(&'static str, bool)>,
    /// What a desktop icon was clicked for, until it can be started.
    asked_to_play: Option<String>,
    /// The user went on with a download while playing.
    loads_in_game: bool,
    /// Builds offered ahead of their release, by product code.
    ahead: HashMap<String, String>,
    /// "Scan for Games", over the settings.
    pub scan_dialog: Option<downloading::ScanDialog>,
    /// This start has looked for games already.
    scanned: bool,
    #[cfg(test)]
    starts: Vec<(String, Option<Login>)>,
    #[cfg(test)]
    notices: Vec<String>,
    /// What the social side raised, and how.
    #[cfg(test)]
    pub alerted: Vec<(crate::alerts::Category, crate::alerts::Decision)>,
    /// Set to stop the sign-in that is running.
    cancel_sign_in: Option<Arc<AtomicBool>>,
    client_window: Option<window::Id>,
    notes: Option<Notes>,
    login_window: Option<window::Id>,
    /// The questions of the first start, while they are asked, and their
    /// window.
    pub setup: Option<crate::setup::Setup>,
    setup_window: Option<window::Id>,
    /// What [`Message::AccountLoaded`] brought meanwhile.
    loaded_early: Option<Result<SavedAccount, String>>,
    /// Whether the client window is.
    pub maximized: bool,
    pub menu: Option<Menu>,
    /// The list of regions in the menu next to Play is open.
    pub region_menu: bool,
    pub settings_open: bool,
    /// The sections open under Settings › Game Settings, by product.
    pub games_open: std::collections::BTreeSet<&'static str>,
    /// The languages of the installed games, once looked up, by product.
    pub game_languages: BTreeMap<String, backend::GameLanguages>,
    /// The titles whose "Additional command line arguments" are switched on
    /// and may be empty.
    pub options_on: std::collections::BTreeSet<&'static str>,
    /// The client is signed in without its window: in the system tray.
    pub hidden: bool,
    /// The desktop shows icons in a system tray.
    pub has_tray: bool,
    /// Seconds until the client closes for a game.
    pub closing: Option<u8>,
    /// To start without the window.
    start_hidden: bool,
    /// The client window was not open yet.
    first_open: bool,
    /// The tour of the window, while it shows.
    pub tour: Option<crate::tour::Tour>,
    pub settings_page: SettingsPage,
    /// The account safety guide, for Settings › Safety.
    pub safety_guide: Vec<crate::view::safety::Part>,
    /// What Settings › Voice Chat shows that is not saved.
    pub voice: crate::voice::Voice,
    /// Voice chat.
    pub calling: calling::Calling,
    /// The sounds of voice chat that were due, and whether the settings let
    /// them be.
    #[cfg(test)]
    pub cues: Vec<(crate::cues::Cue, bool)>,
    /// The sections open under Settings › Notifications.
    pub notify_open: std::collections::BTreeSet<crate::alerts::Section>,
    /// "Reset to Defaults" of that page asks first.
    pub reset_asked: bool,
    /// Switching Battle.net's services on asks first: what it means shows.
    pub services_asked: bool,
    /// The services are on, but the login server has no login of this
    /// account that it takes: signing in again makes one.
    pub friends_need_sign_in: bool,
    /// openbnet starts, and the client opens once the login server has said
    /// whether it takes the stored login.
    login_wait: bool,
    /// The account signed in somewhere else, which ended the connection:
    /// openbnet stays offline until the user goes online.
    pub signed_in_elsewhere: bool,
    /// The question about that shows.
    pub elsewhere_asked: bool,
    /// "Changes saved" shows, until the message with this number.
    pub saved_shown: Option<u64>,
    saved_count: u64,
    /// What the taskbar was told last.
    taskbar_told: Option<Option<usize>>,
    /// The unread conversations at sign-in were told of.
    unread_told: bool,
    /// The block list, over the settings.
    pub list_dialog: Option<ListDialog>,
    /// The friends list's own window, while undocked.
    pub friends_window: Option<window::Id>,
    pub sent_requests: Option<SentRequests>,
    pub report: Option<ReportDialog>,
    /// What is written in the report dialog.
    pub report_text: iced::widget::text_editor::Content,
    /// What is written in a description box of the Chats and Groups
    /// window's dialogs.
    pub dialog_text: iced::widget::text_editor::Content,
    /// The window of chats and groups, and what it shows.
    /// Who the account blocked, as `(account, BattleTag)`, for the
    /// menus that offer "Unblock"; asked for when one opens.
    pub blocked: Vec<(u64, String)>,
    pub chats: chat::Chats,
    /// The account's notifications, as the bell shows them.
    pub notifications: notifications::Notifications,
    /// The notification whose "…" menu is open.
    pub notification_more: Option<notifications::Id>,
    /// The connection for friends and notifications, while it runs.
    link: Option<std::sync::mpsc::Sender<link::Request>>,
    /// The friends, once the friends service has told them.
    pub friends: Option<Vec<friends::Friend>>,
    pub friend_filter: String,
    /// The friend whose card shows.
    pub friend_card: Option<FriendCard>,
    pub friend_menu: Option<FriendMenu>,
    pub add_friend: Option<AddFriend>,
    pub avatar_picker: Option<AvatarPicker>,
    /// The played games of Game Pass whose shop answer was told; see
    /// [`App::tell_played_game_pass`].
    told_game_pass: BTreeSet<&'static str>,
    pub profile: Option<ProfileWindow>,
    pub friends_of: Option<FriendsOf>,
    pub friend_dialog: Option<FriendDialog>,
    /// The installed Protons, looked up whenever the settings open.
    pub protons: Option<Vec<Proton>>,
    /// Counts the edits of launch options.
    options_edits: u64,
    lookups: Queue,
    /// When the live versions were last looked up, and when the session was
    /// last used.
    last_check: Option<u64>,
    last_renewal: Option<u64>,
    content: Content,
    /// How the publisher presents the games. `None` until a catalog is
    /// there, if only a cached one.
    pub presentations: Option<Arc<Presentations>>,
    pub catalog: Fetch,
    /// Game pages by content id.
    pub pages: HashMap<String, PageState>,
    /// How the games with a CD key look, from the shop's pages of them,
    /// whose features are in `pages` under [`Classic::page`].
    pub shop_presentations: BTreeMap<&'static str, Presentation>,
    pub mine: Mine,
    /// When the library was last asked for, in seconds since the Unix epoch.
    last_look: Option<u64>,
    /// The library is to be fetched as soon as the session is free.
    library_due: bool,
    /// When to look at the account once more after a visit to the shop, in
    /// seconds since the Unix epoch.
    second_look: Option<u64>,
    /// The shop was opened in the browser, and the user is not back yet.
    shop_outside: bool,
    pub gallery: Gallery,
    /// The avatars of friends and of the account.
    pub avatars: crate::avatars::Avatars,
    /// What friends do in their games, in words.
    pub status_texts: crate::rich_presence::Texts,
    pub carousel: Carousel,
    /// The banner that makes room for the one showing.
    pub leaving: Option<Leaving>,
    /// Content id of the page the carousel belongs to.
    carousel_page: Option<String>,
    pub home: HomeState,
    pub heroes: Heroes,
    /// How far the rows of the home page are scrolled.
    row_offsets: HashMap<usize, f32>,
    /// Whether [`App::load_sale`] has been.
    sale_asked: bool,
    /// How far down a game's page is.
    pub news_offset: f32,
}

/// Names openbnet's windows to the desktop (the Wayland app id), so they
/// group under one entry and match an `openbattlenet.desktop` file.
fn platform_window() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific {
        application_id: "openbattlenet".to_owned(),
        ..Default::default()
    }
}

fn close_window<T: 'static + Send>(id: window::Id) -> Task<T> {
    parent::closing(id);
    window::close(id)
}

/// A window that openbnet draws the frame of.
/// Why a friend request was refused, as the official client says it. The
/// server's codes are told apart as they become known.
fn refused_request(code: Option<u32>, target: &str) -> String {
    let _ = target;
    match code {
        Some(code) => t!("Sorry, your friend request could not be sent (code {code}).", code = code),
        None => t!("Sorry, your friend request could not be sent.").to_owned(),
    }
}

/// A window's size now, and its smallest, in the units its view is made in:
/// those of an interface size of 100 %.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    size: Size,
    min: Option<Size>,
}

fn own_window(size: Size, min_size: Size, resizable: bool) -> window::Settings {
    let icon = notify::rasterize(crate::ICON, 64)
        .and_then(|(width, height, rgba)| window::icon::from_rgba(rgba, width, height).ok());
    window::Settings {
        size,
        min_size: Some(min_size),
        position: window::Position::Centered,
        resizable,
        decorations: false,
        // See-through for the rounded corners; OPENBNET_OPAQUE=1 gives
        // solid windows, to tell whether the desktop treats the two apart.
        transparent: std::env::var_os("OPENBNET_OPAQUE").is_none(),
        icon,
        platform_specific: platform_window(),
        ..window::Settings::default()
    }
}

impl App {
    /// State from settings without any I/O.
    pub fn new(mut settings: Settings, paths: Paths) -> App {
        settings.migrate();
        let shelf = Shelf::default();
        let title = settings
            .selected_title
            .as_deref()
            .and_then(|id| shelf.title(id))
            .unwrap_or(&TITLES[0]);
        let installs = settings
            .installs
            .keys()
            .map(|product| (product.clone(), Installed::Checking))
            .collect();
        // Tests must not touch the keyring of whoever runs them.
        let store = if cfg!(test) {
            Account::in_files(&paths.data_dir)
        } else {
            Account::new(&paths.data_dir)
        };
        store.use_services(settings.client.online_services);
        look::set(settings.client.layout);
        let transport = HttpTransport::new();
        let web_transport = WebTransport::new(transport.clone());
        let cache = paths.cache_dir.join("content");
        let content = Content::with_transport(&cache, Arc::new(web_transport.clone()));
        let downloads = Downloads::restore(&settings.downloads);
        App {
            settings,
            shapes: HashMap::new(),
            paths,
            transport,
            web_transport,
            gifs: crate::giphy::Store::default(),
            page: Page::Home,
            shelf,
            title,
            collection: Collection::default(),
            search: String::new(),
            bar_open: false,
            web: Web::default(),
            shaders: None,
            told_no_pane: false,
            live: HashMap::new(),
            installs,
            launching: HashMap::new(),
            first_license: HashMap::new(),
            game_programs: HashMap::new(),
            editor_shown: None,
            toasts: Vec::new(),
            alerts: HashMap::new(),
            ratings: HashMap::new(),
            announcements: Vec::new(),
            news_fetch: Fetch::default(),
            downloads,
            install: None,
            key_dialog: None,
            removing_download: None,
            modify: None,
            remove: None,
            next_toast: 0,
            umu: None,
            display: None,
            renderer: None,
            locating: false,
            game_pass: BTreeMap::new(),
            flow: Flow::default(),
            spins: 0,
            account: None,
            store,
            has_helper: None,
            game_sign_in: None,
            play_later: None,
            play_after: None,
            asked_to_play: None,
            loads_in_game: false,
            ahead: HashMap::new(),
            scan_dialog: None,
            scanned: false,
            #[cfg(test)]
            starts: Vec::new(),
            #[cfg(test)]
            notices: Vec::new(),
            #[cfg(test)]
            alerted: Vec::new(),
            cancel_sign_in: None,
            client_window: None,
            notes: None,
            login_window: None,
            setup: None,
            setup_window: None,
            loaded_early: None,
            maximized: false,
            menu: None,
            region_menu: false,
            settings_open: false,
            games_open: Default::default(),
            game_languages: BTreeMap::new(),
            options_on: Default::default(),
            hidden: false,
            has_tray: true,
            closing: None,
            start_hidden: false,
            first_open: true,
            tour: None,
            settings_page: SettingsPage::default(),
            safety_guide: crate::view::safety::guide(),
            voice: crate::voice::Voice::default(),
            calling: calling::Calling::default(),
            #[cfg(test)]
            cues: Vec::new(),
            notify_open: [crate::alerts::Section::Friends].into(),
            reset_asked: false,
            services_asked: false,
            friends_need_sign_in: false,
            login_wait: false,
            signed_in_elsewhere: false,
            elsewhere_asked: false,
            saved_shown: None,
            saved_count: 0,
            taskbar_told: None,
            unread_told: false,
            list_dialog: None,
            friends_window: None,
            sent_requests: None,
            report: None,
            report_text: iced::widget::text_editor::Content::new(),
            dialog_text: iced::widget::text_editor::Content::new(),
            notifications: notifications::Notifications::new(),
            notification_more: None,
            // The list at the left opens with names, as in the official client.
            blocked: Vec::new(),
            chats: chat::Chats { expanded: true, ..chat::Chats::default() },
            link: None,
            friends: None,
            friend_filter: String::new(),
            friend_card: None,
            friend_menu: None,
            add_friend: None,
            avatar_picker: None,
            told_game_pass: BTreeSet::new(),
            profile: None,
            friends_of: None,
            friend_dialog: None,
            protons: None,
            options_edits: 0,
            lookups: Queue::default(),
            last_check: None,
            last_renewal: None,
            content,
            presentations: None,
            catalog: Fetch::default(),
            pages: HashMap::new(),
            shop_presentations: BTreeMap::new(),
            mine: Mine::default(),
            last_look: None,
            library_due: false,
            second_look: None,
            shop_outside: false,
            gallery: Gallery::default(),
            avatars: crate::avatars::Avatars::default(),
            status_texts: crate::rich_presence::Texts::default(),
            carousel: Carousel::default(),
            leaving: None,
            carousel_page: None,
            home: HomeState::default(),
            heroes: Heroes::default(),
            row_offsets: HashMap::new(),
            sale_asked: false,
            news_offset: 0.0,
        }
    }

    pub fn boot() -> (App, Task<Message>) {
        let paths = Paths::discover();
        let mut app = App::new(Settings::load(&paths.settings), paths);
        app.start_hidden = std::env::args().any(|argument| argument == "--minimized");
        app.asked_to_play = crate::instance::wanted();
        app.apply_limits();
        // It may have been switched off in the desktop's own settings.
        app.settings.client.autostart = crate::autostart::is_enabled();

        let check = app.read_installs();

        let data_dir = app.paths.data_dir.clone();
        let umu = Task::perform(
            backend::blocking(move || backend::describe_umu(&data_dir)),
            Message::UmuResolved,
        );

        let display = Task::perform(
            backend::blocking(|| Ok(crate::display::probe())),
            Message::DisplayProbed,
        );

        let store = app.store.clone();
        let account = Task::perform(
            backend::blocking(move || Ok(backend::saved_account(&store))),
            Message::AccountLoaded,
        );

        let data_dir = app.paths.data_dir.clone();
        let protons = Task::batch([find_protons(), app.look_for_latest_proton()]);
        let helper = Task::perform(
            backend::blocking(move || Ok(login::install_helper(&data_dir).is_some())),
            |found| Message::HelperChecked(found.unwrap_or(false)),
        );

        // For looking at the chat window without an account, in debug builds.
        #[cfg(debug_assertions)]
        let helper = if std::env::var_os("OPENBNET_DEMO_CHAT").is_some() {
            let mut app = app;
            app.chats.conversation_mut(1, "Pat#1234");
            let line = |own, text: &str| chat::Line {
                author: if own { 0 } else { 1 },
                name: if own { "Me" } else { "Pat" }.to_owned(),
                own,
                text: text.to_owned(),
                time: unix_now(),
                sending: false,
                gifs: Vec::new(),
            };
            app.chats.add(chat::Room::Whisper(1), line(false, "test"));
            app.chats.add(chat::Room::Whisper(1), line(true, "hello"));
            app.chats.add(chat::Room::Whisper(1), line(true, "😀"));
            app.chats.emoji = Some(chat::Room::Whisper(1));
            let open = app.open_chats(Some(chat::Room::Whisper(1)));
            return (app, Task::batch([check, umu, account, protons, helper, open]));
        } else {
            helper
        };
        let setup = if app.settings.set_up { Task::none() } else { app.ask_setup() };
        (app, Task::batch([check, umu, display, account, protons, helper, setup]))
    }

    /// Asks the questions of the first start. Nobody signs in before they
    /// are answered.
    fn ask_setup(&mut self) -> Task<Message> {
        self.setup = Some(crate::setup::Setup::new(&self.settings));
        self.look_for_network();
        let size = crate::view::SETUP_SIZE;
        let (id, open) = self.open_window(own_window(size, size, false));
        self.setup_window = Some(id);
        open.discard()
    }

    fn setup_event(&mut self, event: crate::setup::Event) -> Task<Message> {
        use crate::setup::Event;
        if event == Event::Safety {
            return open_in_browser(crate::setup::SAFETY.to_owned());
        }
        let Some(setup) = &mut self.setup else { return Task::none() };
        let done = setup.update(event, self.calling.offline);
        // The window shows what the choice looks like.
        look::set(setup.layout);
        if done { self.finish_setup() } else { Task::none() }
    }

    /// Keeps the answers, and starts as ever.
    fn finish_setup(&mut self) -> Task<Message> {
        let Some(setup) = self.setup.take() else { return Task::none() };
        self.menu = None;
        self.settings.set_up = true;
        self.settings.client.layout = setup.layout;
        self.settings.client.online_services = setup.services() == Some(true);
        let mut tasks = vec![
            self.apply_services(),
            self.voice_from_setup(setup.voice() == Some(true)),
            self.save(),
        ];
        tasks.extend(self.setup_window.take().map(close_window));
        if let Some(result) = self.loaded_early.take() {
            tasks.push(self.update(Message::AccountLoaded(result)));
        }
        Task::batch(tasks)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            crate::instance::asks().map(Message::ShowAgain),
            window::close_events().map(Message::WindowClosed),
            window::close_requests().map(Message::CloseRequested),
            tray_events(),
            window::resize_events().map(|(id, size)| Message::Resized(id, size)),
            iced::event::listen_with(|event, status, _| match (event, status) {
                (Input::Window(window::Event::Focused), _) => Some(Message::Focused),
                (
                    Input::Keyboard(keyboard::Event::KeyPressed {
                        key: keyboard::Key::Named(keyboard::key::Named::Escape),
                        ..
                    }),
                    iced::event::Status::Ignored,
                ) => Some(Message::Escape),
                _ => None,
            }),
        ];
        if self.client_window.is_some() {
            all.push(iced::time::every(Duration::from_secs(60)).map(|_| Message::Tick));
        } else if self.hidden {
            let timer = iced::time::every(Duration::from_secs(60));
            all.push(timer.map(|_| Message::Downloading(downloading::Event::Check)));
        }
        // The invite links' time left counts down.
        let counting = match &self.chats.dialog {
            Some(chat::Dialog::Invite { link_tab, link, .. }) => {
                *link_tab && matches!(link, chat::InviteLink::Ready { .. })
            }
            Some(chat::Dialog::GroupSettings(settings)) => {
                settings.section == chat::Section::InviteLinks
            }
            _ => false,
        };
        if counting {
            all.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Redraw));
        }
        // GIFs move, in the chat windows.
        let chatting = self.chats.window.is_some() || !self.chats.popouts.is_empty();
        if chatting && self.gifs.moving {
            let timer = iced::time::every(Duration::from_millis(40));
            all.push(timer.map(|_| Message::Gif(crate::giphy::Event::Frame)));
        }
        if self.downloads.is_busy() {
            let timer = iced::time::every(Duration::from_millis(500));
            all.push(timer.map(|_| Message::TurnDownloads));
        }
        let counting = self.install.as_ref().is_some_and(|dialog| dialog.counting);
        if self.flow.login() == Some(&model::Login::Checking) || counting {
            all.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Spin));
        }
        let banners = self.banners();
        if self.client_window.is_some()
            && self.page == Page::Game
            && self.carousel.rotates(banners)
        {
            // The banner is part of the timer's identity, so every banner
            // gets its full time, also one chosen by hand.
            let current = self.carousel.current(banners);
            let timer = iced::time::every(news::ROTATION)
                .with((self.title.id, current))
                .map(|((_, index), _)| Message::Turn(Turn::Elapsed(index)));
            all.push(timer);
        }
        let voice_shown = self.settings_open && self.settings_page == SettingsPage::VoiceChat;
        all.push(self.voice.subscription(&self.settings.voice, voice_shown));
        let voice_asked = self.setup.as_ref().is_some_and(|s| s.step == crate::setup::Step::Voice);
        all.push(self.calling.subscription(&self.settings.voice, voice_shown || voice_asked));
        if let Some(wanted) = self.shortcuts(voice_shown) {
            all.push(Subscription::run_with(wanted, crate::shortcuts::run));
        }
        Subscription::batch(all)
    }

    pub fn title(&self, id: window::Id) -> String {
        if Some(id) == self.setup_window {
            t!("Welcome to OpenBattlenet").to_owned()
        } else if Some(id) == self.login_window {
            t!("Sign in · OpenBattlenet").to_owned()
        } else if let Some(notes) = self.notes.as_ref().filter(|notes| notes.window == id) {
            t!("Patch Notes for {name} · OpenBattlenet", name = notes.name)
        } else if Some(id) == self.chats.window {
            t!("Chats and Groups · OpenBattlenet").to_owned()
        } else if Some(id) == self.window(Window::AddFriend) {
            t!("Add a Friend · OpenBattlenet").to_owned()
        } else if Some(id) == self.window(Window::AvatarPicker) {
            t!("Select an Avatar · OpenBattlenet").to_owned()
        } else if Some(id) == self.friends_window {
            t!("Friends · OpenBattlenet").to_owned()
        } else if Some(id) == self.window(Window::SentRequests) {
            t!("Sent Friend Requests · OpenBattlenet").to_owned()
        } else if let Some(profile) = self.profile.as_ref().filter(|p| p.window == id) {
            t!("{name} · OpenBattlenet", name = self.profile_name(profile))
        } else if let Some(of) = self.friends_of.as_ref().filter(|of| of.window == id) {
            t!("Friends of {name} · OpenBattlenet", name = of.name)
        } else if let Some(popout) = self.chats.popout_of(id) {
            let name = self.chats.conversation(popout.peer).map_or("", |c| c.battle_tag.as_str());
            t!("{name} · OpenBattlenet", name = name.split('#').next().unwrap_or_default())
        } else if matches!(self.page, Page::Web(_)) && !self.web.title.is_empty() {
            t!("{name} · OpenBattlenet", name = strip::ellipsis(&self.web.title, 80))
        } else {
            "OpenBattlenet".to_owned()
        }
    }

    pub fn view(&self, id: window::Id) -> iced::Element<'_, Message> {
        if Some(id) == self.client_window {
            crate::view::client(self)
        } else if let (true, Some(setup)) = (Some(id) == self.setup_window, &self.setup) {
            crate::view::setup(self, setup)
        } else if let (true, Some(login)) = (Some(id) == self.login_window, self.flow.login()) {
            crate::view::login(self, login)
        } else if let Some(notes) = self.notes.as_ref().filter(|notes| notes.window == id) {
            crate::view::notes(notes)
        } else if Some(id) == self.chats.window {
            crate::view::chats(self)
        } else if let Some(popout) = self.chats.popout_of(id) {
            crate::view::popout(self, *popout)
        } else if let Some(add) = self.add_friend.as_ref().filter(|add| add.window == id) {
            crate::view::add_friend(self, add)
        } else if let Some(picker) = self.avatar_picker.as_ref().filter(|p| p.window == id) {
            crate::view::avatar_picker(self, picker)
        } else if Some(id) == self.friends_window {
            crate::view::friends_window(self)
        } else if let Some(sent) = self.sent_requests.as_ref().filter(|s| s.window == id) {
            crate::view::sent_requests(self, sent)
        } else if let Some(profile) = self.profile.as_ref().filter(|p| p.window == id) {
            crate::view::profile(self, profile)
        } else if let Some(of) = self.friends_of.as_ref().filter(|of| of.window == id) {
            crate::view::friends_of(self, of)
        } else {
            // A window being closed may still be drawn once.
            iced::widget::space().into()
        }
    }

    /// The library to judge ownership by, once loaded.
    pub fn library(&self) -> Option<&Library> {
        self.account.as_ref()?.library.as_ref()
    }

    pub fn variant(&self) -> &'static Variant {
        self.variant_of(self.title)
    }

    /// The version that the tab of `title` shows.
    pub fn variant_of(&self, title: &Title) -> &'static Variant {
        let remembered = self.settings.variants.get(title.id);
        model::remembered_variant(title, remembered.map(String::as_str))
    }

    /// Game accounts to choose from for the shown version.
    pub fn licenses(&self) -> Vec<&License> {
        // The editor plays on no account.
        if self.shows_editor(self.product()) {
            return Vec::new();
        }
        model::licenses(self.library(), self.title, self.variant())
    }

    /// Which of `licenses` is chosen for `product`.
    pub fn selected_license<'a>(
        &self,
        product: &str,
        licenses: &[&'a License],
    ) -> Option<&'a License> {
        let remembered = self.settings.licenses.get(product);
        model::selected_license(
            licenses,
            remembered.map(String::as_str),
            self.settings.region,
        )
    }

    /// The ids of the favorites, also of games there is no word of (now).
    fn favorite_ids(&self) -> &[String] {
        self.settings.favorites.as_deref().unwrap_or_default()
    }

    /// The games in the favorites bar, in order.
    pub fn favorites(&self) -> Vec<&'static Title> {
        self.favorite_ids().iter().filter_map(|id| self.shelf.title(id)).collect()
    }

    pub fn is_favorite(&self, title: &Title) -> bool {
        self.favorite_ids().iter().any(|id| id == title.id)
    }

    /// The games that the arrows go through: the favorites, then all others.
    fn tour(&self) -> Vec<&'static Title> {
        let mut tour = self.favorites();
        let others = self.shelf.entries().iter().map(|entry| entry.title);
        tour.extend(others.filter(|title| !self.is_favorite(title)));
        tour
    }

    pub fn is_installed(&self, title: &Title) -> bool {
        title.own_variants().any(|variant| self.is_present(variant.product))
    }

    /// The games of a collection, in the order of the catalog.
    pub fn collection(&self, collection: Collection) -> Vec<&shelf::Entry> {
        let has = |entry: &&shelf::Entry| self.is_in(collection, entry);
        self.shelf.entries().iter().filter(has).collect()
    }

    fn is_in(&self, collection: Collection, entry: &shelf::Entry) -> bool {
        let player = Player {
            library: self.library(),
            favorites: self.favorite_ids(),
            installed: &|title| self.is_installed(title),
            bought: &|title| self.shop_says_owned(title),
        };
        player.has(collection, entry)
    }

    /// The games on the library page: those found, or the collection.
    pub fn covers(&self) -> Vec<&shelf::Entry> {
        let search = self.search.trim();
        let mut entries = if search.is_empty() {
            self.collection(self.collection)
        } else {
            let found = |entry: &&shelf::Entry| shelf::matches(entry.name(), search);
            self.shelf.entries().iter().filter(found).collect()
        };
        self.sort().apply(&mut entries, &self.settings.last_played);
        if self.settings.only_not_owned && self.offers_not_owned() {
            entries.retain(|entry| !self.is_in(Collection::Mine, entry));
        }
        if self.settings.only_game_pass {
            entries.retain(|entry| entry.in_game_pass());
        }
        entries
    }

    /// Whether the library can list only the games the player does not
    /// have: not among their own.
    pub fn offers_not_owned(&self) -> bool {
        !self.shows_own_games()
    }

    /// Whether the library shows what is the player's, rather than what there
    /// is.
    fn shows_own_games(&self) -> bool {
        self.search.trim().is_empty() && Collection::OWN.contains(&self.collection)
    }

    /// The orders to choose from for the games showing in the library.
    pub fn sorts(&self) -> &'static [Sort] {
        if self.shows_own_games() { Sort::OWN } else { Sort::GENERAL }
    }

    /// Order of the games showing in the library.
    pub fn sort(&self) -> Sort {
        if self.shows_own_games() {
            self.settings.sort
        } else {
            self.settings.general_sort.unwrap_or(Sort::Featured)
        }
    }

    /// The links above the page of the game showing: buttons, and the menu.
    pub fn links(&self) -> (Vec<&Link>, Vec<&Link>) {
        let links = self.shown().map_or(&[][..], |shown| &shown.links);
        news::split_links(links, |link| self.is_offered(link))
    }

    /// What the dialog about the version for phones shows.
    pub fn phone(&self) -> Option<&Code> {
        let shown = self.shown().filter(|_| self.menu == Some(Menu::Phone));
        shown?.links.iter().find_map(|link| link.code.as_ref())
    }

    /// Whether the account lacks what `link` offers. An upgrade is only for
    /// those who have the game. Nothing is offered before the shop answered.
    fn is_offered(&self, link: &Link) -> bool {
        let card = news::shop_product(&link.url).and_then(|name| self.mine.cards.get(name));
        let upgrade = link.id.split('_').any(|word| word == "upgrade");
        let has_game = || self.has_game(self.title) == Some(true);
        // Who has a smaller edition has the product, and yet can upgrade it.
        card.is_some_and(|card| !card.owned || card.upgrade) && (!upgrade || has_game())
    }

    /// Names in the shop of what comes with the game: its own page, and the
    /// larger editions that its green buttons offer.
    fn shop_names<'a>(&'a self, title: &Title) -> impl Iterator<Item = &'a str> + use<'a> {
        let shown = self.presentation(self.variant_of(title).product);
        let own = shown.and_then(|shown| shown.starter.product.as_deref());
        let links = shown.map_or(&[][..], |shown| &shown.links);
        let upgrades = links.iter().filter(|link| link.offer && link.id.contains("upgrade"));
        own.into_iter().chain(upgrades.filter_map(|link| news::shop_product(&link.url)))
    }

    fn shop_says_owned(&self, title: &Title) -> bool {
        let has = |name| self.mine.cards.get(name).is_some_and(|card| card.owned);
        self.shop_names(title).any(has)
    }

    /// Whether the account has a game; `None` while that is not known.
    pub fn has_game(&self, title: &Title) -> Option<bool> {
        let library = self.library();
        let entry = self.shelf.get(title.id);
        // The classic games with a CD key say nothing about the account.
        let is_there = |variant: &Variant| {
            classic::find(variant.product).is_none() && self.is_present(variant.product)
        };
        if title.own_variants().any(is_there)
            || library.zip(entry).is_some_and(|(library, entry)| entry.is_bought(library))
            || self.shop_says_owned(title)
        {
            return Some(true);
        }
        let name = self.presentation(self.variant_of(title).product)?.starter.product.as_ref()?;
        let answered = self.mine.cards.contains_key(name) || self.mine.silent.contains(name);
        (library.is_some() && answered).then_some(false)
    }

    /// Whether the page of the open game waits for the shop to say whether
    /// the account has it.
    pub fn is_finding_out(&self) -> bool {
        self.mine.waiting > 0
            && self.shaders == Some(true)
            && self.has_game(self.title).is_none()
            && self.library().is_some()
            && self.shop_names(self.title).next().is_some()
    }

    /// What the open game shows to those who do not have it.
    pub fn starter(&self) -> Option<&content::Starter> {
        // A game in Game Pass is shown as one of the account's own, to install.
        let lacks = self.has_game(self.title) == Some(false) && !self.in_game_pass(self.title);
        lacks.then(|| self.presentation(self.product()).map(|shown| &shown.starter))?
    }

    /// The shop's page in the place of the news.
    fn game_web_page(&self) -> Option<WebPage> {
        if self.shaders != Some(true) || self.no_pane().is_some() {
            return None;
        }
        let page = WebPage::Game(shelf::intern(self.starter()?.url.as_ref()?));
        let failed = self.web.tab == Some(page) && self.web.failure.is_some();
        (!failed).then_some(page)
    }

    /// Prints why the green buttons of the open game are there or not.
    fn explain_offers(&self) {
        let Some(shown) = self.shown() else {
            return;
        };
        let entry = self.shelf.get(self.title.id);
        let in_library = self.library().zip(entry).map(|(library, entry)| entry.is_owned(library));
        for link in shown.links.iter().filter(|link| link.offer) {
            let name = news::shop_product(&link.url);
            let card = name.and_then(|name| self.mine.cards.get(name));
            eprintln!(
                "openbnet: offer {} of {}: product {name:?}, owned {:?}, upgrade {:?}, \
                 game in library {in_library:?}, installed {}, shown {}",
                link.id,
                self.title.id,
                card.map(|card| card.owned),
                card.map(|card| card.upgrade),
                self.is_installed(self.title),
                self.is_offered(link),
            );
        }
    }

    pub fn row_offset(&self, row: usize) -> f32 {
        self.row_offsets.get(&row).copied().unwrap_or_default()
    }

    /// Where an arrow leads.
    pub fn neighbour(&self, step: Step) -> Option<&'static Title> {
        strip::neighbour(&self.tour(), self.title.id, step, |title| self.is_installed(title))
    }

    /// The pane, if an arrow goes through its pages rather than the games.
    fn turns_page(&self, step: Step) -> Option<&openbnet_pane::Pane> {
        let there_is = match step {
            Step::Back => self.web.back,
            Step::Forward => self.web.forward,
        };
        let pane = self.web.pane.as_deref()?;
        // What came before the page of one game can be that of another.
        let has_history = !matches!(self.web_page(), None | Some(WebPage::Game(_)));
        (has_history && there_is).then_some(pane)
    }

    /// Whether an arrow leads anywhere.
    pub fn can_go(&self, step: Step) -> bool {
        self.turns_page(step).is_some() || self.neighbour(step).is_some()
    }

    /// Why the publisher's pages cannot show inside the window.
    pub fn no_pane(&self) -> Option<&'static str> {
        if self.shaders == Some(false) {
            Some(t!("showing it here needs a graphics card that OpenBattlenet can use"))
        } else if !openbnet_pane::is_installed() {
            Some(t!("the openbnet-webpane program, which shows web pages here, is not installed"))
        } else {
            None
        }
    }

    /// The page of the publisher's that is showing.
    pub fn web_page(&self) -> Option<WebPage> {
        match self.page {
            Page::Web(page) => Some(page),
            Page::Home if self.has_web_home() => Some(WebPage::Home),
            Page::Game => self.game_web_page(),
            _ => None,
        }
    }

    /// Whether the home page is the publisher's rather than openbnet's own.
    fn has_web_home(&self) -> bool {
        let failed = self.web.tab == Some(WebPage::Home) && self.web.failure.is_some();
        self.shaders == Some(true) && self.no_pane().is_none() && !failed
    }

    fn is_present(&self, product: &str) -> bool {
        matches!(self.installs.get(product), Some(Installed::Present { .. }))
    }

    /// The card under the icon of `title`.
    pub fn hover_card(&self, title: &'static Title) -> strip::Card {
        let variant = self.variant_of(title);
        let product = variant.product;
        let details = self.is_present(product).then(|| {
            let published = self.presentation(product).and_then(|shown| shown.name.as_deref());
            let licenses = model::licenses(self.library(), title, variant);
            let license = self.selected_license(product, &licenses);
            let mut button = self.primary(product);
            if self.is_signing_in(product) {
                // The whole sentence does not fit there.
                button.label = t!("Signing in…");
            }
            strip::details(title, variant, published, license, button)
        });
        strip::Card {
            title: self.shelf.name_of(title).to_owned(),
            details,
        }
    }

    /// The live version of `product` in the chosen region.
    fn live_version(&self, product: &str) -> Option<&Live> {
        self.live.get(&(product.to_owned(), self.settings.region))
    }

    /// Whether the chosen region has `product`, as far as that is known.
    pub fn is_published(&self, product: &str) -> bool {
        self.live_version(product) != Some(&Live::Unpublished)
    }

    /// Whether the game of `product` can be had yet.
    pub fn is_out(&self, product: &str) -> bool {
        // What is not has no product, and the title's id stands in for one.
        self.shelf.get(product).is_none_or(shelf::Entry::is_out)
    }

    pub fn has_update(&self, product: &str) -> bool {
        updates::update_available(self.installs.get(product), self.live_version(product))
    }

    /// The installed products that have an update.
    pub fn updates(&self) -> Vec<&'static str> {
        let mut updates: Vec<_> = self
            .installs
            .keys()
            .filter(|product| self.has_update(product))
            .filter_map(|product| Some(self.shelf.title_for_product(product)?.1.product))
            .collect();
        updates.sort_unstable();
        updates
    }

    /// The announcements that the user has not cleared.
    pub fn whats_new(&self) -> impl Iterator<Item = &HomeCard> {
        let cleared = &self.settings.cleared_news;
        self.announcements.iter().filter(|card| !cleared.contains(news_id(card)))
    }

    pub fn has_unseen_news(&self) -> bool {
        self.whats_new().any(|card| !self.settings.seen_news.contains(news_id(card)))
    }

    /// The big button of `product`.
    pub fn primary(&self, product: &str) -> Primary {
        if !self.is_out(product) {
            return model::coming_soon();
        }
        if self.shows_editor(product) {
            return self.editor_primary(product);
        }
        // A game is being installed while its expansion is.
        let expansion = classic::expansion_of(product)
            .and_then(|expansion| self.launching.get(expansion.product))
            .filter(|state| **state == Launching::Installing);
        let chosen = self.launching.get(&self.chosen_instance(product));
        let launching = chosen.or(expansion).copied().unwrap_or_default();
        let installed = self.installs.get(product);
        let button = model::primary(installed, self.live_version(product), launching);
        if launching != Launching::Idle {
            return button;
        }
        // What comes ahead of its release does not change the game.
        let entry = self.downloads.get(product).filter(|entry| !entry.is_ahead());
        let button = match entry.map(|entry| (entry.kind(), entry.stage())) {
            None => button,
            // The old version works until it is time.
            Some(_) if entry.is_some_and(|entry| self.waits_for_hours(entry).is_some()) => {
                Primary { label: t!("Play"), press: Some(Press::Play) }
            }
            Some((kind, stage)) if stage.is_active() => {
                Primary { label: kind.doing(), press: None }
            }
            Some((Kind::Install, _)) => {
                Primary { label: t!("Continue"), press: Some(Press::Continue) }
            }
            // The official client began it, and not enough is there.
            Some(_) if self.unfinished(product).is_some_and(|found| !found.playable) => {
                Primary { label: t!("Continue"), press: Some(Press::Continue) }
            }
            // The old version still works.
            Some((Kind::Update, _)) if self.is_present(product) => {
                Primary { label: t!("Play"), press: Some(Press::Play) }
            }
            Some(_) => button,
        };
        let is_blocked = match button.press {
            _ if self.other_classic(product).is_some() => true,
            Some(Press::Play) => {
                self.blocking(product).is_some() || self.chosen_account_in_use(product).is_some()
            }
            Some(Press::Install) => {
                !self.may_have(product) || self.lacks_for(product).is_some()
            }
            _ => false,
        };
        // Its anti-cheat does not run on Linux.
        let new = matches!(button.press, Some(Press::Install | Press::Continue));
        if new && model::auto_login(product) == Some(model::AutoLogin::Ricochet) {
            return Primary { label: t!("Not Compatible"), press: None };
        }
        Primary { press: button.press.filter(|_| !is_blocked), ..button }
    }

    /// The button while the editor of `product` is shown: its own Play and
    /// Stop, beside those of the game.
    fn editor_primary(&self, product: &str) -> Primary {
        let launching = self.launching.get(&model::editor_key(product)).copied();
        let launching = launching.unwrap_or_default();
        if launching != Launching::Idle {
            return model::primary(self.installs.get(product), None, launching);
        }
        let press = Some(Press::Play).filter(|_| self.changing(product).is_none());
        Primary { label: t!("Play"), press }
    }

    /// Whether the version menu of `product` has its editor chosen, and it
    /// is there.
    pub fn shows_editor(&self, product: &str) -> bool {
        self.editor_shown == Some(product) && self.installed_editor(product).is_some()
    }

    /// The product that is being changed in the folder of `product`.
    fn changing(&self, product: &str) -> Option<&str> {
        match self.installs.get(product) {
            Some(Installed::Present { root, .. }) => self.downloads.at_work_in(root),
            _ => None,
        }
    }

    /// The same, if the game cannot be started until that has ended.
    fn blocking(&self, product: &str) -> Option<&str> {
        let Some(Installed::Present { root, .. }) = self.installs.get(product) else {
            return None;
        };
        self.changing(product).filter(|_| !self.downloads.may_make_way(root))
    }

    /// The game that the one with a CD key adds to, if it is not installed.
    fn lacks_for(&self, product: &str) -> Option<&'static str> {
        classic::find(product)?.needs.filter(|needed| !self.is_present(needed))
    }

    /// The other game with a CD key, while it runs or is being installed:
    /// both are in one folder.
    fn other_classic(&self, product: &str) -> Option<&'static str> {
        classic::find(product)?;
        let others = classic::ALL.iter().map(|classic| classic.product);
        others.filter(|other| *other != product).find(|other| self.is_running(other))
    }

    /// The download of a game with a CD key, if it waits for that.
    pub fn installer_of(&self, product: &str) -> Option<&crate::settings::Installer> {
        let classic = classic::find(product)?;
        let installer = self.settings.installers.get(product)?;
        let tome = classic.download_in(&installer.root).join(classic::TOME);
        tome.is_file().then_some(installer)
    }

    /// Whether the account has the game of `product`, as far as that is
    /// known. Free ones are everybody's. Those with a CD key are offered only
    /// to an account that surely has one: they are not the remaster.
    fn may_have(&self, product: &str) -> bool {
        if classic::find(product).is_some() {
            return self.has_classic(product) == Some(true);
        }
        let Some((title, _)) = self.shelf.title_for_product(product) else {
            return true;
        };
        title.free_to_play
            || self.library().is_none()
            || self.has_game(title) == Some(true)
            || self.in_game_pass(title)
    }

    /// Whether the catalog says Xbox Game Pass includes `title`.
    fn listed_in_game_pass(&self, title: &Title) -> bool {
        self.shelf.get(title.id).is_some_and(shelf::Entry::in_game_pass)
    }

    /// Whether the account may play `title` through Xbox Game Pass: the
    /// catalog says Game Pass includes it, and the login server gave its login
    /// (see [`App::check_game_pass`]). The account site does not list such
    /// games among the account's own.
    fn in_game_pass(&self, title: &Title) -> bool {
        self.listed_in_game_pass(title) && self.game_pass.get(title.id) == Some(&GamePass::Given)
    }

    /// Whether the account site or the shop says the account has `title`.
    /// Unlike [`Self::has_game`], a game that is installed is not the
    /// account's for that: one from Game Pass is installed, too. Nor is one
    /// of another publisher the account has only played, see [`Self::bought`]:
    /// ownership goes before Game Pass, and without it Game Pass decides.
    fn account_has(&self, title: &Title) -> bool {
        self.bought(title)
    }


    /// Whether `product` is in Game Pass and the account site does not list
    /// it among the account's games, member or not.
    fn listed_only_in_game_pass(&self, product: &str) -> bool {
        self.shelf.title_for_product(product).is_some_and(|(title, _)| {
            let unlisted = !title.free_to_play && !self.account_has(title);
            self.listed_in_game_pass(title) && unlisted
        })
    }

    /// Whether the account has `product` only through Xbox Game Pass, as far
    /// as openbnet can tell.
    pub fn only_through_game_pass(&self, product: &str) -> bool {
        self.shelf.title_for_product(product).is_some_and(|(title, _)| {
            self.in_game_pass(title) && !title.free_to_play && !self.account_has(title)
        })
    }

    /// Whether "Included with Xbox Game Pass" shows above Play: as in the
    /// official client, whenever the catalog says Game Pass includes the
    /// game, also for an account that bought it.
    pub fn shows_game_pass(&self, product: &str) -> bool {
        let listed = |(title, _): (&Title, _)| self.listed_in_game_pass(title);
        self.shelf.title_for_product(product).is_some_and(listed)
    }

    /// Says, once each, what the shop answered about the games of Xbox Game
    /// Pass that the account has a game account for but no purchase of:
    /// whether the shop counts playing it through Game Pass as owning it.
    fn tell_played_game_pass(&mut self) {
        let Some(library) = self.library() else { return };
        let mut told = Vec::new();
        for entry in self.shelf.entries() {
            let title = entry.title;
            let played = entry.is_outside() && entry.is_owned(library) && !entry.is_bought(library);
            if !played || !self.in_game_pass(title) || self.told_game_pass.contains(title.id) {
                continue;
            }
            let card = self.shop_names(title).find_map(|name| self.mine.cards.get(name));
            let Some(card) = card else { continue };
            let product = title.variant(title.default).map_or(title.id, |variant| variant.product);
            let says = if card.owned { "owned" } else { "not owned" };
            eprintln!("openbnet: the shop says {product}, played through Game Pass, is {says}");
            told.push(title.id);
        }
        self.told_game_pass.extend(told);
    }

    /// Whether the account bought `title`: its purchase history, or the shop.
    fn bought(&self, title: &Title) -> bool {
        let library = self.library();
        let entry = self.shelf.get(title.id);
        library.zip(entry).is_some_and(|(library, entry)| entry.is_bought(library))
            || self.shop_says_owned(title)
    }

    /// Whether a CD key for `product` is registered in the account.
    pub fn has_classic(&self, product: &str) -> Option<bool> {
        let is_it = |name: &str| classic::named(name).is_some_and(|it| it.product == product);
        self.library()?.has_key_for(is_it)
    }

    /// Why the big button is disabled, or what to know before pressing it.
    pub fn button_hint(&self, product: &str) -> Option<String> {
        if !self.is_out(product) {
            return Some(t!("This game is not out yet.").to_owned());
        }
        if self.downloads.get(product).is_some_and(|entry| entry.stage().is_active()) {
            return None;
        }
        if let Some(other) = self.blocking(product) {
            let name = self.shelf.product_name(other);
            return Some(t!("Files in the game's folder are being changed for {name}.", name = name));
        }
        if let Some(other) = self.other_classic(product) {
            let name = self.shelf.product_name(other);
            return Some(t!("Close {name} first.", name = name));
        }
        match self.installs.get(product) {
            Some(Installed::Present { .. } | Installed::Checking) => None,
            _ if classic::find(product).is_some() && self.has_classic(product).is_none() => {
                let is_loading = self.account.as_ref().is_some_and(|account| account.refreshing);
                Some(if is_loading {
                    t!("Loading your library…").to_owned()
                } else {
                    t!("Your library could not be loaded.").to_owned()
                })
            }
            _ if !self.may_have(product) => {
                Some(t!("The account you are signed in with does not have this game.").to_owned())
            }
            _ if let Some(needed) = self.lacks_for(product) => {
                let name = self.shelf.product_name(needed);
                Some(t!("Install {name} first. This adds to it.", name = name))
            }
            Some(Installed::Missing { root }) => {
                Some(t!("The game is no longer at {folder}.", folder = root.display()))
            }
            None => None,
        }
    }

    /// Folders of the games that run, or are about to.
    fn folders_in_use(&self) -> Vec<PathBuf> {
        let running = self.launching.iter().filter(|(_, state)| **state != Launching::Idle);
        running
            .filter_map(|(key, _)| match self.installs.get(model::product_of(key)) {
                Some(Installed::Present { root, .. }) => Some(root.clone()),
                _ => None,
            })
            .collect()
    }

    /// Whether a download waits for a game to end rather than for another
    /// download.
    pub fn waits_for_game(&self, entry: &crate::downloads::Entry) -> bool {
        entry.stage() == Stage::Queued
            && (self.holds_for_game()
                || self.folders_in_use().iter().any(|folder| folder == entry.root()))
    }

    /// Radius of the client window's corners.
    pub fn corner(&self) -> f32 {
        if self.maximized { 0.0 } else { theme::CORNER }
    }

    /// The same where the page is, which openbnet's own layout has beside
    /// its side bar.
    pub fn page_corner(&self) -> f32 {
        if look::is_own() { 0.0 } else { self.corner() }
    }

    pub fn presentation(&self, product: &str) -> Option<&Presentation> {
        let catalog = self.presentations.as_ref().and_then(|it| it.products.get(product));
        catalog.or_else(|| self.shop_presentations.get(product))
    }

    /// How the game showing looks to those with the account's expansion.
    fn edition(&self) -> Option<&Edition> {
        let editions = &self.shown()?.editions;
        editions.iter().find(|edition| self.settings.expansions.contains(&edition.id))
    }

    /// What the page of the game showing has. That of a game with a CD key
    /// is the shop's page of its expansion once that is installed.
    fn shown(&self) -> Option<&Presentation> {
        let product = self.product();
        let expansion = classic::expansion_of(product).filter(|it| self.is_present(it.product));
        self.presentation(expansion.map_or(product, |expansion| expansion.product))
    }

    /// The art behind the page of the game showing.
    pub fn art(&self) -> &Option<ImageRef> {
        let general = self.shown().map_or(&None, |shown| &shown.background);
        let own = self.edition().map(|edition| &edition.background);
        own.filter(|image| image.is_some()).unwrap_or(general)
    }

    pub fn logo(&self) -> &Option<ImageRef> {
        let general = self.shown().map_or(&None, |shown| &shown.logo);
        let own = self.edition().map(|edition| &edition.logo);
        own.filter(|image| image.is_some()).unwrap_or(general)
    }

    /// The icon of a title.
    pub fn icon(&self, title: &Title) -> Option<Key> {
        title
            .variant(title.default)
            .into_iter()
            .chain(title.own_variants())
            .find_map(|variant| self.presentation(variant.product)?.icon.clone())
            .map(|image| Key {
                image,
                slot: Slot::Icon,
            })
    }

    fn content_id(&self) -> Option<&str> {
        // That of a game with a CD key is known before its page is there.
        let product = self.product();
        let expansion = classic::expansion_of(product).filter(|it| self.is_present(it.product));
        if let Some(classic) = expansion.or_else(|| classic::find(product)) {
            return Some(classic.page);
        }
        self.shown()?.content_id.as_deref()
    }

    pub fn news(&self) -> News<'_> {
        match self.content_id() {
            // A page is asked for as soon as its title shows.
            Some(id) => self
                .pages
                .get(id)
                .map_or(News::Loading, |page| news::news(&self.catalog, true, Some(page))),
            None => news::news(&self.catalog, self.presentations.is_some(), None),
        }
    }

    fn banners(&self) -> usize {
        match self.news() {
            News::Page { page, .. } => page.banners.len(),
            _ => 0,
        }
    }

    /// The pictures showing now, most important first.
    pub fn pictures(&self) -> Vec<Key> {
        let mut keys: Vec<Key> =
            self.favorites().into_iter().filter_map(|title| self.icon(title)).collect();
        match self.page {
            Page::Home if self.has_web_home() => {}
            Page::Home => self.home_pictures(&mut keys),
            Page::Library => keys.extend(
                self.covers().into_iter().filter_map(|entry| self.cover(entry)),
            ),
            Page::Game => self.game_pictures(&mut keys),
            Page::Web(_) => {}
        }
        for entry in self.whats_new() {
            let key = |image: &Option<ImageRef>, slot| Some(Key { image: image.clone()?, slot });
            keys.extend(key(&entry.icon, Slot::Icon));
            keys.extend(key(&entry.card.image, Slot::Tile));
        }
        // Those in the menu of games to add, at once when it opens.
        keys.extend(self.shelf.entries().iter().filter_map(|entry| self.icon(entry.title)));
        // Those of the games that friends play, beside their names.
        let friends = self.friends.iter().flatten();
        keys.extend(friends.filter_map(|friend| self.icon(self.game_of(friend)?)));
        keys
    }

    /// The game a friend plays, where openbnet knows it. Every version of
    /// World of Warcraft says it is `WoW`: which one it is, their status
    /// names first, as in "Forever - Elwynn Forest".
    pub fn game_of(&self, friend: &friends::Friend) -> Option<&'static Title> {
        let title = openbnet_account::title_for_title_id(friend.game.as_ref()?.program)?;
        if title.id != "wow" {
            return Some(title);
        }
        let flavour = self.doing(friend).and_then(wow_flavour).and_then(catalog::title);
        Some(flavour.unwrap_or(title))
    }

    /// What a friend does in their game, in words: "Main Menu". The
    /// server's finished line where it told one, as the official client
    /// shows it; else the text of the game's own list that their status
    /// names, once that is loaded.
    pub fn doing<'a>(&'a self, friend: &'a friends::Friend) -> Option<&'a str> {
        let game = friend.game.as_ref()?;
        let listed = || self.status_texts.text(game.rich_presence?);
        game.doing.as_deref().or_else(listed)
    }

    /// The upright picture of a game.
    pub fn cover(&self, entry: &shelf::Entry) -> Option<Key> {
        // That of a game with a CD key is the shop's picture of it.
        let shop = || self.shop_presentations.get(entry.title.default)?.background.clone();
        let image = entry.game.as_ref().and_then(|game| game.key_art.clone()).or_else(shop)?;
        Some(Key {
            image,
            slot: Slot::Cover,
        })
    }

    fn home_pictures(&self, keys: &mut Vec<Key>) {
        let Some(home) = &self.home.home else {
            return;
        };
        let mut push = |image: &Option<ImageRef>, slot| {
            if let Some(image) = image.clone() {
                keys.push(Key { image, slot });
            }
        };
        let current = self.heroes.carousel.current(home.heroes.len());
        let (before, after) = home.heroes.split_at(current);
        if let Some(hero) = after.first() {
            push(&hero.card.image, Slot::Hero);
            push(&hero.card.logo, Slot::HeroLogo);
        }
        for hero in &home.heroes {
            push(&hero.card.image, Slot::Tile);
            push(&hero.icon, Slot::Icon);
        }
        let rows = std::iter::once(&home.recommended)
            .chain(home.sections.iter().map(|(_, cards)| cards));
        for card in rows.flat_map(|cards| cards.iter().take(home::MAX_CARDS)) {
            push(&card.icon, Slot::Icon);
            push(&card.card.image, Slot::Tile);
        }
        for hero in after.iter().skip(1).chain(before) {
            push(&hero.card.image, Slot::Hero);
            push(&hero.card.logo, Slot::HeroLogo);
        }
    }

    fn game_pictures(&self, keys: &mut Vec<Key>) {
        let mut push = |image: &Option<ImageRef>, slot| {
            if let Some(image) = image.clone() {
                keys.push(Key { image, slot });
            }
        };
        push(self.logo(), Slot::Logo);
        push(self.art(), look::pick(Slot::Band, Slot::Background));
        push(&self.rating().map(news::symbol), Slot::Rating);
        if self.shows_game_pass(self.product()) {
            let logo = ImageRef::Web { url: openbnet_content::GAME_PASS_LOGO.to_owned() };
            push(&Some(logo), Slot::Mark);
        }
        let links = self.shown().map_or(&[][..], |shown| &shown.links);
        for link in links {
            push(&link.icon, Slot::Icon);
            push(&link.code.as_ref().map(|code| code.image.clone()), Slot::Logo);
        }
        if let News::Page { page, .. } = self.news() {
            // The banner showing first, then those that follow it.
            let current = self.carousel.current(page.banners.len());
            let (before, after) = page.banners.split_at(current);
            for banner in after.iter().chain(before) {
                push(&banner.image, Slot::Banner);
                push(&banner.logo, Slot::BannerLogo);
            }
            for card in page.featured.iter().take(news::MAX_CARDS) {
                push(&card.image, Slot::Card);
            }
            for (_, cards) in &page.features {
                for card in cards {
                    push(&card.image, Slot::Card);
                }
            }
            for (_, videos) in &page.videos {
                for card in videos.iter().take(news::MAX_VIDEOS) {
                    push(&card.image, Slot::Tile);
                }
            }
            for offer in offers(page) {
                push(&offer.icon, Slot::Icon);
                push(&offer.card.image, Slot::Tile);
            }
            for card in &page.news.cards {
                push(&card.image, Slot::Tile);
            }
        }
    }

    /// The part of the shop for the game showing. Test versions have no link
    /// to it, but the others of the game do.
    pub fn shop_section(&self) -> Option<String> {
        let others = self.title.own_variants().map(|variant| variant.product);
        std::iter::once(self.product()).chain(others).find_map(|product| {
            let shown_as = self.presentation(product)?;
            let link = shown_as.links.iter().find(|link| link.id == "shop")?;
            news::shop_section(&link.url, shown_as.content_id.as_deref())
        })
    }

    /// Whether further articles are on their way, or failed to load.
    pub fn more_news(&self) -> More {
        let page = self.content_id().and_then(|id| self.pages.get(id));
        page.map_or(More::Idle, |page| page.more)
    }

    /// What has a tab of its own at the moment. The publisher's catalog says
    /// from when until when; a tab is not taken away from someone who is
    /// looking at its page.
    /// The page of the sale whose items fill "Recommended on Sale", while
    /// the catalog has that row on the home page.
    pub fn sale_section(&self, now: u64) -> Option<&'static str> {
        let known = self.presentations.as_ref()?;
        if !known.sales_section.iter().any(|period| period.contains(now)) {
            return None;
        }
        let sale = known.events.iter().find(|(event, periods)| {
            event.sale && periods.iter().any(|period| period.contains(now))
        })?;
        Some(&sale.0.url)
    }

    pub fn events(&self, now: u64) -> Vec<&'static events::Event> {
        let known = self.presentations.iter().flat_map(|known| &known.events);
        let mut shown: Vec<_> = known
            .filter(|(_, periods)| periods.iter().any(|period| period.contains(now)))
            .map(|(event, _)| *event)
            .collect();
        if let Page::Web(WebPage::Promotion(event)) = self.page
            && !shown.contains(&event)
        {
            shown.push(event);
        }
        shown
    }

    pub fn product(&self) -> &'static str {
        self.variant().product
    }

    pub fn current_install(&self) -> Option<&Installed> {
        self.installs.get(self.product())
    }

    pub fn is_signing_in(&self, product: &str) -> bool {
        self.instances(product).any(|state| matches!(state, Launching::SigningIn(_)))
    }

    /// Whether a game is running.
    pub fn in_game(&self) -> bool {
        let playing = |state: &Launching| matches!(state, Launching::Running | Launching::Stopping);
        self.launching.values().any(playing)
    }

    /// Whether `product` does anything, on any of its game accounts.
    pub fn is_running(&self, product: &str) -> bool {
        self.instances(product).any(|state| *state != Launching::Idle)
    }

    /// What `product` does on each game account it runs on.
    fn instances<'a>(&'a self, product: &'a str) -> impl Iterator<Item = &'a Launching> + 'a {
        let of = move |key: &String| model::product_of(key) == product;
        self.launching.iter().filter(move |(key, _)| of(key)).map(|(_, state)| state)
    }

    /// The entry in `launching` for `product` played on the game account
    /// `license`: the product's own, unless that plays on another one.
    fn instance(&self, product: &str, license: Option<&str>) -> String {
        let Some(license) = license else {
            return product.to_owned();
        };
        let other = model::instance_key(product, license);
        let first = self.first_license.get(product).map(String::as_str);
        if self.launching.contains_key(&other) {
            other
        } else if !self.launching.contains_key(product) || first == Some(license) {
            product.to_owned()
        } else {
            other
        }
    }

    /// The game account that tells instances of `product` apart: `license`
    /// or the one chosen, for games whose accounts are chosen from a menu.
    fn played_on(&self, product: &str, license: Option<&License>) -> Option<String> {
        let (title, variant) = self.shelf.title_for_product(product)?;
        let licenses = model::licenses(self.library(), title, variant);
        if licenses.is_empty() {
            return None;
        }
        let license = license.or_else(|| self.selected_license(product, &licenses))?;
        Some(license.key.clone())
    }

    /// The game that plays on the game account `license` already, if one
    /// does. One account is in one World of Warcraft at a time, whichever
    /// version; each test realm's are accounts of their own, with keys of
    /// their own.
    fn account_in_use(&self, license: &str) -> Option<&str> {
        let busy = self.launching.iter().filter(|(_, state)| **state != Launching::Idle);
        busy.map(|(key, _)| key.as_str()).find_map(|key| {
            let product = model::product_of(key);
            let on = match key.split_once('/') {
                Some((_, license)) => Some(license),
                None => self.first_license.get(product).map(String::as_str),
            };
            (on == Some(license)).then_some(product)
        })
    }

    /// The same for the game account chosen for `product`.
    fn chosen_account_in_use(&self, product: &str) -> Option<&str> {
        self.account_in_use(&self.played_on(product, None)?)
    }

    /// The entry in `launching` that the button of `product` is for.
    fn chosen_instance(&self, product: &str) -> String {
        self.instance(product, self.played_on(product, None).as_deref())
    }

    /// Notes that the instance `key` of `product` has begun to `state`.
    fn begin(&mut self, key: &str, license: Option<String>, state: Launching) {
        let product = model::product_of(key);
        if key == product {
            match license {
                Some(license) => self.first_license.insert(product.to_owned(), license),
                None => self.first_license.remove(product),
            };
        }
        self.launching.insert(key.to_owned(), state);
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let next = self.react(message);
        self.tell_taskbar();
        let leave = self.leave_if_signed_out();
        let gifs = self.load_gifs();
        // A running game needs the computer more than the line on a tile.
        let shows = self.client_window.is_some()
            && self.page == Page::Home
            && self.launching.is_empty()
            && !self.settings_open;
        self.heroes.run(shows, self.home.heroes(), Instant::now());
        Task::batch([next, leave, gifs])
    }

    /// Goes back to signing in once the session has ended: the client only
    /// shows while somebody is signed in. Not over a game, which would lose
    /// the keyboard to the sign-in window, and not while a sign-in to a game
    /// is about to bring a new session.
    /// The client's own window, with nothing loaded in it yet.
    fn open_client_window(&mut self) -> Task<Message> {
        let (id, open) = self.open_window(window::Settings {
            // Its X may mean the system tray.
            exit_on_close_request: false,
            ..own_window(Size::new(1280.0, 800.0), Size::new(1024.0, 640.0), true)
        });
        self.maximized = false;
        self.hidden = false;
        self.client_window = Some(id);
        open.discard()
    }

    /// Brings the window back, from the taskbar or the system tray.
    fn show_again(&mut self) -> Task<Message> {
        if self.hidden {
            return self.show_client();
        }
        match self.client_window.or(self.login_window).or(self.setup_window) {
            Some(id) => Task::batch([window::minimize(id, false), window::gain_focus(id)]),
            None => Task::none(),
        }
    }

    fn show_client(&mut self) -> Task<Message> {
        let open = self.open_client_window();
        let friends = if self.settings.friends_undocked && self.friends_window.is_none() {
            self.open_friends_window()
        } else {
            Task::none()
        };
        Task::batch([
            open,
            friends,
            self.refresh_library(),
            self.load_content(),
            self.load_whats_new(),
            self.reopen_web(),
        ])
    }

    /// Takes the client window away; its icon in the system tray brings it
    /// back. The connection, downloads and other windows go on. A desktop
    /// without a tray gets it minimized, so that it is not lost.
    fn to_tray(&mut self) -> Task<Message> {
        if !self.has_tray {
            return self.client_window.map_or_else(Task::none, |id| window::minimize(id, true));
        }
        let Some(id) = self.client_window.take() else {
            return Task::none();
        };
        self.web.close();
        self.menu = None;
        self.settings_open = false;
        self.install = None;
        self.key_dialog = None;
        self.modify = None;
        self.remove = None;
        self.hidden = true;
        close_window(id)
    }

    /// "On Game Launch".
    fn after_launch(&mut self) -> Task<Message> {
        match self.settings.client.on_launch {
            OnLaunch::KeepOpen => Task::none(),
            OnLaunch::Minimize => {
                self.client_window.map_or_else(Task::none, |id| window::minimize(id, true))
            }
            OnLaunch::Tray => self.to_tray(),
            OnLaunch::Exit if self.settings.client.countdown && self.client_window.is_some() => {
                self.closing = Some(CLOSING_SECONDS);
                closing_tick()
            }
            OnLaunch::Exit => self.handle(Event::Quit),
        }
    }

    /// The installed games, by name.
    pub fn installed_games(&self) -> Vec<InstalledGame> {
        let mut games: Vec<InstalledGame> = self
            .installs
            .iter()
            .filter_map(|(product, state)| {
                let Installed::Present { root, .. } = state else {
                    return None;
                };
                let (title, variant) = self.shelf.title_for_product(product)?;
                // An expansion has its game's section.
                if model::settings_section(variant.product) != variant.product {
                    return None;
                }
                Some(InstalledGame {
                    product: variant.product,
                    title,
                    name: self.shelf.product_name(product),
                    root: root.clone(),
                })
            })
            .collect();
        games.sort_by(|a, b| a.name.cmp(&b.name));
        games
    }

    /// Reads the languages and optional parts of the installed games, of all
    /// while the settings show, else of those that are not known.
    fn look_up_languages(&mut self) -> Task<Message> {
        let mut games = self.installed_games();
        games.retain(|game| self.settings_open || !self.game_languages.contains_key(game.product));
        Task::batch(games.into_iter().map(|game| {
            let (transport, region) = (self.transport.clone(), self.settings.region);
            let product = game.product;
            Task::perform(
                backend::detached(move || {
                    Ok(backend::game_languages(&transport, product, &game.root, region))
                }),
                move |found| Message::GameLanguages(product.to_owned(), found.unwrap_or_default()),
            )
        }))
    }

    /// The languages of a game: what it is being changed to, else what it is
    /// installed in.
    pub fn languages_of(&self, product: &str) -> Option<Languages> {
        let changing = self.downloads.get(product).and_then(|entry| entry.languages());
        changing
            .or_else(|| self.game_languages.get(product)?.installed.as_ref())
            .cloned()
    }

    /// Whether a game's languages may be changed now.
    pub fn may_change_languages(&self, product: &str) -> bool {
        !self.is_running(product)
            && self.downloads.get(product).is_none()
            && self.game_languages.get(product).is_some_and(|known| !known.offered.is_empty())
    }

    fn set_languages(&mut self, product: &'static str, languages: Languages) -> Task<Message> {
        self.menu = None;
        if !self.may_change_languages(product)
            || self.languages_of(product).as_ref() == Some(&languages)
        {
            return Task::none();
        }
        let Some(Installed::Present { root, .. }) = self.installs.get(product) else {
            return Task::none();
        };
        let locale = languages.text.clone();
        let saved = Saved::new(product, root.clone(), locale, Kind::Update);
        self.downloads.add(Saved { languages: Some(languages), ..saved });
        self.turn_downloads(true)
    }

    fn client_option(&mut self, option: ClientOption) -> Task<Message> {
        self.menu = None;
        let client = &mut self.settings.client;
        match option {
            ClientOption::Layout(layout) => {
                client.layout = layout;
                look::set(layout);
                // Each has the game's art in its own way.
                return Task::batch([self.saved_changes(), self.load_pictures()]);
            }
            ClientOption::Language(code) => {
                if client.language() == code {
                    return Task::none();
                }
                client.language = Some(code.to_owned());
                return Task::batch([self.saved_changes(), self.change_language()]);
            }
            ClientOption::OnLaunch(choice) => client.on_launch = choice,
            ClientOption::Countdown(on) => client.countdown = on,
            ClientOption::OnClose(choice) => client.on_close = choice,
            // The only question with an answer that is remembered.
            ClientOption::ResetDismissed => self.settings.of_age = false,
            ClientOption::Autostart(on) => {
                client.autostart = on;
                return self.save_autostart();
            }
            ClientOption::AutostartHidden(on) => {
                client.autostart_hidden = on;
                return self.save_autostart();
            }
            ClientOption::StartPage(choice) => client.start_page = choice,
            ClientOption::Size(size) => {
                client.size = (size != 100).then_some(size);
                return Task::batch([self.saved_changes(), self.keep_window_sizes()]);
            }
            ClientOption::SeveralInstances(on) => client.several_instances = on,
            // Only once the user has read what it means.
            ClientOption::OnlineServices(true) => {
                self.services_asked = !client.online_services;
                return Task::none();
            }
            ClientOption::OnlineServices(false) => {
                client.online_services = false;
                return Task::batch([self.apply_services(), self.saved_changes()]);
            }
        }
        self.saved_changes()
    }

    /// Follows "Connect to Battle.net's social and login services": what
    /// may use the login server, and the connection to it.
    fn apply_services(&mut self) -> Task<Message> {
        let on = self.settings.client.online_services;
        self.store.use_services(on);
        if on {
            return self.connect();
        }
        // A game that waits to be signed in is not going to be.
        self.cancel_game_sign_in();
        self.friends_need_sign_in = false;
        self.disconnect();
        // Nothing is going to answer any more.
        self.login_answered(Ok(()))
    }

    /// Everything under Settings › App but the language, as the official
    /// button leaves it.
    fn reset_client_options(&mut self) -> Task<Message> {
        let language = self.settings.client.language.take();
        self.settings.client = crate::settings::ClientSettings { language, ..Default::default() };
        look::set(self.settings.client.layout);
        // The services are off again too, as at first.
        Task::batch([
            self.apply_services(),
            self.save_autostart(),
            self.load_pictures(),
            self.keep_window_sizes(),
        ])
    }

    fn save_autostart(&mut self) -> Task<Message> {
        let client = &self.settings.client;
        let (on, hidden) = (client.autostart, client.autostart_hidden);
        // Tests must not start anything with the computer of whoever runs
        // them.
        let written = if cfg!(test) { Ok(()) } else { crate::autostart::set(on, hidden) };
        if let Err(error) = written {
            self.settings.client.autostart = !on;
            let text = t!("Could not change what starts with the computer: {error}", error = error);
            return self.notify(Notice::new(Tone::Error, text));
        }
        self.saved_changes()
    }

    /// Asks for everything of the publisher's again, in the language chosen.
    fn change_language(&mut self) -> Task<Message> {
        if cfg!(test) {
            return Task::none();
        }
        openbnet_core::locale::set(self.settings.client.language());
        // Nothing is loaded before the questions of the first start.
        if self.setup.is_some() {
            return Task::none();
        }
        self.presentations = None;
        self.catalog = Fetch::default();
        self.pages.clear();
        self.alerts.clear();
        self.web.close();
        Task::batch([self.load_content(), self.reopen_web()])
    }

    fn leave_if_signed_out(&mut self) -> Task<Message> {
        // Offline, nothing in the client needs the session but the library's
        // refresh and the shop's prices: it stays, with "Log In" in the menu.
        let ended = self.client_window.is_some()
            && self.settings.client.online_services
            && self.launching.is_empty()
            && self.game_sign_in.is_none()
            && self.account.as_ref().is_some_and(|account| account.needs_sign_in);
        if ended { self.handle(Event::SignInAgain) } else { Task::none() }
    }

    fn react(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ShowPage(Page::Web(page)) => self.show_web(page),
            Message::ShowPage(Page::Home) if self.shaders == Some(true) => {
                if self.no_pane().is_some() {
                    return self.show_page(Page::Home);
                }
                self.show_web(WebPage::Home)
            }
            Message::ShowPage(page) => self.show_page(page),
            Message::SelectTitle(id) => self.select_title(id),
            Message::ShowCollection(collection) => {
                self.collection = collection;
                self.search.clear();
                self.show_page(Page::Library)
            }
            Message::Search(search) => {
                self.search = search;
                self.load_pictures()
            }
            // Other games are shown then, whose pictures may not be loaded.
            Message::OnlyNotOwned(on) => {
                self.settings.only_not_owned = on;
                Task::batch([self.save(), self.load_pictures()])
            }
            Message::OnlyGamePass(on) => {
                self.settings.only_game_pass = on;
                Task::batch([self.save(), self.load_pictures()])
            }
            Message::SelectSort(sort) => {
                self.menu = None;
                if self.shows_own_games() {
                    self.settings.sort = sort;
                } else {
                    self.settings.general_sort = Some(sort);
                }
                self.save()
            }
            Message::ToggleFavorite(id) => {
                self.menu = None;
                let favorites = self.settings.favorites.get_or_insert_default();
                if favorites.iter().any(|favorite| favorite == id) {
                    favorites.retain(|favorite| favorite != id);
                } else {
                    favorites.push(id.to_owned());
                }
                Task::batch([self.save(), self.load_pictures()])
            }
            Message::MoveFavorite { id, before } => {
                let favorites = self.settings.favorites.get_or_insert_default();
                shelf::reorder(favorites, id, before);
                self.save()
            }
            Message::ToggleBar => {
                self.bar_open = !self.bar_open;
                Task::none()
            }
            Message::SelectVersion(product) => {
                self.editor_shown = None;
                self.show_product(product)
            }
            Message::SelectEditor(product) => {
                self.menu = None;
                if self.installed_editor(product).is_some() {
                    self.editor_shown = Some(product);
                }
                Task::none()
            }
            Message::RegionSubmenu(open) => {
                self.region_menu = open;
                Task::none()
            }
            Message::SelectRegion(region) => {
                self.menu = None;
                let product = self.product();
                if !model::regions(product).contains(&region) {
                    return Task::none();
                }
                self.settings.game_regions.insert(product.to_owned(), region);
                self.save()
            }
            Message::SelectLicense(key) => {
                self.menu = None;
                self.settings.licenses.insert(self.product().to_owned(), key);
                self.save()
            }
            Message::ToggleMenu(menu) => {
                self.menu = (self.menu != Some(menu)).then_some(menu);
                self.region_menu = false;
                match self.menu {
                    Some(Menu::WhatsNew) => {
                        Task::batch([self.see_whats_new(), self.load_whats_new()])
                    }
                    // There may be new ones.
                    Some(Menu::Setting(SettingList::Proton(_))) => find_protons(),
                    // Opening the bell is seeing what is under it.
                    Some(Menu::Notifications) => {
                        self.notification_more = None;
                        self.notifications.mark_seen();
                        self.ask_link(link::Request::Seen);
                        self.keep_notification_marks()
                    }
                    _ => Task::none(),
                }
            }
            Message::SetPresence(presence) => {
                self.menu = None;
                self.settings.presence = presence;
                self.ask_link(link::Request::Publish(presence));
                self.save()
            }
            Message::OpenAccountPage(url) => {
                self.menu = None;
                self.show_web(WebPage::Account(url))
            }
            Message::OpenSignedIn(page) => self.open_signed_in(page.to_owned()),
            Message::SignedInAddress(address) => open_in_browser(address),
            Message::ProfileRead(profile) => {
                let account = self.account.as_mut();
                // Only the same account's: another may have signed in
                // meanwhile. By the BattleTag it cannot be told, as that is
                // what changes.
                let same = |mine: Option<u64>, read: Option<u64>| match (mine, read) {
                    (Some(mine), Some(read)) => mine == read,
                    _ => true,
                };
                if let (Some(account), Some(profile)) = (account, profile)
                    && same(account.profile.account_id, profile.account_id)
                {
                    account.profile = profile;
                }
                Task::none()
            }
            Message::CopyBattleTag => {
                let tag = self.account.as_ref().map(|account| model::display_name(&account.profile));
                tag.map_or_else(Task::none, |tag| iced::clipboard::write(tag.to_owned()))
            }
            Message::ToggleSide => {
                self.menu = None;
                self.settings.side_collapsed = !self.settings.side_collapsed;
                self.save()
            }
            Message::ToggleSocial => {
                self.menu = None;
                self.settings.social_collapsed = !self.settings.social_collapsed;
                self.save()
            }
            Message::FoldGroup(group) => {
                if !self.settings.folded_groups.remove(&group) {
                    self.settings.folded_groups.insert(group);
                }
                self.save()
            }
            Message::FriendFilter(filter) => {
                self.friend_filter = filter;
                Task::none()
            }
            Message::FriendHover { id, row, over } => {
                let card = match &mut self.friend_card {
                    Some(card) if card.id == id => card,
                    _ if !over => return Task::none(),
                    card => card.insert(FriendCard { id: id.clone(), row: false, card: false }),
                };
                if row {
                    card.row = over;
                } else {
                    card.card = over;
                }
                if card.row || card.card {
                    return Task::none();
                }
                // Time to move from the friend to the card.
                Task::perform(
                    async { tokio::time::sleep(Duration::from_millis(250)).await },
                    move |()| Message::FriendCardTimeout(id.clone()),
                )
            }
            Message::Social(link::Update::Shown { friends, notifications }) => {
                // What came, went or started, for Settings › Notifications;
                // not the first list, which has everyone.
                let mut told: Vec<(crate::alerts::Category, bool, String, String)> = Vec::new();
                if let Some(before) = &self.friends {
                    for (category, friend) in crate::alerts::friend_changes(before, &friends) {
                        let text = match category {
                            crate::alerts::Category::FriendOnline => t!("is now online").to_owned(),
                            crate::alerts::Category::FriendOffline => t!("is now offline").to_owned(),
                            _ => t!("is now playing {game}", game = friend.activity.as_deref().unwrap_or("")),
                        };
                        told.push((category, friend.favorite, friend.name().to_owned(), text));
                    }
                    let known: Vec<notifications::Id> =
                        self.notifications.list().iter().map(|shown| shown.id).collect();
                    for shown in notifications.list() {
                        let category = match shown.id {
                            notifications::Id::FriendRequest(_) => crate::alerts::Category::FriendRequest,
                            notifications::Id::GroupInvite(_) => crate::alerts::Category::GroupInvite,
                            notifications::Id::Whisper(_) | notifications::Id::Channel { .. } => continue,
                        };
                        if !shown.read && !known.contains(&shown.id) {
                            let from = shown.title.split('#').next().unwrap_or_default().to_owned();
                            told.push((category, false, from, shown.text.clone()));
                        }
                    }
                }
                self.friends = Some(friends);
                // It may have been sent before the connection heard of what
                // the user did here.
                let mut notifications = notifications;
                notifications.merge_marks(self.notifications.marks());
                self.notifications = notifications;
                // The icons of the games that friends play now.
                let mut tasks = vec![self.keep_notification_marks(), self.load_pictures()];
                for (category, favorite, title, text) in told {
                    tasks.push(self.raise(category, favorite, title, text));
                }
                Task::batch(tasks)
            }
            Message::Social(link::Update::VoiceAccess { room, access }) => {
                self.voice_access(room, access)
            }
            Message::Social(link::Update::Calls(calls)) => self.calls_changed(calls),
            Message::Social(link::Update::MembersNow { group, states }) => {
                self.members_now(group, states);
                Task::none()
            }
            Message::Social(link::Update::VoiceLost) => self.voice_lost(),
            Message::Social(link::Update::SignedIn | link::Update::Unreachable)
            | Message::LoginWaited => self.login_answered(Ok(())),
            Message::Social(link::Update::SignedOut) => {
                self.link = None;
                self.end_voice();
                // At the start, signing in comes before the client.
                if self.login_wait {
                    return self.login_answered(Err(AccountError::SignedOut));
                }
                // The panel says how to get one.
                self.friends_need_sign_in = self.settings.client.online_services;
                Task::none()
            }
            Message::Social(link::Update::SignedInElsewhere) => {
                // Signed out or switched off meanwhile: nothing to ask.
                if !self.signed_in() || !self.settings.client.online_services {
                    return Task::none();
                }
                self.link = None;
                self.end_voice();
                self.friends = None;
                self.friend_card = None;
                self.friend_menu = None;
                self.friend_dialog = None;
                self.store.hold_off(true);
                self.signed_in_elsewhere = true;
                self.elsewhere_asked = true;
                Task::none()
            }
            Message::GoOnline => {
                self.be_online_again();
                self.connect()
            }
            Message::StayOffline => {
                self.elsewhere_asked = false;
                Task::none()
            }
            Message::Social(link::Update::Limits(limits)) => {
                self.chats.limits = limits;
                // A new connection: nobody was told on it.
                self.chats.typing.clear();
                Task::none()
            }
            Message::Social(link::Update::Conversations(found)) => {
                // "Unread chat message on login": the first time only.
                let first = !std::mem::replace(&mut self.unread_told, true);
                let mut told = Vec::new();
                for (peer, battle_tag, unread) in found {
                    let conversation = self.chats.conversation_mut(peer, &battle_tag);
                    conversation.battle_tag = battle_tag.clone();
                    let seen = self.chats.shows(chat::Room::Whisper(peer));
                    self.chats.set_unread(chat::Room::Whisper(peer), unread && !seen);
                    if first && unread && !seen {
                        told.push(battle_tag.split('#').next().unwrap_or_default().to_owned());
                    }
                }
                let category = crate::alerts::Category::UnreadOnLogin;
                let tasks: Vec<_> = told
                    .into_iter()
                    .map(|name| self.raise(category, false, name, t!("Unread messages").to_owned()))
                    .collect();
                Task::batch(tasks)
            }
            Message::Social(link::Update::Lines { room, lines, history }) => {
                let incoming = !history && lines.iter().any(|line| !line.own);
                let outgoing = !history && !lines.is_empty() && lines.iter().all(|line| line.own);
                let mut tasks = Vec::new();
                let new_chat = matches!(room, chat::Room::Whisper(peer) if self.chats.conversation(peer).is_none());
                // A message from someone not in the list, new or closed,
                // puts them back in it.
                if let chat::Room::Whisper(peer) = room
                    && self.chats.conversation(peer).is_none()
                {
                    // "Automatically create pop-out windows for new chats",
                    // unless a game is being played and they should not.
                    let social = &self.settings.social;
                    let playing = self.launching.values().any(|state| *state != Launching::Idle);
                    if incoming
                        && social.auto_popout
                        && !(social.hide_popouts_in_game && playing)
                    {
                        tasks.push(Task::done(Message::PopOutChat(peer)));
                    }
                    let id = peer.to_string();
                    let friend = self.friends.iter().flatten().find(|f| f.id == id);
                    let tag = friend.map(|f| f.battle_tag.clone()).unwrap_or_default();
                    self.chats.conversation_mut(peer, &tag);
                }
                let lines: Vec<chat::Line> =
                    lines.into_iter().map(|line| self.named(room, line)).collect();
                let last_incoming = lines
                    .iter()
                    .rev()
                    .find(|line| !line.own)
                    .map(|line| (line.name.clone(), line.text.clone()));
                if history {
                    self.chats.add_history(room, lines);
                } else {
                    for line in lines {
                        self.chats.add(room, line);
                    }
                }
                // Settings › Notifications › Chats, for whispers and chats
                // of several friends; a channel of a group tells only of
                // mentions. A chat's bell ("All", "Mentions Only", "None")
                // decides first whether it tells at all.
                let chat_room = match room {
                    chat::Room::Whisper(_) => true,
                    chat::Room::Channel { group, channel } => {
                        self.chats.group(group).is_some_and(|found| found.multichat)
                            && self
                                .chats
                                .notifications
                                .get(&group)
                                .is_none_or(|settings| settings.enabled && settings.of(channel) == chat::Notify::All)
                    }
                };
                if chat_room && !history {
                    use crate::alerts::Category;
                    let active = self.chats.shows(room);
                    if incoming && let Some((name, words)) = last_incoming {
                        let category = if active {
                            Category::IncomingMessageActive
                        } else if new_chat {
                            Category::NewChat
                        } else {
                            Category::IncomingMessage
                        };
                        tasks.push(self.raise(category, false, name, words));
                    } else if outgoing {
                        tasks.push(self.raise(Category::OutgoingMessage, false, String::new(), String::new()));
                    }
                }
                self.seen_room();
                // "Alert me (by flashing) when I receive a chat message":
                // the window that shows the room asks for attention, which
                // the desktop does not give a window in front.
                if incoming && self.settings.social.flash {
                    let shown = match room {
                        chat::Room::Whisper(peer) => self.window(Window::Popout(peer)),
                        chat::Room::Channel { .. } => None,
                    };
                    if let Some(id) = shown.or(self.chats.window).or(self.client_window) {
                        tasks.push(window::request_user_attention(
                            id,
                            Some(window::UserAttention::Informational),
                        ));
                    }
                }
                Task::batch(tasks)
            }
            Message::Social(link::Update::Groups(groups)) => {
                // What was read of each channel stays.
                let old = std::mem::replace(&mut self.chats.groups, groups);
                for group in &mut self.chats.groups {
                    let Some(before) = old.iter().find(|found| found.id == group.id) else {
                        continue;
                    };
                    // The group list leaves the message of the day out.
                    if group.message.is_none() {
                        group.message.clone_from(&before.message);
                    }
                    for channel in &mut group.channels {
                        if let Some(was) = before.channels.iter().find(|c| c.id == channel.id) {
                            channel.lines.clone_from(&was.lines);
                            channel.loaded = was.loaded;
                        }
                    }
                }
                // A group no longer had is no longer open: the window then
                // shows its welcome page, and reopens there.
                if let Some(chat::Room::Channel { group, .. }) = self.chats.open
                    && self.chats.group(group).is_none()
                {
                    self.chats.open = None;
                }
                self.seen_room();
                let left = self.voice_groups_changed();
                // A group just joined by an invitation is opened.
                let joined = self.chats.joining.and_then(|id| self.chats.group(id));
                let joined = joined.map(|joined| {
                    (joined.id, joined.channels.first().map_or(0, |channel| channel.id))
                });
                if let Some((group, channel)) = joined {
                    self.chats.joining = None;
                    let room = chat::Room::Channel { group, channel };
                    return Task::batch([left, self.update(Message::OpenRoom(room))]);
                }
                left
            }
            Message::Social(link::Update::Unread(room)) => {
                let shown = self.chats.shows(room);
                if shown {
                    self.ask_link(link::Request::History(room));
                    return Task::none();
                }
                self.chats.set_unread(room, true);
                match room {
                    chat::Room::Channel { group, channel } => self.notify_channel(group, channel),
                    chat::Room::Whisper(_) => Task::none(),
                }
            }
            Message::Social(link::Update::Read(room)) => {
                self.chats.set_unread(room, false);
                Task::none()
            }
            Message::Social(link::Update::Avatars(accounts)) => {
                self.avatars.set_accounts(accounts);
                self.avatars.load(&self.paths.cache_dir, &self.web_transport)
            }
            Message::Social(link::Update::AvatarSet(avatar)) => {
                if let Some(own) = self.own_account() {
                    self.avatars.set_account(own, avatar);
                }
                self.avatars.load(&self.paths.cache_dir, &self.web_transport)
            }
            Message::OpenAvatarPicker => {
                if let Some(picker) = &self.avatar_picker {
                    return window::gain_focus(picker.window);
                }
                if !self.may_change_avatar() {
                    return Task::none();
                }
                let size = crate::view::AVATAR_PICKER_SIZE;
                let (id, open) = self.open_window(own_window(size, size, false));
                self.avatar_picker =
                    Some(AvatarPicker { window: id, game: None, games: Vec::new() });
                self.refresh_avatar_picker();
                Task::batch([
                    open.discard(),
                    self.avatars.load(&self.paths.cache_dir, &self.web_transport),
                ])
            }
            Message::AvatarFilter(game) => {
                if let Some(picker) = &mut self.avatar_picker {
                    picker.game = game.filter(|code| !code.is_empty());
                }
                // Those of the game first, now that they show.
                self.refresh_avatar_picker();
                self.avatars.load(&self.paths.cache_dir, &self.web_transport)
            }
            Message::ChooseAvatar(avatar) => {
                // Closing it forgets it.
                let Some(picker) = &self.avatar_picker else { return Task::none() };
                let picker = picker.clone();
                if self.may_change_avatar() {
                    self.ask_link(link::Request::SetAvatar(avatar));
                }
                window::close(picker.window)
            }
            Message::AvatarManifest(result) => {
                self.avatars.manifest_loaded(result);
                // Opened before the manifest was there.
                if self.avatar_picker.is_some() {
                    self.refresh_avatar_picker();
                }
                self.avatars.load(&self.paths.cache_dir, &self.web_transport)
            }
            Message::AvatarLoaded { id, result } => {
                self.avatars.picture_loaded(id, result);
                self.avatars.load(&self.paths.cache_dir, &self.web_transport)
            }
            Message::Social(link::Update::StatusTexts(file)) => {
                self.status_texts.found(file);
                self.status_texts.load(&self.paths.cache_dir, &self.transport)
            }
            Message::StatusTexts { file, result } => {
                if std::env::var_os(link::FIELDS_VARIABLE).is_some()
                    && let Ok(table) = &result
                {
                    print_status_texts(&file, table);
                }
                self.status_texts.loaded(&file, result);
                self.status_texts.load(&self.paths.cache_dir, &self.transport)
            }
            Message::Social(link::Update::NotSent { room, text }) => {
                if let Some(lines) = self.chats_lines_mut(room) {
                    lines.retain(|line| !(line.sending && line.text == text));
                }
                self.chats.drafts.insert(room, text);
                Task::none()
            }
            Message::OpenChats => self.open_chats(None),
            Message::OpenAddFriend => {
                if let Some(add) = &self.add_friend {
                    return window::gain_focus(add.window);
                }
                let size = crate::view::ADD_FRIEND_SIZE;
                let (id, open) = self.open_window(own_window(size, size, false));
                self.add_friend = Some(AddFriend {
                    window: id,
                    target: String::new(),
                    confirming: false,
                    share_name: true,
                    sending: false,
                    result: None,
                    filter: String::new(),
                    open: [false; 2],
                    suggestions: None,
                    sent: Vec::new(),
                    pending: Vec::new(),
                });
                self.ask_link(link::Request::Suggestions);
                Task::batch([
                    open.discard(),
                    iced::widget::operation::focus(crate::view::ADD_FRIEND_FIELD),
                ])
            }
            Message::AddFriendTarget(target) => {
                if let Some(add) = &mut self.add_friend {
                    add.target = target;
                }
                Task::none()
            }
            Message::AddFriendRequest => {
                if let Some(add) = &mut self.add_friend
                    && !add.target.trim().is_empty()
                    && !add.sending
                {
                    add.confirming = true;
                }
                Task::none()
            }
            Message::AddFriendShareName(on) => {
                if let Some(add) = &mut self.add_friend {
                    add.share_name = on;
                }
                Task::none()
            }
            Message::AddFriendSend => {
                let Some(add) = &mut self.add_friend else { return Task::none() };
                add.confirming = false;
                add.sending = true;
                add.result = None;
                let request = link::Request::Invite {
                    target: add.target.trim().to_owned(),
                    real_id: add.share_name,
                };
                self.ask_link(request);
                if self.link.is_none()
                    && let Some(add) = &mut self.add_friend
                {
                    add.sending = false;
                    add.result = Some(AddFriendResult::Refused(
                        t!("Sorry, you can't do this while OpenBattlenet is not connected.").to_owned(),
                    ));
                }
                Task::none()
            }
            Message::AddFriendFilter(filter) => {
                if let Some(add) = &mut self.add_friend {
                    add.filter = filter;
                }
                Task::none()
            }
            Message::AddFriendList(list) => {
                if let Some(add) = &mut self.add_friend
                    && let Some(open) = add.open.get_mut(list)
                {
                    *open = !*open;
                }
                Task::none()
            }
            Message::AddFriendAdd(account) => {
                let Some(add) = &mut self.add_friend else { return Task::none() };
                let Some(found) = add.suggestions.as_ref().and_then(|found| {
                    let lists = [&found.friends_of, &found.recent];
                    lists.into_iter().flatten().flatten().find(|them| them.account == account)
                }) else {
                    return Task::none();
                };
                let target = found.battle_tag.clone();
                add.sent.push(account);
                add.pending.push(target.clone());
                self.ask_link(link::Request::Invite { target, real_id: false });
                if self.link.is_none()
                    && let Some(add) = &mut self.add_friend
                {
                    add.sent.retain(|sent| *sent != account);
                    add.pending.clear();
                    add.result = Some(AddFriendResult::Refused(
                        t!("Sorry, you can't do this while OpenBattlenet is not connected.").to_owned(),
                    ));
                }
                Task::none()
            }
            Message::Social(link::Update::Suggestions { friends_of, recent }) => {
                if let Some(add) = &mut self.add_friend {
                    add.suggestions = Some(Suggestions { friends_of, recent });
                }
                Task::none()
            }
            Message::AddFriendCancel => {
                if let Some(add) = &mut self.add_friend {
                    add.confirming = false;
                }
                Task::none()
            }
            Message::OpenProfile(friend) => self.open_profile(friend),
            Message::ProfileMenu(open) => {
                if let Some(profile) = &mut self.profile {
                    profile.menu = open;
                }
                Task::none()
            }
            Message::ProfileNote(note) => {
                let Some(profile) = &mut self.profile else { return Task::none() };
                let starts = profile.note.is_none() && note.is_some();
                profile.note = note;
                if starts {
                    return iced::widget::operation::focus(crate::view::PROFILE_NOTE);
                }
                Task::none()
            }
            Message::ProfileNoteSave => {
                let Some(profile) = &mut self.profile else { return Task::none() };
                if let (Some(id), Some(note)) = (profile.friend.clone(), profile.note.take()) {
                    self.change_friend(&id, link::FriendChange::Note(note.trim().to_owned()));
                }
                Task::none()
            }
            Message::FriendsOfFilter(filter) => {
                if let Some(of) = &mut self.friends_of {
                    of.filter = filter;
                }
                Task::none()
            }
            Message::FriendsOfMutual(on) => {
                if let Some(of) = &mut self.friends_of {
                    of.mutual = on;
                }
                Task::none()
            }
            Message::FriendsOfAdd(account) => {
                let Some(of) = &mut self.friends_of else { return Task::none() };
                let listed = of.friends.iter().flatten().flatten();
                let Some((_, tag)) = listed.into_iter().find(|(id, _)| *id == account) else {
                    return Task::none();
                };
                let target = tag.clone();
                of.sent.push(account);
                of.pending.push(target.clone());
                self.ask_link(link::Request::Invite { target, real_id: false });
                if self.link.is_none() {
                    let text = t!("Sorry, you can't do this while OpenBattlenet is not connected.");
                    return self.show_toast(Notice::new(Tone::Error, text.to_owned()));
                }
                Task::none()
            }
            Message::Social(link::Update::FriendsOf { account, friends }) => {
                if let Some(profile) = &mut self.profile
                    && profile.friend.as_deref() == Some(account.to_string().as_str())
                    && friends.is_some()
                {
                    profile.their_friends.clone_from(&friends);
                }
                if let Some(of) = &mut self.friends_of
                    && of.friend == account.to_string()
                {
                    of.friends = Some(friends);
                }
                Task::none()
            }
            Message::Social(link::Update::Invited { target, refused })
                if self.friends_of.as_ref().is_some_and(|of| of.pending.contains(&target)) =>
            {
                let Some(of) = &mut self.friends_of else { return Task::none() };
                of.pending.retain(|pending| *pending != target);
                let Some(code) = refused else { return Task::none() };
                let listed = of.friends.iter().flatten().flatten();
                if let Some((account, _)) = listed.into_iter().find(|(_, tag)| *tag == target) {
                    let account = *account;
                    of.sent.retain(|sent| *sent != account);
                }
                self.show_toast(Notice::new(Tone::Error, refused_request(code, &target)))
            }
            Message::Social(link::Update::Invited { target, refused }) => {
                if let Some(add) = &mut self.add_friend {
                    // From the lists of suggested friends: "Add" stays
                    // "Sent" unless refused.
                    if let Some(at) = add.pending.iter().position(|p| *p == target) {
                        add.pending.remove(at);
                        if refused.is_some() {
                            let lists = add.suggestions.iter().flat_map(|found| {
                                [&found.friends_of, &found.recent].into_iter().flatten().flatten()
                            });
                            let accounts: Vec<u64> = lists
                                .filter(|them| them.battle_tag == target)
                                .map(|them| them.account)
                                .collect();
                            add.sent.retain(|sent| !accounts.contains(sent));
                        }
                    } else {
                        add.sending = false;
                    }
                    add.result = Some(match refused {
                        None => AddFriendResult::Sent(target),
                        Some(code) => AddFriendResult::Refused(refused_request(code, &target)),
                    });
                }
                Task::none()
            }
            Message::OpenFriendMenu { id, card } => {
                if !card {
                    self.friend_card = None;
                }
                self.friend_menu = Some(FriendMenu { id, card, sub: None });
                Task::none()
            }
            Message::CloseFriendMenu => {
                if let Some(menu) = self.friend_menu.take()
                    && menu.card
                    && self.friend_card.as_ref().is_some_and(|c| c.id == menu.id && !c.row && !c.card)
                {
                    self.friend_card = None;
                }
                Task::none()
            }
            Message::FriendSubmenu(sub) => {
                if let Some(menu) = &mut self.friend_menu {
                    menu.sub = sub;
                }
                Task::none()
            }
            Message::FriendDo(id, act) => self.friend_do(id, act),
            Message::FriendNoteEdited(written) => {
                match &mut self.friend_dialog {
                    Some(FriendDialog::Note { note, .. }) => *note = written,
                    Some(FriendDialog::SuggestNote { note, .. }) => {
                        *note = written.chars().take(chat::NOTE_LIMIT).collect();
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::SuggestFriendTo(group) => {
                let Some(FriendDialog::Invite { id, name }) = self.friend_dialog.take() else {
                    return Task::none();
                };
                self.friend_dialog = Some(FriendDialog::SuggestNote {
                    id,
                    name,
                    group,
                    note: String::new(),
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::FRIEND_NOTE)
            }
            Message::ConfirmFriendDialog => {
                match self.friend_dialog.take() {
                    Some(FriendDialog::Note { id, note, .. }) => {
                        let note = note.trim().to_owned();
                        self.change_friend(&id, link::FriendChange::Note(note));
                    }
                    Some(FriendDialog::Remove { id, .. }) => {
                        self.change_friend(&id, link::FriendChange::Remove);
                    }
                    Some(FriendDialog::Block { id, .. }) => {
                        self.change_friend(&id, link::FriendChange::Block);
                        // Asked after the block, so the menus learn of it.
                        self.ask_link(link::Request::BlockList);
                    }
                    Some(FriendDialog::BlockMember { account, name, busy: false, done: false, .. }) => {
                        self.ask_link(link::Request::Block { account });
                        let error = self.link.is_none().then(|| {
                            t!("Sorry, you can't do this while OpenBattlenet is not connected.").to_owned()
                        });
                        let busy = error.is_none();
                        self.friend_dialog =
                            Some(FriendDialog::BlockMember { account, name, busy, done: false, error });
                    }
                    Some(FriendDialog::SuggestNote { id, name, group, note, busy: false, .. }) => {
                        let tag = self
                            .friends
                            .iter()
                            .flatten()
                            .find(|friend| friend.id == id)
                            .map_or_else(|| name.clone(), |friend| friend.battle_tag.clone());
                        if let Ok(account) = id.parse::<u64>() {
                            let note = note.trim().to_owned();
                            let friends = vec![(account, tag)];
                            self.ask_link(link::Request::Suggest { group, friends, note: note.clone() });
                            self.friend_dialog = Some(FriendDialog::SuggestNote {
                                id,
                                name,
                                group,
                                note,
                                busy: true,
                                error: None,
                            });
                        }
                    }
                    other => self.friend_dialog = other,
                }
                Task::none()
            }
            Message::InviteFriendTo(group) => {
                if let Some(FriendDialog::Invite { id, .. }) = self.friend_dialog.take() {
                    self.change_friend(&id, link::FriendChange::InviteToGroup(group));
                }
                Task::none()
            }
            Message::CloseFriendDialog => {
                self.friend_dialog = None;
                Task::none()
            }
            Message::Social(link::Update::Blocked { account, done }) => {
                if done && !self.blocked.iter().any(|(found, _)| *found == account) {
                    let battle_tag = self
                        .chats
                        .groups
                        .iter()
                        .flat_map(|group| &group.members)
                        .find(|member| member.account == account)
                        .map(|member| member.battle_tag.clone())
                        .unwrap_or_default();
                    // At once, so the channel shows them blocked; the
                    // server's list follows.
                    self.blocked.push((account, battle_tag));
                }
                if done {
                    self.ask_link(link::Request::BlockList);
                }
                let Some(FriendDialog::BlockMember { account: shown, busy, done: said, error, .. }) =
                    &mut self.friend_dialog
                else {
                    return Task::none();
                };
                if *shown != account {
                    return Task::none();
                }
                *busy = false;
                if !done {
                    // Inferred: the official shows the native layer's
                    // message here, which openbnet does not have.
                    *error = Some(t!("The player could not be blocked.").to_owned());
                    return Task::none();
                }
                *said = true;
                *error = None;
                // Official: `window.setTimeout(() => this.confirmModal(), 3e3)`.
                Task::perform(async { tokio::time::sleep(Duration::from_secs(3)).await }, move |()| {
                    Message::BlockShown(account)
                })
            }
            Message::BlockShown(account) => {
                if matches!(
                    self.friend_dialog,
                    Some(FriendDialog::BlockMember { account: shown, done: true, .. }) if shown == account
                ) {
                    self.friend_dialog = None;
                }
                Task::none()
            }
            Message::Social(link::Update::Refused(text)) => {
                self.show_toast(Notice::new(Tone::Error, text))
            }
            Message::StartChat(id) => {
                self.friend_card = None;
                self.chats.dialog = None;
                let Some(friend) = self.friends.iter().flatten().find(|f| f.id == id) else {
                    return Task::none();
                };
                let Ok(peer) = friend.id.parse::<u64>() else { return Task::none() };
                let tag = friend.battle_tag.clone();
                self.chats.conversation_mut(peer, &tag);
                self.open_chats(Some(chat::Room::Whisper(peer)))
            }
            Message::OpenRoom(room) => {
                self.chats.open = Some(room);
                self.load_room(room);
                iced::widget::operation::focus(crate::view::CHAT_FIELD)
            }
            Message::ToggleChatRail => {
                self.chats.expanded = !self.chats.expanded;
                Task::none()
            }
            Message::ChatDraft(room, draft) => {
                self.tell_typing(room, !draft.is_empty());
                self.chats.drafts.insert(room, draft);
                Task::none()
            }
            Message::SendChat(room) => self.send_chat(room),
            Message::Gif(event) => self.gif_event(event),
            Message::ResizeSentRequests(edge) => self
                .window(Window::SentRequests)
                .map_or_else(Task::none, |id| window::drag_resize(id, edge.direction())),
            Message::ResizeFriends(edge) => self
                .friends_window
                .map_or_else(Task::none, |id| window::drag_resize(id, edge.direction())),
            Message::ResizeChats(edge) => self
                .chats
                .window
                .map_or_else(Task::none, |id| window::drag_resize(id, edge.direction())),
            Message::ResizePopout(peer, edge) => self
                .chats
                .popout(peer)
                .map_or_else(Task::none, |p| window::drag_resize(p.window, edge.direction())),
            Message::PopOutChat(peer) => self.pop_out(peer),
            Message::CloseChat(peer) => {
                self.chats.conversations.retain(|c| c.peer != peer);
                if self.chats.open == Some(chat::Room::Whisper(peer)) {
                    self.chats.open =
                        self.chats.conversations.first().map(|c| chat::Room::Whisper(c.peer));
                    if let Some(room) = self.chats.open {
                        self.load_room(room);
                    }
                }
                Task::none()
            }
            Message::ShowAgain(play) => {
                let show = self.show_again();
                let play = play.map_or_else(Task::none, |product| self.ask_to_play(product));
                Task::batch([show, play])
            }
            Message::ToggleEmoji(room) => {
                self.chats.emoji = (self.chats.emoji != Some(room)).then_some(room);
                if self.chats.emoji.is_some() {
                    self.chats.gif = None;
                }
                Task::none()
            }
            Message::PickEmoji(room, emoji) => {
                let mut draft = self.chats.draft(room).to_owned();
                draft.push_str(&emoji);
                self.chats.drafts.insert(room, draft);
                self.chats.picker.used(&emoji);
                self.chats.emoji = None;
                iced::widget::operation::focus(crate::view::CHAT_FIELD)
            }
            Message::EmojiSearch(search) => {
                self.chats.picker.search = search;
                self.chats.picker.scrolled = 0.0;
                crate::view::emoji_scroll_to(0.0)
            }
            Message::EmojiScrolled(offset) => {
                self.chats.picker.scrolled = offset;
                Task::none()
            }
            Message::EmojiGroup(group) => {
                self.chats.picker.search.clear();
                let offset = crate::view::emoji_group_offset(&self.chats.picker, group);
                self.chats.picker.scrolled = offset;
                crate::view::emoji_scroll_to(offset)
            }
            Message::ToggleTones => {
                self.chats.picker.choosing_tone = !self.chats.picker.choosing_tone;
                Task::none()
            }
            Message::PickTone(tone) => {
                self.chats.picker.tone = tone;
                self.chats.picker.choosing_tone = false;
                Task::none()
            }
            Message::DismissNotification(id) => {
                self.notification_more = None;
                self.notifications.dismiss(id);
                self.ask_link(link::Request::Dismiss(id));
                self.keep_notification_marks()
            }
            Message::ViewNotification(id) => {
                let shown = self.notifications.list().iter().find(|shown| shown.id == id);
                let title = shown.map(|shown| shown.title.clone()).unwrap_or_default();
                self.menu = None;
                let kept = self.update(Message::DismissNotification(id));
                let opened = match id {
                    notifications::Id::Whisper(peer) => {
                        self.chats.conversation_mut(peer, &title);
                        self.open_chats(Some(chat::Room::Whisper(peer)))
                    }
                    notifications::Id::Channel { group, channel } => {
                        self.open_chats(Some(chat::Room::Channel { group, channel }))
                    }
                    notifications::Id::FriendRequest(_) | notifications::Id::GroupInvite(_) => {
                        Task::none()
                    }
                };
                Task::batch([kept, opened])
            }
            Message::AnswerFriendRequest { invitation, accept } => {
                let id = notifications::Id::FriendRequest(invitation);
                self.notification_more = None;
                self.notifications.dismiss(id);
                self.ask_link(link::Request::Answer { invitation, accept });
                self.keep_notification_marks()
            }
            Message::AnswerGroupInvite { invitation, accept } => {
                let id = notifications::Id::GroupInvite(invitation);
                self.notification_more = None;
                // As the official client, a group joined is opened.
                let answered = self.chats.invitations.iter().find(|i| i.id == invitation);
                if accept && let Some(answered) = answered {
                    self.chats.joining = Some(answered.group);
                }
                self.chats.invitations.retain(|i| i.id != invitation);
                if matches!(self.chats.dialog, Some(chat::Dialog::Invitation { invitation: open })
                    if open == invitation)
                {
                    self.chats.dialog = None;
                }
                self.notifications.dismiss(id);
                self.ask_link(link::Request::AnswerGroup { invitation, accept });
                self.keep_notification_marks()
            }
            Message::ClearNotifications(kind) => {
                self.notification_more = None;
                self.notifications.clear(kind);
                self.ask_link(link::Request::Clear(kind));
                self.keep_notification_marks()
            }
            Message::NotificationMore(id) => {
                self.notification_more = id;
                Task::none()
            }
            Message::BellGroupSettings(group) => {
                self.notification_more = None;
                self.menu = None;
                let opened = self.open_chats(None);
                Task::batch([opened, self.update(Message::OpenNotifications(group))])
            }
            Message::FriendCardTimeout(id) => {
                let card = self.friend_card.as_ref().filter(|card| card.id == id);
                // The menu from the card keeps it.
                let menu = self.friend_menu.as_ref().is_some_and(|menu| menu.card && menu.id == id);
                if !menu && card.is_some_and(|card| !card.row && !card.card) {
                    self.friend_card = None;
                }
                Task::none()
            }
            Message::ToggleIconLinks => {
                self.menu = None;
                self.settings.icon_links = !self.settings.icon_links;
                self.save()
            }
            Message::CloseMenu => {
                self.menu = None;
                Task::none()
            }
            Message::Follow(target) => {
                self.menu = None;
                self.follow(target)
            }
            Message::WebInBrowser => {
                let Some(page) = self.web_page() else {
                    return Task::none();
                };
                let showing = self.web.address().unwrap_or(page.url());
                let showing = showing.to_owned();
                self.open_outside(showing)
            }
            Message::Web(number, event) => match self.web.event(number, event) {
                Then::Nothing => Task::none(),
                Then::Arrived(url) => self.follow_pane(&url),
                // Openbnet's own home page stands in.
                Then::Failed if self.page == Page::Home => self.load_content(),
                Then::Failed => Task::none(),
                Then::Fulfil(Wish::OfAge) => {
                    self.settings.of_age = true;
                    self.save()
                }
                Then::Fulfil(Wish::Library) => self.show_page(Page::Library),
                Then::Fulfil(Wish::Open(url)) => self.follow(Target::Url(url)),
                Then::Fulfil(Wish::OpenSignedIn(url)) => self.open_signed_in(url),
                Then::Fulfil(Wish::Game { code, edition }) => {
                    match self.shelf.product_of(&code, edition) {
                        Some(product) => self.show_product(&product),
                        None => Task::none(),
                    }
                }
                Then::OpenInBrowser(url) => self.open_outside(url),
                Then::Copy(text) => iced::clipboard::write(text),
            },
            Message::ReloadWeb => {
                if let Some(pane) = &self.web.pane {
                    self.web.failure = None;
                    pane.reload();
                    return Task::none();
                }
                let Some(page) = self.web_page() else {
                    return Task::none();
                };
                let showing = self.web.address().unwrap_or(page.url()).to_owned();
                self.open_pane(page, showing)
            }
            Message::ChooseOnPage(index) => {
                self.web.choose(index);
                Task::none()
            }
            Message::Go(step) => {
                if let Some(pane) = self.turns_page(step) {
                    match step {
                        Step::Back => pane.back(),
                        Step::Forward => pane.forward(),
                    }
                    return Task::none();
                }
                match self.neighbour(step) {
                    Some(title) => self.select_title(title.id),
                    None => Task::none(),
                }
            }
            Message::Shaders(shaders) => {
                self.shaders = Some(shaders);
                if !shaders {
                    self.web.close();
                }
                // What it is made of depends on this.
                if self.page == Page::Home && self.client_window.is_some() {
                    return match self.web_page() {
                        Some(page) if !self.web.is_open() => {
                            self.open_pane(page, self.first_page(page))
                        }
                        _ => self.load_content(),
                    };
                }
                Task::none()
            }
            Message::UrlOpened(result) => {
                match result {
                    Ok(()) => Task::none(),
                    Err(error) => self.notify(Notice::new(
                        Tone::Error,
                        t!("Could not open your browser: {error}", error = error),
                    )),
                }
            }
            Message::Turn(turn) => {
                let count = self.banners();
                let before = self.carousel.current(count);
                self.carousel.turn(turn, count);
                let current = self.carousel.current(count);
                if current != before {
                    self.leaving = Some(Leaving::new(before, current, turn, Instant::now()));
                }
                self.load_pictures()
            }
            Message::BannerArrived => {
                self.leaving = None;
                Task::none()
            }
            Message::RetryLibrary => self.refresh_library(),
            Message::RetryNews => {
                self.gallery.forget_failures();
                if self.catalog.failed() {
                    self.catalog.forget();
                }
                let id = self.content_id().map(str::to_owned);
                if let Some(page) = id.and_then(|id| self.pages.get_mut(&id)) {
                    page.fetch.forget();
                }
                self.load_content()
            }
            Message::TurnHero(turn) => {
                self.heroes.turn(turn, self.home.heroes(), Instant::now());
                self.load_pictures()
            }
            Message::HeroOver(index) => {
                self.heroes.over(index, self.home.heroes(), Instant::now());
                self.load_pictures()
            }
            Message::HeroArrived => {
                self.heroes.arrived();
                Task::none()
            }
            Message::HoverHero(index, on) => {
                self.heroes.hover(index, on);
                Task::none()
            }
            Message::ScrollRow(row, x) => {
                operation::scroll_to(row_id(row), AbsoluteOffset { x, y: 0.0 })
            }
            Message::RowScrolled(row, x) => {
                self.row_offsets.insert(row, x);
                Task::none()
            }
            Message::NewsScrolled(y) => {
                self.news_offset = y;
                Task::none()
            }
            Message::NewsToTop => {
                operation::scroll_to(NEWS_ID, AbsoluteOffset { x: 0.0, y: 0.0 })
            }
            Message::LoadMoreNews => self.load_more_news(),
            Message::MoreNewsLoaded { content_id, asked, result } => {
                if let Err(error) = &result {
                    eprintln!("openbnet: could not load more news: {error}");
                }
                if let Some(page) = self.pages.get_mut(&content_id) {
                    page.finish_more(asked, result.ok());
                }
                self.load_pictures()
            }
            Message::RetryHome => {
                self.gallery.forget_failures();
                self.home.fetch.forget();
                self.load_content()
            }
            Message::SaleLoaded(cards) => {
                if let Some(home) = self.home.home.as_mut().filter(|home| home.on_sale.is_empty()) {
                    home.on_sale = cards;
                }
                self.load_pictures()
            }
            Message::HomeCached(home) => {
                self.home.cached(home);
                self.load_pictures()
            }
            Message::HomeLoaded(result) => {
                if let Err(error) = &result {
                    eprintln!("openbnet: could not load the home page: {error}");
                }
                self.home.fetched(result.ok(), unix_now());
                self.load_pictures()
            }
            Message::WhatsNewCached(cached) => {
                if let Some(cached) = cached.filter(|_| self.announcements.is_empty()) {
                    self.announcements = cached;
                }
                self.load_pictures()
            }
            Message::WhatsNewLoaded(result) => {
                self.news_fetch.finish(result.is_ok(), unix_now());
                match result {
                    Ok(cards) => self.announce(cards),
                    Err(error) => {
                        eprintln!("openbnet: could not load what is new: {error}");
                        Task::none()
                    }
                }
            }
            Message::RetryWhatsNew => {
                self.news_fetch.forget();
                self.load_whats_new()
            }
            Message::ClearWhatsNew => {
                let all = self.announcements.iter().map(|card| news_id(card).to_owned());
                self.settings.cleared_news = all.collect();
                // Its icon goes with the last announcement.
                if self.menu == Some(Menu::WhatsNew) {
                    self.menu = None;
                }
                self.save()
            }
            Message::RatingLoaded { url, result } => {
                let state = self.ratings.entry(url).or_default();
                state.fetch.finish(result.is_ok(), unix_now());
                match result {
                    Ok(rating) => state.rating = rating,
                    Err(error) => eprintln!("openbnet: could not load an age rating: {error}"),
                }
                self.load_pictures()
            }
            Message::AlertLoaded { address, result } => {
                let alert = self.alerts.entry(address).or_default();
                alert.fetch.finish(result.is_ok(), unix_now());
                match result {
                    Ok(text) => alert.text = text,
                    Err(error) => eprintln!("openbnet: could not load a game's alert: {error}"),
                }
                Task::none()
            }
            Message::CatalogCached(cached) => {
                if let (None, Some(cached)) = (&self.presentations, cached) {
                    self.set_presentations(cached);
                }
                Task::batch([
                    self.fill_favorites(),
                    self.load_content(),
                    self.ask_about_all(),
                    self.load_sale(),
                ])
            }
            Message::CatalogLoaded { region, result } => {
                if region != self.settings.region {
                    return Task::none();
                }
                self.catalog.finish(result.is_ok(), unix_now());
                match result {
                    Ok(presentations) => self.set_presentations(presentations),
                    Err(error) => eprintln!("openbnet: could not load the catalog: {error}"),
                }
                Task::batch([
                    self.fill_favorites(),
                    self.load_content(),
                    self.ask_about_all(),
                    self.load_sale(),
                ])
            }
            Message::PageCached { content_id, page } => {
                self.pages.entry(content_id).or_default().cached(page);
                self.load_pictures()
            }
            Message::ShopProductLoaded { product, result, cached } => {
                self.shop_product_loaded(product, result, cached)
            }
            Message::PageLoaded { content_id, result } => {
                if let Err(error) = &result {
                    eprintln!("openbnet: could not load a game page: {error}");
                }
                self.mine.pages.remove(&content_id);
                self.mine.products.clear();
                self.pages
                    .entry(content_id)
                    .or_default()
                    .fetched(result.ok(), unix_now());
                Task::batch([self.load_shop_cards(), self.load_pictures()])
            }
            Message::ShopCardsLoaded { asked, result } => {
                match result {
                    Ok(cards) if asked == self.mine.account => {
                        let changed = self.learn_expansions(&cards);
                        self.mine.answered(cards);
                        self.tell_played_game_pass();
                        if std::env::var_os("OPENBNET_DEBUG_OFFERS").is_some() {
                            self.explain_offers();
                        }
                        let save = if changed { self.save() } else { Task::none() };
                        let web = self.show_web_of_game();
                        let packs = self.licensed_packs();
                        return Task::batch([save, web, self.load_pictures(), packs]);
                    }
                    Ok(_) => {}
                    // The general offers stay.
                    Err(error) => {
                        eprintln!("openbnet: could not load the account's offers: {error}");
                        // Whether the session itself has ended is for the
                        // renewal to find out: at the next tick, not in ten
                        // minutes.
                        if error.refused {
                            self.last_renewal = None;
                        }
                        if asked == self.mine.account {
                            self.mine.waiting = 0;
                            self.mine.ask_again();
                        }
                    }
                }
                Task::none()
            }
            Message::PictureLoaded { key, result } => {
                if let Err(error) = &result {
                    eprintln!("openbnet: could not load a picture: {error}");
                }
                self.gallery.finish(&key, result.ok(), unix_now());
                self.load_pictures()
            }
            Message::LiveLoaded {
                product,
                region,
                result,
            } => {
                let lookup = (product, region);
                self.lookups.finish(&lookup);
                let mut ahead = None;
                match result {
                    Ok(version) => {
                        let live = version.map_or(Live::Unpublished, Live::Ready);
                        self.live.insert(lookup.clone(), live);
                        ahead = Some(lookup.0);
                    }
                    Err(error) => {
                        eprintln!("openbnet: could not look up {}: {error}", lookup.0);
                        // What was known is better than nothing.
                        let known = self.live.get(&lookup);
                        if !matches!(known, Some(Live::Ready(_) | Live::Unpublished)) {
                            self.live.insert(lookup, Live::Failed(error));
                        }
                    }
                }
                let ahead = match ahead {
                    Some(product) if !self.has_update(&product) => self.look_ahead(&product),
                    _ => Task::none(),
                };
                Task::batch([self.start_lookups(), self.auto_update(), ahead])
            }
            Message::Locate => self.locate(self.product()),
            Message::LocateProduct(product) => self.locate(product),
            Message::Located { product, result } => {
                self.locating = false;
                self.located(&product, result)
            }
            Message::InstallAfresh(product) => {
                self.settings.installers.remove(product);
                self.open_install(product)
            }
            Message::KeyTyped(typed) => {
                if let Some(dialog) = &mut self.key_dialog {
                    dialog.typed = typed;
                    dialog.wrong = false;
                }
                Task::none()
            }
            Message::KeyFound { product, key } => self.key_found(product, key),
            Message::UseKey => self.use_key(),
            Message::CloseKey => {
                self.key_dialog = None;
                Task::none()
            }
            Message::SetUp { product, result } => self.set_up_ended(product, result),
            Message::InstallsChecked(states) => {
                for (product, state) in states {
                    let (Installed::Present { root, .. } | Installed::Missing { root }) = &state
                    else {
                        continue;
                    };
                    // Unless it was located elsewhere in the meantime.
                    if self.settings.installs.get(&product) == Some(root) {
                        self.installs.insert(product, state);
                    }
                }
                self.find_unfinished();
                Task::batch([
                    self.look_up_languages(),
                    self.forget_updates(),
                    self.fill_favorites(),
                    self.look_up_new(),
                    self.play_asked(),
                ])
            }
            Message::Play(product) if self.shows_editor(product) => self.start_editor(product),
            Message::Play(product) => self.play(product),
            Message::PlayWithoutLogin(product) if self.changing(product).is_some() => {
                self.make_way(product, false);
                Task::none()
            }
            Message::PlayWithoutLogin(product) => self.start(product, None),
            Message::Stop(product) if self.shows_editor(product) => {
                self.stop_instance(model::editor_key(product))
            }
            Message::Stop(product) => self.stop_game(product),
            Message::HelperChecked(has_helper) => {
                self.has_helper = Some(has_helper);
                Task::none()
            }
            Message::GamePassChecked(id, answer) => {
                self.game_pass.insert(id, answer);
                Task::none()
            }
            Message::LoginFound(product, handoff, license, found) => {
                self.login_found(product, handoff, license, found)
            }
            Message::CancelGameSignIn => {
                self.cancel_game_sign_in();
                Task::none()
            }
            Message::GameSignedIn(result) => self.game_signed_in(result),
            Message::Update(product) => {
                self.queue_update(product);
                self.turn_downloads(true)
            }
            Message::Install(product) => self.open_install(product),
            Message::InstallFacts { product, result } => self.facts_found(product, result),
            Message::ChooseFolder => self.choose_folder(),
            Message::FolderChosen(folder) => {
                self.locating = false;
                let name = self.folder_name();
                let Some((dialog, folder)) = self.install.as_mut().zip(folder) else {
                    return Task::none();
                };
                dialog.folder = installer::folder_in(&folder, &name);
                self.look_at_place()
            }
            Message::PlaceChecked(folder, place) => {
                if let Some(dialog) = self.install.as_mut().filter(|it| it.folder == folder) {
                    dialog.place = Some(place);
                }
                Task::none()
            }
            Message::SelectLocale(locale) => {
                self.menu = None;
                if let Some(dialog) = &mut self.install {
                    dialog.locale = locale;
                }
                Task::none()
            }
            Message::CloseInstall => {
                self.menu = None;
                self.install = None;
                Task::none()
            }
            Message::StartInstall => {
                self.menu = None;
                let Some(dialog) = self.install.take_if(|dialog| dialog.can_start()) else {
                    return Task::none();
                };
                self.settings.locale = Some(dialog.locale.clone());
                let saved =
                    Saved::new(dialog.product, dialog.folder, dialog.locale, Kind::Install);
                self.downloads.add(Saved { packs: dialog.packs.tags(), ..saved });
                self.turn_downloads(true)
            }
            Message::ChoosePack(index, wanted) => {
                if let Some(packs) = self.packs_shown() {
                    packs.choose(index, wanted);
                }
                Task::none()
            }
            Message::PackSizes { product, sizes } => {
                let install = self.install.as_mut().filter(|dialog| dialog.product == product);
                if let Some(dialog) = install {
                    dialog.packs.sized(sizes);
                } else if let Some(dialog) = self.modify.as_mut().filter(|it| it.product == product) {
                    dialog.packs.sized(sizes);
                }
                Task::none()
            }
            Message::GameSize(product, size) => {
                if let Some(dialog) = self.install.as_mut().filter(|it| it.product == product) {
                    dialog.measured = size;
                    dialog.counting = false;
                }
                Task::none()
            }
            Message::Modify(product) => self.open_modify(product),
            Message::ModifyLanguages(languages) => {
                self.menu = None;
                if let Some(dialog) = &mut self.modify {
                    dialog.languages = Some(languages);
                }
                Task::none()
            }
            Message::CloseModify => {
                self.close_modify();
                Task::none()
            }
            Message::StartModify => self.start_modify(),
            Message::AskRemove(product) => {
                self.menu = None;
                if self.may_remove(product) {
                    let (root, is_there) = match self.installs.get(product) {
                        Some(Installed::Present { root, .. }) => (root.clone(), true),
                        Some(Installed::Missing { root }) => (root.clone(), false),
                        _ => return Task::none(),
                    };
                    self.remove =
                        Some(installer::RemoveDialog { product, root, is_there, delete: false });
                }
                Task::none()
            }
            Message::DeleteFiles(delete) => {
                if let Some(dialog) = &mut self.remove {
                    dialog.delete = delete && dialog.is_there;
                }
                Task::none()
            }
            Message::CloseRemove => {
                self.remove = None;
                Task::none()
            }
            Message::Remove => self.remove_game(),
            Message::Removed { product, root, result } => self.game_removed(product, root, result),
            Message::PauseDownload(product) => {
                self.downloads.pause(product);
                self.turn_downloads(true)
            }
            Message::ResumeDownload(product) => {
                self.downloads.resume(product);
                self.load_in_game();
                self.turn_downloads(true)
            }
            Message::MoveDownloadUp(product) => {
                let used = self.folders_in_use();
                self.downloads.move_up(product, |folder| used.iter().all(|used| used != folder));
                self.turn_downloads(true)
            }
            Message::CancelDownload(product) => self.cancel_download(product),
            Message::RemoveDownload(product) => {
                let stage = self.downloads.get(product).map(|entry| entry.stage());
                if matches!(stage, Some(Stage::Preparing | Stage::Running)) {
                    self.removing_download = Some(product);
                    return Task::none();
                }
                self.cancel_download(product)
            }
            Message::ConfirmRemoveDownload(remove) => match self.removing_download.take() {
                Some(product) if remove => self.cancel_download(product),
                _ => Task::none(),
            },
            Message::PauseDownloads => {
                self.downloads.pause_all();
                self.turn_downloads(true)
            }
            Message::StartDownloads => self.start_all_downloads(),
            Message::TurnDownloads => self.turn_downloads(false),
            Message::Downloaded(saved, installed) => self.downloaded(saved, installed),
            Message::Launch { product, event } => self.launch_event(product, event),
            Message::UmuResolved(result) => {
                let failed = result.as_ref().err().map(|error| {
                    Notice::new(Tone::Error, t!("Games cannot be started: {error}", error = error))
                });
                self.umu = Some(result);
                failed.map_or_else(Task::none, |notice| self.notify(notice))
            }
            Message::DisplayProbed(result) => {
                self.display = result.ok();
                Task::none()
            }
            Message::RendererKnown(information) => {
                self.renderer = Some((information.graphics_backend, information.graphics_adapter));
                Task::none()
            }
            Message::Notified(Outcome::OpenLog(log)) | Message::OpenLog(log) => {
                // From the menu beside Play.
                self.menu = self.menu.filter(|menu| *menu != Menu::Options);
                Task::perform(
                    backend::detached(move || backend::open_log(&log)),
                    Message::LogOpened,
                )
            }
            Message::Notified(Outcome::Failed(notice, error)) => {
                eprintln!("openbnet: no desktop notification: {error}");
                self.show_toast(notice)
            }
            Message::CloseToast(id) => {
                self.toasts.retain(|toast| toast.id != id);
                Task::none()
            }
            Message::LogOpened(result) => match result {
                Ok(()) => Task::none(),
                Err(error) => {
                    let text = t!("Could not open the log: {error}", error = error);
                    self.notify(Notice::new(Tone::Error, text))
                }
            },
            Message::ShowSettingsPage(page) => {
                self.voice.leave();
                self.settings_page = page;
                // Not at the start: iced has no renderer until a window is open.
                if page == SettingsPage::About && self.renderer.is_none() {
                    return iced::system::information().map(Message::RendererKnown);
                }
                Task::none()
            }
            Message::SocialOption(option, on) => {
                let social = &mut self.settings.social;
                match option {
                    SocialOption::HideRealId => social.hide_real_id = on,
                    SocialOption::HideOffline => social.hide_offline = on,
                    SocialOption::HideOfflineAll => social.hide_offline_all = on,
                    SocialOption::Flash => social.flash = on,
                    SocialOption::FilterLanguage => social.filter_language = on,
                    SocialOption::ShareTyping => social.share_typing = on,
                    SocialOption::ShowMedia => social.show_media = on,
                    SocialOption::AutoPopout => social.auto_popout = on,
                    SocialOption::HidePopoutsInGame => social.hide_popouts_in_game = on,
                }
                self.save()
            }
            Message::ResetSettings => {
                match self.settings_page {
                    SettingsPage::App => return self.reset_client_options(),
                    SettingsPage::Downloads => return self.reset_downloading(),
                    // It has no such button.
                    SettingsPage::GameSettings => return Task::none(),
                    SettingsPage::FriendsChat => self.settings.social = Default::default(),
                    // Official: asks first.
                    SettingsPage::Notifications => {
                        self.reset_asked = true;
                        return Task::none();
                    }
                    SettingsPage::VoiceChat => {
                        return self.update(Message::Voice(crate::voice::Event::AskReset));
                    }
                    SettingsPage::Safety | SettingsPage::Privacy | SettingsPage::About => {
                        return Task::none();
                    }
                }
                self.save()
            }
            Message::ConfirmServices(on) => {
                if !std::mem::take(&mut self.services_asked) || !on {
                    return Task::none();
                }
                self.settings.client.online_services = true;
                Task::batch([self.apply_services(), self.saved_changes()])
            }
            Message::ConfirmReset(reset) => {
                self.reset_asked = false;
                if !reset {
                    return Task::none();
                }
                self.settings.notify = Default::default();
                self.saved_changes()
            }
            Message::NotifyOption(option, on) => {
                let notify = &mut self.settings.notify;
                match option {
                    NotifyOption::TaskbarCount => notify.taskbar_count = on,
                    NotifyOption::Toasts => notify.toasts = on,
                    NotifyOption::HideToastsInGame => notify.hide_toasts_in_game = on,
                    NotifyOption::HideToastsFullScreen => notify.hide_toasts_full_screen = on,
                    NotifyOption::Sounds => notify.sounds = on,
                    NotifyOption::MuteInGame => notify.mute_in_game = on,
                }
                self.saved_changes()
            }
            Message::NotifyPosition(position) => {
                self.settings.notify.position = position;
                self.saved_changes()
            }
            Message::NotifyMonitor(monitor) => {
                self.settings.notify.monitor = monitor;
                self.saved_changes()
            }
            Message::NotifyVolume(volume) => {
                // Greyed with the sounds off: it does not move.
                if !self.settings.notify.sounds {
                    return Task::none();
                }
                self.settings.notify.volume = volume.min(100);
                self.saved_changes()
            }
            Message::NotifyCell(category, column, who) => {
                self.settings.notify.set(category, column, who);
                self.saved_changes()
            }
            Message::NotifyFold(section) => {
                if !self.notify_open.remove(&section) {
                    self.notify_open.insert(section);
                }
                Task::none()
            }
            Message::NotifyFoldAll => {
                if self.notify_open.is_empty() {
                    self.notify_open = crate::alerts::Section::ALL.into();
                } else {
                    self.notify_open.clear();
                }
                Task::none()
            }
            Message::SavedShown(count) => {
                if self.saved_shown == Some(count) {
                    self.saved_shown = None;
                }
                Task::none()
            }
            Message::OpenNotifySettings(section) => {
                self.menu = None;
                self.notification_more = None;
                self.settings_page = SettingsPage::Notifications;
                if let Some(section) = section {
                    self.notify_open.insert(section);
                }
                let client = self.client_window.map_or_else(Task::none, window::gain_focus);
                Task::batch([client, self.update(Message::OpenSettings)])
            }
            Message::OpenList(kind) => {
                self.list_dialog = Some(ListDialog { kind, items: None, selected: None, notice: None });
                self.ask_link(match kind {
                    ListKind::Blocked => link::Request::BlockList,
                });
                if self.link.is_none()
                    && let Some(dialog) = &mut self.list_dialog
                {
                    dialog.items = Some(None);
                }
                Task::none()
            }
            Message::ListSelect(id) => {
                if let Some(dialog) = &mut self.list_dialog {
                    dialog.selected = Some(id);
                }
                Task::none()
            }
            Message::ListAct => {
                let Some(dialog) = &mut self.list_dialog else { return Task::none() };
                let Some(id) = dialog.selected.take() else { return Task::none() };
                let name = dialog
                    .items
                    .iter()
                    .flatten()
                    .flatten()
                    .find(|(item, _)| *item == id)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default();
                let request = match dialog.kind {
                    ListKind::Blocked => link::Request::Unblock { account: id, battle_tag: name },
                };
                self.ask_link(request);
                Task::none()
            }
            Message::CloseList => {
                self.list_dialog = None;
                Task::none()
            }
            Message::Social(link::Update::BlockList(found)) => {
                if let Some(found) = &found {
                    self.blocked = found.clone();
                }
                if let Some(dialog) = &mut self.list_dialog
                    && dialog.kind == ListKind::Blocked
                {
                    dialog.items = Some(found);
                }
                Task::none()
            }
            Message::Social(link::Update::SentRequests(sent)) => {
                if let Some(window) = &mut self.sent_requests {
                    window.items = Some(sent);
                }
                Task::none()
            }
            Message::OpenSentRequests => {
                self.menu = None;
                self.ask_link(link::Request::SentRequests);
                let items = if self.link.is_some() { None } else { Some(Vec::new()) };
                if let Some(window) = &mut self.sent_requests {
                    window.items = items.or(window.items.take());
                    return window::gain_focus(window.window);
                }
                let size = crate::view::SENT_REQUESTS_SIZE;
                let (id, open) = self.open_window(own_window(size, Size::new(320.0, 240.0), true));
                self.sent_requests = Some(SentRequests { window: id, items });
                open.discard()
            }
            Message::NewGroup => {
                self.dialog_text = iced::widget::text_editor::Content::new();
                self.chats.dialog = Some(chat::Dialog::Create {
                    joining: false,
                    name: String::new(),
                    link: String::new(),
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::GroupTab(to_join) => {
                if let Some(chat::Dialog::Create { joining, error, .. }) = &mut self.chats.dialog {
                    *joining = to_join;
                    *error = None;
                }
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::GroupName(text) => {
                if let Some(chat::Dialog::Create { name, .. }) = &mut self.chats.dialog {
                    *name = chat::cut(&text, chat::GROUP_NAME_LIMIT);
                }
                Task::none()
            }
            Message::GroupLink(text) => {
                if let Some(chat::Dialog::Create { link, error, .. }) = &mut self.chats.dialog {
                    *link = text;
                    *error = None;
                }
                Task::none()
            }
            Message::DialogEdit(action) => {
                use iced::widget::text_editor::{Action, Edit, Motion};
                // What the official client lets each box hold.
                let most = match &self.chats.dialog {
                    Some(chat::Dialog::BanMember { .. }) => chat::BAN_REASON_LIMIT,
                    Some(chat::Dialog::SuggestNote { .. }) => chat::NOTE_LIMIT,
                    Some(chat::Dialog::MessageOfTheDay { .. }) => chat::MOTD_LIMIT,
                    Some(
                        chat::Dialog::Create { .. }
                        | chat::Dialog::GroupSettings(_)
                        | chat::Dialog::CreateChannel { .. }
                        | chat::Dialog::ChannelSettings { .. },
                    ) => chat::DESCRIPTION_LIMIT,
                    _ => usize::MAX,
                };
                // "Add a Note" sends with Enter.
                if matches!(self.chats.dialog, Some(chat::Dialog::SuggestNote { .. }))
                    && matches!(action, Action::Edit(Edit::Enter))
                {
                    return self.update(Message::SubmitSuggestNote);
                }
                self.dialog_text.perform(action);
                let written = self.dialog_text.text();
                let written = written.strip_suffix('\n').unwrap_or(&written);
                if written.chars().count() > most {
                    let kept = chat::cut(written, most);
                    self.dialog_text = iced::widget::text_editor::Content::with_text(&kept);
                    self.dialog_text.perform(Action::Move(Motion::DocumentEnd));
                }
                Task::none()
            }
            Message::SubmitGroup => {
                let Some(chat::Dialog::Create { joining, name, link, busy, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                let request = if *joining {
                    if link.trim().is_empty() {
                        return Task::none();
                    }
                    link::Request::JoinGroup(link.trim().to_owned())
                } else {
                    if name.trim().is_empty() {
                        return Task::none();
                    }
                    let description = self.dialog_text.text().trim().to_owned();
                    link::Request::CreateGroup { name: name.trim().to_owned(), description }
                };
                *busy = true;
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::GroupMade(made)) => match made {
                Ok(group) => {
                    self.chats.dialog = None;
                    let first =
                        self.chats.group(group).and_then(|g| g.channels.first()).map(|c| c.id);
                    match first {
                        Some(channel) => {
                            self.update(Message::OpenRoom(chat::Room::Channel { group, channel }))
                        }
                        None => Task::none(),
                    }
                }
                Err(why) => {
                    if let Some(chat::Dialog::Create { busy, error, .. }) = &mut self.chats.dialog {
                        *busy = false;
                        *error = Some(why);
                    }
                    Task::none()
                }
            },
            Message::NewChat => {
                self.chats.dialog = Some(chat::Dialog::StartChat {
                    filter: String::new(),
                    chosen: std::collections::BTreeSet::new(),
                    busy: false,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::ChatFilter(text) => {
                if let Some(chat::Dialog::StartChat { filter, .. }) = &mut self.chats.dialog {
                    *filter = text;
                }
                Task::none()
            }
            Message::StartChatToggle(account) => {
                if let Some(chat::Dialog::StartChat { chosen, .. }) = &mut self.chats.dialog
                    && !chosen.remove(&account)
                {
                    chosen.insert(account);
                }
                Task::none()
            }
            Message::StartChosen => {
                let Some(chat::Dialog::StartChat { chosen, busy, .. }) = &mut self.chats.dialog else {
                    return Task::none();
                };
                if *busy || chosen.is_empty() {
                    return Task::none();
                }
                let accounts: Vec<u64> = chosen.iter().copied().collect();
                if let [one] = accounts[..] {
                    return self.update(Message::StartChat(one.to_string()));
                }
                // Official: `validateMultichatSize`, the account counted.
                if accounts.len() + 1 > self.chats.limits.chat_members {
                    let full = chat_full_words(self.chats.limits.chat_members);
                    return self.show_toast(Notice::new(Tone::Error, full));
                }
                *busy = true;
                self.ask_link(link::Request::CreateChat { accounts });
                Task::none()
            }
            Message::AddPeopleTo(group) => {
                self.chats.group_menu = None;
                self.chats.dialog = Some(chat::Dialog::AddPeople {
                    group: Some(group),
                    with: None,
                    filter: String::new(),
                    chosen: std::collections::BTreeSet::new(),
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::AddPeopleWith(peer) => {
                self.chats.dialog = Some(chat::Dialog::AddPeople {
                    group: None,
                    with: Some(peer),
                    filter: String::new(),
                    chosen: std::collections::BTreeSet::new(),
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::AddPeopleFilter(text) => {
                if let Some(chat::Dialog::AddPeople { filter, .. }) = &mut self.chats.dialog {
                    *filter = text;
                }
                Task::none()
            }
            Message::AddPeopleToggle(account) => {
                if let Some(chat::Dialog::AddPeople { chosen, .. }) = &mut self.chats.dialog
                    && !chosen.remove(&account)
                {
                    chosen.insert(account);
                }
                Task::none()
            }
            Message::SendAddPeople => {
                let Some(chat::Dialog::AddPeople { group, .. }) = &self.chats.dialog else {
                    return Task::none();
                };
                let already = group.and_then(|id| self.chats.group(id)).map_or(0, chat::Group::chat_count);
                let most = self.chats.limits.chat_members;
                let Some(chat::Dialog::AddPeople { group, with, chosen, busy, error, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy || chosen.is_empty() {
                    return Task::none();
                }
                let (group, with) = (*group, *with);
                let mut accounts: Vec<u64> = chosen.iter().copied().collect();
                // The friend of the conversation, chosen already.
                if let Some(peer) = with {
                    accounts.retain(|&account| account != peer);
                    accounts.insert(0, peer);
                }
                let count = accounts.len() + if group.is_some() { already } else { 1 };
                if count > most {
                    *error = Some(chat_full_words(most));
                    return Task::none();
                }
                *busy = true;
                *error = None;
                self.ask_link(match group {
                    Some(group) => link::Request::AddToChat { group, accounts },
                    None => link::Request::CreateChat { accounts },
                });
                Task::none()
            }
            Message::Social(link::Update::ChatMade(made)) => match made {
                Ok(group) => {
                    self.chats.dialog = None;
                    // Opened once it is among the groups, as one joined.
                    self.chats.joining = Some(group);
                    let first = self.chats.group(group).and_then(|g| g.channels.first()).map(|c| c.id);
                    match first {
                        Some(channel) => {
                            self.chats.joining = None;
                            self.update(Message::OpenRoom(chat::Room::Channel { group, channel }))
                        }
                        None => Task::none(),
                    }
                }
                Err(why) => {
                    match &mut self.chats.dialog {
                        Some(chat::Dialog::StartChat { busy, .. }) => {
                            *busy = false;
                            return self.show_toast(Notice::new(Tone::Error, why));
                        }
                        Some(chat::Dialog::AddPeople { busy, error, .. }) => {
                            *busy = false;
                            *error = Some(why);
                        }
                        _ => return self.show_toast(Notice::new(Tone::Error, why)),
                    }
                    Task::none()
                }
            },
            Message::Social(link::Update::ChatInvited(done)) => {
                match (&mut self.chats.dialog, done) {
                    (Some(chat::Dialog::AddPeople { busy, error, .. }), Err(why)) => {
                        *busy = false;
                        *error = Some(why);
                    }
                    (Some(chat::Dialog::AddPeople { .. }), Ok(())) => self.chats.dialog = None,
                    (_, Err(why)) => return self.show_toast(Notice::new(Tone::Error, why)),
                    _ => {}
                }
                Task::none()
            }
            Message::RenameChat(group) => {
                self.chats.group_menu = None;
                let Some(found) = self.chats.group(group) else { return Task::none() };
                let Some(channel) = found.channels.first() else { return Task::none() };
                // Official: `prefill` with the name given, empty when none.
                self.chats.dialog = Some(chat::Dialog::RenameChat {
                    group,
                    channel: channel.id,
                    name: channel.name.clone(),
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::ChatNameEdit(text) => {
                let most = self.chats.limits.chat_name;
                if let Some(chat::Dialog::RenameChat { name, .. }) = &mut self.chats.dialog {
                    *name = chat::cut(&text, most);
                }
                Task::none()
            }
            Message::SaveChatName(reset) => {
                let Some(chat::Dialog::RenameChat { group, channel, name, busy, error }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                let name = if reset { String::new() } else { name.trim().to_owned() };
                // Official: `validation: "length"`; an empty name is what
                // "Reset Name" gives.
                if *busy || (!reset && name.is_empty()) {
                    return Task::none();
                }
                *busy = true;
                *error = None;
                // The name is the chat's club's own, not its channel's.
                let (group, _) = (*group, *channel);
                self.ask_link(link::Request::SaveGroupProfile { group, name: Some(name), description: None });
                Task::none()
            }
            Message::PushNotify(group) => {
                self.chats.bell_menu = None;
                let mut settings = self.chats.notifications.get(&group).cloned().unwrap_or_default();
                // Unsaid is shown on, as the official checkbox's default.
                settings.push = Some(!settings.push.unwrap_or(true));
                self.chats.notifications.insert(group, settings.clone());
                self.ask_link(link::Request::SaveNotifications { group, settings });
                Task::none()
            }
            Message::InviteMembers(group) => {
                // A plain member, who may not invite, suggests instead, as
                // the official Add People button does.
                if self.chats.group(group).is_some_and(chat::Group::suggests) {
                    return self.update(Message::SuggestMembers(group));
                }
                self.chats.group_menu = None;
                self.chats.dialog = Some(chat::Dialog::Invite {
                    group,
                    link_tab: false,
                    filter: String::new(),
                    chosen: std::collections::BTreeSet::new(),
                    pending: std::collections::BTreeSet::new(),
                    link: chat::InviteLink::Loading,
                    options: false,
                    life: chat::LINK_LIFE_DEFAULT,
                    uses: chat::LINK_USES_DEFAULT,
                    picking: None,
                    busy: false,
                });
                self.ask_link(link::Request::GroupPending(group));
                Task::none()
            }
            Message::InviteTab(to_link) => {
                let Some(chat::Dialog::Invite { group, link_tab, link, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                *link_tab = to_link;
                if to_link && *link == chat::InviteLink::Loading {
                    let group = *group;
                    self.ask_link(link::Request::InviteLink(group));
                }
                Task::none()
            }
            Message::InviteFilter(text) => {
                if let Some(chat::Dialog::Invite { filter, .. }) = &mut self.chats.dialog {
                    *filter = text;
                }
                Task::none()
            }
            Message::InviteToggle(account) => {
                if let Some(chat::Dialog::Invite { chosen, .. }) = &mut self.chats.dialog
                    && !chosen.remove(&account)
                {
                    chosen.insert(account);
                }
                Task::none()
            }
            Message::SendInvites => {
                let Some(chat::Dialog::Invite { group, chosen, busy, .. }) = &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if chosen.is_empty() {
                    return Task::none();
                }
                *busy = true;
                let request = link::Request::InviteMany {
                    group: *group,
                    accounts: chosen.iter().copied().collect(),
                };
                self.ask_link(request);
                Task::none()
            }
            Message::SuggestMembers(group) => {
                self.chats.group_menu = None;
                if self.chats.group(group).is_none() {
                    return Task::none();
                }
                self.chats.dialog = Some(chat::Dialog::Suggest {
                    group,
                    filter: String::new(),
                    chosen: std::collections::BTreeSet::new(),
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::SuggestFilter(text) => {
                if let Some(chat::Dialog::Suggest { filter, .. }) = &mut self.chats.dialog {
                    *filter = text;
                }
                Task::none()
            }
            Message::SuggestToggle(account) => {
                if let Some(chat::Dialog::Suggest { chosen, .. }) = &mut self.chats.dialog
                    && !chosen.remove(&account)
                {
                    chosen.insert(account);
                }
                Task::none()
            }
            Message::SendSuggestions => {
                let friends_known = self.friends.clone();
                let Some(chat::Dialog::Suggest { group, chosen, busy, error, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if chosen.is_empty() || *busy {
                    return Task::none();
                }
                let group = *group;
                let friends: Vec<(u64, String)> = chosen
                    .iter()
                    .map(|account| {
                        let tag = friends_known
                            .iter()
                            .flatten()
                            .find(|friend| friend.id == account.to_string())
                            .map(|friend| friend.battle_tag.clone())
                            .unwrap_or_default();
                        (*account, tag)
                    })
                    .collect();
                if let [(account, name)] = friends.as_slice() {
                    // One friend: "Add a Note" first, as the official client.
                    self.chats.dialog = Some(chat::Dialog::SuggestNote {
                        group,
                        account: *account,
                        name: name.clone(),
                        busy: false,
                        error: None,
                    });
                    self.dialog_text = iced::widget::text_editor::Content::new();
                    return iced::widget::operation::focus(crate::view::DIALOG_FIELD);
                }
                *busy = true;
                *error = None;
                self.ask_link(link::Request::Suggest { group, friends, note: String::new() });
                Task::none()
            }
            Message::SubmitSuggestNote => {
                let note: String =
                    self.dialog_text.text().trim().chars().take(chat::NOTE_LIMIT).collect();
                let Some(chat::Dialog::SuggestNote { group, account, name, busy, error }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                *error = None;
                let request =
                    link::Request::Suggest { group: *group, friends: vec![(*account, name.clone())], note };
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::Suggested(done)) => {
                if let Some(FriendDialog::SuggestNote { busy, error, .. }) = &mut self.friend_dialog
                    && *busy
                {
                    match &done {
                        Ok(()) => self.friend_dialog = None,
                        Err(why) => {
                            *busy = false;
                            *error = Some(why.clone());
                        }
                    }
                }
                match &mut self.chats.dialog {
                    Some(
                        chat::Dialog::Suggest { busy, error, .. }
                        | chat::Dialog::SuggestNote { busy, error, .. },
                    ) if *busy => match done {
                        Ok(()) => self.chats.dialog = None,
                        Err(why) => {
                            *busy = false;
                            *error = Some(why);
                        }
                    },
                    _ => {}
                }
                Task::none()
            }
            Message::Social(link::Update::GroupSuggestions { group, suggestions }) => {
                if suggestions.is_empty() {
                    self.chats.suggestions.remove(&group);
                } else {
                    self.chats.suggestions.insert(group, suggestions);
                }
                Task::none()
            }
            Message::AnswerSuggestion { suggestion, accept } => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &self.chats.dialog {
                    let group = settings.group;
                    self.ask_link(link::Request::AnswerSuggestion { group, suggestion, accept });
                }
                Task::none()
            }
            Message::Social(link::Update::SuggestionRefused(words)) => {
                self.show_toast(Notice::new(Tone::Error, words))
            }
            Message::ReviewSuggestions(group) => {
                let task = self.update(Message::OpenGroupSettings(group));
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.section = chat::Section::Members;
                    settings.list = chat::MemberList::Suggested;
                }
                task
            }
            Message::OpenGroupInvitation(invitation) => {
                if self.chats.invitations.iter().any(|i| i.id == invitation) {
                    self.chats.dialog = Some(chat::Dialog::Invitation { invitation });
                }
                Task::none()
            }
            Message::Social(link::Update::GroupInvitations(invitations)) => {
                // An invitation answered elsewhere, or withdrawn, closes.
                if let Some(chat::Dialog::Invitation { invitation }) = self.chats.dialog
                    && !invitations.iter().any(|i| i.id == invitation)
                {
                    self.chats.dialog = None;
                }
                self.chats.invitations = invitations;
                Task::none()
            }
            Message::Social(link::Update::GroupInvited(sent)) => {
                self.chats.dialog = None;
                if sent == 0 {
                    return self.show_toast(Notice::new(
                        Tone::Error,
                        t!("The invitations could not be sent.").to_owned(),
                    ));
                }
                Task::none()
            }
            Message::Social(link::Update::GroupPending { group: of, accounts }) => {
                if let Some(chat::Dialog::Invite { group, pending, .. }) = &mut self.chats.dialog
                    && *group == of
                {
                    *pending = accounts.into_iter().collect();
                }
                Task::none()
            }
            Message::Social(link::Update::InviteLink { group: of, link: found }) => {
                if let Some(chat::Dialog::Invite { group, link, .. }) = &mut self.chats.dialog
                    && *group == of
                {
                    *link = found.unwrap_or(chat::InviteLink::Failed);
                }
                Task::none()
            }
            Message::CopyInviteLink => match &self.chats.dialog {
                Some(chat::Dialog::Invite { link: chat::InviteLink::Ready { url, .. }, .. }) => {
                    iced::clipboard::write(url.clone())
                }
                _ => Task::none(),
            },
            Message::LinkOptions(open) => {
                if let Some(chat::Dialog::Invite { options, picking, .. }) = &mut self.chats.dialog {
                    *options = open;
                    *picking = None;
                }
                Task::none()
            }
            Message::LinkPicking(which) => {
                if let Some(chat::Dialog::Invite { picking, .. }) = &mut self.chats.dialog {
                    *picking = which;
                }
                Task::none()
            }
            Message::LinkLife(chosen) => {
                if let Some(chat::Dialog::Invite { life, picking, .. }) = &mut self.chats.dialog {
                    *life = chosen.min(chat::LINK_LIVES.len() - 1);
                    *picking = None;
                }
                Task::none()
            }
            Message::LinkUses(chosen) => {
                if let Some(chat::Dialog::Invite { uses, picking, .. }) = &mut self.chats.dialog {
                    *uses = chosen.min(chat::LINK_USES.len() - 1);
                    *picking = None;
                }
                Task::none()
            }
            Message::GenerateLink => {
                let Some(chat::Dialog::Invite { group, link, life, uses, picking, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *link == chat::InviteLink::Loading {
                    return Task::none();
                }
                *link = chat::InviteLink::Loading;
                *picking = None;
                let request = link::Request::NewInviteLink {
                    group: *group,
                    uses: chat::LINK_USES[*uses].1,
                    lasts: chat::LINK_LIVES[*life].1,
                };
                self.ask_link(request);
                Task::none()
            }
            Message::ManageLinks => {
                let Some(chat::Dialog::Invite { group, .. }) = &self.chats.dialog else {
                    return Task::none();
                };
                let group = *group;
                let task = self.update(Message::OpenGroupSettings(group));
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.section = chat::Section::InviteLinks;
                }
                task
            }
            Message::OpenGroupSettings(group) => {
                self.chats.channel_menu = None;
                self.chats.group_menu = None;
                // Moderators too: they manage members, invites and links,
                // and see the group's profile without changing it.
                let Some(found) = self.chats.group(group).filter(|g| g.moderates()) else {
                    return Task::none();
                };
                self.dialog_text = iced::widget::text_editor::Content::with_text(&found.description);
                self.chats.dialog = Some(chat::Dialog::GroupSettings(Box::new(chat::GroupSettings {
                    group,
                    name: found.name.clone(),
                    ..chat::GroupSettings::default()
                })));
                self.ask_link(link::Request::GroupLists(group));
                Task::none()
            }
            Message::SettingsSection(section) => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.section = section;
                    settings.picking_role = None;
                }
                Task::none()
            }
            Message::SettingsList(list) => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.list = list;
                    settings.picking_role = None;
                }
                Task::none()
            }
            Message::SortMembers => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.descending = !settings.descending;
                }
                Task::none()
            }
            Message::GroupSettingsName(text) => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.name = chat::cut(&text, chat::GROUP_NAME_LIMIT);
                }
                Task::none()
            }
            Message::UndoGroupProfile => {
                let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog else {
                    return Task::none();
                };
                let Some(found) = self.chats.groups.iter().find(|g| g.id == settings.group) else {
                    return Task::none();
                };
                settings.name = found.name.clone();
                self.dialog_text = iced::widget::text_editor::Content::with_text(&found.description);
                Task::none()
            }
            Message::SaveGroupProfile => {
                let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog else {
                    return Task::none();
                };
                let Some(found) = self.chats.groups.iter().find(|g| g.id == settings.group) else {
                    return Task::none();
                };
                let (name, description) =
                    chat::profile_changes(found, &settings.name, &self.dialog_text.text());
                if settings.busy || (name.is_none() && description.is_none()) {
                    return Task::none();
                }
                settings.busy = true;
                let group = settings.group;
                self.ask_link(link::Request::SaveGroupProfile { group, name, description });
                Task::none()
            }
            Message::Social(link::Update::GroupProfileSaved(done)) => {
                if let Some(chat::Dialog::RenameChat { busy, error, .. }) = &mut self.chats.dialog {
                    if done {
                        self.chats.dialog = None;
                    } else {
                        *busy = false;
                        *error = Some(t!("The chat could not be renamed.").to_owned());
                    }
                    return Task::none();
                }
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.busy = false;
                }
                if done {
                    return Task::none();
                }
                self.show_toast(Notice::new(Tone::Error, t!("The group could not be changed.").to_owned()))
            }
            Message::PickRole(account) => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog {
                    settings.picking_role = account;
                }
                Task::none()
            }
            Message::SetRole(account, to) => {
                let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog else {
                    return Task::none();
                };
                settings.picking_role = None;
                let group = settings.group;
                let Some(found) = self.chats.group(group) else { return Task::none() };
                let Some(from) =
                    found.members.iter().find(|m| m.account == account).map(|m| m.role)
                else {
                    return Task::none();
                };
                if !chat::may_assign(found, from) || !(2..=4).contains(&to) || from == to {
                    return Task::none();
                }
                self.ask_link(link::Request::SetRole { group, account, from, to });
                Task::none()
            }
            Message::Social(link::Update::RoleSet(done)) => {
                if done {
                    return Task::none();
                }
                self.show_toast(Notice::new(Tone::Error, t!("The role could not be changed.").to_owned()))
            }
            Message::Social(link::Update::GroupLists { group, lists }) => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog
                    && settings.group == group
                {
                    settings.lists = Some(lists);
                }
                Task::none()
            }
            Message::RevokeLink(ticket) => {
                if let Some(chat::Dialog::GroupSettings(settings)) = &self.chats.dialog {
                    let group = settings.group;
                    self.ask_link(link::Request::RevokeLink { group, ticket });
                }
                Task::none()
            }
            Message::AskDeleteGroup => {
                let Some(chat::Dialog::GroupSettings(settings)) = &self.chats.dialog else {
                    return Task::none();
                };
                let Some(found) = self.chats.group(settings.group).filter(|g| g.role == 1) else {
                    return Task::none();
                };
                self.chats.dialog = Some(chat::Dialog::DeleteGroup {
                    group: found.id,
                    name: found.name.clone(),
                    typed: String::new(),
                    busy: false,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::DeleteGroupTyped(text) => {
                if let Some(chat::Dialog::DeleteGroup { typed, .. }) = &mut self.chats.dialog {
                    *typed = text;
                }
                Task::none()
            }
            Message::DeleteGroup => {
                let Some(chat::Dialog::DeleteGroup { group, typed, busy, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy || typed != chat::DELETE_WORD {
                    return Task::none();
                }
                *busy = true;
                let group = *group;
                self.ask_link(link::Request::DeleteGroup(group));
                Task::none()
            }
            Message::Social(link::Update::GroupDeleted { group, done }) => {
                self.chats.dialog = None;
                if !done {
                    return self.show_toast(Notice::new(
                        Tone::Error,
                        t!("The group could not be deleted.").to_owned(),
                    ));
                }
                if matches!(self.chats.open, Some(chat::Room::Channel { group: of, .. }) if of == group)
                {
                    self.chats.open = None;
                }
                Task::none()
            }
            Message::GroupMenu(which) => {
                self.chats.group_menu = which;
                Task::none()
            }
            Message::BellMenu(which) => {
                self.chats.bell_menu = which;
                Task::none()
            }
            Message::BellNotify(group, channel, notify) => {
                self.chats.bell_menu = None;
                if self.chats.group(group).is_none() {
                    return Task::none();
                }
                // As the official client: shown at once, then saved; a
                // failure only tells.
                let settings =
                    self.chats.notifications.get(&group).cloned().unwrap_or_default().with(channel, notify);
                self.chats.notifications.insert(group, settings.clone());
                self.ask_link(link::Request::SaveNotifications { group, settings });
                Task::none()
            }
            Message::OpenNotifications(group) => {
                self.chats.group_menu = None;
                self.chats.bell_menu = None;
                if self.chats.group(group).is_none() {
                    return Task::none();
                }
                let settings = self.chats.notifications.get(&group).cloned().unwrap_or_default();
                self.chats.dialog =
                    Some(chat::Dialog::Notifications { group, settings, busy: false });
                Task::none()
            }
            Message::NotificationsEnabled(on) => {
                if let Some(chat::Dialog::Notifications { settings, .. }) = &mut self.chats.dialog {
                    settings.enabled = on;
                }
                Task::none()
            }
            Message::ChannelNotify(channel, notify) => {
                let Some(chat::Dialog::Notifications { group, settings, .. }) = &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if !settings.enabled {
                    return Task::none();
                }
                let channels: Vec<u64> = match channel {
                    Some(channel) => vec![channel],
                    None => self
                        .chats
                        .groups
                        .iter()
                        .find(|found| found.id == *group)
                        .map(|found| found.channels.iter().map(|c| c.id).collect())
                        .unwrap_or_default(),
                };
                for channel in channels {
                    settings.channels.insert(channel, notify);
                }
                Task::none()
            }
            Message::SaveNotifications => {
                let Some(chat::Dialog::Notifications { group, settings, busy }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                let request =
                    link::Request::SaveNotifications { group: *group, settings: settings.clone() };
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::GroupMessage { group, text }) => {
                if let Some(found) = self.chats.groups.iter_mut().find(|found| found.id == group) {
                    found.message = Some(text).filter(|text| !text.trim().is_empty());
                }
                Task::none()
            }
            Message::Social(link::Update::Mentioned { group, channel, name, text }) => {
                // The group's own settings first (its bell, its
                // "Notification Settings"), then Settings › Notifications ›
                // @mention.
                let settings = self.chats.notifications.get(&group);
                if !crate::alerts::group_allows_mention(settings, channel) {
                    return Task::none();
                }
                let name = name.split('#').next().unwrap_or_default().to_owned();
                self.raise(crate::alerts::Category::Mention, false, name, text)
            }
            Message::Social(link::Update::GroupNotifications { group, settings }) => {
                self.chats.notifications.insert(group, settings);
                Task::none()
            }
            Message::Social(link::Update::NotificationsSaved { group, settings, done }) => {
                if done {
                    self.chats.notifications.insert(group, settings);
                    if matches!(self.chats.dialog, Some(chat::Dialog::Notifications { .. })) {
                        self.chats.dialog = None;
                    }
                    return Task::none();
                }
                if let Some(chat::Dialog::Notifications { busy, .. }) = &mut self.chats.dialog {
                    *busy = false;
                }
                self.show_toast(Notice::new(
                    Tone::Error,
                    t!("The notification settings could not be saved.").to_owned(),
                ))
            }
            Message::OpenPrivacy(group) => {
                self.chats.group_menu = None;
                if self.chats.group(group).is_some() {
                    self.chats.dialog = Some(chat::Dialog::Privacy { group, saved: false });
                }
                Task::none()
            }
            Message::PrivacyGame(on) | Message::PrivacyWhisper(on) => {
                let Some(chat::Dialog::Privacy { group, saved }) = &mut self.chats.dialog else {
                    return Task::none();
                };
                *saved = false;
                let group = *group;
                let game = matches!(message, Message::PrivacyGame(_));
                // Shown at once; the server's answer brings the groups back.
                if let Some(found) = self.chats.groups.iter_mut().find(|found| found.id == group) {
                    if game {
                        found.privacy.game = on;
                    } else {
                        found.privacy.whisper = on;
                    }
                }
                let request = if game {
                    link::Request::SetPrivacy { group, game: Some(on), whisper: None }
                } else {
                    link::Request::SetPrivacy { group, game: None, whisper: Some(on) }
                };
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::PrivacySaved(done)) => {
                if let Some(chat::Dialog::Privacy { saved, .. }) = &mut self.chats.dialog {
                    *saved = done;
                }
                if done {
                    return Task::none();
                }
                self.show_toast(Notice::new(
                    Tone::Error,
                    t!("The privacy settings could not be saved.").to_owned(),
                ))
            }
            Message::ReportGroup(group) => {
                self.chats.group_menu = None;
                // A group not joined yet is reported from its invitation.
                let own = Some(self.account_number());
                let name = self.chats.group(group).map(|found| {
                    if found.multichat { found.chat_name(own) } else { found.name.clone() }
                });
                let name = name.or_else(|| {
                    let invited = self.chats.invitations.iter().find(|i| i.group == group);
                    invited.map(|invited| invited.name.clone())
                });
                let Some(name) = name else { return Task::none() };
                self.dialog_text = iced::widget::text_editor::Content::new();
                self.chats.dialog = Some(chat::Dialog::Report {
                    group,
                    name,
                    reason: None,
                    picking: false,
                    sending: false,
                });
                Task::none()
            }
            Message::GroupReportPicking(open) => {
                if let Some(chat::Dialog::Report { picking, .. }) = &mut self.chats.dialog {
                    *picking = open;
                }
                Task::none()
            }
            Message::GroupReportReason(chosen) => {
                if let Some(chat::Dialog::Report { reason, picking, .. }) = &mut self.chats.dialog {
                    *reason = Some(chosen);
                    *picking = false;
                }
                Task::none()
            }
            Message::SendGroupReport => {
                let Some(chat::Dialog::Report { group, reason, sending, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                let Some(reason) = *reason else { return Task::none() };
                if *sending {
                    return Task::none();
                }
                *sending = true;
                let request =
                    link::Request::ReportGroup { group: *group, reason, text: self.dialog_text.text() };
                self.ask_link(request);
                if self.link.is_none() {
                    self.chats.dialog = None;
                    return self.show_toast(Notice::new(
                        Tone::Error,
                        t!("Sorry, you can't do this while OpenBattlenet is not connected.").to_owned(),
                    ));
                }
                Task::none()
            }
            Message::Social(link::Update::GroupReported(sent)) => {
                if matches!(self.chats.dialog, Some(chat::Dialog::Report { .. })) {
                    self.chats.dialog = None;
                }
                let notice = if sent {
                    Notice::new(Tone::Good, t!("Thank you. Your report has been sent.").to_owned())
                } else {
                    Notice::new(Tone::Error, t!("Your report could not be sent.").to_owned())
                };
                self.show_toast(notice)
            }
            Message::LeaveGroup(group) => {
                self.chats.group_menu = None;
                let Some(found) = self.chats.group(group) else { return Task::none() };
                self.chats.dialog = Some(if found.multichat {
                    chat::Dialog::LeaveChat { group, busy: false }
                } else if found.role != openbnet_social::club::role::OWNER {
                    chat::Dialog::Leave { group, name: found.name.clone(), busy: false }
                } else if found.members.len() <= 1 {
                    chat::Dialog::LeaveAndDelete { group, busy: false }
                } else {
                    chat::Dialog::LeaveOwner { group }
                });
                Task::none()
            }
            Message::TransferOwnership => {
                let Some(chat::Dialog::LeaveOwner { group }) = self.chats.dialog else {
                    return Task::none();
                };
                self.chats.dialog = Some(chat::Dialog::TransferOwner {
                    group,
                    filter: String::new(),
                    chosen: None,
                    busy: false,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::TransferFilter(text) => {
                if let Some(chat::Dialog::TransferOwner { filter, .. }) = &mut self.chats.dialog {
                    *filter = text;
                }
                Task::none()
            }
            Message::TransferChoose(account) => {
                if let Some(chat::Dialog::TransferOwner { chosen, .. }) = &mut self.chats.dialog {
                    *chosen = Some(account);
                }
                Task::none()
            }
            Message::AssignOwner => {
                let Some(chat::Dialog::TransferOwner { group, chosen: Some(account), busy, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                let request = link::Request::AssignOwner { group: *group, account: *account };
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::OwnerAssigned { group, done }) => {
                if !done {
                    if let Some(chat::Dialog::TransferOwner { busy, .. }) = &mut self.chats.dialog {
                        *busy = false;
                    }
                    return self.show_toast(Notice::new(
                        Tone::Error,
                        t!("The group's owner could not be changed.").to_owned(),
                    ));
                }
                // As in the official client, leaving is asked next.
                if matches!(self.chats.dialog, Some(chat::Dialog::TransferOwner { .. })) {
                    let name = self.chats.group(group).map(|g| g.name.clone()).unwrap_or_default();
                    self.chats.dialog = Some(chat::Dialog::Leave { group, name, busy: false });
                }
                Task::none()
            }
            Message::ConfirmLeave => {
                match &mut self.chats.dialog {
                    Some(
                        chat::Dialog::Leave { group, busy, .. } | chat::Dialog::LeaveChat { group, busy },
                    ) if !*busy => {
                        *busy = true;
                        let group = *group;
                        self.ask_link(link::Request::LeaveGroup(group));
                    }
                    Some(chat::Dialog::LeaveAndDelete { group, busy }) if !*busy => {
                        *busy = true;
                        let group = *group;
                        self.ask_link(link::Request::DeleteGroup(group));
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::Social(link::Update::GroupLeft { group, done }) => {
                if matches!(self.chats.dialog, Some(chat::Dialog::Leave { .. } | chat::Dialog::LeaveChat { .. })) {
                    self.chats.dialog = None;
                }
                if !done {
                    return self.show_toast(Notice::new(
                        Tone::Error,
                        t!("You could not leave the group.").to_owned(),
                    ));
                }
                if matches!(self.chats.open, Some(chat::Room::Channel { group: of, .. }) if of == group)
                {
                    self.chats.open = None;
                }
                self.chats.notifications.remove(&group);
                Task::none()
            }
            Message::NewChannel(group) => {
                self.dialog_text = iced::widget::text_editor::Content::new();
                self.chats.dialog = Some(chat::Dialog::CreateChannel {
                    group,
                    name: String::new(),
                    everyone: true,
                    picking: false,
                    busy: false,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::ChannelName(text) => {
                let text = chat::cut(&text, self.chats.limits.channel_name);
                if let Some(
                    chat::Dialog::CreateChannel { name, .. }
                    | chat::Dialog::ChannelSettings { name, .. },
                ) = &mut self.chats.dialog
                {
                    *name = text;
                }
                Task::none()
            }
            Message::ChannelPicking(open) => {
                if let Some(
                    chat::Dialog::CreateChannel { picking, .. }
                    | chat::Dialog::ChannelSettings { picking, .. },
                ) = &mut self.chats.dialog
                {
                    *picking = open;
                }
                Task::none()
            }
            Message::ChannelEveryone(all) => {
                if let Some(
                    chat::Dialog::CreateChannel { everyone, picking, .. }
                    | chat::Dialog::ChannelSettings { everyone, picking, .. },
                ) = &mut self.chats.dialog
                {
                    *everyone = all;
                    *picking = false;
                }
                Task::none()
            }
            Message::ChannelMenu(which) => {
                self.chats.channel_menu = which;
                Task::none()
            }
            Message::MemberMenu(which) => {
                if which.is_some() {
                    // Fresh, so the menu offers Unblock to whoever is blocked.
                    self.ask_link(link::Request::BlockList);
                }
                self.chats.member_menu = which;
                Task::none()
            }
            Message::MemberDo(menu, entry) => self.member_do(menu, entry),
            Message::ConfirmRemoveMember => {
                let Some(chat::Dialog::RemoveMember { group, account, busy, error, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                *error = None;
                let (group, account) = (*group, *account);
                // Someone invited to a chat who has not joined: the
                // invitation is taken back.
                let invited = self
                    .chats
                    .group(group)
                    .is_some_and(|found| found.invited.iter().any(|member| member.account == account));
                self.ask_link(if invited {
                    link::Request::RevokeChatInvite { group, account }
                } else {
                    link::Request::Kick { group, account }
                });
                Task::none()
            }
            Message::ConfirmBanMember => {
                let Some(chat::Dialog::BanMember { group, account, busy, error, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                *error = None;
                let (group, account) = (*group, *account);
                let reason = self.dialog_text.text();
                let reason: String = reason.trim().chars().take(chat::BAN_REASON_LIMIT).collect();
                self.ask_link(link::Request::Ban { group, account, reason });
                Task::none()
            }
            Message::Unban(account) => {
                let Some(chat::Dialog::GroupSettings(settings)) = &mut self.chats.dialog else {
                    return Task::none();
                };
                let group = settings.group;
                // Gone from the list at once, as in the official client;
                // the server's list follows.
                if let Some(lists) = &mut settings.lists {
                    lists.banned.retain(|ban| ban.account != account);
                }
                self.ask_link(link::Request::Unban { group, account });
                Task::none()
            }
            Message::Social(link::Update::MemberRemoved(done)) => {
                match (&mut self.chats.dialog, done) {
                    (
                        Some(chat::Dialog::RemoveMember { busy, error, .. } | chat::Dialog::BanMember { busy, error, .. }),
                        Err(words),
                    ) => {
                        *busy = false;
                        *error = Some(
                            words.unwrap_or(t!("Something went wrong. Please try again.")).to_owned(),
                        );
                    }
                    (Some(chat::Dialog::RemoveMember { .. } | chat::Dialog::BanMember { .. }), Ok(())) => {
                        self.chats.dialog = None;
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::Social(link::Update::RemovedFromGroup { group, banned }) => {
                // Official: the group's name in "A moderator has removed you
                // from <group>.", over whatever the window shows.
                let Some(found) = self.chats.group(group) else { return Task::none() };
                let own = Some(self.account_number());
                let chat = found.multichat;
                let name = if chat { found.chat_name(own) } else { found.name.clone() };
                self.chats.member_menu = None;
                self.chats.dialog = Some(chat::Dialog::Removed { group: name, banned, chat });
                Task::none()
            }
            Message::ClearChannel(group, channel) => {
                self.chats.channel_menu = None;
                let room = chat::Room::Channel { group, channel };
                self.chats.set_unread(room, false);
                self.ask_link(link::Request::MarkRead(room));
                Task::none()
            }
            Message::EditChannel(group, channel) => {
                self.chats.channel_menu = None;
                let Some(found) = self
                    .chats
                    .group(group)
                    .and_then(|g| g.channels.iter().find(|c| c.id == channel))
                else {
                    return Task::none();
                };
                self.dialog_text = iced::widget::text_editor::Content::with_text(&found.description);
                self.chats.dialog = Some(chat::Dialog::ChannelSettings {
                    group,
                    channel,
                    was: found.name.clone(),
                    name: found.name.clone(),
                    everyone: found.everyone,
                    picking: false,
                    busy: false,
                    error: None,
                });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::SaveChannel => {
                let Some(chat::Dialog::ChannelSettings {
                    group, channel, name, everyone, busy, ..
                }) = &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if name.trim().chars().count() < chat::CHANNEL_NAME_MIN || *busy {
                    return Task::none();
                }
                let (group, channel) = (*group, *channel);
                let name = name.trim().to_owned();
                let everyone = *everyone;
                let description = self.dialog_text.text().trim().to_owned();
                let Some(found) =
                    self.chats.group(group).and_then(|g| g.channels.iter().find(|c| c.id == channel))
                else {
                    return Task::none();
                };
                let change = chat::channel_change(found, name, description, everyone);
                if change == openbnet_social::club::StreamChange::default() {
                    // Nothing changed: Save just closes.
                    self.chats.dialog = None;
                    return Task::none();
                }
                if let Some(chat::Dialog::ChannelSettings { busy, .. }) = &mut self.chats.dialog {
                    *busy = true;
                }
                self.ask_link(link::Request::UpdateChannel { group, channel, change });
                Task::none()
            }
            Message::Social(link::Update::ChannelSaved(done)) => {
                let Err(why) = done else {
                    self.chats.dialog = None;
                    return Task::none();
                };
                let words = why.unwrap_or(t!("The channel could not be changed."));
                if let Some(
                    chat::Dialog::ChannelSettings { busy, error, .. } | chat::Dialog::RenameChat { busy, error, .. },
                ) = &mut self.chats.dialog
                {
                    *busy = false;
                    *error = Some(words.to_owned());
                    return Task::none();
                }
                self.show_toast(Notice::new(Tone::Error, words.to_owned()))
            }
            Message::AskDeleteChannel(group, channel) => {
                self.chats.channel_menu = None;
                let Some(found) = self
                    .chats
                    .group(group)
                    .and_then(|g| g.channels.iter().find(|c| c.id == channel))
                else {
                    return Task::none();
                };
                let name = found.name.clone();
                self.chats.dialog =
                    Some(chat::Dialog::DeleteChannel { group, channel, name, busy: false, error: None });
                Task::none()
            }
            Message::DeleteChannel => {
                let Some(chat::Dialog::DeleteChannel { group, channel, busy, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                let request = link::Request::DeleteChannel { group: *group, channel: *channel };
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::ChannelDeleted { group, channel, done }) => {
                if let Err(why) = done {
                    // As the official client: the dialog stays, the reason
                    // at its top.
                    let words = why.unwrap_or(t!("The channel could not be deleted."));
                    if let Some(chat::Dialog::DeleteChannel { busy, error, .. }) = &mut self.chats.dialog {
                        *busy = false;
                        *error = Some(words.to_owned());
                        return Task::none();
                    }
                    return self.show_toast(Notice::new(Tone::Error, words.to_owned()));
                }
                self.chats.dialog = None;
                // Out of a channel that is gone, into the group's first.
                if self.chats.open == Some(chat::Room::Channel { group, channel }) {
                    let first = self.chats.group(group).and_then(|g| g.channels.first()).map(|c| c.id);
                    if let Some(first) = first {
                        return self.update(Message::OpenRoom(chat::Room::Channel {
                            group,
                            channel: first,
                        }));
                    }
                }
                Task::none()
            }
            Message::EditMessageOfTheDay(group) => {
                let Some(found) = self.chats.group(group).filter(|g| g.moderates()) else {
                    return Task::none();
                };
                let now = found.message.clone().unwrap_or_default();
                self.dialog_text = iced::widget::text_editor::Content::with_text(&now);
                self.chats.dialog = Some(chat::Dialog::MessageOfTheDay { group, busy: false });
                iced::widget::operation::focus(crate::view::DIALOG_FIELD)
            }
            Message::SaveMessageOfTheDay => {
                let Some(chat::Dialog::MessageOfTheDay { group, busy }) = &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if *busy {
                    return Task::none();
                }
                *busy = true;
                let group = *group;
                let text = self.dialog_text.text().trim().to_owned();
                self.ask_link(link::Request::SetMessageOfTheDay { group, text });
                Task::none()
            }
            Message::Social(link::Update::MessageOfTheDaySaved(done)) => {
                if done {
                    self.chats.dialog = None;
                    return Task::none();
                }
                if let Some(chat::Dialog::MessageOfTheDay { busy, .. }) = &mut self.chats.dialog {
                    *busy = false;
                }
                self.show_toast(Notice::new(
                    Tone::Error,
                    t!("The Message of the Day could not be saved.").to_owned(),
                ))
            }
            Message::SubmitChannel => {
                let Some(chat::Dialog::CreateChannel { group, name, everyone, busy, .. }) =
                    &mut self.chats.dialog
                else {
                    return Task::none();
                };
                if name.trim().chars().count() < chat::CHANNEL_NAME_MIN || *busy {
                    return Task::none();
                }
                *busy = true;
                let request = link::Request::CreateChannel {
                    group: *group,
                    name: name.trim().to_owned(),
                    description: self.dialog_text.text().trim().to_owned(),
                    everyone: *everyone,
                };
                self.ask_link(request);
                Task::none()
            }
            Message::Social(link::Update::ChannelMade(made)) => {
                self.chats.dialog = None;
                match made {
                    Some((group, channel)) => {
                        self.update(Message::OpenRoom(chat::Room::Channel { group, channel }))
                    }
                    None => self.show_toast(Notice::new(
                        Tone::Error,
                        t!("The channel could not be created.").to_owned(),
                    )),
                }
            }
            Message::CloseChatDialog => {
                self.chats.dialog = None;
                Task::none()
            }
            Message::ToggleMembers => {
                self.chats.members_folded = !self.chats.members_folded;
                Task::none()
            }
            Message::Redraw => Task::none(),
            Message::ReportPicking(open) => {
                if let Some(report) = &mut self.report {
                    report.picking = open;
                }
                Task::none()
            }
            Message::ReportReason(reason) => {
                if let Some(report) = &mut self.report {
                    report.reason = Some(reason);
                    report.picking = false;
                }
                Task::none()
            }
            Message::ReportEdit(action) => {
                // No limit, as in the official client.
                self.report_text.perform(action);
                Task::none()
            }
            Message::ReportBlock(on) => {
                if let Some(report) = &mut self.report {
                    report.block = on;
                }
                Task::none()
            }
            Message::SendReport => {
                let Some(report) = &mut self.report else { return Task::none() };
                let Some(reason) = report.reason else { return Task::none() };
                report.sending = true;
                let request = link::Request::Report {
                    account: report.account,
                    reason,
                    text: self.report_text.text(),
                    block: report.block,
                };
                self.ask_link(request);
                if self.link.is_none() {
                    self.report = None;
                    return self.show_toast(Notice::new(
                        Tone::Error,
                        t!("Sorry, you can't do this while OpenBattlenet is not connected.").to_owned(),
                    ));
                }
                Task::none()
            }
            Message::CloseReport => {
                self.report = None;
                Task::none()
            }
            Message::Social(link::Update::Reported(sent)) => {
                // "Block and Remove from friends list" may have gone with it.
                if sent && self.report.as_ref().is_some_and(|report| report.block) {
                    self.ask_link(link::Request::BlockList);
                }
                self.report = None;
                let notice = if sent {
                    Notice::new(Tone::Good, t!("Thank you. Your report has been sent.").to_owned())
                } else {
                    Notice::new(Tone::Error, t!("Your report could not be sent.").to_owned())
                };
                self.show_toast(notice)
            }
            Message::CancelSentRequest(id) => {
                self.ask_link(link::Request::Revoke(id));
                Task::none()
            }
            Message::OpenFriendSettings => {
                self.menu = None;
                self.settings_page = SettingsPage::FriendsChat;
                let client = self.client_window.map_or_else(Task::none, window::gain_focus);
                Task::batch([client, self.update(Message::OpenSettings)])
            }
            Message::OpenAppSettings => {
                self.menu = None;
                self.settings_page = SettingsPage::App;
                let client = self.client_window.map_or_else(Task::none, window::gain_focus);
                Task::batch([client, self.update(Message::OpenSettings)])
            }
            Message::UndockFriends => {
                self.menu = None;
                self.settings.friends_undocked = true;
                Task::batch([self.open_friends_window(), self.save()])
            }
            Message::DockFriends => {
                self.menu = None;
                self.settings.friends_undocked = false;
                let close = self.friends_window.take().map_or_else(Task::none, close_window);
                let client = self.client_window.map_or_else(Task::none, window::gain_focus);
                Task::batch([close, client, self.save()])
            }
            Message::Social(link::Update::Unblocked { battle_tag, done }) => {
                if done {
                    self.blocked.retain(|(_, name)| *name != battle_tag);
                } else {
                    // Taken off at once when asked; the server's list puts
                    // them back.
                    self.ask_link(link::Request::BlockList);
                }
                if let Some(dialog) = &mut self.list_dialog
                    && dialog.kind == ListKind::Blocked
                {
                    if done {
                        if let Some(Some(items)) = &mut dialog.items {
                            items.retain(|(_, name)| *name != battle_tag);
                        }
                        dialog.notice = Some(t!("{battle_tag} is no longer blocked.", battle_tag = battle_tag));
                    } else {
                        dialog.notice = Some(t!("{battle_tag} could not be unblocked.", battle_tag = battle_tag));
                    }
                }
                Task::none()
            }
            Message::OpenSettings => {
                self.menu = None;
                self.settings_open = true;
                let tray = Task::perform(
                    backend::blocking(|| Ok(crate::tray::is_available())),
                    |there| Message::TrayChecked(there.unwrap_or(false)),
                );
                let tray = if cfg!(test) { Task::none() } else { tray };
                Task::batch([find_protons(), tray, self.look_up_languages()])
            }
            Message::Escape if self.tour.is_some() => {
                // `exitOnEsc`: a step ends the tour, the last card goes.
                let action = if crate::tour::Tour::dims(self.tour) {
                    crate::tour::Action::Skip
                } else {
                    crate::tour::Action::Dismiss
                };
                self.update(Message::Tour(action))
            }
            Message::Tour(action) => self.tour_action(action),
            Message::Setup(event) => self.setup_event(event),
            Message::SafetyLink(link) => open_in_browser(crate::view::safety::address(&link)),
            Message::OpenBlizzCon => self.open_blizzcon(),
            Message::Call(event) => self.call(event),
            Message::Voice(event) => {
                let was_on = self.settings.voice.enabled;
                if crate::voice::update(&mut self.voice, &mut self.settings.voice, event) {
                    if was_on && !self.settings.voice.enabled {
                        return self.voice_off();
                    }
                    self.voice_settings_changed();
                    self.saved_changes()
                } else {
                    Task::none()
                }
            }
            Message::Escape if self.voice.escape() => Task::none(),
            Message::CloseSettings | Message::Escape => {
                // The dialog on top first.
                if std::mem::take(&mut self.elsewhere_asked)
                    || self.report.take().is_some()
                    || self.scan_dialog.take().is_some()
                    || std::mem::take(&mut self.reset_asked)
                    || std::mem::take(&mut self.services_asked)
                    || self.calling.asked.take().is_some()
                    || self.chats.lightbox.take().is_some()
                    || self.key_dialog.take().is_some()
                    || self.removing_download.take().is_some()
                    || self.close_modify()
                    || self.remove.take().is_some()
                    || self.list_dialog.take().is_some()
                    || self.chats.dialog.take().is_some()
                {
                    return Task::none();
                }
                if !std::mem::take(&mut self.settings_open) && self.menu != Some(Menu::Phone) {
                    self.install = None;
                }
                self.menu = self.menu.filter(|menu| *menu != Menu::Phone);
                Task::none()
            }
            Message::ProtonsFound(found) => {
                self.protons = Some(found);
                Task::none()
            }
            Message::LatestProton(Ok(release)) => self.found_latest_proton(release),
            Message::LatestProton(Err(error)) => {
                eprintln!("openbnet: could not look up the latest GE-Proton: {error}");
                self.lacking_proton(&error)
            }
            Message::ProtonInstalled(name, Ok(path)) => {
                eprintln!("openbnet: installed {name} in {}", path.display());
                let text = t!("{name} is installed", name = name);
                Task::batch([self.notify(Notice::new(Tone::Good, text)), find_protons()])
            }
            Message::ProtonInstalled(name, Err(error)) => {
                eprintln!("openbnet: could not install {name}: {error}");
                if proton::installed().is_empty() {
                    return self.lacking_proton(&error);
                }
                // The newest that is installed is used meanwhile.
                let text = t!("Could not install {name}: {error}", name = name, error = error);
                self.notify(Notice::new(Tone::Warning, text))
            }
            Message::SelectProton(choice) => {
                self.settings.proton = choice;
                self.save()
            }
            Message::OverrideProton(title, choice) => {
                self.menu = None;
                match choice {
                    Some(choice) => {
                        self.settings.proton_overrides.insert(title.to_owned(), choice)
                    }
                    None => self.settings.proton_overrides.remove(title),
                };
                self.save()
            }
            Message::LaunchOptions(title, line) => {
                // Stays switched on while the line is empty.
                self.options_on.insert(title);
                if line.is_empty() {
                    self.settings.launch_options.remove(title);
                } else {
                    self.settings.launch_options.insert(title.to_owned(), line);
                }
                // Not at every key: saving waits for the disk.
                self.options_edits += 1;
                let edit = self.options_edits;
                let pause = std::time::Duration::from_millis(500);
                Task::perform(async move { tokio::time::sleep(pause).await }, move |()| {
                    Message::SaveLaunchOptions(edit)
                })
            }
            Message::SaveLaunchOptions(edit) if edit == self.options_edits => self.save(),
            Message::SaveLaunchOptions(_) => Task::none(),
            Message::UseLaunchOptions(title, on) => {
                let settings = &mut self.settings;
                // What was written is kept for when it is switched on again.
                let (from, to) = if on {
                    self.options_on.insert(title);
                    (&mut settings.launch_options_off, &mut settings.launch_options)
                } else {
                    self.options_on.remove(title);
                    (&mut settings.launch_options, &mut settings.launch_options_off)
                };
                if let Some(line) = from.remove(title) {
                    to.insert(title.to_owned(), line);
                }
                self.save()
            }
            Message::ClientOption(option) => self.client_option(option),
            Message::Downloading(event) => self.downloading(event),
            Message::OpenDownloadSettings => {
                self.menu = None;
                self.settings_page = SettingsPage::Downloads;
                self.update(Message::OpenSettings)
            }
            Message::ToggleGameSettings(product) => {
                if !self.games_open.remove(product) {
                    self.games_open.insert(product);
                }
                Task::none()
            }
            Message::AllGameSettings(open) => {
                self.games_open = if open {
                    self.installed_games().iter().map(|game| game.product).collect()
                } else {
                    Default::default()
                };
                Task::none()
            }
            Message::OpenGameSettings(product) => {
                let product = model::settings_section(product);
                self.settings_page = SettingsPage::GameSettings;
                self.games_open = [product].into();
                // With only its section open, the game's bar at the top.
                let index = self.installed_games().iter().position(|game| game.product == product);
                let y = index.map_or(0.0, crate::view::game_settings_offset);
                let place = AbsoluteOffset { x: 0.0, y };
                Task::batch([
                    self.update(Message::OpenSettings),
                    operation::scroll_to(crate::view::SETTINGS_PAGE_SCROLL, place),
                ])
            }
            Message::GameLanguages(product, languages) => {
                self.game_languages.insert(product, languages);
                Task::none()
            }
            Message::SetLanguages(product, languages) => self.set_languages(product, languages),
            Message::Tray(crate::tray::Event::Open) => self.show_again(),
            Message::Tray(crate::tray::Event::Quit) => self.handle(Event::Quit),
            Message::TrayChecked(there) => {
                self.has_tray = there;
                // Started without a window, which nothing could bring back.
                if !there && self.hidden {
                    let shown = self.show_client();
                    let id = self.client_window;
                    let minimize = id.map_or_else(Task::none, |id| window::minimize(id, true));
                    return Task::batch([shown, minimize]);
                }
                Task::none()
            }
            Message::ClosingTick => match &mut self.closing {
                Some(left) if *left > 1 => {
                    *left -= 1;
                    closing_tick()
                }
                Some(_) => {
                    self.closing = None;
                    self.handle(Event::Quit)
                }
                None => Task::none(),
            },
            Message::StayOpen => {
                self.closing = None;
                Task::none()
            }
            Message::AccountLoaded(result) if self.setup.is_some() => {
                self.loaded_early = Some(result);
                Task::none()
            }
            Message::AccountLoaded(result) => {
                let saved = result.unwrap_or_else(|error| {
                    eprintln!("openbnet: could not read the saved account: {error}");
                    SavedAccount {
                        profile: None,
                        library: None,
                    }
                });
                // A cache without a session belongs to nobody openbnet knows,
                // so it is only used together with a profile.
                let found = saved.profile.is_some();
                if let Some(profile) = saved.profile {
                    self.account = Some(AccountState::new(profile, saved.library));
                }
                let region = self.follow_region();
                Task::batch([region, self.handle(Event::Loaded { saved: found })])
            }
            Message::SessionChecked(Err(AccountError::Lapsed)) => {
                // Offline, the client works without the session: the
                // library as it was, the games, downloads. "Log In" is in
                // the menu.
                let checking = self.flow.login() == Some(&model::Login::Checking);
                if checking && !self.settings.client.online_services
                    && let Some(account) = &mut self.account
                {
                    eprintln!("openbnet: the session has ended; the client opens signed out");
                    account.lapsed();
                    return self.handle(Event::Checked(Ok(())));
                }
                self.handle(Event::Checked(Err(AccountError::SignedOut)))
            }
            Message::SessionChecked(result) => {
                if result.is_ok() {
                    self.last_renewal = Some(unix_now());
                    // Friends, chat and the games need a login of their own,
                    // which may have ended although the site's has not. The
                    // connection that tells is the one the client then uses.
                    if self.flow.login() == Some(&model::Login::Checking) && self.may_connect() {
                        self.login_wait = true;
                        let late = async { tokio::time::sleep(LOGIN_WAIT).await };
                        let late = Task::perform(late, |()| Message::LoginWaited);
                        return Task::batch([self.connect(), late]);
                    }
                }
                self.handle(Event::Checked(result))
            }
            Message::Spin => {
                self.spins = self.spins.wrapping_add(1);
                Task::none()
            }
            Message::SignInFinished { surface, result } => {
                self.cancel_sign_in = None;
                let profile = result.as_ref().ok().cloned();
                let event = Event::SignInFinished {
                    surface,
                    result: result.map(|_| ()),
                };
                let actions = self.flow.handle(event);
                if let Some(profile) = profile
                    && actions.contains(&Action::OpenClient)
                {
                    self.account = Some(match self.account.take() {
                        Some(account) => account.signed_in_again(profile),
                        None => AccountState::new(profile, None),
                    });
                }
                self.perform(actions)
            }
            Message::UseBrowser => self.handle(Event::UseBrowser),
            Message::CancelSignIn => self.handle(Event::Cancel),
            Message::Retry => self.handle(Event::Retry),
            Message::Quit => self.handle(Event::Quit),
            Message::SignInAgain => {
                let can = self.account.as_ref().is_none_or(AccountState::can_sign_in_again);
                if can { self.handle(Event::SignInAgain) } else { Task::none() }
            }
            Message::LibraryRefreshed(result) => {
                if let Some(account) = &mut self.account {
                    account.refresh_finished(result);
                }
                self.renew_if_in_doubt();
                let play = match self.play_later.take() {
                    Some(product) if self.launching.remove(product).is_some() => {
                        self.play(product)
                    }
                    _ => Task::none(),
                };
                Task::batch([
                    play,
                    self.check_game_pass(),
                    self.catch_up_library(),
                    self.follow_region(),
                    self.open_game_sign_in(),
                    self.fill_favorites(),
                    self.show_web_of_game(),
                    self.ask_about_all(),
                    self.load_pictures(),
                ])
            }
            Message::Renewed(result) => {
                if let Err(AccountError::Other(error)) = &result {
                    eprintln!("openbnet: could not renew the session: {error}");
                    // Tried again in a minute rather than in ten.
                    self.last_renewal = None;
                }
                if let Some(account) = &mut self.account {
                    account.renewal_finished(&result);
                }
                self.renew_if_in_doubt();
                Task::batch([self.open_game_sign_in(), self.catch_up_library()])
            }
            Message::SignOut => {
                if self.account.as_ref().is_some_and(AccountState::can_sign_out) {
                    self.disconnect();
                    self.web.close();
                    if matches!(self.page, Page::Web(_)) {
                        self.page = Page::Home;
                    }
                    self.handle(Event::SignOut)
                } else {
                    Task::none()
                }
            }
            Message::SessionDeleted(result) => {
                if result.is_ok() {
                    // What the client showed belonged to it.
                    self.account = None;
                }
                self.handle(Event::SessionDeleted(result))
            }
            Message::WindowClosed(id) => {
                parent::closing(id);
                self.shapes.remove(&id);
                // openbnet forgets a window before closing it itself, so only
                // windows the user closed are still known here.
                let which = if self.client_window == Some(id) {
                    self.client_window = None;
                    Window::Client
                } else if self.login_window == Some(id) {
                    self.login_window = None;
                    Window::Login
                } else if self.setup_window == Some(id) {
                    // Without answers it does not start.
                    return iced::exit();
                } else if self.window(Window::Notes) == Some(id) {
                    self.notes = None;
                    return Task::none();
                } else if self.chats.window == Some(id) {
                    self.chats.window = None;
                    return Task::none();
                } else if self.chats.popout_of(id).is_some() {
                    self.chats.popouts.retain(|popout| popout.window != id);
                    return Task::none();
                } else if self.window(Window::AddFriend) == Some(id) {
                    self.add_friend = None;
                    return Task::none();
                } else if self.window(Window::AvatarPicker) == Some(id) {
                    self.avatar_picker = None;
                    self.avatars.want(Vec::new());
                    return Task::none();
                } else if self.friends_window == Some(id) {
                    // Closed by the user: the list goes back into the client.
                    self.friends_window = None;
                    self.settings.friends_undocked = false;
                    return self.save();
                } else if self.window(Window::SentRequests) == Some(id) {
                    self.sent_requests = None;
                    return Task::none();
                } else if self.window(Window::Profile) == Some(id) {
                    self.profile = None;
                    return Task::none();
                } else if self.window(Window::FriendsOf) == Some(id) {
                    self.friends_of = None;
                    return Task::none();
                } else {
                    return Task::none();
                };
                self.handle(Event::WindowClosed(which))
            }
            Message::DragWindow(which) => self.window(which).map_or_else(Task::none, window::drag),
            // Reported back as closed, like any other way of closing it.
            Message::CloseWindow(Window::Client)
                if self.settings.client.on_close == OnClose::Tray =>
            {
                self.to_tray()
            }
            // The desktop's own way of closing a window.
            Message::CloseRequested(id) if self.client_window == Some(id) => {
                self.update(Message::CloseWindow(Window::Client))
            }
            Message::CloseRequested(_) => Task::none(),
            Message::CloseWindow(which) => {
                self.window(which).map_or_else(Task::none, close_window)
            }
            Message::Minimize(which) => self
                .window(which)
                .map_or_else(Task::none, |id| window::minimize(id, true)),
            Message::ToggleMaximize(which) => self
                .window(which)
                .map_or_else(Task::none, window::toggle_maximize),
            Message::Resize(edge) => self
                .client_window
                .map_or_else(Task::none, |id| window::drag_resize(id, edge.direction())),
            Message::ResizeNotes(edge) => self
                .window(Window::Notes)
                .map_or_else(Task::none, |id| window::drag_resize(id, edge.direction())),
            Message::Notes(id, event) => {
                let Some(notes) = self.notes.as_mut().filter(|notes| notes.window == id) else {
                    return Task::none();
                };
                match notes.web.event(notes.number, event) {
                    Then::OpenInBrowser(url) | Then::Fulfil(Wish::Open(url)) => {
                        open_in_browser(url)
                    }
                    Then::Copy(text) => iced::clipboard::write(text),
                    _ => Task::none(),
                }
            }
            Message::ReloadNotes => match &self.notes {
                Some(notes) => {
                    let (name, url) = (notes.name.clone(), notes.url.clone());
                    self.open_notes(name, url)
                }
                None => Task::none(),
            },
            Message::NotesInBrowser => match &self.notes {
                Some(notes) => open_in_browser(notes.url.clone()),
                None => Task::none(),
            },
            Message::Resized(id, size) => {
                if let Some(shape) = self.shapes.get_mut(&id) {
                    shape.size = size;
                }
                window::is_maximized(id).map(move |maximized| Message::Maximized(id, maximized))
            }
            Message::Maximized(id, maximized) => {
                if self.client_window == Some(id) {
                    self.maximized = maximized;
                }
                if let Some(notes) = self.notes.as_mut().filter(|notes| notes.window == id) {
                    notes.maximized = maximized;
                }
                if self.chats.window == Some(id) {
                    self.chats.maximized = maximized;
                }
                for popout in self.chats.popouts.iter_mut().filter(|p| p.window == id) {
                    popout.maximized = maximized;
                }
                Task::none()
            }
            // The official client may have updated a game meanwhile.
            Message::Focused => {
                let installs = self.read_installs();
                if !std::mem::take(&mut self.shop_outside) {
                    return installs;
                }
                Task::batch([installs, self.after_shop(), self.load_shop_cards()])
            }
            Message::Tick => {
                let now = unix_now();
                let mut tasks = vec![self.load_whats_new(), self.load_alert(), self.load_rating()];
                if self.downloads.has_foreign() {
                    tasks.push(self.read_installs());
                }
                if self.second_look.is_some_and(|at| now >= at) {
                    self.second_look = None;
                    tasks.push(self.look_at_account());
                    tasks.push(self.load_shop_cards());
                }
                tasks.push(self.catch_up_library());
                if self.downloads.is_busy() {
                    // In case openbnet does not get to end properly.
                    tasks.push(self.save_downloads());
                }
                if self.web.is_stale(now) {
                    self.web.close();
                }
                if updates::due(self.last_renewal, now, updates::KEEP_ALIVE_EVERY) {
                    tasks.push(self.renew_session(now));
                }
                tasks.push(self.downloading(downloading::Event::Check));
                Task::batch(tasks)
            }
        }
    }

    /// How much larger than the desktop gives it openbnet draws, by
    /// "INTERFACE SIZE"; for every window.
    pub fn scale_factor(&self, _: window::Id) -> f32 {
        f32::from(self.settings.client.size()) / 100.0
    }

    /// Opens a window, and keeps what it is opened with.
    fn open_window(&mut self, settings: window::Settings) -> (window::Id, Task<window::Id>) {
        let shape = Shape { size: settings.size, min: settings.min_size };
        let (id, open) = window::open(settings);
        self.shapes.insert(id, shape);
        (id, open)
    }

    /// After a change of the interface size: the windows keep their size in
    /// the units their views are made in, and so grow or shrink on screen.
    /// iced takes the new size for these.
    fn keep_window_sizes(&self) -> Task<Message> {
        Task::batch(self.shapes.iter().flat_map(|(&id, shape)| {
            let resize = (!self.is_maximized(id)).then(|| window::resize(id, shape.size));
            [Some(window::set_min_size(id, shape.min)), resize].into_iter().flatten()
        }))
    }

    fn is_maximized(&self, id: window::Id) -> bool {
        (self.client_window == Some(id) && self.maximized)
            || self.notes.as_ref().is_some_and(|notes| notes.window == id && notes.maximized)
            || (self.chats.window == Some(id) && self.chats.maximized)
            || self.chats.popouts.iter().any(|popout| popout.window == id && popout.maximized)
    }

    fn window(&self, which: Window) -> Option<window::Id> {
        match which {
            Window::Client => self.client_window,
            Window::Login => self.login_window,
            Window::Setup => self.setup_window,
            Window::Notes => self.notes.as_ref().map(|notes| notes.window),
            Window::Chats => self.chats.window,
            Window::Popout(peer) => self.chats.popout(peer).map(|popout| popout.window),
            Window::AddFriend => self.add_friend.as_ref().map(|add| add.window),
            Window::AvatarPicker => self.avatar_picker.as_ref().map(|picker| picker.window),
            Window::Friends => self.friends_window,
            Window::SentRequests => self.sent_requests.as_ref().map(|sent| sent.window),
            Window::Profile => self.profile.as_ref().map(|profile| profile.window),
            Window::FriendsOf => self.friends_of.as_ref().map(|of| of.window),
        }
    }

    /// Tells the user something: through the desktop if it can.
    fn notify(&mut self, notice: Notice) -> Task<Message> {
        #[cfg(test)]
        self.notices.push(notice.text.clone());
        let icon = notice
            .product
            .as_deref()
            .and_then(|product| self.shelf.title_for_product(product))
            .and_then(|(title, _)| self.icon(title))
            .and_then(|key| self.gallery.get(&key).cloned());
        let (sender, outcomes) = mpsc::unbounded();
        let start = async move {
            // It may wait for an answer for long, so nothing waits for it.
            let spawned = std::thread::Builder::new()
                .name("openbnet-notice".to_owned())
                .spawn({
                    let (notice, sender) = (notice.clone(), sender.clone());
                    move || notify::run(notice, icon, &sender)
                });
            if let Err(error) = spawned {
                let _ = sender.unbounded_send(Outcome::Failed(notice, error.to_string()));
            }
        };
        Task::batch([
            Task::future(start).discard(),
            Task::run(outcomes, Message::Notified),
        ])
    }

    /// Shows a notice in the client window. Without one it waits there.
    fn show_toast(&mut self, notice: Notice) -> Task<Message> {
        let toast = Toast {
            id: self.next_toast,
            notice,
        };
        self.next_toast += 1;
        let timer = if self.client_window.is_some() {
            close_later(&toast)
        } else {
            Task::none()
        };
        self.toasts.push(toast);
        timer
    }

    /// The next tick asks again whether a session just refused has ended.
    fn renew_if_in_doubt(&mut self) {
        if self.account.as_ref().is_some_and(AccountState::in_doubt) {
            self.last_renewal = None;
        }
    }

    /// Uses the session so it does not lapse, unless something else is using
    /// it, which is as good.
    fn renew_session(&mut self, now: u64) -> Task<Message> {
        let begins = !self.flow.signing_out()
            && self.account.as_mut().is_some_and(AccountState::begin_renewal);
        if !begins {
            return Task::none();
        }
        self.last_renewal = Some(now);
        let store = self.store.clone();
        // Not detached: quitting waits for it, so rotated cookies are saved.
        Task::perform(
            backend::blocking(move || Ok(backend::keep_alive(&store))),
            |result| Message::Renewed(backend::flatten(result)),
        )
    }

    fn handle(&mut self, event: Event) -> Task<Message> {
        if self.setup.is_some() && event == Event::Quit {
            return iced::exit();
        }
        let actions = self.flow.handle(event);
        self.perform(actions)
    }

    /// Carries out what the flow decided.
    fn perform(&mut self, actions: Vec<Action>) -> Task<Message> {
        Task::batch(actions.into_iter().map(|action| self.act(action)))
    }

    fn act(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::OpenClient => {
                let first = std::mem::take(&mut self.first_open);
                let page = match (&self.settings.selected_title, self.settings.client.start_page) {
                    (Some(id), StartPage::LastGame) if first => {
                        let title = self.shelf.title(id).map(|title| title.id);
                        title.map_or_else(Task::none, |id| self.select_title(id))
                    }
                    _ => Task::none(),
                };
                // Started with the computer, for the tray only.
                if std::mem::take(&mut self.start_hidden) {
                    self.hidden = true;
                    let tray = Task::perform(backend::blocking(|| Ok(wait_for_tray())), |there| {
                        Message::TrayChecked(there.unwrap_or(false))
                    });
                    let downloads = self.begin_downloads();
                    return Task::batch([page, self.connect(), self.refresh_library(), tray, downloads]);
                }
                let open = self.open_client_window();
                // Undocked last time: the friends list in its window again.
                let friends = if self.settings.friends_undocked {
                    self.open_friends_window()
                } else {
                    Task::none()
                };
                let social = Task::batch([self.connect(), friends]);
                let refresh = self.refresh_library();
                let downloads = self.begin_downloads();
                let toasts = Task::batch(self.toasts.iter().map(close_later));
                Task::batch([
                    page,
                    downloads,
                    toasts,
                    open,
                    refresh,
                    social,
                    self.load_content(),
                    self.load_whats_new(),
                    // The page that was open when the session ended.
                    self.reopen_web(),
                ])
            }
            Action::CloseClient => {
                self.web.close();
                self.hidden = false;
                self.closing = None;
                self.cancel_game_sign_in();
                self.toasts.clear();
                self.menu = None;
                self.settings_open = false;
                self.install = None;
                self.key_dialog = None;
                self.modify = None;
                self.remove = None;
                self.downloads.rest();
                let saved = self.save_downloads();
                let windows = self
                    .client_window
                    .take()
                    .into_iter()
                    .chain(self.friends_window.take())
                    .chain(self.sent_requests.take().map(|sent| sent.window))
                    .chain(self.close_notes());
                Task::batch(windows.map(close_window).chain([saved]))
            }
            Action::OpenLogin => {
                let size = crate::view::LOGIN_SIZE;
                let (id, open) = self.open_window(own_window(size, size, false));
                self.login_window = Some(id);
                open.discard()
            }
            Action::CloseLogin => {
                self.settings_open = false;
                match self.login_window.take() {
                    Some(id) => close_window(id),
                    None => Task::none(),
                }
            }
            Action::CheckSession => {
                let store = self.store.clone();
                // Not detached, like renewing it.
                Task::perform(
                    backend::blocking(move || Ok(backend::resume(&store))),
                    |result| Message::SessionChecked(backend::flatten(result)),
                )
            }
            Action::StartSignIn(surface) => {
                let cancel = Arc::new(AtomicBool::new(false));
                self.cancel_sign_in = Some(cancel.clone());
                let store = self.store.clone();
                Task::perform(
                    backend::blocking(move || Ok(backend::sign_in(&store, surface, &cancel))),
                    move |result| Message::SignInFinished {
                        surface,
                        result: backend::flatten(result),
                    },
                )
            }
            Action::CancelSignIn => {
                if let Some(cancel) = &self.cancel_sign_in {
                    cancel.store(true, Ordering::Relaxed);
                }
                Task::none()
            }
            Action::DeleteSession => {
                self.mine.forget();
                self.library_due = false;
                self.second_look = None;
                self.settings.expansions.clear();
                self.settings.of_age = false;
                let store = self.store.clone();
                let delete = Task::perform(
                    backend::blocking(move || backend::sign_out(&store)),
                    Message::SessionDeleted,
                );
                Task::batch([self.save(), delete])
            }
            Action::Notice(Status { tone, text }) => self.notify(Notice::new(tone, text)),
            Action::Exit => {
                // openbnet only ends once that window has closed.
                self.cancel_game_sign_in();
                iced::exit()
            }
        }
    }

    /// Fetches the library, unless the session is in use or of no use.
    fn refresh_library(&mut self) -> Task<Message> {
        let begins = !self.flow.signing_out()
            && self.account.as_mut().is_some_and(AccountState::begin_refresh);
        if !begins {
            return Task::none();
        }
        self.library_due = false;
        self.last_look = Some(unix_now());
        // It uses the session as well.
        self.last_renewal = Some(unix_now());
        let store = self.store.clone();
        let saved = self.store.clone();
        Task::perform(
            backend::blocking(move || Ok(backend::refresh_library(&store))),
            |result| Message::LibraryRefreshed(backend::flatten(result)),
        )
        // It reads the BattleTag too, which may have been changed.
        .chain(Task::perform(
            backend::blocking(move || Ok(saved.saved_profile())),
            |profile| Message::ProfileRead(profile.ok().flatten()),
        ))
    }

    /// Opens the connection for friends, their status and the bell, unless
    /// it is open, there is no one signed in, or the user has not switched
    /// Battle.net's services on.
    fn connect(&mut self) -> Task<Message> {
        if !self.may_connect() || cfg!(test) {
            return Task::none();
        }
        self.friends_need_sign_in = false;
        self.be_online_again();
        let (requests, updates) =
            link::start(self.store.clone(), self.settings.presence, self.kept_notifications());
        let link = requests.clone();
        self.store.use_tokens_from(move |program| link::game_token(&link, program));
        self.link = Some(requests);
        // Known from the start, so channels show blocked people as such.
        self.ask_link(link::Request::BlockList);
        if self.settings.voice.enabled {
            self.ask_link(link::Request::Voice(true));
        }
        Task::run(updates, Message::Social)
    }

    /// Goes on with the start, if it waited for the login server.
    fn login_answered(&mut self, result: Result<(), AccountError>) -> Task<Message> {
        if !std::mem::take(&mut self.login_wait) {
            return Task::none();
        }
        self.handle(Event::Checked(result))
    }

    /// Forgets that the account signed in somewhere else.
    fn be_online_again(&mut self) {
        self.signed_in_elsewhere = false;
        self.elsewhere_asked = false;
        self.store.hold_off(false);
    }

    /// Whether [`App::connect`] would open the connection.
    fn may_connect(&self) -> bool {
        self.link.is_none() && self.signed_in() && self.settings.client.online_services
    }

    /// Ends the connection; what it showed was the account's.
    fn disconnect(&mut self) {
        self.end_voice();
        self.ask_link(link::Request::Stop);
        self.be_online_again();
        self.link = None;
        self.friends = None;
        self.blocked.clear();
        self.friend_card = None;
        self.notifications = notifications::Notifications::new();
        self.chats.clear();
    }

    /// Whether the connection for friends runs, but has shown nothing yet.
    pub fn connecting(&self) -> bool {
        self.link.is_some() && self.friends.is_none()
    }

    /// Opens the window of chats and groups at `room`, or brings it forward.
    /// Without a room it opens where it was left, chat or channel, as the
    /// official client does; the first time since sign-in nothing is chosen
    /// yet, and it opens on the Groups and Chats page.
    fn open_chats(&mut self, room: Option<chat::Room>) -> Task<Message> {
        if let Some(room) = room {
            self.chats.open = Some(room);
        }
        if let Some(room) = self.chats.open {
            self.load_room(room);
        }
        // As in the official client, the box to write in is not chosen until
        // it is clicked: it shows dark until then.
        if let Some(id) = self.chats.window {
            return window::gain_focus(id);
        }
        let (id, open) = self.open_window(own_window(
            crate::view::CHATS_SIZE,
            Size::new(520.0, 340.0),
            true,
        ));
        self.chats.window = Some(id);
        open.discard()
    }

    /// The conversation with `peer` in a window of its own, as the official
    /// client's "Open chat in a new window".
    fn pop_out(&mut self, peer: u64) -> Task<Message> {
        if let Some(popout) = self.chats.popout(peer) {
            return window::gain_focus(popout.window);
        }
        let (id, open) = self.open_window(own_window(
            crate::view::POPOUT_SIZE,
            Size::new(280.0, 300.0),
            true,
        ));
        self.chats.popouts.push(chat::Popout { window: id, peer, maximized: false });
        let room = chat::Room::Whisper(peer);
        if self.chats.needs_history(room) {
            self.ask_link(link::Request::History(room));
        }
        self.seen(room);
        open.discard()
    }

    /// Asks for the history of `room` if it has none yet, and marks it read.
    fn load_room(&mut self, room: chat::Room) {
        if self.chats.needs_history(room) {
            self.ask_link(link::Request::History(room));
        } else if let chat::Room::Channel { group, channel } = room {
            self.ask_link(link::Request::Watch { group, channel });
        }
        self.seen_room();
    }

    /// The open room is seen, if its window shows.
    fn seen_room(&mut self) {
        let Some(room) = self.chats.open.filter(|_| self.chats.window.is_some()) else {
            return;
        };
        self.seen(room);
    }

    /// `room` is on the screen: it is read.
    fn seen(&mut self, room: chat::Room) {
        let unread = match room {
            chat::Room::Whisper(peer) => self.chats.conversation(peer).is_some_and(|c| c.unread),
            chat::Room::Channel { group, channel } => self
                .chats
                .group(group)
                .and_then(|g| g.channels.iter().find(|c| c.id == channel))
                .is_some_and(|c| c.unread),
        };
        if unread {
            self.chats.set_unread(room, false);
            self.ask_link(link::Request::MarkRead(room));
        }
    }

    fn chats_lines_mut(&mut self, room: chat::Room) -> Option<&mut Vec<chat::Line>> {
        match room {
            chat::Room::Whisper(peer) => self
                .chats
                .conversations
                .iter_mut()
                .find(|c| c.peer == peer)
                .map(|c| &mut c.lines),
            chat::Room::Channel { group, channel } => self
                .chats
                .groups
                .iter_mut()
                .find(|g| g.id == group)
                .and_then(|g| g.channels.iter_mut().find(|c| c.id == channel))
                .map(|c| &mut c.lines),
        }
    }

    /// Sends `text` to `room`, showing it at once as being sent. `false`
    /// when there is no connection to send it over.
    pub(crate) fn send_line(&mut self, room: chat::Room, text: String) -> bool {
        if self.link.is_none() {
            return false;
        }
        let own = self.account_number();
        let name = self.own_name();
        let line = chat::Line {
            author: own,
            name,
            own: true,
            text: text.clone(),
            time: unix_now(),
            sending: true,
            gifs: Vec::new(),
        };
        self.chats.add(room, line);
        self.tell_typing(room, false);
        self.ask_link(link::Request::Send { room, text });
        true
    }

    /// Tells the people of `room` that the account began or stopped typing,
    /// if "Let others know when I am typing" is on. Only changes are told.
    fn tell_typing(&mut self, room: chat::Room, typing: bool) {
        let typing = typing && self.settings.social.share_typing;
        let changed = if typing {
            self.chats.typing.insert(room)
        } else {
            self.chats.typing.remove(&room)
        };
        if changed {
            self.ask_link(link::Request::Typing { room, typing });
        }
    }

    /// The account's own number, as the login server knows it, if known.
    pub fn own_account(&self) -> Option<u64> {
        self.account.as_ref().and_then(|account| account.profile.account_id)
    }

    /// The account's own number, as the login server knows it.
    fn account_number(&self) -> u64 {
        self.account.as_ref().and_then(|account| account.profile.account_id).unwrap_or(0)
    }

    fn own_name(&self) -> String {
        let tag = self
            .account
            .as_ref()
            .and_then(|account| account.profile.battle_tag.clone())
            .unwrap_or_default();
        tag.split('#').next().unwrap_or_default().to_owned()
    }

    /// Gives a message its writer's name: the account's own, a friend's, or
    /// the one the conversation has.
    fn named(&self, room: chat::Room, mut line: chat::Line) -> chat::Line {
        // Whose it is goes by its writer: the server's calls about a group
        // do not say whose they are for.
        let own = self.account_number();
        if line.author != 0 && own != 0 {
            line.own = line.author == own;
        }
        if line.own {
            line.name = self.own_name();
            return line;
        }
        let id = line.author.to_string();
        let friend = self.friends.iter().flatten().find(|friend| friend.id == id);
        let tag = match (friend, room) {
            // A Real ID friend's real name follows, as in the friends list.
            (Some(friend), _) => {
                let name = friend.battle_tag.split('#').next().unwrap_or_default();
                match friend.full_name.as_deref().filter(|_| !self.settings.social.hide_real_id) {
                    Some(full) => format!("{name} ({full})"),
                    None => name.to_owned(),
                }
            }
            (None, chat::Room::Whisper(peer)) => {
                self.chats.conversation(peer).map(|c| c.battle_tag.clone()).unwrap_or_default()
            }
            // Someone in the group only: the name the server gave.
            (None, chat::Room::Channel { group, .. }) => {
                let member = self.chats.group(group).and_then(|g| {
                    g.members.iter().find(|member| member.account == line.author)
                });
                member.map_or_else(|| line.name.clone(), |member| member.name.clone())
            }
        };
        line.name = tag.split('#').next().unwrap_or_default().to_owned();
        line
    }

    /// A member's name as the official client shows it in a group's
    /// dialogs: with the real name of a Real ID friend, unless the
    /// settings hide it (`btagWithRealId`).
    pub fn member_name(&self, member: &chat::Member) -> String {
        let id = member.account.to_string();
        let full = self.friends.iter().flatten().find(|friend| friend.id == id).and_then(|friend| {
            friend.full_name.as_deref().filter(|_| !self.settings.social.hide_real_id)
        });
        match full {
            Some(full) => format!("{} ({full})", member.name),
            None => member.name.clone(),
        }
    }

    /// Does what was chosen in the menu on a person in a group.
    fn member_do(&mut self, menu: chat::MemberMenu, entry: chat::MemberEntry) -> Task<Message> {
        use chat::MemberEntry;
        self.chats.member_menu = None;
        let Some(group) = self.chats.group(menu.group) else { return Task::none() };
        // In a chat of several friends, also those invited.
        let everyone = group.members.iter().chain(&group.invited);
        let Some(member) = everyone.clone().find(|m| m.account == menu.account).cloned() else {
            return Task::none();
        };
        let group_id = group.id;
        let multichat = group.multichat;
        let may_assign = chat::may_assign(group, member.role);
        let may_kick = chat::may_kick(group, member.role);
        let may_ban = chat::may_ban(group, member.role);
        let id = member.account.to_string();
        let friend = self.friends.iter().flatten().any(|friend| friend.id == id);
        let name = self.member_name(&member);
        match entry {
            MemberEntry::JoinVoice => {
                // The channel shown, or the group's first.
                let shown = match self.chats.open {
                    Some(chat::Room::Channel { group, channel }) if group == group_id => Some(channel),
                    _ => self.chats.group(group_id).and_then(|g| g.channels.first()).map(|c| c.id),
                };
                let Some(channel) = shown else { return Task::none() };
                let room = chat::Room::Channel { group: group_id, channel };
                if !self.calling.is_in(room) {
                    return self.call(calling::Event::Turn(room));
                }
            }
            MemberEntry::ViewProfile => return self.open_profile(None),
            MemberEntry::StartChat if friend => {
                return self.update(Message::StartChat(id));
            }
            MemberEntry::WishList if friend => return self.friend_do(id, FriendDo::WishList),
            MemberEntry::StartChat | MemberEntry::WishList => {}
            MemberEntry::SendFriendRequest => {
                let opened = self.update(Message::OpenAddFriend);
                if let Some(add) = &mut self.add_friend {
                    add.target = member.battle_tag.clone();
                    add.confirming = true;
                }
                return opened;
            }
            MemberEntry::InviteToGroup => {
                self.chats.person_dialogs = true;
                self.friend_dialog = Some(FriendDialog::Invite { id, name: member.name });
            }
            MemberEntry::Role { role, .. } => {
                if may_assign && role != member.role && (2..=4).contains(&role) {
                    let request = link::Request::SetRole {
                        group: group_id,
                        account: member.account,
                        from: member.role,
                        to: role,
                    };
                    self.ask_link(request);
                }
            }
            MemberEntry::Remove if may_kick => {
                self.chats.dialog = Some(chat::Dialog::RemoveMember {
                    group: group_id,
                    account: member.account,
                    name,
                    busy: false,
                    error: None,
                });
            }
            MemberEntry::Ban if may_ban => {
                self.dialog_text = iced::widget::text_editor::Content::new();
                self.chats.dialog = Some(chat::Dialog::BanMember {
                    group: group_id,
                    account: member.account,
                    name,
                    busy: false,
                    error: None,
                });
                return iced::widget::operation::focus(crate::view::DIALOG_FIELD);
            }
            MemberEntry::RemoveFromChat if multichat => {
                self.chats.dialog = Some(chat::Dialog::RemoveMember {
                    group: group_id,
                    account: member.account,
                    name,
                    busy: false,
                    error: None,
                });
            }
            MemberEntry::Remove | MemberEntry::Ban | MemberEntry::RemoveFromChat => {}
            MemberEntry::Report => {
                self.chats.person_dialogs = true;
                self.report = Some(ReportDialog {
                    account: member.account,
                    name: member.name,
                    reason: None,
                    picking: false,
                    block: false,
                    sending: false,
                });
                self.report_text = iced::widget::text_editor::Content::new();
            }
            MemberEntry::Block => {
                self.chats.person_dialogs = true;
                self.friend_dialog = Some(FriendDialog::BlockMember {
                    account: member.account,
                    name,
                    busy: false,
                    done: false,
                    error: None,
                });
            }
            MemberEntry::Unblock => {
                let battle_tag = member.battle_tag.clone();
                self.blocked.retain(|(account, _)| *account != member.account);
                self.ask_link(link::Request::Unblock { account: member.account, battle_tag });
            }
        }
        Task::none()
    }

    /// Does what was chosen in the menu about a friend.
    fn friend_do(&mut self, id: String, act: FriendDo) -> Task<Message> {
        self.friend_menu = None;
        self.chats.person_dialogs = false;
        if let Some(profile) = &mut self.profile {
            profile.menu = false;
        }
        self.friend_card = None;
        let Some(friend) = self.friends.iter().flatten().find(|f| f.id == id) else {
            return Task::none();
        };
        let name = friend.name().to_owned();
        match act {
            FriendDo::StartChat => return self.update(Message::StartChat(id)),
            FriendDo::InviteToGroup => self.friend_dialog = Some(FriendDialog::Invite { id, name }),
            FriendDo::SetNote => {
                let note = friend.note.clone().unwrap_or_default();
                self.friend_dialog = Some(FriendDialog::Note { id, name, note });
                return iced::widget::operation::focus(crate::view::FRIEND_NOTE);
            }
            FriendDo::Favorite(on) => {
                // Shown at once; the server's word follows.
                if let Some(friend) = self.friends.iter_mut().flatten().find(|f| f.id == id) {
                    friend.favorite = on;
                }
                self.change_friend(&id, link::FriendChange::Favorite(on));
            }
            FriendDo::UpgradeToRealId => {
                self.change_friend(&id, link::FriendChange::UpgradeToRealId);
            }
            FriendDo::Remove => self.friend_dialog = Some(FriendDialog::Remove { id, name }),
            FriendDo::Report => {
                let Ok(account) = id.parse::<u64>() else { return Task::none() };
                self.report = Some(ReportDialog {
                    account,
                    name,
                    reason: None,
                    picking: false,
                    block: false,
                    sending: false,
                });
                self.report_text = iced::widget::text_editor::Content::new();
            }
            FriendDo::Block => {
                // With the real name too, for a Real ID friend.
                let name = match &friend.full_name {
                    Some(full) => format!("{name} ({full})"),
                    None => name,
                };
                self.friend_dialog = Some(FriendDialog::Block { id, name });
            }
            FriendDo::ViewProfile => return self.open_profile(Some(id)),
            FriendDo::ViewFriends => return self.open_friends_of(id, name),
            FriendDo::WishList => {
                let url = crate::view::wish_list(&friend.battle_tag);
                return self.update(Message::Follow(Target::Url(url)));
            }
        }
        Task::none()
    }

    /// The name a profile window is about.
    pub fn profile_name(&self, profile: &ProfileWindow) -> String {
        match &profile.friend {
            Some(id) => {
                let friend = self.friends.iter().flatten().find(|f| &f.id == id);
                friend.map_or_else(String::new, |friend| friend.name().to_owned())
            }
            None => {
                let own = self.account.as_ref().and_then(|a| a.profile.battle_tag.clone());
                let own = own.unwrap_or_default();
                own.split('#').next().unwrap_or_default().to_owned()
            }
        }
    }

    /// One profile window at a time, as the official client has it: a new
    /// one takes the place of the last.
    fn open_profile(&mut self, friend: Option<String>) -> Task<Message> {
        self.friend_menu = None;
        self.friend_card = None;
        // "Mutual Friends" comes from the friend's own friends list, the
        // one "View Friends" shows (the official profile page subscribes
        // to the same "friends of friend" list).
        if let Some(account) = friend.as_deref().and_then(|id| id.parse::<u64>().ok()) {
            self.ask_link(link::Request::FriendsOf { account });
        }
        if let Some(profile) = &mut self.profile {
            *profile = ProfileWindow::new(profile.window, friend);
            return window::gain_focus(profile.window);
        }
        let size = crate::view::PROFILE_SIZE;
        let (id, open) = self.open_window(own_window(size, size, false));
        self.profile = Some(ProfileWindow::new(id, friend));
        open.discard()
    }

    /// The friends list in a window of its own, where the panel was.
    fn open_friends_window(&mut self) -> Task<Message> {
        if let Some(id) = self.friends_window {
            return window::gain_focus(id);
        }
        let mut settings = own_window(
            crate::view::FRIENDS_WINDOW_SIZE,
            Size::new(260.0, 400.0),
            true,
        );
        settings.position = window::Position::Default;
        let (id, open) = self.open_window(settings);
        self.friends_window = Some(id);
        open.discard()
    }

    fn open_friends_of(&mut self, friend: String, name: String) -> Task<Message> {
        let Ok(account) = friend.parse::<u64>() else { return Task::none() };
        self.ask_link(link::Request::FriendsOf { account });
        let asked = if self.link.is_some() { None } else { Some(None) };
        let fresh = |window| FriendsOf {
            window,
            friend,
            name,
            friends: asked,
            filter: String::new(),
            mutual: true,
            sent: Vec::new(),
            pending: Vec::new(),
        };
        if let Some(of) = &mut self.friends_of {
            *of = fresh(of.window);
            return window::gain_focus(of.window);
        }
        let size = crate::view::FRIENDS_OF_SIZE;
        let (id, open) = self.open_window(own_window(size, size, false));
        self.friends_of = Some(fresh(id));
        Task::batch([
            open.discard(),
            iced::widget::operation::focus(crate::view::FRIENDS_OF_FILTER),
        ])
    }

    fn change_friend(&mut self, id: &str, change: link::FriendChange) {
        if let Ok(account) = id.parse() {
            self.ask_link(link::Request::Friend { account, change });
        }
    }

    /// A channel not shown got a message: under the bell, in CHATS, as the
    /// official `ClubMessage` notification ("Unread messages in <channel>",
    /// a chat of several friends' `MultichatMessage`: "Unread messages").
    /// Only if the group's own settings let all its messages be told of:
    /// notifications on and the channel at "All". "Mentions" has the
    /// mention told instead ([`link::Update::Mentioned`]), "Nothing" none.
    /// A channel has one notification, brought up to date by each message;
    /// it stays until "View", "Dismiss" or "Clear all", as a whisper's does.
    fn notify_channel(&mut self, group: u64, channel: u64) -> Task<Message> {
        let settings = self.chats.notifications.get(&group).cloned().unwrap_or_default();
        if !settings.enabled || settings.of(channel) != chat::Notify::All {
            return Task::none();
        }
        let own = self.own_account();
        let Some(found) = self.chats.group(group) else { return Task::none() };
        let name = if found.multichat { found.chat_name(own) } else { found.name.clone() };
        let channel_name =
            found.channels.iter().find(|c| c.id == channel).map_or(String::new(), |c| c.name.clone());
        let notification =
            notifications::from_channel(group, channel, &name, &channel_name, unix_now());
        self.notifications.apply([notifications::Change::Added(notification.clone())]);
        self.ask_link(link::Request::Notify(notification));
        self.keep_notification_marks()
    }

    /// Whether the avatar can be changed now: only through the login
    /// server, and with the friends list there, as the official client.
    pub fn may_change_avatar(&self) -> bool {
        self.link.is_some() && self.friends.is_some() && self.own_account().is_some()
    }

    /// What "Select an Avatar" offers, once the manifest is there; and
    /// loading the pictures it shows.
    fn refresh_avatar_picker(&mut self) {
        let mut games = self.avatar_games();
        if !games.is_empty() {
            games.insert(0, AvatarGame { code: String::new(), name: t!("All Games").to_owned() });
        }
        if let Some(picker) = &mut self.avatar_picker {
            picker.games = games;
        }
        self.avatars.want(self.avatars_to_choose());
    }

    /// The games in the filter of "Select an Avatar", by name.
    pub fn avatar_games(&self) -> Vec<AvatarGame> {
        let Some(manifest) = self.avatars.manifest() else { return Vec::new() };
        let mut games: Vec<AvatarGame> = manifest
            .collections()
            .keys()
            .filter(|code| code.as_str() != crate::avatars::DEFAULT_COLLECTION)
            .map(|code| AvatarGame { code: code.clone(), name: self.avatar_game_name(code) })
            .collect();
        games.sort_by_key(|game| {
            (game.code != crate::avatars::BATTLE_NET, game.name.to_lowercase())
        });
        games
    }

    /// What a game of the avatar manifest is called: the catalog's name,
    /// else its code as it is.
    fn avatar_game_name(&self, code: &str) -> String {
        if code == crate::avatars::BATTLE_NET {
            return "Battle.net".to_owned();
        }
        self.shelf
            .title_for_product(code)
            .map(|(title, _)| self.shelf.name_of(title).to_owned())
            .unwrap_or_else(|| code.to_uppercase())
    }

    /// The avatars "Select an Avatar" shows, in order: the default one,
    /// then those of the chosen game, or of every game.
    pub fn avatars_to_choose(&self) -> Vec<u32> {
        let Some(manifest) = self.avatars.manifest() else { return Vec::new() };
        let default = crate::avatars::DEFAULT;
        let game = self.avatar_picker.as_ref().and_then(|picker| picker.game.as_deref());
        let mut shown = vec![default];
        let games = self.avatar_games();
        let codes = games
            .iter()
            .map(|game| game.code.as_str())
            .filter(|code| game.is_none_or(|chosen| chosen == *code));
        for code in codes {
            let ids = manifest.collections().get(code).into_iter().flatten();
            for id in ids {
                if !shown.contains(id) {
                    shown.push(*id);
                }
            }
        }
        shown
    }

    fn ask_link(&mut self, request: link::Request) {
        if let Some(link) = &self.link
            && link.send(request).is_err()
        {
            self.link = None;
            self.end_voice();
        }
    }

    /// The bell as the last run left it: what the user did, and the
    /// conversations on it.
    fn kept_notifications(&self) -> notifications::Notifications {
        let marks = self.settings.notification_marks.iter().filter_map(|(id, (seen, gone))| {
            let mark = notifications::Mark { seen: *seen, dismissed: *gone };
            Some((notifications::Id::parse(id)?, mark))
        });
        let mut kept = notifications::Notifications::with_marks(marks);
        let shown = self.settings.notifications.iter().filter_map(|(id, title, time)| {
            Some(notifications::Notification {
                id: notifications::Id::parse(id)?,
                title: title.clone(),
                text: String::new(),
                time: *time,
                read: false,
                count: 1,
                real_id: false,
            })
        });
        kept.restore(shown);
        kept
    }

    /// Keeps what the user did under the bell, and the conversations on it,
    /// for the next run.
    fn keep_notification_marks(&mut self) -> Task<Message> {
        let marks: std::collections::BTreeMap<String, (u64, u64)> = self
            .notifications
            .marks()
            .map(|(id, mark)| (id.to_string(), (mark.seen, mark.dismissed)))
            .collect();
        let shown: Vec<(String, String, u64)> = self
            .notifications
            .list()
            .iter()
            .filter(|shown| shown.kind().is_chat())
            .map(|shown| (shown.id.to_string(), shown.title.clone(), shown.time))
            .collect();
        if marks == self.settings.notification_marks && shown == self.settings.notifications {
            return Task::none();
        }
        self.settings.notification_marks = marks;
        self.settings.notifications = shown;
        self.save()
    }

    /// Fetches the library if that had to wait.
    fn catch_up_library(&mut self) -> Task<Message> {
        if self.library_due { self.refresh_library() } else { Task::none() }
    }

    /// The user may have bought something. The shop does not say so in a way
    /// to rely on, so every visit counts.
    fn after_shop(&mut self) -> Task<Message> {
        if !self.signed_in() {
            return Task::none();
        }
        self.second_look = Some(unix_now() + SECOND_LOOK);
        self.look_at_account()
    }

    /// Fetches the library, and has the shop asked about every game again
    /// when its page shows next. What is known stays until the answers come.
    fn look_at_account(&mut self) -> Task<Message> {
        self.mine.ask_again();
        self.library_due = true;
        self.refresh_library()
    }

    /// What the account has can change elsewhere too, so a click on a game
    /// asks the shop about that game, and the library is never old.
    fn look_again(&mut self) -> Task<Message> {
        if !self.signed_in() {
            return Task::none();
        }
        let now = unix_now();
        if self.page == Page::Game {
            let asked = self.mine.looked.insert(self.title.id, now);
            if asked.is_none_or(|at| updates::due(Some(at), now, GAME_EVERY)) {
                let names: Vec<String> = self.shop_names(self.title).map(str::to_owned).collect();
                names.iter().for_each(|name| _ = self.mine.products.remove(name));
                if let Some(id) = self.content_id().map(str::to_owned) {
                    self.mine.pages.remove(&id);
                }
            } else if let Some(at) = asked {
                self.mine.looked.insert(self.title.id, at);
            }
        }
        if updates::due(self.last_look, now, LIBRARY_EVERY) {
            return self.refresh_library();
        }
        Task::none()
    }

    /// Asks the shop about every game that the library does not have, once
    /// for each time that the account is looked at: some purchases have
    /// names there that do not tell which game they are.
    fn ask_about_all(&mut self) -> Task<Message> {
        let can = self.client_window.is_some() && self.signed_in() && self.presentations.is_some();
        if !can || self.mine.all_asked || self.library().is_none() {
            return Task::none();
        }
        self.mine.all_asked = true;
        let titles = self.shelf.entries().iter().map(|entry| entry.title);
        let missing = titles.filter(|title| {
            let entry = self.shelf.get(title.id);
            let owned = self.library().zip(entry).is_some_and(|(all, entry)| entry.is_owned(all));
            // One of Game Pass may have only been played: whether it was
            // bought, the shop says.
            let played = owned && self.in_game_pass(title) && !self.bought(title);
            (!owned || played) && !title.free_to_play && (played || !self.is_installed(title))
        });
        let names = missing.flat_map(|title| self.shop_names(title));
        let names: BTreeSet<String> =
            names.filter(|name| !self.mine.products.contains(*name)).map(str::to_owned).collect();
        self.ask_shop(Vec::new(), names.into_iter().collect())
    }

    fn ask_shop(&mut self, ids: Vec<String>, products: Vec<String>) -> Task<Message> {
        if ids.is_empty() && products.is_empty() {
            return Task::none();
        }
        self.mine.products.extend(products.iter().cloned());
        self.mine.waiting += 1;
        let (store, asked) = (self.store.clone(), self.mine.account);
        Task::perform(
            backend::detached(move || Ok(backend::shop_cards(&store, &ids, &products))),
            move |result| {
                let failed = |message| Err(backend::ShopError { message, refused: false });
                let result = result.unwrap_or_else(failed);
                Message::ShopCardsLoaded { asked, result }
            },
        )
    }

    /// Shows the shop's page about a game that the account does not have,
    /// and puts it away once the account has it.
    fn show_web_of_game(&mut self) -> Task<Message> {
        if self.page != Page::Game || self.client_window.is_none() {
            return Task::none();
        }
        let Some(page) = self.web_page() else {
            self.web.hide(unix_now());
            return Task::none();
        };
        if !self.web.is_open() {
            return self.open_pane(page, page.url().to_owned());
        }
        if self.web.tab != Some(page) {
            self.web.navigate(page, page.url());
        }
        self.web.show();
        Task::none()
    }

    /// Opens an address in the browser, where the user may go shopping.
    fn open_outside(&mut self, url: String) -> Task<Message> {
        self.shop_outside |=
            news::is_shop_url(&url) || is_checkout(&url);
        open_in_browser(url)
    }

    fn set_presentations(&mut self, presentations: Arc<Presentations>) {
        self.shelf.update(&presentations.games, |product| {
            presentations.products.get(product)?.name.clone()
        });
        self.presentations = Some(presentations);
        // It may be one that only the publisher's catalog has, or be called
        // something else now.
        let selected = self.settings.selected_title.as_deref();
        if let Some(title) = selected.and_then(|id| self.shelf.title(id)) {
            self.title = title;
        }
    }

    /// Fills the favorites bar with the player's games, the first time they
    /// are known. From then on it is the user's.
    fn fill_favorites(&mut self) -> Task<Message> {
        let known = self.settings.favorites.is_none()
            && self.presentations.is_some()
            && self.library().is_some()
            && self.account.as_ref().is_some_and(|account| !account.refreshing)
            && self.installs.values().all(|state| *state != Installed::Checking);
        if !known {
            return Task::none();
        }
        let mine: Vec<String> = self
            .collection(Collection::Mine)
            .into_iter()
            .map(|entry| entry.title.id.to_owned())
            .collect();
        if mine.is_empty() {
            return Task::none();
        }
        self.settings.favorites = Some(mine);
        Task::batch([self.save(), self.load_pictures()])
    }

    fn show_page(&mut self, page: Page) -> Task<Message> {
        let before = std::mem::replace(&mut self.page, page);
        // Also from a page about the account to another web page: a code may
        // have been redeemed, or the BattleTag changed.
        let left_account = matches!(before, Page::Web(WebPage::Account(_))) && before != page;
        let left_shop =
            matches!(before, Page::Web(_)) && !matches!(page, Page::Web(_)) || left_account;
        let account = if left_shop {
            self.after_shop()
        } else if matches!(page, Page::Game | Page::Library) {
            self.look_again()
        } else {
            Task::none()
        };
        match page {
            // See `show_web_of_game`.
            Page::Game if self.web_page().is_some() => {}
            Page::Web(_) => self.web.show(),
            Page::Home if self.web.tab == Some(WebPage::Home) => self.web.show(),
            _ => self.web.hide(unix_now()),
        }
        self.menu = None;
        self.carousel.turn(Turn::Hover(false), 0);
        self.leaving = None;
        self.heroes.leave();
        // A page starts at its top and its left, also when it shows already.
        let mut tasks: Vec<_> = self
            .row_offsets
            .drain()
            .map(|(row, _)| operation::scroll_to(row_id(row), AbsoluteOffset { x: 0.0, y: 0.0 }))
            .collect();
        if std::mem::take(&mut self.news_offset) > 0.0 {
            tasks.push(operation::scroll_to(NEWS_ID, AbsoluteOffset { x: 0.0, y: 0.0 }));
        }
        tasks.extend([account, self.load_content()]);
        Task::batch(tasks)
    }

    fn select_title(&mut self, id: &str) -> Task<Message> {
        let Some(title) = self.shelf.title(id) else {
            return Task::none();
        };
        self.title = title;
        let show = self.show_page(Page::Game);
        self.settings.selected_title = Some(title.id.to_owned());
        let saved = self.save();
        Task::batch([show, saved, self.look_up_new(), self.check_game_pass()])
    }

    /// Asks the login server for the login of the open game, when the account
    /// has it only through Xbox Game Pass: the account site lists no such game
    /// and nothing else says whether the account is a member, but the login
    /// server gives a login only to those who may play. The login is not used.
    fn check_game_pass(&mut self) -> Task<Message> {
        let title = self.title;
        let asked = self.game_pass.contains_key(title.id);
        let may_ask = self.settings.client.online_services && !self.signed_in_elsewhere;
        let unlisted = self.library().is_some() && !self.account_has(title);
        if asked || !may_ask || !self.listed_in_game_pass(title) || !unlisted {
            return Task::none();
        }
        let Some((handoff, _)) = self.handoff(self.product()) else {
            return Task::none();
        };
        self.game_pass.insert(title.id, GamePass::Asking);
        let store = self.store.clone();
        let program = handoff.program();
        Task::perform(
            backend::blocking(move || {
                let answer = match store.game_token(&program) {
                    Ok(Some(_)) => GamePass::Given,
                    Err(error) if error.is_refusal() => GamePass::Refused,
                    Ok(None) => GamePass::NotKnown("a sign-in is needed first".to_owned()),
                    Err(error) => GamePass::NotKnown(error.to_string()),
                };
                Ok(answer)
            }),
            move |answer| {
                let answer = answer.unwrap_or_else(|error| GamePass::NotKnown(error.to_string()));
                Message::GamePassChecked(title.id, answer)
            },
        )
    }

    /// Shows a version of a game: the page it belongs to, with it selected.
    fn show_product(&mut self, product: &str) -> Task<Message> {
        let Some((title, variant)) = self.shelf.title_for_product(product) else {
            return Task::none();
        };
        self.settings
            .variants
            .insert(title.id.to_owned(), variant.product.to_owned());
        self.select_title(title.id)
    }

    fn follow(&mut self, target: Target) -> Task<Message> {
        match target {
            Target::Url(url) if news::is_shop_url(&url) => self.open_shop(url),
            Target::Url(url)
                if content::patch_notes::is_page(&url) && self.no_pane().is_none() =>
            {
                let name = self.shelf.name_of(self.title).to_owned();
                self.open_notes(name, url)
            }
            Target::Url(url) => self.open_outside(url),
            Target::Play { product } => match product {
                Some(product) => self.show_product(&product),
                None => Task::none(),
            },
        }
    }

    /// Shows patch notes in a window of their own, in the place of others.
    fn open_notes(&mut self, name: String, url: String) -> Task<Message> {
        let earlier = self.close_notes().map_or_else(Task::none, close_window);
        let (id, open) =
            self.open_window(own_window(crate::view::NOTES_SIZE, Size::new(420.0, 260.0), true));
        let mut web = Web::default();
        let number = web.restart(WebPage::Home);
        self.notes = Some(Notes {
            window: id,
            number,
            name,
            url: url.clone(),
            web,
            maximized: false,
        });
        // The desktop puts it in the middle of the window that it belongs to.
        if let Some(client) = self.client_window {
            parent::adopt(id, client);
        }
        // The page is the same for everyone, so it gets no session.
        let page = Task::future(async move { web::open(url, None) })
            .then(move |events| Task::run(events, move |event| Message::Notes(id, event)));
        Task::batch([earlier, open.discard(), page])
    }

    /// Forgets the window with patch notes, which is then to be closed.
    fn close_notes(&mut self) -> Option<window::Id> {
        self.notes.take().map(|notes| notes.window)
    }

    /// Opens a page of the publisher's in the browser, signed in as the
    /// account when it can be.
    fn open_signed_in(&mut self, page: String) -> Task<Message> {
        self.menu = None;
        // The token for it is the login server's.
        if !self.signed_in() || !self.settings.client.online_services {
            return self.open_outside(page);
        }
        let account = self.store.clone();
        let asked = page.clone();
        Task::perform(
            backend::blocking(move || Ok(account.signed_in_address(&asked))),
            move |result| {
                // Signed out, offline or refused: the page as it is.
                let address = result.ok().and_then(Result::ok).flatten();
                Message::SignedInAddress(address.unwrap_or(page))
            },
        )
    }

    /// The tour: steps through it, and from a page without the favorites
    /// bar to the home page first, as the official client leaves the shop.
    fn tour_action(&mut self, action: crate::tour::Action) -> Task<Message> {
        self.menu = None;
        self.tour = crate::tour::Tour::after(self.tour, action);
        if action == crate::tour::Action::Start && matches!(self.page, Page::Web(_)) {
            return self.show_page(Page::Home);
        }
        Task::none()
    }

    /// BlizzCon's page on a tab of its own, which shows while it is open, as
    /// the official client opens it in its BlizzCon tab; in the browser where
    /// there is no pane for it.
    fn open_blizzcon(&mut self) -> Task<Message> {
        self.menu = None;
        let url = nydus_url(BLIZZCON, self.settings.region);
        if self.no_pane().is_some() {
            return self.open_outside(url);
        }
        self.open_web(WebPage::Promotion(events::blizzcon()), url)
    }

    /// Where every link into the publisher's shop goes.
    fn open_shop(&mut self, url: String) -> Task<Message> {
        let Some(reason) = self.no_pane() else {
            let page = self
                .events(unix_now())
                .into_iter()
                // A sale's page is the shop's: its tab does not light up.
                .find(|event| !event.sale && url.starts_with(&event.url))
                .map_or(WebPage::Shop, WebPage::Promotion);
            return self.open_web(page, url);
        };
        let open = self.open_outside(url);
        if std::mem::replace(&mut self.told_no_pane, true) {
            return open;
        }
        let text = t!("The shop opens in your browser: {reason}.", reason = reason);
        Task::batch([open, self.notify(Notice::new(Tone::Normal, text))])
    }

    /// Shows a web tab: the page it was left with, or its first one, also
    /// when the tab shows already.
    fn show_web(&mut self, page: WebPage) -> Task<Message> {
        if self.no_pane().is_some() {
            let show = self.show_page(Page::Web(page));
            return Task::batch([show, self.open_outside(self.first_page(page))]);
        }
        let left = self.page != page.page() && self.web.tab == Some(page);
        if left && self.web.is_open() && self.web.failure.is_none() {
            return self.show_page(page.page());
        }
        self.open_web(page, self.first_page(page))
    }

    /// Where a tab begins.
    fn first_page(&self, page: WebPage) -> String {
        let told = if page == WebPage::Home && self.settings.of_age { "#of-age" } else { "" };
        if let WebPage::Account(account) = page {
            return account.url(self.settings.region);
        }
        format!("{}{told}", page.url())
    }

    /// Shows an address on a web tab, in the pane there is or a new one.
    /// There is only one, because of the memory it takes.
    fn open_web(&mut self, page: WebPage, url: String) -> Task<Message> {
        if self.web.is_open() {
            self.web.navigate(page, &url);
            return self.show_page(page.page());
        }
        let open = self.open_pane(page, url);
        Task::batch([self.show_page(page.page()), open])
    }

    /// Keeps the tabs in step with the pane, which can go from the page of
    /// one to that of another, by a link or by an arrow.
    fn follow_pane(&mut self, url: &str) -> Task<Message> {
        let Some(showing) = self.web_page() else {
            return Task::none();
        };
        // An arrow can lead back to the page about a game, which belongs
        // beside that game.
        if let Some((_, rest)) = url.split_once("/embedded/product/")
            && !matches!(showing, WebPage::Game(_))
        {
            let name = rest.split(['/', '?', '#']).next().unwrap_or_default();
            let is = |title: &&'static Title| {
                let shown = self.presentation(self.variant_of(title).product);
                shown.is_some_and(|shown| shown.starter.product.as_deref() == Some(name))
            };
            let title = self.shelf.entries().iter().map(|entry| entry.title).find(is);
            return title.map_or_else(Task::none, |title| self.select_title(title.id));
        }
        let events = self.events(unix_now());
        let promotion = || events.into_iter().find(|event| url.starts_with(&event.url));
        let page = if url.starts_with("https://content-ui.battle.net/") {
            WebPage::Home
        } else if let Some(event) = promotion() {
            WebPage::Promotion(event)
        } else if news::is_shop_url(url) || is_checkout(url) {
            WebPage::Shop
        } else {
            return Task::none();
        };
        // The page about a game stays where that game is.
        if page == showing || url.contains("/embedded/") || url.contains("/api/") {
            return Task::none();
        }
        self.web.tab = Some(page);
        self.show_page(page.page())
    }

    fn signed_in(&self) -> bool {
        !self.flow.signing_out()
            && self.account.as_ref().is_some_and(|account| !account.needs_sign_in)
    }

    fn open_pane(&mut self, page: WebPage, url: String) -> Task<Message> {
        let number = self.web.restart(page);
        // Signed in to the site only while openbnet is.
        let account = self.signed_in().then(|| self.store.clone());
        Task::future(async move { web::open(url, account) })
            .then(move |events| Task::run(events, move |event| Message::Web(number, event)))
    }

    /// Loads what the publisher has for the page showing, as far as it is
    /// due: the catalog, then the home page or the page that the catalog
    /// names for the game, then the pictures on it.
    /// Nothing loads without a client window to show it in.
    fn load_content(&mut self) -> Task<Message> {
        let page = self.content_id().map(str::to_owned);
        if page != self.carousel_page {
            self.carousel.restart();
            self.leaving = None;
            self.carousel_page = page;
        }
        if self.client_window.is_none() {
            return Task::none();
        }
        Task::batch([
            self.load_catalog(),
            self.load_home(),
            self.load_shop_pages(),
            self.load_page(),
            self.load_alert(),
            self.load_rating(),
            self.load_shop_cards(),
            self.show_web_of_game(),
            self.load_pictures(),
        ])
    }

    /// The sale's items, when the home page came before the catalog said
    /// there is a sale. Once a run: the home page brings them from then on.
    fn load_sale(&mut self) -> Task<Message> {
        let lacking = self.home.home.as_ref().is_some_and(|home| home.on_sale.is_empty());
        let Some(sale) = self.sale_section(unix_now()).filter(|_| lacking && !self.sale_asked)
        else {
            return Task::none();
        };
        self.sale_asked = true;
        let content = self.content.clone();
        Task::perform(
            backend::detached(move || Ok(content.sale_offers(sale))),
            |cards: Result<Vec<HomeCard>, String>| Message::SaleLoaded(cards.unwrap_or_default()),
        )
    }

    fn load_home(&mut self) -> Task<Message> {
        let own = self.page == Page::Home && !self.has_web_home();
        if !own || !self.home.fetch.begin(unix_now()) {
            return Task::none();
        }
        let content = self.content.clone();
        let sale = self.sale_section(unix_now());
        let fetch = Task::perform(
            backend::detached(move || backend::fetch_home(&content, sale)),
            Message::HomeLoaded,
        );
        if self.home.home.is_some() {
            return fetch;
        }
        let content = self.content.clone();
        Task::perform(
            backend::detached(move || Ok(backend::cached_home(&content))),
            |cached| Message::HomeCached(cached.ok().flatten()),
        )
        .chain(fetch)
    }

    fn load_whats_new(&mut self) -> Task<Message> {
        if !self.news_fetch.begin(unix_now()) {
            return Task::none();
        }
        let content = self.content.clone();
        let fetch = Task::perform(
            backend::detached(move || backend::fetch_whats_new(&content)),
            Message::WhatsNewLoaded,
        );
        if !self.announcements.is_empty() {
            return fetch;
        }
        let content = self.content.clone();
        Task::perform(
            backend::detached(move || Ok(content.cached_whats_new())),
            |cached| Message::WhatsNewCached(cached.ok().flatten()),
        )
        .chain(fetch)
    }

    /// Takes in what the publisher announces now, and forgets what was noted
    /// about announcements that are gone.
    fn announce(&mut self, cards: Vec<HomeCard>) -> Task<Message> {
        self.announcements = cards;
        let there: BTreeSet<&str> = self.announcements.iter().map(news_id).collect();
        let before = self.settings.seen_news.len() + self.settings.cleared_news.len();
        self.settings.seen_news.retain(|id| there.contains(id.as_str()));
        self.settings.cleared_news.retain(|id| there.contains(id.as_str()));
        let after = self.settings.seen_news.len() + self.settings.cleared_news.len();
        let mut tasks = vec![self.load_pictures()];
        if after != before {
            tasks.push(self.save());
        }
        if self.menu == Some(Menu::WhatsNew) {
            tasks.push(self.see_whats_new());
        }
        Task::batch(tasks)
    }

    /// What is in the panel is on screen.
    fn see_whats_new(&mut self) -> Task<Message> {
        if !self.has_unseen_news() {
            return Task::none();
        }
        let shown: Vec<_> = self.whats_new().map(|card| news_id(card).to_owned()).collect();
        self.settings.seen_news.extend(shown);
        self.save()
    }

    /// Uses the region that the account plays in. Nobody has to choose it:
    /// games rarely differ by it, and the library knows.
    fn follow_region(&mut self) -> Task<Message> {
        let region = self.library().and_then(model::home_region);
        region.map_or_else(Task::none, |region| self.use_region(region))
    }

    fn use_region(&mut self, region: Region) -> Task<Message> {
        if self.settings.region == region {
            return Task::none();
        }
        self.settings.region = region;
        let saved = self.save();
        // The catalog and the live versions can differ by region.
        self.catalog = Fetch::default();
        Task::batch([saved, self.check_updates(), self.load_content()])
    }

    fn load_catalog(&mut self) -> Task<Message> {
        if !self.catalog.begin(unix_now()) {
            return Task::none();
        }
        let region = self.settings.region;
        let content = self.content.clone();
        let fetch = Task::perform(
            backend::detached(move || backend::fetch_presentations(&content, region)),
            move |result| Message::CatalogLoaded {
                region,
                result: result.map(Arc::new),
            },
        );
        if self.presentations.is_some() {
            return fetch;
        }
        let content = self.content.clone();
        Task::perform(
            backend::detached(move || Ok(backend::cached_presentations(&content))),
            |cached| Message::CatalogCached(cached.ok().flatten().map(Arc::new)),
        )
        .chain(fetch)
    }

    /// The pages of the games with a CD key, which their icons and covers
    /// come from as well: first those kept, then the shop's.
    fn load_shop_pages(&mut self) -> Task<Message> {
        let (now, region) = (unix_now(), self.settings.region);
        let mut tasks = Vec::new();
        for classic in &classic::ALL {
            let page = self.pages.entry(classic.page.to_owned()).or_default();
            if !page.fetch.begin(now) {
                continue;
            }
            let product = classic.product;
            let slug = classic.page.trim_start_matches("shop:");
            let content = self.content.clone();
            let fetch = Task::perform(
                backend::detached(move || {
                    content.shop_product(slug, region).map_err(|error| error.to_string())
                }),
                move |result| Message::ShopProductLoaded { product, result, cached: false },
            );
            if self.shop_presentations.contains_key(product) {
                tasks.push(fetch);
                continue;
            }
            let content = self.content.clone();
            let cached = Task::perform(
                backend::detached(move || {
                    content.cached_shop_product(slug, region).ok_or_else(String::new)
                }),
                move |result| Message::ShopProductLoaded { product, result, cached: true },
            );
            tasks.push(cached.chain(fetch));
        }
        Task::batch(tasks)
    }

    fn shop_product_loaded(
        &mut self,
        product: &'static str,
        result: Result<content::Product, String>,
        cached: bool,
    ) -> Task<Message> {
        let Some(classic) = classic::find(product) else { return Task::none() };
        let page = self.pages.entry(classic.page.to_owned()).or_default();
        let found = match result {
            Ok(found) => found,
            Err(error) => {
                if !cached {
                    eprintln!("openbnet: could not load the shop's page of {product}: {error}");
                    page.fetched(None, unix_now());
                }
                return Task::none();
            }
        };
        if cached {
            page.cached(Some(found.page));
        } else {
            page.fetched(Some(found.page), unix_now());
        }
        let shop = Link {
            id: "shop".to_owned(),
            label: t!("Shop").to_owned(),
            url: found.url,
            icon: None,
            external: false,
            offer: false,
            code: None,
        };
        let presentation = Presentation {
            icon: found.icon,
            background: found.art,
            logo: Some(ImageRef::Web { url: classic.logo.to_owned() }),
            content_id: Some(classic.page.to_owned()),
            links: vec![shop],
            ..Presentation::default()
        };
        if !cached || !self.shop_presentations.contains_key(product) {
            self.shop_presentations.insert(product, presentation);
        }
        self.load_pictures()
    }

    fn load_page(&mut self) -> Task<Message> {
        if self.page != Page::Game {
            return Task::none();
        }
        // Those of the games with a CD key come with [`Self::load_shop_pages`].
        let Some(id) = self.content_id().filter(|id| !id.starts_with("shop:")).map(str::to_owned)
        else {
            return Task::none();
        };
        let page = self.pages.entry(id.clone()).or_default();
        if !page.fetch.begin(unix_now()) {
            return Task::none();
        }
        let known = page.page.is_some();
        let (content, lookup, content_id) = (self.content.clone(), id.clone(), id.clone());
        let fetch = Task::perform(
            backend::detached(move || content.page(&lookup).map_err(|error| error.to_string())),
            move |result| Message::PageLoaded {
                content_id: content_id.clone(),
                result,
            },
        );
        if known {
            return fetch;
        }
        let (content, lookup) = (self.content.clone(), id.clone());
        Task::perform(
            backend::detached(move || Ok(content.cached_page(&lookup))),
            move |page| Message::PageCached {
                content_id: id.clone(),
                page: page.ok().flatten(),
            },
        )
        .chain(fetch)
    }

    /// Asks whether something is wrong with the game on screen.
    fn load_alert(&mut self) -> Task<Message> {
        if self.page != Page::Game || self.client_window.is_none() {
            return Task::none();
        }
        let shown = self.shown();
        let Some(address) = shown.and_then(|shown| shown.alert.clone()) else {
            return Task::none();
        };
        let alert = self.alerts.entry(address.clone()).or_default();
        if !alert.fetch.begin_after(news::KEEP_ALERT, unix_now()) {
            return Task::none();
        }
        let (content, lookup) = (self.content.clone(), address.clone());
        Task::perform(
            backend::detached(move || content.alert(&lookup).map_err(|error| error.to_string())),
            move |result| Message::AlertLoaded { address: address.clone(), result },
        )
    }

    /// Asks for the age rating of the game on screen, shown to those who do
    /// not have it.
    fn load_rating(&mut self) -> Task<Message> {
        if self.page != Page::Game || self.client_window.is_none() {
            return Task::none();
        }
        let url = self.starter().and_then(|starter| starter.url.clone());
        let Some(url) = url.filter(|url| news::is_shop_url(url)) else {
            return Task::none();
        };
        let state = self.ratings.entry(url.clone()).or_default();
        if !state.fetch.begin_after(news::KEEP_RATING, unix_now()) {
            return Task::none();
        }
        let page = url.clone();
        let rating = move || openbnet_account::rating(&page).map_err(|error| error.to_string());
        Task::perform(backend::detached(rating), move |result| Message::RatingLoaded {
            url: url.clone(),
            result,
        })
    }

    /// The age rating of the game on screen, for those who do not have it.
    pub fn rating(&self) -> Option<&Rating> {
        self.ratings.get(self.starter()?.url.as_ref()?)?.rating.as_ref()
    }

    /// What the publisher says is wrong with the game on screen.
    pub fn alert(&self) -> Option<&str> {
        let address = self.shown()?.alert.as_ref()?;
        self.alerts.get(address)?.text.as_deref()
    }

    /// Asks the shop about the offers on the game's page and above it, once
    /// for every time that the page is loaded.
    fn load_shop_cards(&mut self) -> Task<Message> {
        if self.page != Page::Game || self.client_window.is_none() || !self.signed_in() {
            return Task::none();
        }
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let offered = shown.links.iter().filter(|link| link.offer);
        let own = match self.has_game(self.title) {
            Some(true) if !self.shop_says_owned(self.title) => None,
            _ => shown.starter.product.as_deref(),
        };
        let products: BTreeSet<String> = offered
            .filter_map(|link| news::shop_product(&link.url))
            .chain(own)
            .filter(|name| !self.mine.products.contains(*name))
            .map(str::to_owned)
            .collect();
        let id = self.content_id().map(str::to_owned);
        let page = id.as_ref().and_then(|id| self.pages.get(id)?.page.as_ref());
        let news = id.filter(|id| page.is_some() && !self.mine.pages.contains(id));
        let cards = page.filter(|_| news.is_some()).map_or(&[][..], offers);
        let ids = cards.iter().map(|offer| offer.card.id.clone());
        let mut ids: Vec<_> = ids.filter(|id| !id.is_empty()).collect();
        let editions = if news.is_some() { &shown.editions[..] } else { &[] };
        for (_, cards) in EXPANSIONS.iter().filter(|(id, _)| editions.iter().any(|e| e.id == *id)) {
            ids.extend(cards.iter().map(|card| (*card).to_owned()));
        }
        if !ids.is_empty() || !products.is_empty() {
            self.mine.pages.extend(news);
        }
        self.ask_shop(ids, products.into_iter().collect())
    }

    /// Notes which expansions the account has; whether that is news.
    fn learn_expansions(&mut self, cards: &HashMap<String, ShopCard>) -> bool {
        let known = self.settings.expansions.clone();
        for (id, offers) in EXPANSIONS {
            let mut answers = offers.iter().filter_map(|offer| cards.get(*offer)).peekable();
            if answers.peek().is_none() {
                continue;
            }
            if answers.any(|card| card.owned) {
                self.settings.expansions.insert((*id).to_owned());
            } else {
                self.settings.expansions.remove(*id);
            }
        }
        self.settings.expansions != known
    }

    fn load_more_news(&mut self) -> Task<Message> {
        let Some(id) = self.content_id().map(str::to_owned) else {
            return Task::none();
        };
        let Some(asked) = self.pages.get_mut(&id).and_then(PageState::begin_more) else {
            return Task::none();
        };
        let (content, lookup) = (self.content.clone(), id.clone());
        Task::perform(
            backend::detached(move || {
                content.more_news(&lookup, asked).map_err(|error| error.to_string())
            }),
            move |result| Message::MoreNewsLoaded {
                content_id: id.clone(),
                asked,
                result,
            },
        )
    }

    fn load_pictures(&mut self) -> Task<Message> {
        if self.client_window.is_none() {
            return Task::none();
        }
        let start = self.gallery.request(&self.pictures(), unix_now());
        Task::batch(start.into_iter().map(|key| {
            let (content, lookup) = (self.content.clone(), key.clone());
            Task::perform(
                backend::detached(move || backend::picture(&content, &lookup)),
                move |result| Message::PictureLoaded {
                    key: key.clone(),
                    result,
                },
            )
        }))
    }

    /// Reads the remembered installations again: their versions change
    /// without openbnet, and drives come and go.
    fn read_installs(&self) -> Task<Message> {
        let remembered: Vec<_> = self
            .settings
            .installs
            .iter()
            .map(|(product, root)| (product.clone(), root.clone()))
            .collect();
        if remembered.is_empty() {
            return Task::none();
        }
        Task::perform(
            backend::detached(move || Ok(backend::revalidate(remembered))),
            |result| Message::InstallsChecked(result.unwrap_or_default()),
        )
    }

    /// Looks up the live versions of all installed games.
    fn check_updates(&mut self) -> Task<Message> {
        self.last_check = Some(unix_now());
        self.queue_lookups(|_| true);
        self.look_up_versions();
        self.start_lookups()
    }

    /// Looks up the live versions not known yet.
    fn look_up_new(&mut self) -> Task<Message> {
        if self.last_check.is_none() {
            self.last_check = Some(unix_now());
        }
        self.queue_lookups(|known| known.is_none());
        self.look_up_versions();
        // One that failed has another chance when its game shows.
        let product = self.product();
        if self.is_present(product) && !matches!(self.live_version(product), Some(Live::Ready(_))) {
            self.add_lookup(product.to_owned(), true);
        }
        self.start_lookups()
    }

    /// Queues the versions in the menu of the shown game, to leave out those
    /// the region does not have.
    fn look_up_versions(&mut self) {
        let shown = self.title;
        if self.page != Page::Game || shown.variants.len() < 2 {
            return;
        }
        for variant in shown.variants {
            if self.live_version(variant.product).is_none() {
                self.add_lookup(variant.product.to_owned(), false);
            }
        }
    }

    /// Queues the installed products for which `wanted` holds, given what is
    /// known about their live version.
    fn queue_lookups(&mut self, wanted: impl Fn(Option<&Live>) -> bool) {
        let mut products: Vec<String> = self
            .installs
            .keys()
            .filter(|product| self.is_present(product) && wanted(self.live_version(product)))
            .cloned()
            .collect();
        products.sort();
        let shown = self.product();
        for product in products {
            let urgent = product == shown;
            self.add_lookup(product, urgent);
        }
    }

    /// The version service does not know the classic games.
    fn add_lookup(&mut self, product: String, urgent: bool) {
        if classic::find(&product).is_none() {
            self.lookups.add((product, self.settings.region), urgent);
        }
    }

    fn start_lookups(&mut self) -> Task<Message> {
        Task::batch(self.lookups.start().into_iter().map(|(product, region)| {
            self.live
                .entry((product.clone(), region))
                .or_insert(Live::Loading);
            let (transport, lookup) = (self.transport.clone(), product.clone());
            Task::perform(
                backend::detached(move || backend::live_version(&transport, &lookup, region)),
                move |result| Message::LiveLoaded {
                    product: product.clone(),
                    region,
                    result,
                },
            )
        }))
    }

    fn locate(&mut self, wanted: &'static str) -> Task<Message> {
        self.menu = None;
        let queued = self.downloads.get(wanted).is_some() || self.is_running(wanted);
        if self.locating || queued || !self.is_out(wanted) {
            return Task::none();
        }
        let Some((title, _)) = self.shelf.title_for_product(wanted) else {
            return Task::none();
        };
        self.locating = true;
        let product = wanted.to_owned();
        let lookup = product.clone();
        let dialog_title = t!("Locate {game}", game = self.shelf.product_name(&product));
        Task::perform(
            async move {
                let folder = rfd::AsyncFileDialog::new()
                    .set_title(dialog_title)
                    .pick_folder()
                    .await?;
                let dir = folder.path().to_path_buf();
                Some(backend::blocking(move || backend::locate(&dir, title, &lookup)).await)
            },
            move |result| Message::Located {
                product: product.clone(),
                result,
            },
        )
    }

    fn located(
        &mut self,
        product: &str,
        result: Option<Result<Located, String>>,
    ) -> Task<Message> {
        let Some(result) = result else {
            return Task::none();
        };
        match result {
            Ok(Located::Found {
                root,
                versions,
                show,
            }) => {
                let text = model::found_message(&root, &versions, |product| {
                    self.shelf.product_name(product)
                });
                for found in versions {
                    let known = self.installs.get(found.product);
                    if !model::adopts(found.product == show, known) {
                        continue;
                    }
                    let product = found.product.to_owned();
                    self.settings.installs.insert(product.clone(), root.clone());
                    self.settings.left_out.remove(&product);
                    let state = Installed::Present {
                        root: root.clone(),
                        version: found.version,
                        unfinished: None,
                    };
                    self.installs.insert(product, state);
                }
                let found = self.notify(about(&self.shelf, show, Tone::Good, text));
                let saved = self.save();
                // Unless the user has gone elsewhere in the meantime.
                let next = if show != product && self.product() == product {
                    self.show_product(show)
                } else {
                    self.look_up_new()
                };
                // Which tells what is unfinished there, too.
                let read = self.read_installs();
                Task::batch([found, saved, next, read, self.fill_favorites()])
            }
            Ok(other) => {
                let name = |product: &str| self.shelf.product_name(product);
                match model::locate_message(&other, product, name) {
                    Some(text) => {
                        self.notify(about(&self.shelf, product, Tone::Warning, text))
                    }
                    None => Task::none(),
                }
            }
            Err(error) => {
                let text = t!("Could not read that folder: {error}", error = error);
                self.notify(about(&self.shelf, product, Tone::Error, text))
            }
        }
    }

    fn queue_update(&mut self, product: &'static str) {
        if let Some(Installed::Present { root, .. }) = self.installs.get(product) {
            // What is installed keeps its language.
            let locale = installer::DEFAULT_LOCALE.to_owned();
            self.downloads.add(Saved::new(product, root.clone(), locale, Kind::Update));
        }
    }

    fn save_downloads(&mut self) -> Task<Message> {
        self.settings.downloads = self.downloads.saved();
        self.save()
    }

    /// What downloads by itself once the client is there. With automatic
    /// updates on, what waits in the queue goes on, as if the user pressed
    /// "Start All".
    fn begin_downloads(&mut self) -> Task<Message> {
        self.downloads.wake();
        let waiting = !self.downloads.entries().is_empty();
        let all = if waiting && self.settings.downloading.updates != settings::AutoUpdates::Never {
            self.start_all_downloads()
        } else {
            Task::none()
        };
        Task::batch([all, self.scan(false), self.auto_update(), self.play_asked()])
    }

    /// "Start All": every download in the queue, and every update.
    fn start_all_downloads(&mut self) -> Task<Message> {
        self.downloads.start_all();
        for product in self.updates() {
            self.queue_update(product);
        }
        self.load_in_game();
        self.turn_downloads(true)
    }

    /// Looks at the queue, and starts what is next. `changed`: the user
    /// changed something about it.
    fn turn_downloads(&mut self, changed: bool) -> Task<Message> {
        let used = self.folders_in_use();
        let is_free = |folder: &std::path::Path| used.iter().all(|used| used != folder);
        self.hold_downloads();
        let (holds, is_time) = (self.holds_for_game(), self.is_time());
        let may_run = |entry: &crate::downloads::Entry| {
            !holds && (is_time || !entry.is_auto()) && is_free(entry.root())
        };
        let ended = self.downloads.turn(self.settings.region, &self.transport, may_run);
        let mut tasks = vec![self.play_after_download()];
        if changed || !ended.is_empty() {
            tasks.push(self.save_downloads());
        }
        for end in ended {
            tasks.push(match end {
                Ended::Done(saved) if classic::find(&saved.product).is_some() => {
                    self.installer_ready(saved)
                }
                Ended::Done(saved) if saved.ahead.is_some() => self.loaded_ahead(saved),
                Ended::Done(saved) => {
                    let place = vec![(saved.product.clone(), saved.root.clone())];
                    Task::perform(
                        backend::detached(move || Ok(backend::revalidate(place))),
                        move |found| {
                            let found = found.ok().and_then(|found| found.into_iter().next());
                            let root = saved.root.clone();
                            let installed =
                                found.map_or(Installed::Missing { root }, |(_, state)| state);
                            Message::Downloaded(saved.clone(), installed)
                        },
                    )
                }
                Ended::Failed { product, error } => {
                    self.notify(about(&self.shelf, &product, Tone::Error, error))
                }
            });
        }
        Task::batch(tasks)
    }

    fn downloaded(&mut self, saved: Saved, installed: Installed) -> Task<Message> {
        let Installed::Present { version, .. } = &installed else {
            let text = t!("The game was not found at {folder}.", folder = saved.root.display());
            return self.notify(about(&self.shelf, &saved.product, Tone::Error, text));
        };
        let text = match saved.kind {
            Kind::Install => t!("Installed and ready to play.").to_owned(),
            Kind::Update if saved.packs.is_some() => t!("Its installation was changed.").to_owned(),
            Kind::Update if saved.languages.is_some() => t!("Its language was changed.").to_owned(),
            Kind::Update => t!("Updated to version {version}.", version = version),
        };
        // What was there of the next build went with the old one.
        self.settings.downloaded_ahead.remove(&saved.product);
        if saved.kind == Kind::Install {
            self.make_icons(&saved.product);
        }
        self.adopt(&saved.product, saved.root, installed, text)
    }

    /// Takes in a game that has just been installed or updated.
    fn adopt(
        &mut self,
        product: &str,
        root: PathBuf,
        installed: Installed,
        text: String,
    ) -> Task<Message> {
        self.settings.installs.insert(product.to_owned(), root);
        self.settings.left_out.remove(product);
        self.installs.insert(product.to_owned(), installed);
        self.game_languages.remove(product);
        let told = if text.is_empty() {
            Task::none()
        } else {
            self.notify(about(&self.shelf, product, Tone::Good, text))
        };
        Task::batch([
            told,
            self.save(),
            self.fill_favorites(),
            self.look_up_new(),
            self.look_up_languages(),
        ])
    }

    /// A game with a CD key was downloaded.
    fn installer_ready(&mut self, saved: Saved) -> Task<Message> {
        let Some(classic) = classic::find(&saved.product) else {
            return Task::none();
        };
        let expansion = classic::expansion_of(classic.product).is_some_and(|expansion| {
            saved.packs.as_ref().is_some_and(|packs| packs.get(expansion.product) == Some(&true))
        });
        let installer = |expansion| crate::settings::Installer {
            root: saved.root.clone(),
            locale: saved.locale.clone(),
            expansion,
        };
        let follows = classic::expansion_of(classic.product).filter(|_| expansion);
        if let Some(follows) = follows {
            self.settings.installers.insert(follows.product.to_owned(), installer(false));
        }
        // Only the expansion was downloaded, for a game that is there.
        let is_there = self.is_present(classic.product);
        let first = follows.filter(|_| is_there).unwrap_or(classic);
        self.settings.installers.insert(saved.product.clone(), installer(expansion && !is_there));
        Task::batch([self.save(), self.find_key(first)])
    }

    /// The expansion of the installed game `product` that the account has a
    /// CD key for, if it is not installed or on its way.
    fn expansion_offer(&self, product: &str) -> Option<&'static Classic> {
        let expansion = classic::expansion_of(product)?;
        let is_new = !self.is_present(expansion.product)
            && self.downloads.get(product).is_none()
            && self.downloads.get(expansion.product).is_none()
            && !self.is_running(expansion.product);
        (self.is_present(product) && is_new && self.has_classic(expansion.product) == Some(true))
            .then_some(expansion)
    }

    /// Downloads the expansion of the installed game `product` into its
    /// folder, as a download of the game, after which it is installed.
    fn install_expansion(&mut self, product: &str) -> Task<Message> {
        let Some(expansion) = self.expansion_offer(product) else {
            return Task::none();
        };
        // Downloaded already.
        if self.installer_of(expansion.product).is_some() {
            return self.find_key(expansion);
        }
        let Some(Installed::Present { root, .. }) = self.installs.get(product) else {
            return Task::none();
        };
        let locale = self.settings.installers.get(product).map(|it| it.locale.clone());
        let locale = locale.unwrap_or_else(|| installer::DEFAULT_LOCALE.to_owned());
        let packs = [(expansion.product.to_owned(), true)].into();
        let saved = Saved { packs: Some(packs), ..Saved::new(product, root.clone(), locale, Kind::Install) };
        self.downloads.add(saved);
        self.turn_downloads(true)
    }

    /// Whether the games in the folder let one be unpacked there.
    fn can_set_up(&self, product: &str) -> bool {
        !self.is_running(product)
            && self.other_classic(product).is_none()
            && self.lacks_for(product).is_none()
    }

    /// Installs the downloaded game with the account's CD key.
    fn find_key(&mut self, classic: &'static Classic) -> Task<Message> {
        let product = classic.product;
        if !self.can_set_up(product) {
            return Task::none();
        }
        self.launching.insert(product.to_owned(), Launching::Installing);
        let store = self.store.clone();
        Task::perform(
            backend::blocking(move || Ok(backend::account_key(&store, classic))),
            move |key| Message::KeyFound { product, key: key.ok().flatten() },
        )
    }

    fn key_found(&mut self, product: &'static str, key: Option<CdKey>) -> Task<Message> {
        // It is not running, only being installed.
        self.launching.remove(product);
        if let Some(key) = key {
            return self.set_up(product, key);
        }
        let text = t!("Downloaded. Enter your CD key to install the game.").to_owned();
        Task::batch([
            self.notify(about(&self.shelf, product, Tone::Good, text)),
            self.ask_for_key(product),
        ])
    }

    fn ask_for_key(&mut self, product: &'static str) -> Task<Message> {
        self.key_dialog =
            Some(installer::KeyDialog { product, typed: String::new(), wrong: false });
        iced::widget::operation::focus(crate::view::DIALOG_FIELD)
    }

    /// Unpacks the game, with the key that the user typed.
    fn use_key(&mut self) -> Task<Message> {
        let Some(dialog) = &mut self.key_dialog else {
            return Task::none();
        };
        let Some(key) = classic::cd_key(&dialog.typed) else {
            dialog.wrong = true;
            return Task::none();
        };
        let product = dialog.product;
        self.key_dialog = None;
        self.set_up(product, key)
    }

    fn set_up(&mut self, product: &'static str, key: CdKey) -> Task<Message> {
        let root = self.installer_of(product).map(|it| it.root.clone());
        let Some((root, classic)) =
            root.zip(classic::find(product)).filter(|_| self.can_set_up(product))
        else {
            return Task::none();
        };
        self.launching.insert(product.to_owned(), Launching::Installing);
        Task::perform(
            backend::detached(move || backend::set_up(classic, root, &key)),
            move |result| Message::SetUp { product, result },
        )
    }

    fn set_up_ended(
        &mut self,
        product: &'static str,
        result: Result<Installed, String>,
    ) -> Task<Message> {
        self.launching.remove(product);
        let error = match result {
            Ok(installed) => {
                if let Installed::Present { root, .. } = &installed {
                    let (root, text) = (root.clone(), t!("Installed and ready to play.").to_owned());
                    self.make_icons(product);
                    let wanted = self.settings.installers.get_mut(product).map(|it| {
                        std::mem::take(&mut it.expansion)
                    });
                    let follows = classic::expansion_of(product).filter(|expansion| {
                        wanted == Some(true) && self.installer_of(expansion.product).is_some()
                    });
                    let adopted = self.adopt(product, root, installed, String::new());
                    // Its expansion is installed next, and then it is ready.
                    let next = follows.map_or_else(Task::none, |follows| self.find_key(follows));
                    if follows.is_some_and(|it| self.launching.contains_key(it.product)) {
                        return Task::batch([adopted, next]);
                    }
                    // The game that an expansion is a part of is what was installed.
                    let game = classic::find(product).and_then(|classic| classic.needs);
                    let told = self.notify(about(&self.shelf, game.unwrap_or(product), Tone::Good, text));
                    return Task::batch([adopted, next, told]);
                }
                t!("the files are not as expected").to_owned()
            }
            Err(error) => error,
        };
        let name = self.shelf.product_name(product);
        let text = t!("Could not install {name}: {error}", name = name, error = error);
        self.notify(Notice::about(product, name, Tone::Error, text))
    }

    /// What the official client has begun for `product` and not ended.
    fn unfinished(&self, product: &str) -> Option<Unfinished> {
        match self.installs.get(product) {
            Some(Installed::Present { unfinished, .. }) => *unfinished,
            _ => None,
        }
    }

    /// How far a game is that is being downloaded. What openbnet began can be
    /// played at the end only.
    pub fn readiness(&self, entry: &crate::downloads::Entry) -> Readiness {
        self.unfinished(entry.product())
            .map_or(Readiness::Setup, |found| found.readiness(entry.progress.downloaded))
    }

    /// Shows what the official client has not finished as paused downloads,
    /// with which openbnet can go on.
    fn find_unfinished(&mut self) {
        for (product, installed) in &self.installs {
            if let Installed::Present { root, unfinished, .. } = installed {
                let locale = installer::DEFAULT_LOCALE.to_owned();
                let saved = Saved::new(product, root.clone(), locale, Kind::Update);
                self.downloads.found(saved, *unfinished);
            }
        }
    }

    /// Takes updates out of the queue that the official client has done.
    fn forget_updates(&mut self) -> Task<Message> {
        let done = |product: &str| {
            self.is_present(product)
                && matches!(self.live_version(product), Some(Live::Ready(_)))
                && !self.has_update(product)
                && self.unfinished(product).is_none()
        };
        let done: Vec<String> = self
            .downloads
            .entries()
            .iter()
            .map(|entry| entry.product().to_owned())
            .filter(|product| done(product))
            .collect();
        let finished = self.downloads.entries().iter().filter(|entry| {
            entry.kind() == Kind::Update && done.iter().any(|it| it == entry.product())
        });
        let mut folders: Vec<_> = finished
            .map(|entry| (entry.product().to_owned(), entry.root().to_owned()))
            .collect();
        if self.downloads.forget(|product| done.iter().any(|it| it == product)) {
            folders.retain(|(product, _)| self.downloads.get(product).is_none());
            let tidy = move || folders.iter().for_each(|(_, root)| openbnet_install::tidy(root));
            std::thread::spawn(tidy);
            self.save_downloads()
        } else {
            Task::none()
        }
    }

    fn cancel_download(&mut self, product: &str) -> Task<Message> {
        self.menu = None;
        let Some(saved) = self.downloads.cancel(product) else {
            return Task::none();
        };
        if saved.kind == Kind::Update {
            self.skip_update(&saved);
        }
        let told = if saved.kind == Kind::Install {
            // The expansion's is in the game's folder, which has to stay.
            let folder = match classic::find(product) {
                Some(_) => saved.root.join(classic::DOWNLOAD),
                None => saved.root.clone(),
            };
            let text = t!("What was downloaded so far is still in {folder}. Delete that folder if you do not \
                 need it.", folder = folder.display());
            self.notify(about(&self.shelf, product, Tone::Normal, text))
        } else {
            Task::none()
        };
        Task::batch([told, self.turn_downloads(true)])
    }

    fn open_install(&mut self, product: &'static str) -> Task<Message> {
        if self.primary(product).press != Some(Press::Install) {
            return Task::none();
        }
        self.menu = None;
        if let Some(classic) = classic::find(product).filter(|_| self.installer_of(product).is_some())
        {
            self.install = None;
            return self.find_key(classic);
        }
        self.install = Some(Dialog::new(product));
        let (transport, region) = (self.transport.clone(), self.settings.region);
        Task::perform(
            backend::detached(move || backend::install_facts(&transport, product, region)),
            move |result| Message::InstallFacts { product, result },
        )
    }

    fn facts_found(
        &mut self,
        product: &'static str,
        result: Result<Facts, String>,
    ) -> Task<Message> {
        if self.install.as_ref().is_none_or(|dialog| dialog.product != product) {
            return Task::none();
        }
        let common = result
            .as_ref()
            .is_ok_and(|facts| facts.shared)
            .then(|| self.shared_folder(product))
            .flatten();
        let language = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG"));
        // An expansion goes into the language of its game.
        let game = classic::find(product).and_then(|classic| classic.needs);
        let game = game.and_then(|game| self.settings.installers.get(game));
        let wishes = [
            game.map(|installer| installer.locale.clone()).unwrap_or_default(),
            self.settings.locale.clone().unwrap_or_default(),
            language.unwrap_or_default(),
        ];
        let packs = result.as_ref().map(|facts| facts.packs.clone()).unwrap_or_default();
        if let Some(dialog) = &mut self.install {
            if let Ok(facts) = &result {
                let wishes = wishes.iter().map(String::as_str);
                dialog.locale = installer::choose_locale(&facts.locales, wishes);
            }
            dialog.answered(result);
            dialog.fixed = common.is_some();
        }
        let folder = common.unwrap_or_else(|| self.default_folder(product));
        if let Some(dialog) = &mut self.install {
            dialog.folder = folder;
        }
        let sizes = self.look_up_sizes(product, None, packs);
        let measure = self.measure_game(product);
        Task::batch([self.look_at_place(), sizes, measure, self.licensed_packs()])
    }

    /// Counts what the files of a game to be installed take, which takes
    /// some seconds: some publishers ask for far less room than that.
    fn measure_game(&mut self, product: &'static str) -> Task<Message> {
        let dialog = self.install.as_mut().filter(|dialog| dialog.facts().is_some());
        let Some(dialog) = dialog.filter(|_| classic::find(product).is_none()) else {
            return Task::none();
        };
        let (transport, region) = (self.transport.clone(), self.settings.region);
        let locale = dialog.locale.clone();
        dialog.counting = true;
        Task::perform(
            backend::detached(move || {
                openbnet_install::game_size(product, region, &locale, &transport)
                    .map_err(|error| error.to_string())
            }),
            move |size| {
                if let Err(error) = &size {
                    eprintln!("openbnet: could not count the files of {product}: {error}");
                }
                Message::GameSize(product, size.ok())
            },
        )
    }

    /// Asks how large the optional parts of a game are. That takes some
    /// seconds.
    fn look_up_sizes(
        &self,
        product: &'static str,
        root: Option<PathBuf>,
        packs: Vec<Pack>,
    ) -> Task<Message> {
        if packs.is_empty() {
            return Task::none();
        }
        if classic::find(product).is_some() {
            let space = |pack: &Pack| installer::expansion_in(pack).map_or(0, |it| it.space);
            let sizes = Some(packs.iter().map(space).collect());
            return Task::done(Message::PackSizes { product, sizes });
        }
        let (transport, region) = (self.transport.clone(), self.settings.region);
        Task::perform(
            backend::detached(move || {
                let root = root.as_deref();
                openbnet_install::pack_sizes(root, product, &packs, region, &transport)
                    .map_err(|error| error.to_string())
            }),
            move |sizes| Message::PackSizes { product, sizes: sizes.ok() },
        )
    }

    fn packs_shown(&mut self) -> Option<&mut installer::Packs> {
        let modify = self.modify.as_mut().map(|dialog| &mut dialog.packs);
        modify.or_else(|| self.install.as_mut().map(|dialog| &mut dialog.packs))
    }

    /// Whether an installed game has something to choose, whether or not it
    /// can be changed now.
    pub fn is_modifiable(&self, product: &str) -> bool {
        if classic::find(product).is_some() {
            return self.expansion_offer(product).is_some();
        }
        let known = self.game_languages.get(product).filter(|_| self.is_present(product));
        known.is_some_and(|it| !it.packs.is_empty() || it.installed.is_some() && it.offered.len() > 1)
    }

    pub fn may_modify(&self, product: &str) -> bool {
        self.is_modifiable(product)
            && !self.is_running(product)
            && self.downloads.get(product).is_none()
    }

    fn open_modify(&mut self, product: &'static str) -> Task<Message> {
        self.menu = None;
        // A game with a CD key has its expansion to add, and nothing else.
        if let Some(expansion) = self.expansion_offer(product).filter(|_| self.may_modify(product))
        {
            let pack = installer::expansion_pack(expansion);
            let choice = installer::Choice { pack, had: false, wanted: false, owned: false };
            self.modify = Some(installer::ModifyDialog {
                product,
                had: None,
                languages: None,
                offered: Vec::new(),
                packs: installer::Packs {
                    choices: vec![choice],
                    sizes: Some(vec![expansion.space]),
                    sizes_failed: false,
                },
                shared: false,
            });
            return self.licensed_packs();
        }
        let Some(Installed::Present { root, .. }) = self.installs.get(product) else {
            return Task::none();
        };
        let Some(known) = self.game_languages.get(product).filter(|_| self.may_modify(product))
        else {
            return Task::none();
        };
        let choice = |(pack, had): &(Pack, bool)| installer::Choice {
            pack: pack.clone(),
            had: *had,
            wanted: *had,
            owned: false,
        };
        let packs = known.packs.iter().map(|(pack, _)| pack.clone()).collect();
        let dialog = installer::ModifyDialog {
            product,
            had: known.installed.clone(),
            languages: known.installed.clone(),
            offered: known.offered.clone(),
            packs: installer::Packs {
                choices: known.packs.iter().map(choice).collect(),
                ..Default::default()
            },
            shared: known.shared,
        };
        let sizes = self.look_up_sizes(product, Some(root.clone()), packs);
        self.modify = Some(dialog);
        Task::batch([sizes, self.licensed_packs()])
    }

    /// Ticks the packs for those with a license, such as a DLC, that the
    /// account has, and asks the shop about the game's products to learn
    /// which. A pack counts as had when an edition that the account has bears
    /// its very name.
    fn licensed_packs(&mut self) -> Task<Message> {
        let owned = self.mine.cards.values().flat_map(|card| &card.owned_editions);
        let names: Vec<&str> = owned.map(String::as_str).collect();
        // An expansion with a CD key is the account's if the key is.
        let keys: Vec<&str> = classic::ALL
            .iter()
            .filter(|it| it.needs.is_some() && self.has_classic(it.product) == Some(true))
            .map(|it| it.product)
            .collect();
        let has = |pack: &Pack| match installer::expansion_in(pack) {
            Some(expansion) => keys.contains(&expansion.product),
            None => pack.titles.values().any(|title| names.contains(&title.as_str())),
        };
        // Offered only to those who have it.
        let mine = |choice: &installer::Choice| {
            installer::expansion_in(&choice.pack).is_none_or(|it| keys.contains(&it.product))
        };
        let mut product = None;
        if let Some(dialog) = &mut self.modify {
            dialog.packs.retain(mine);
            dialog.packs.owned(has);
            product = Some(dialog.product).filter(|_| dialog.packs.has_licensed());
        } else if let Some(dialog) = &mut self.install {
            dialog.packs.retain(mine);
            dialog.packs.owned(has);
            product = Some(dialog.product).filter(|_| dialog.packs.has_licensed());
        }
        let product = product.filter(|product| classic::find(product).is_none());
        let Some(product) = product.filter(|_| self.signed_in()) else {
            return Task::none();
        };
        let Some((title, _)) = self.shelf.title_for_product(product) else {
            return Task::none();
        };
        let asked =
            |name: &&str| self.mine.products.contains(*name) || self.mine.cards.contains_key(*name);
        let names = self.shop_names(title).filter(|name| !asked(name)).map(str::to_owned);
        let names: Vec<String> = names.collect();
        self.ask_shop(Vec::new(), names)
    }

    /// Returns whether it was open.
    fn close_modify(&mut self) -> bool {
        if matches!(self.menu, Some(Menu::ModifyText | Menu::ModifySpeech)) {
            self.menu = None;
        }
        self.modify.take().is_some()
    }

    fn start_modify(&mut self) -> Task<Message> {
        self.menu = None;
        let Some(dialog) = self.modify.take_if(|dialog| dialog.is_changed()) else {
            return Task::none();
        };
        if classic::find(dialog.product).is_some() {
            let wanted = dialog.packs.choices.iter().any(|choice| choice.wanted && !choice.had);
            return if wanted { self.install_expansion(dialog.product) } else { Task::none() };
        }
        let Some(Installed::Present { root, .. }) =
            self.installs.get(dialog.product).filter(|_| self.may_modify(dialog.product))
        else {
            return Task::none();
        };
        let languages = dialog.languages.filter(|languages| dialog.had.as_ref() != Some(languages));
        let locale = languages.as_ref().map_or(installer::DEFAULT_LOCALE, |it| &it.text).to_owned();
        let saved = Saved::new(dialog.product, root.clone(), locale, Kind::Update);
        let packs = dialog.packs.tags().filter(|_| dialog.packs.is_changed());
        self.downloads.add(Saved { languages, packs, ..saved });
        self.turn_downloads(true)
    }

    /// What the open game wrote when it last ran, if it did.
    pub fn log(&self) -> Option<PathBuf> {
        Some(model::log_path(&self.paths.data_dir, self.title)).filter(|log| log.is_file())
    }

    /// Whether a game can be taken off the list now: not while anything uses
    /// its folder.
    pub fn may_remove(&self, product: &str) -> bool {
        let Some(Installed::Present { root, .. } | Installed::Missing { root }) =
            self.installs.get(product)
        else {
            return false;
        };
        !self.locating
            && !self.is_running(product)
            && self.downloads.get(product).is_none_or(crate::downloads::Entry::is_foreign)
            && self.downloads.at_work_in(root).is_none()
            && !self.folders_in_use().contains(root)
    }

    fn remove_game(&mut self) -> Task<Message> {
        let Some(dialog) = self.remove.take() else {
            return Task::none();
        };
        let product = dialog.product;
        if !self.may_remove(product) {
            return Task::none();
        }
        if !dialog.delete {
            self.settings.left_out.insert(product.to_owned(), dialog.root);
            return self.take_off(product, &[product], None);
        }
        // Keeps everything else away from the folder.
        self.launching.insert(product.to_owned(), Launching::Removing);
        let (transport, region) = (self.transport.clone(), self.settings.region);
        let root = dialog.root.clone();
        Task::perform(
            backend::detached(move || {
                openbnet_install::remove::remove(&root, product, region, &transport)
                    .map_err(|error| error.to_string())
            }),
            move |result| Message::Removed { product, root: dialog.root.clone(), result },
        )
    }

    fn game_removed(
        &mut self,
        product: &'static str,
        root: PathBuf,
        result: Result<bool, String>,
    ) -> Task<Message> {
        self.launching.remove(product);
        match result {
            Ok(is_left) => {
                // An expansion is in the same files.
                let both = classic::find(product).is_some();
                let gone: Vec<&str> = if both {
                    let all = classic::ALL.iter().map(|classic| classic.product);
                    all.filter(|it| self.settings.installs.get(*it) == Some(&root)).collect()
                } else {
                    vec![product]
                };
                let taken = self.take_off(product, &gone, Some(root).filter(|_| is_left));
                Task::batch([taken, self.remove_prefixes(&gone)])
            }
            Err(error) => {
                let name = self.shelf.product_name(product);
                let text = t!("Could not delete {name}: {error}", name = name, error = error);
                let told = self.notify(Notice::about(product, name, Tone::Error, text));
                Task::batch([told, self.read_installs()])
            }
        }
    }

    /// Deletes the prefixes of games whose files were deleted, unless another
    /// game on the list has the same one.
    fn remove_prefixes(&self, gone: &[&str]) -> Task<Message> {
        let used: BTreeSet<PathBuf> =
            self.settings.installs.keys().filter_map(|it| model::game_prefix(it)).collect();
        let prefixes: BTreeSet<PathBuf> = gone
            .iter()
            .filter_map(|product| model::game_prefix(product))
            .filter(|prefix| !used.contains(prefix))
            .collect();
        if prefixes.is_empty() {
            return Task::none();
        }
        Task::perform(
            backend::detached(move || {
                prefixes.iter().for_each(backend::remove_prefix);
                Ok(())
            }),
            |_: Result<(), String>| Message::Redraw,
        )
    }

    /// Takes games off the list. `left`: the folder in which the deletion of
    /// `product` left something.
    fn take_off(&mut self, product: &str, gone: &[&str], left: Option<PathBuf>) -> Task<Message> {
        for product in gone {
            self.settings.installs.remove(*product);
            self.settings.downloaded_ahead.remove(*product);
            self.settings.skipped_updates.remove(*product);
            self.remove_icons(product);
            self.settings.installers.remove(*product);
            self.installs.remove(*product);
            self.game_languages.remove(*product);
            self.downloads.cancel(product);
            self.games_open.remove(*product);
        }
        let name = self.shelf.product_name(product);
        let text = match left {
            None => t!("It is no longer among your installed games.").to_owned(),
            Some(folder) => t!(
                "The game was deleted. Files that are not part of it are still in {folder}.",
                folder = folder.display()
            ),
        };
        Task::batch([
            self.notify(Notice::about(product, name, Tone::Good, text)),
            self.save_downloads(),
            self.fill_favorites(),
            self.look_up_new(),
        ])
    }

    /// Where the other versions of a game are that shares its folder.
    fn shared_folder(&self, product: &str) -> Option<PathBuf> {
        if let Some(classic) = classic::find(product) {
            // Only the game that it adds to.
            return match self.installs.get(classic.needs?) {
                Some(Installed::Present { root, .. }) => Some(root.clone()),
                _ => None,
            };
        }
        let (title, _) = self.shelf.title_for_product(product)?;
        title.variants.iter().find_map(|variant| {
            let queued = self.downloads.get(variant.product);
            match self.installs.get(variant.product) {
                Some(Installed::Present { root, .. }) => Some(root.clone()),
                _ => queued.map(|entry| entry.root().to_owned()),
            }
        })
    }

    /// Name of the folder to make for the game in the dialog.
    fn folder_name(&self) -> String {
        let Some(dialog) = &self.install else {
            return String::new();
        };
        let given = dialog.facts().and_then(|facts| facts.dirname.clone());
        given.unwrap_or_else(|| dialog.product.to_owned())
    }

    /// The game's own folder in [`App::games_folder`], unless another version
    /// has that folder.
    fn default_folder(&self, product: &str) -> PathBuf {
        let games = self.games_folder();
        let name = self.folder_name();
        let folder = games.join(&name);
        let installed = self.settings.installs.iter();
        let installed = installed.map(|(of, root)| (of.as_str(), root.as_path()));
        let queued = self.downloads.entries().iter().map(|entry| (entry.product(), entry.root()));
        // A test version is named like the game.
        let taken = installed.chain(queued).any(|(of, root)| of != product && root == folder);
        if taken { games.join(format!("{name} ({product})")) } else { folder }
    }

    fn look_at_place(&mut self) -> Task<Message> {
        let Some(dialog) = &mut self.install else {
            return Task::none();
        };
        dialog.place = None;
        let (folder, product) = (dialog.folder.clone(), dialog.product);
        let shown = folder.clone();
        Task::perform(
            backend::detached(move || Ok(backend::look_at_place(&folder, product))),
            move |place| {
                let unknown = Place { free: None, holds: installer::Holds::Nothing };
                Message::PlaceChecked(shown.clone(), place.unwrap_or(unknown))
            },
        )
    }

    fn choose_folder(&mut self) -> Task<Message> {
        let Some(dialog) = self.install.as_ref().filter(|dialog| !dialog.fixed) else {
            return Task::none();
        };
        if self.locating {
            return Task::none();
        }
        self.locating = true;
        let title = t!("Install {game}", game = self.shelf.product_name(dialog.product));
        let start = dialog.folder.ancestors().skip(1).find(|folder| folder.is_dir());
        let start = start.map(std::path::Path::to_owned);
        Task::perform(
            async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
                if let Some(start) = start {
                    dialog = dialog.set_directory(start);
                }
                Some(dialog.pick_folder().await?.path().to_path_buf())
            },
            Message::FolderChosen,
        )
    }

    fn play(&mut self, product: &'static str) -> Task<Message> {
        if self.changing(product).is_some() {
            self.make_way(product, true);
            return Task::none();
        }
        // The token that signs a game in is the login server's: without
        // Battle.net's services, or while the account is in use somewhere
        // else, the game asks for the login itself.
        if !self.settings.client.online_services || self.signed_in_elsewhere {
            return self.start(product, None);
        }
        let Some((handoff, license)) = self.handoff(product) else {
            // Right after signing in, the licenses are still on their way.
            let loading = self.account.as_ref().is_some_and(|account| {
                account.library.is_none() && account.refreshing
            });
            if loading && !model::takes_no_login(product) && Handoff::may_be(product) && self.is_present(product) {
                self.launching.insert(product.to_owned(), Launching::Starting);
                self.play_later = Some(product);
                return Task::none();
            }
            return self.start(product, None);
        };
        let played_on = self.played_on(product, Some(&license));
        let key = self.instance(product, played_on.as_deref());
        let elsewhere = played_on.as_deref().and_then(|license| self.account_in_use(license));
        if self.launching.contains_key(&key) || elsewhere.is_some() || !self.is_present(product) {
            return Task::none();
        }
        let license = license.clone();
        self.begin(&key, played_on, Launching::Starting);
        let (store, data_dir) = (self.store.clone(), self.paths.data_dir.clone());
        Task::perform(
            backend::blocking(move || Ok(handoff::find(&store, &data_dir, handoff))),
            move |found| {
                let found = found.unwrap_or(Found::NoHelper);
                Message::LoginFound(product, handoff, license.clone(), found)
            },
        )
    }

    /// How `product` is signed in and the license it is played on, if
    /// openbnet knows both.
    pub fn handoff(&self, product: &str) -> Option<(Handoff, License)> {
        // These have never heard of signing in.
        if model::takes_no_login(product) {
            return None;
        }
        let (title, variant) = self.shelf.title_for_product(product)?;
        let licenses = model::licenses(self.library(), title, variant);
        let client = self.settings.region.code().to_ascii_uppercase();
        let license = match self.selected_license(product, &licenses) {
            Some(license) => Some(license.clone()),
            // Other games have one license, which there is no menu for.
            None => self.library().and_then(|library| {
                let outside = || {
                    let shelved = self.shelf.get(title.id)?;
                    let mut license = shelved.license(library).filter(|_| !variant.test)?.clone();
                    // The publisher's catalog gives Call of Duty's no region; the
                    // official client signs them in as its own (`ZEUS:retail
                    // region=US` in its log), not as a global game.
                    if license.region.is_empty() {
                        license.region = client.clone();
                    }
                    Some(license)
                };
                model::only_license(library, title, variant).cloned().or_else(outside)
            }),
        };
        let mut license = match license {
            Some(license) => license,
            // Games whose game account is made when first played, such as
            // Warcraft Rumble: the code the official client uses for them.
            None if title.free_to_play || self.library().is_some_and(|l| title.is_owned(|id| l.owns(id))) => {
                handoff::unbound_license(product, &client)?
            }
            // A game in Game Pass the official client's log names.
            None if self.listed_only_in_game_pass(product) && !variant.test
                && let Some(license) = handoff::unbound_license(product, &client) =>
            {
                license
            }
            // Another game of the publisher's catalog in Game Pass, which the
            // account site does not list: under the code the catalog files it
            // under. The login server says whether the account may play it.
            None if self.listed_only_in_game_pass(product) && !variant.test => {
                let entry = self.shelf.get(title.id)?;
                let program = entry.game.as_ref().filter(|_| entry.is_outside())?.id.clone();
                License {
                    key: format!("{program}-{client}"),
                    program,
                    title: None,
                    name: String::new(),
                    region: client.clone(),
                    game: String::new(),
                    status: None,
                }
            }
            None => return None,
        };
        if let Some(region) = self.game_region(product) {
            license.region = region.code().to_ascii_uppercase();
        }
        Some((Handoff::of(&license, title.name)?, license))
    }

    /// Where `product` is played, if that can be chosen.
    pub fn game_region(&self, product: &str) -> Option<Region> {
        let regions = model::regions(product);
        let chosen = self.settings.game_regions.get(product).copied();
        chosen
            .into_iter()
            .chain([self.settings.region])
            .find(|region| regions.contains(region))
            // Taiwan's players are with Asia's.
            .or_else(|| regions.last().copied())
    }

    /// The same, if openbnet tells the game: as it signs it in.
    pub fn told_region(&self) -> Option<Region> {
        let product = self.product();
        self.game_region(product).filter(|_| self.is_present(product) && self.signs_in(product))
    }

    /// Whether Play will sign `product` in.
    pub fn signs_in(&self, product: &str) -> bool {
        self.settings.client.online_services && !self.signed_in_elsewhere && self.could_sign_in(product)
    }

    /// Whether Play would sign `product` in, were Battle.net's services on.
    pub fn could_sign_in(&self, product: &str) -> bool {
        self.has_helper != Some(false) && self.handoff(product).is_some()
    }

    fn login_found(
        &mut self,
        product: &'static str,
        handoff: Handoff,
        license: License,
        found: Found,
    ) -> Task<Message> {
        let key = self.instance(product, self.played_on(product, Some(&license)).as_deref());
        if self.launching.remove(&key) != Some(Launching::Starting) {
            return Task::none();
        }
        self.has_helper = Some(found != Found::NoHelper);
        match found {
            Found::NoHelper => {
                let text = t!(
                    "Starting {name} without signing in: openbnet-gamelogin.exe is missing from this installation.",
                    name = handoff.name()
                );
                let notice = about(&self.shelf, product, Tone::Error, text);
                Task::batch([self.notify(notice), self.start(product, None)])
            }
            Found::NotGiven => {
                let text = t!("Battle.net gave no login for {name}, so you log in inside the game.", name = handoff.name());
                let notice = about(&self.shelf, product, Tone::Normal, text);
                Task::batch([self.notify(notice), self.start(product, None)])
            }
            Found::Failed(error) => {
                let name = handoff.name();
                let text = t!("Could not sign in to {name}: {error}", name = name, error = error);
                self.notify(about(&self.shelf, product, Tone::Error, text))
            }
            Found::Token(helper, token) => self.start(
                product,
                Some(Login { handoff, helper, token, license }),
            ),
            Found::NoToken(_) if self.game_sign_in.is_some() => {
                let text = t!("Another game is waiting for you to sign in. Finish that first.");
                self.notify(about(&self.shelf, product, Tone::Normal, text.to_owned()))
            }
            Found::NoToken(helper) => {
                let played_on = self.played_on(product, Some(&license));
                self.begin(&key, played_on, Launching::SigningIn(handoff));
                self.game_sign_in = Some(GameSignIn {
                    product,
                    key,
                    handoff,
                    license,
                    helper,
                    cancel: Arc::new(AtomicBool::new(false)),
                    open: false,
                });
                self.open_game_sign_in()
            }
        }
    }

    /// Gives the web page the session of now: a pane keeps the one it was
    /// opened with. One that is out of sight opens again when it is wanted.
    fn reopen_web(&mut self) -> Task<Message> {
        let address = self.web.address().map(str::to_owned);
        self.web.close();
        match self.web_page() {
            Some(page) if self.no_pane().is_none() => {
                self.open_pane(page, address.unwrap_or_else(|| self.first_page(page)))
            }
            _ => Task::none(),
        }
    }

    /// Opens the window of a game sign-in that is wanted, once nothing else
    /// uses the session, which it replaces.
    fn open_game_sign_in(&mut self) -> Task<Message> {
        let busy = self.flow.signing_out();
        let Some(wanted) = self.game_sign_in.as_mut().filter(|wanted| !wanted.open) else {
            return Task::none();
        };
        if busy || !self.account.as_mut().is_some_and(AccountState::begin_game_sign_in) {
            return Task::none();
        }
        wanted.open = true;
        let (store, handoff) = (self.store.clone(), wanted.handoff);
        let cancel = wanted.cancel.clone();
        Task::perform(
            backend::blocking(move || Ok(backend::sign_in_to_game(&store, handoff, &cancel))),
            |result| Message::GameSignedIn(backend::flatten(result)),
        )
    }

    fn cancel_game_sign_in(&mut self) {
        let Some(wanted) = &self.game_sign_in else {
            return;
        };
        wanted.cancel.store(true, Ordering::Relaxed);
        self.launching.remove(&wanted.key);
        // One that is open reports back when its window has closed. Until
        // then the session is in use.
        if !wanted.open {
            self.game_sign_in = None;
        }
    }

    fn game_signed_in(&mut self, result: Result<GameToken, AccountError>) -> Task<Message> {
        let Some(wanted) = self.game_sign_in.take() else {
            return Task::none();
        };
        if let Some(account) = &mut self.account {
            account.game_sign_in_finished(result.is_ok());
        }
        // It also left a new session, and a login for friends and chat.
        let refresh = if result.is_ok() {
            Task::batch([self.reopen_web(), self.refresh_library(), self.connect()])
        } else {
            Task::none()
        };
        self.launching.remove(&wanted.key);
        if wanted.cancel.load(Ordering::Relaxed) {
            return refresh;
        }
        let name = wanted.handoff.name();
        let next = match result {
            Ok(token) => self.start(
                wanted.product,
                Some(Login {
                    handoff: wanted.handoff,
                    helper: wanted.helper,
                    token,
                    license: wanted.license,
                }),
            ),
            Err(AccountError::Cancelled | AccountError::BrowserClosed) => Task::none(),
            // The game's own login screen still works.
            Err(AccountError::NoWindow(_)) => self.start(wanted.product, None),
            Err(error) => {
                let text = match error {
                    AccountError::OtherAccount => t!("That was a different Battle.net account. Sign in to {name} with the \
                         account OpenBattlenet uses.", name = name),
                    error => t!("Could not sign in to {name}: {error}", name = name, error = error.describe()),
                };
                self.notify(about(&self.shelf, wanted.product, Tone::Error, text))
            }
        };
        Task::batch([refresh, next])
    }

    /// What the user wrote to start this game with.
    pub fn launch_options(&self, id: &str) -> &str {
        self.settings.launch_options.get(id).map_or("", String::as_str)
    }

    fn launch_request(
        &self,
        title: &'static Title,
        product: &str,
        root: PathBuf,
        login: Option<Login>,
    ) -> LaunchRequest {
        let id = model::settings_id(title, product);
        LaunchRequest {
            title,
            product: product.to_owned(),
            region: self.settings.region,
            root,
            data_dir: self.paths.data_dir.clone(),
            own_proton: self.settings.proton_overrides.get(id).cloned(),
            proton: self.settings.proton.clone(),
            latest_proton: self.settings.latest_proton.clone(),
            launch_options: self.launch_options(id).to_owned(),
            by_hand: !self.settings.client.online_services,
            login,
            editor: false,
        }
    }

    /// The editor of `product`, if it is installed with the game.
    pub fn installed_editor(&self, product: &str) -> Option<&'static model::Editor> {
        model::editor(product).filter(|_| self.is_present(product))
    }

    /// Starts the editor of `product` beside the game, whichever account
    /// is chosen: it signs in to nothing.
    fn start_editor(&mut self, product: &'static str) -> Task<Message> {
        let key = model::editor_key(product);
        let is_busy = self.launching.contains_key(&key) || self.changing(product).is_some();
        if is_busy || self.installed_editor(product).is_none() {
            return Task::none();
        }
        let Some(Installed::Present { root, .. }) = self.installs.get(product) else {
            return Task::none();
        };
        let Some((title, _)) = self.shelf.title_for_product(product) else {
            return Task::none();
        };
        let mut request = self.launch_request(title, product, root.clone(), None);
        request.editor = true;
        #[cfg(test)]
        self.starts.push((key.clone(), None));
        self.begin(&key, None, Launching::Starting);
        self.run_launch(key, request)
    }

    /// Starts a game, signed in with `login` if there is one.
    fn start(&mut self, product: &'static str, login: Option<Login>) -> Task<Message> {
        let played_on = self.played_on(product, login.as_ref().map(|login| &login.license));
        // Without a login, the game asks for one itself: only once.
        let played_on = played_on.filter(|_| login.is_some());
        let key = self.instance(product, played_on.as_deref());
        let elsewhere = played_on.as_deref().and_then(|license| self.account_in_use(license));
        let busy = self.launching.contains_key(&key) || elsewhere.is_some();
        if busy || self.changing(product).is_some() {
            return Task::none();
        }
        let Some(Installed::Present { root, .. }) = self.installs.get(product) else {
            return Task::none();
        };
        let Some((title, _)) = self.shelf.title_for_product(product) else {
            return Task::none();
        };
        let request = self.launch_request(title, product, root.clone(), login);
        #[cfg(test)]
        self.starts.push((request.product.clone(), request.login.clone()));
        self.begin(&key, played_on, Launching::Starting);
        self.run_launch(key, request)
    }

    /// Starts what `request` asks for, with its events for `key` in
    /// [`App::launching`].
    fn run_launch(&self, key: String, request: LaunchRequest) -> Task<Message> {
        let transport = self.transport.clone();
        let events = iced::stream::channel(
            2,
            async move |mut events: mpsc::Sender<LaunchEvent>| {
                let launch = move || backend::launch(&transport, request);
                let started = tokio::task::spawn_blocking(launch).await;
                // `send` waits for room: a dropped `Exited` would leave the
                // button reading "Stop" for good.
                let game = match started {
                    Ok(Ok(game)) => game,
                    Ok(Err(error)) => {
                        let _ = events.send(LaunchEvent::Failed(error.to_string())).await;
                        return;
                    }
                    Err(error) => {
                        let failed = LaunchEvent::Failed(format!("internal error: {error}"));
                        let _ = events.send(failed).await;
                        return;
                    }
                };
                let _ = events.send(LaunchEvent::Folder(game.programs().clone())).await;
                let _ = events.send(LaunchEvent::Started).await;
                let (exit, refused) = tokio::task::spawn_blocking(move || game.wait())
                    .await
                    .unwrap_or_else(|error| (Err(error.to_string()), None));
                if let Some(handoff) = refused {
                    let _ = events.send(LaunchEvent::Refused(handoff)).await;
                }
                let _ = events.send(LaunchEvent::Exited(exit)).await;
            },
        );
        Task::run(events, move |event| Message::Launch {
            product: key.clone(),
            event,
        })
    }

    /// Ends the game on the account chosen for it.
    fn stop_game(&mut self, product: &'static str) -> Task<Message> {
        self.stop_instance(self.chosen_instance(product))
    }

    /// Ends the start of a game under `key` in [`App::launching`], by its
    /// programs: the others in its folder go on. The button says so until
    /// it is seen to have ended.
    fn stop_instance(&mut self, key: String) -> Task<Message> {
        let running = self.launching.get(&key) == Some(&Launching::Running);
        let Some(programs) = self.game_programs.get(&key).filter(|_| running).cloned() else {
            return Task::none();
        };
        let others = self.game_programs.iter().filter(|(other, _)| **other != key);
        let alone = others.into_iter().all(|(_, other)| other.folder != programs.folder);
        self.launching.insert(key, Launching::Stopping);
        Task::perform(backend::detached(move || Ok(programs.stop(alone))), |_| Message::Spin)
    }

    fn launch_event(&mut self, key: String, event: LaunchEvent) -> Task<Message> {
        let product = model::product_of(&key).to_owned();
        if let LaunchEvent::Folder(programs) = event {
            self.game_programs.insert(key, programs);
            return Task::none();
        }
        let title = self.shelf.title_for_product(&product).map(|(title, _)| title);
        if let LaunchEvent::Refused(handoff) = event {
            let text = t!("{name} did not accept its login", name = handoff.name());
            let name = self.shelf.product_name(&product);
            return self.notify(Notice::about(&product, name, Tone::Warning, text));
        }
        let mut saved = Task::none();
        if let (LaunchEvent::Started, Some(title)) = (&event, title) {
            self.settings.last_played.insert(title.id.to_owned(), unix_now());
            saved = self.save();
        }
        let after = match &event {
            LaunchEvent::Started => self.after_launch(),
            _ => Task::none(),
        };
        let has_ended = matches!(event, LaunchEvent::Exited(_));
        // However it ended, the button is ready again.
        match event {
            LaunchEvent::Started => {
                self.launching.insert(key, Launching::Running);
            }
            _ => {
                self.launching.remove(&key);
                self.game_programs.remove(&key);
            }
        };
        // No window of the login server's comes up over a game.
        self.store.hold_checkpoints(self.in_game());
        let loads = if has_ended { self.load_after_game() } else { Task::none() };
        let name = self.shelf.product_name(&product);
        let log = title.map(|title| model::log_path(&self.paths.data_dir, title));
        let notice = |tone, text| Notice::about(&product, name.clone(), tone, text);
        let told = self.notify(match event {
            LaunchEvent::Folder(_)
            | LaunchEvent::Started
            | LaunchEvent::Refused(_)
            | LaunchEvent::Exited(Ok(0)) => {
                return Task::batch([saved, after, loads]);
            }
            LaunchEvent::Failed(message) => {
                notice(Tone::Error, t!("Could not start {name}: {message}", name = name, message = message))
            }
            LaunchEvent::Exited(Ok(code)) => {
                notice(Tone::Warning, t!("{name} exited with status {code}.", name = name, code = code)).with_log(log)
            }
            LaunchEvent::Exited(Err(error)) => {
                notice(Tone::Error, t!("Lost track of {name}: {error}", name = name, error = error)).with_log(log)
            }
        });
        Task::batch([told, loads])
    }

    /// Saves, and shows "Changes saved" for a while, as the official
    /// Notifications page does.
    fn saved_changes(&mut self) -> Task<Message> {
        self.saved_count += 1;
        let count = self.saved_count;
        self.saved_shown = Some(count);
        let gone = Task::perform(
            async { tokio::time::sleep(Duration::from_secs(3)).await },
            move |()| Message::SavedShown(count),
        );
        Task::batch([self.save(), gone])
    }

    /// Tells the taskbar the number of the bell, when it changed.
    fn tell_taskbar(&mut self) {
        let signed_in = self.link.is_some();
        let count = self.settings.notify.badge(if signed_in { self.notifications.unread_count() } else { 0 });
        if self.taskbar_told == Some(count) {
            return;
        }
        // Nothing to take away before anything was shown.
        if self.taskbar_told.is_none() && count.is_none() {
            self.taskbar_told = Some(None);
            return;
        }
        self.taskbar_told = Some(count);
        #[cfg(not(test))]
        notify::taskbar(count);
    }

    /// Tells of something on the social side, as Settings › Notifications
    /// says: a toast (a desktop notification) and a sound, either or both
    /// or none. `favorite`: it is about a favorite friend.
    fn raise(
        &mut self,
        category: crate::alerts::Category,
        favorite: bool,
        title: String,
        text: String,
    ) -> Task<Message> {
        let playing = self.launching.values().any(|state| *state != Launching::Idle);
        let notify = &self.settings.notify;
        let decision = notify.decide(category, favorite, playing);
        // Tests look at what was decided; nothing sounds or shows.
        #[cfg(test)]
        {
            let _ = (title, text);
            self.alerted.push((category, decision));
            Task::none()
        }
        #[cfg(not(test))]
        {
            // Played here, at the slider's volume, where a player is; else
            // by the desktop, with the toast.
            let own_sound = decision.sound && notify::can_play();
            if own_sound {
                notify::play(category.sound_name(), notify.volume);
            }
            if !decision.toast {
                return Task::none();
            }
            let mut notice = Notice::new(Tone::Normal, text);
            notice.title = title;
            notice.silent = !decision.sound || own_sound;
            notice.sound = decision.sound.then(|| category.sound_name());
            self.notify(notice)
        }
    }

    fn save(&mut self) -> Task<Message> {
        match self.settings.save(&self.paths.settings) {
            Ok(()) => Task::none(),
            Err(error) => {
                let path = self.paths.settings.display();
                let text = t!("Could not save settings to {path}: {error}", path = path, error = error);
                self.notify(Notice::new(Tone::Error, text))
            }
        }
    }
}

/// Expansions that change how their game looks, and the cards of the shop for
/// the products that have them. It has none for Diablo IV's first one
/// (`FenX1`), so that cannot be told.
const EXPANSIONS: &[(&str, &[&str])] = &[
    (
        "FenX2",
        &[
            "blt0a11974afe6fcf09",
            "blt10d202fda7e4bf57",
            "blt120ade6f2fd3a2ec",
            "blt5d94c1c0d75f49c8",
        ],
    ),
    // Diablo II: Resurrected's, Reign of the Warlock.
    ("osi_row_x2_art_override", &["bltb4b9a9494b1b49ef"]),
];

/// The window with the patch notes of a game.
pub struct Notes {
    window: window::Id,
    /// Of the only pane there is in `web`.
    number: u64,
    /// The game's.
    pub name: String,
    url: String,
    pub web: Web,
    pub maximized: bool,
}

/// What the shop said about its offers to the account that is signed in.
#[derive(Debug, Default)]
pub struct Mine {
    pub cards: HashMap<String, ShopCard>,
    /// Content IDs of the pages whose offers it was asked about.
    pages: HashSet<String>,
    /// Names of the products it was asked about.
    products: HashSet<String>,
    /// Products about which it had nothing to say.
    silent: HashSet<String>,
    /// How many questions are not answered yet.
    waiting: usize,
    /// It was asked about all games.
    all_asked: bool,
    /// When a click on a game last asked about it, in seconds since the Unix
    /// epoch.
    looked: HashMap<&'static str, u64>,
    /// Another number after signing out, so that late answers do not count.
    account: u64,
}

impl Mine {
    fn forget(&mut self) {
        *self = Mine { account: self.account + 1, ..Mine::default() };
    }

    fn answered(&mut self, cards: HashMap<String, ShopCard>) {
        self.waiting = self.waiting.saturating_sub(1);
        self.cards.extend(cards);
        if self.waiting == 0 {
            let silent = self.products.iter().filter(|name| !self.cards.contains_key(*name));
            self.silent.extend(silent.cloned());
        }
    }

    /// Forgets what was asked, not what was answered.
    fn ask_again(&mut self) {
        self.all_asked = false;
        self.pages.clear();
        self.products.clear();
    }
}

/// The offers shown on a game's page, if they are enough for a row.
pub fn offers(page: &content::Page) -> &[content::HomeCard] {
    let offers = &page.recommended[..page.recommended.len().min(home::MAX_CARDS)];
    if offers.len() < news::MIN_OFFERS { &[] } else { offers }
}

/// Where the shop takes the order.
/// Official: `group.error.multichat.invite.full`, with the most a chat
/// holds.
fn chat_full_words(most: usize) -> String {
    t!("Chats only support up to {most} members.", most = most)
}

fn is_checkout(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next());
    host.is_some_and(|host| host.ends_with(".checkout.battle.net"))
}

pub(crate) fn open_in_browser(url: String) -> Task<Message> {
    Task::perform(
        backend::detached(move || backend::open_url(&url)),
        Message::UrlOpened,
    )
}

/// What an announcement is remembered by.
fn news_id(entry: &HomeCard) -> &str {
    let card = &entry.card;
    if card.id.is_empty() { &card.title } else { &card.id }
}

/// A notice about the game of `product`.
fn about(shelf: &Shelf, product: &str, tone: Tone, text: String) -> Notice {
    Notice::about(product, shelf.product_name(product), tone, text)
}

impl App {
    /// Looks up the latest release of GE-Proton, for games that use the
    /// default Proton: unless the user chose one for all of them.
    fn look_for_latest_proton(&self) -> Task<Message> {
        if self.settings.proton.is_some() || cfg!(test) {
            return Task::none();
        }
        let transport = self.transport.clone();
        let latest = move || crate::ge_proton::latest(&transport);
        Task::perform(backend::blocking(latest), Message::LatestProton)
    }

    /// Keeps `release` as the default, and installs it if it is not there.
    fn found_latest_proton(&mut self, release: crate::ge_proton::Release) -> Task<Message> {
        let name = release.tag.clone();
        let saved = if self.settings.latest_proton.as_deref() == Some(name.as_str()) {
            Task::none()
        } else {
            self.settings.latest_proton = Some(name.clone());
            self.save()
        };
        if proton::is_installed(&proton::installed(), &name) {
            return saved;
        }
        eprintln!("openbnet: downloading {name}");
        let told = self.notify(Notice::new(Tone::Normal, t!("Downloading {name}…", name = name)));
        let transport = self.transport.clone();
        let install = move || crate::ge_proton::install(&transport, &release);
        let installed = Task::perform(backend::detached(install), move |result| {
            Message::ProtonInstalled(name.clone(), result)
        });
        Task::batch([saved, told, installed])
    }

    /// Tells the user when no Proton is installed and none could be.
    fn lacking_proton(&mut self, error: &str) -> Task<Message> {
        if !proton::installed().is_empty() {
            return Task::none();
        }
        let text = t!("No Proton is installed, and GE-Proton could not be installed: {error}", error = error);
        self.notify(Notice::new(Tone::Error, text))
    }
}

fn find_protons() -> Task<Message> {
    Task::perform(backend::detached(|| Ok(proton::installed())), |found| {
        Message::ProtonsFound(found.unwrap_or_default())
    })
}

/// How long the countdown before closing for a game is.
const CLOSING_SECONDS: u8 = 5;

fn closing_tick() -> Task<Message> {
    let second = async { tokio::time::sleep(Duration::from_secs(1)).await };
    Task::perform(second, |()| Message::ClosingTick)
}

/// Whether the desktop has a system tray. When the computer starts, it may
/// not be there at once.
fn wait_for_tray() -> bool {
    (0..15).any(|_| {
        let there = crate::tray::is_available();
        if !there {
            std::thread::sleep(Duration::from_secs(1));
        }
        there
    })
}

/// Shows openbnet in the system tray as long as it runs, as the official
/// client does, and tells what is clicked there.
fn tray_events() -> Subscription<Message> {
    if cfg!(test) {
        return Subscription::none();
    }
    // Anew in another language: the desktop keeps the menu's words.
    Subscription::run_with(openbnet_core::locale::current().code, |_| {
        iced::stream::channel(4, async move |mut events: mpsc::Sender<Message>| {
            let (sender, mut clicks) = iced::futures::channel::mpsc::unbounded();
            let shown = tokio::task::spawn_blocking(move || {
                let there = crate::tray::is_available();
                let tray = crate::tray::Tray::show(move |event| {
                    let _ = sender.unbounded_send(event);
                });
                (there, tray)
            });
            let Ok((there, _tray)) = shown.await else {
                return;
            };
            // A start without a window looks for itself, and for longer.
            if there {
                let _ = events.send(Message::TrayChecked(true)).await;
            }
            while let Some(event) = clicks.next().await {
                let _ = events.send(Message::Tray(event)).await;
            }
        })
    })
}

/// Closes a toast when its time is over.
fn close_later(toast: &Toast) -> Task<Message> {
    let (id, time) = (toast.id, toast_time(toast.notice.tone));
    Task::perform(async move { tokio::time::sleep(time).await }, move |()| {
        Message::CloseToast(id)
    })
}

/// Which World of Warcraft a status names before its first " - ": the
/// title of WoW: Forever or of Classic, whose versions all show as Classic.
/// `None` for the game itself, whose status starts with a place.
fn wow_flavour(doing: &str) -> Option<&'static str> {
    let first = doing.split(" - ").next()?.trim();
    if first.contains("Forever") {
        Some("wow-forever")
    } else if first.contains("Classic") || first.contains("Anniversary") {
        Some("wow-classic")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoff::tests::license;
    use crate::model::FoundVersion;
    use openbnet_content::{Card, Game, HomeCard};
    use openbnet_core::catalog;

    /// An application with an open client window. The tasks that updates
    /// return are dropped, so nothing is fetched or opened.
    fn app(dir: &std::path::Path) -> App {
        let paths = Paths {
            settings: dir.join("settings.json"),
            data_dir: dir.join("data"),
            cache_dir: dir.join("cache"),
        };
        let mut app = App::new(Settings::default(), paths);
        app.client_window = Some(window::Id::unique());
        app
    }

    fn send(app: &mut App, message: Message) {
        let _ = app.update(message);
    }

    fn image(name: &str) -> ImageRef {
        ImageRef::Web {
            url: format!("https://images.example/{name}"),
        }
    }

    /// A catalog where each product has a page named after it.
    fn catalog(products: &[&'static str]) -> Arc<Presentations> {
        let presentation = |product: &str| Presentation {
            editions: Vec::new(),
            icon: Some(image("icon")),
            background: Some(image(product)),
            content_id: Some(format!("page-{product}")),
            alert: Some(format!("alert-{product}")),
            ..Presentation::default()
        };
        let products = products.iter().map(|product| {
            ((*product).to_owned(), presentation(product))
        });
        Arc::new(Presentations {
            products: products.collect(),
            ..Presentations::default()
        })
    }

    /// The same with games that only the publisher's catalog has: one that
    /// is out and one that is not.
    fn catalog_with_games() -> Arc<Presentations> {
        let mut all = Arc::unwrap_or_clone(catalog(&["fenris", "exa"]));
        all.games = [("EXA", "Example Quest", "exa"), ("SOON", "Announced Game", "")]
            .map(|(id, name, product)| Game {
                id: id.to_owned(),
                name: name.to_owned(),
                products: if product.is_empty() { Vec::new() } else { vec![product.to_owned()] },
                key_art: Some(image(id)),
                ..Game::default()
            })
            .into();
        Arc::new(all)
    }

    fn loaded(app: &mut App, presentations: Arc<Presentations>) {
        let region = app.settings.region;
        let result = Ok(presentations);
        send(app, Message::CatalogLoaded { region, result });
    }

    fn banner(index: usize) -> Card {
        Card {
            id: index.to_string(),
            title: "Example".to_owned(),
            image: Some(image(&format!("banner-{index}"))),
            ..Card::default()
        }
    }

    fn page(banners: usize) -> content::Page {
        content::Page {
            banners: (0..banners).map(banner).collect(),
            ..content::Page::default()
        }
    }

    #[test]
    fn tabs_of_events_come_and_go_as_the_catalog_says() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        assert!(app.events(150).is_empty(), "not known yet");
        let event = events::anniversary();
        let mut presentations = Arc::unwrap_or_clone(catalog(&["fenris"]));
        let period = |from, until| content::Period { from, until };
        presentations.events = vec![(event, vec![period(100, 200), period(300, 400)])];
        loaded(&mut app, Arc::new(presentations));
        let shows = |app: &App| [99, 100, 199, 200, 300].map(|now| app.events(now).len());
        assert_eq!(shows(&app), [0, 1, 1, 0, 1]);
        // Not from under someone who is looking at it.
        app.page = Page::Web(WebPage::Promotion(event));
        assert_eq!(shows(&app), [1; 5]);
    }

    #[test]
    fn upgrades_are_offered_to_those_who_lack_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let mut presentations = Arc::unwrap_or_clone(catalog(&["wow"]));
        let link = |id: &str, page: &str| Link {
            id: id.to_owned(),
            label: id.to_owned(),
            url: format!("https://us.shop.battle.net/en-us/{page}"),
            icon: None,
            external: false,
            offer: id == "upgrade",
            code: None,
        };
        presentations.products.get_mut("wow").unwrap().links =
            vec![link("upgrade", "product/saga-2"), link("shop", "family/saga")];
        loaded(&mut app, Arc::new(presentations));
        send(&mut app, Message::SelectTitle("wow"));
        let shown = |app: &App| app.links().0.len();
        assert_eq!(shown(&app), 1);
        let answer = |app: &mut App, owned| {
            let card = ShopCard { owned, ..ShopCard::default() };
            app.mine.cards.insert("saga-2".to_owned(), card);
        };
        answer(&mut app, false);
        // Not without the game.
        assert_eq!(shown(&app), 1);
        let here = Installed::Present {
            root: "/games".into(),
            version: "1".to_owned(),
            unfinished: None,
        };
        app.installs.insert("wow".to_owned(), here);
        assert_eq!(shown(&app), 2);
        answer(&mut app, true);
        assert_eq!(shown(&app), 1);
    }

    #[test]
    fn every_version_of_a_game_has_its_section_of_the_shop() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let mut presentations = Arc::unwrap_or_clone(catalog(&["wow", "wowt"]));
        let section = "https://nydus.battle.net/App/enUS/client/shop/family/example";
        presentations.products.get_mut("wow").unwrap().links = vec![content::Link {
            id: "shop".to_owned(),
            label: "Shop".to_owned(),
            url: section.to_owned(),
            icon: None,
            external: false,
            offer: false,
            code: None,
        }];
        loaded(&mut app, Arc::new(presentations));
        send(&mut app, Message::SelectTitle("wow"));
        assert_eq!(app.shop_section().as_deref(), Some(section));
        send(&mut app, Message::SelectVersion("wowt"));
        assert_eq!((app.product(), app.shop_section().as_deref()), ("wowt", Some(section)));
    }

    #[test]
    fn another_game_starts_at_its_top() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("diablo4"));
        send(&mut app, Message::NewsScrolled(500.0));
        send(&mut app, Message::RowScrolled(GAME_ROWS, 80.0));
        assert_eq!((app.news_offset, app.row_offset(GAME_ROWS)), (500.0, 80.0));
        send(&mut app, Message::SelectTitle("wow"));
        assert_eq!((app.news_offset, app.row_offset(GAME_ROWS)), (0.0, 0.0));
    }

    #[test]
    fn choosing_a_version_switches_tabs_and_is_remembered_per_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("wow"));
        send(&mut app, Message::SelectVersion("wowt"));
        send(&mut app, Message::SelectVersion("wow_anniversary"));
        assert_eq!((app.title.id, app.product()), ("wow-classic", "wow_anniversary"));
        send(&mut app, Message::SelectTitle("wow"));
        assert_eq!(app.product(), "wowt");
        send(&mut app, Message::SelectTitle("wow-forever"));
        assert_eq!(app.product(), "wowf");

        // Survives a restart.
        let saved = Settings::load(&app.paths.settings);
        let mut app = App::new(saved, app.paths.clone());
        assert_eq!(app.title.id, "wow-forever");
        send(&mut app, Message::SelectTitle("wow-classic"));
        assert_eq!(app.product(), "wow_anniversary");
    }

    #[test]
    fn the_account_is_remembered_per_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectVersion("wow"));
        send(&mut app, Message::ToggleMenu(Menu::License));
        send(&mut app, Message::SelectLicense("2:1".to_owned()));
        assert_eq!(app.menu, None);
        send(&mut app, Message::SelectVersion("wowf"));
        send(&mut app, Message::SelectLicense("1:9".to_owned()));
        let saved = Settings::load(&app.paths.settings).licenses;
        assert_eq!(saved["wow"], "2:1");
        assert_eq!(saved["wowf"], "1:9");
    }

    #[test]
    fn locating_adopts_the_versions_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("wow"));
        let elsewhere = Installed::Present {
            root: PathBuf::from("/other"),
            version: "1".to_owned(),
            unfinished: None,
        };
        app.installs.insert("wow_classic".to_owned(), elsewhere.clone());
        let versions = ["wow_classic", "wowf"].map(|product| FoundVersion {
            product,
            version: "2".to_owned(),
        });
        let found = Located::Found {
            root: PathBuf::from("/games/wow"),
            versions: versions.to_vec(),
            show: "wowf",
        };
        let located = |product: &str| Message::Located {
            product: product.to_owned(),
            result: Some(Ok(found.clone())),
        };
        send(&mut app, located("wow"));
        assert_eq!((app.title.id, app.product()), ("wow-forever", "wowf"));
        assert!(matches!(app.current_install(), Some(Installed::Present { .. })));
        assert_eq!(app.settings.installs["wowf"], PathBuf::from("/games/wow"));
        assert_eq!(app.installs["wow_classic"], elsewhere);
        assert!(!app.installs.contains_key("wow"));

        // The user has moved on while the dialog was open.
        send(&mut app, Message::SelectTitle("diablo4"));
        send(&mut app, located("wow"));
        assert_eq!(app.title.id, "diablo4");
    }

    #[test]
    fn content_loads_from_catalog_to_page_to_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("wow"));
        assert_eq!(app.news(), News::Loading);

        let region = app.settings.region;
        let other = if region == Region::Eu { Region::Us } else { Region::Eu };
        // For a region no longer chosen: ignored.
        send(
            &mut app,
            Message::CatalogLoaded {
                region: other,
                result: Ok(catalog(&["wow"])),
            },
        );
        assert!(app.presentations.is_none());
        send(
            &mut app,
            Message::CatalogLoaded {
                region,
                result: Ok(catalog(&["wow", "fenris"])),
            },
        );
        assert_eq!(app.news(), News::Loading);
        assert!(app.pages.contains_key("page-wow"));
        assert!(!app.pages.contains_key("page-fenris"), "not showing");

        let loaded = |id: &str, result| Message::PageLoaded {
            content_id: id.to_owned(),
            result,
        };
        send(&mut app, loaded("page-wow", Ok(page(3))));
        assert!(matches!(app.news(), News::Page { stale: false, .. }));
        send(&mut app, Message::Turn(Turn::Previous));
        assert_eq!(app.carousel.current(3), 2);
        // The banner showing is loaded before the others.
        let names: Vec<_> = app
            .pictures()
            .into_iter()
            .filter(|key| key.slot == Slot::Banner)
            .map(|key| key.image)
            .collect();
        assert_eq!(names, [image("banner-2"), image("banner-0"), image("banner-1")]);

        // Another page starts at its first banner.
        send(&mut app, Message::SelectTitle("diablo4"));
        assert_eq!(app.carousel.current(3), 0);
        send(&mut app, loaded("page-fenris", Err("no network".to_owned())));
        assert_eq!(app.news(), News::Failed);
        send(&mut app, Message::RetryNews);
        assert_eq!(app.news(), News::Loading);

        // Only icons are needed elsewhere.
        send(&mut app, Message::ShowPage(Page::Web(WebPage::Shop)));
        assert!(app.pictures().iter().all(|key| key.slot == Slot::Icon));
    }

    #[test]
    fn play_targets_show_the_game_without_starting_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let play = |product: Option<&str>| Message::Follow(Target::Play {
            product: product.map(str::to_owned),
        });
        send(&mut app, play(Some("wow_classic_era")));
        assert_eq!((app.title.id, app.product()), ("wow-classic", "wow_classic_era"));
        assert!(app.launching.is_empty());
        send(&mut app, play(Some("nope")));
        send(&mut app, play(None));
        assert_eq!(app.product(), "wow_classic_era");
    }

    fn present(version: &str) -> Installed {
        Installed::Present {
            root: PathBuf::from("/games/example"),
            version: version.to_owned(),
            unfinished: None,
        }
    }

    fn live(app: &mut App, product: &str, result: Result<&str, &str>) {
        let region = app.settings.region;
        let message = Message::LiveLoaded {
            product: product.to_owned(),
            region,
            result: result.map(|version| Some(version.to_owned())).map_err(str::to_owned),
        };
        send(app, message);
    }

    #[test]
    fn arrows_lead_to_installed_games_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        for product in ["wowf", "fenristest", "s2"] {
            app.installs.insert(product.to_owned(), present("1.0"));
        }
        send(&mut app, Message::SelectTitle("diablo4"));
        // In the order of the favorites, then of the others.
        assert_eq!(app.page, Page::Game);
        let at = |app: &App, step| app.neighbour(step).map(|title| title.id);
        assert_eq!(at(&app, Step::Back), Some("wow-forever"));
        assert_eq!(at(&app, Step::Forward), Some("starcraft2"));
        send(&mut app, Message::SelectTitle("overwatch"));
        assert_eq!(at(&app, Step::Forward), Some("diablo4"));
        send(&mut app, Message::SelectTitle("starcraft2"));
        assert_eq!(at(&app, Step::Forward), None);
        send(&mut app, Message::ToggleFavorite("starcraft2"));
        assert_eq!(at(&app, Step::Forward), Some("wow-forever"));
    }

    fn home(heroes: usize) -> Home {
        let card = |index| HomeCard {
            card: banner(index),
            game: None,
            icon: None,
        };
        Home {
            heroes: (0..heroes).map(card).collect(),
            recommended: vec![card(7)],
            sections: Vec::new(),
            ..Home::default()
        }
    }

    #[test]
    fn the_client_starts_at_home_with_the_cached_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        assert_eq!(app.page, Page::Home);
        send(&mut app, Message::HomeCached(Some(home(3))));
        send(&mut app, Message::TurnHero(Turn::To(1)));
        // The slide showing is loaded first, the others last.
        let images: Vec<_> = app
            .pictures()
            .into_iter()
            .filter(|key| key.slot == Slot::Hero)
            .map(|key| key.image)
            .collect();
        assert_eq!(images, ["banner-1", "banner-2", "banner-0"].map(image));
        send(&mut app, Message::HomeLoaded(Err("offline".to_owned())));
        assert!(matches!(app.home.shown(), home::Shown::Home { stale: true, .. }));
        send(&mut app, Message::RetryHome);
        send(&mut app, Message::HomeLoaded(Ok(home(2))));
        assert!(matches!(app.home.shown(), home::Shown::Home { stale: false, .. }));
        send(&mut app, Message::HeroArrived);
        assert!(app.heroes.clock.since.is_some());
        send(&mut app, Message::HoverHero(0, true));
        assert!(app.heroes.clock.since.is_none());
        send(&mut app, Message::HoverHero(0, false));
        send(&mut app, Message::ShowPage(Page::Library));
        assert!(app.heroes.clock.since.is_none());
    }

    #[test]
    fn the_bar_is_filled_once_with_the_players_games() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        app.installs.insert("exa".to_owned(), present("1"));
        app.settings.installs.insert("s2".to_owned(), PathBuf::from("/games/example"));
        app.installs.insert("s2".to_owned(), Installed::Checking);
        loaded(&mut app, catalog_with_games());
        assert_eq!(app.settings.favorites, None, "the library is refreshing");
        let offline = || Err(AccountError::Other("offline".to_owned()));
        send(&mut app, Message::LibraryRefreshed(offline()));
        assert_eq!(app.settings.favorites, None, "an installation is being read");
        let checked = vec![("s2".to_owned(), present("1"))];
        send(&mut app, Message::InstallsChecked(checked));
        let ids = |app: &App| -> Vec<_> {
            app.favorites().iter().map(|title| title.id).collect()
        };
        assert_eq!(ids(&app), ["bnet-exa", "starcraft2"]);
        assert_eq!(app.favorites()[0].name, "Example Quest");

        let before = Some("bnet-exa");
        send(&mut app, Message::MoveFavorite { id: "starcraft2", before });
        assert_eq!(ids(&app), ["starcraft2", "bnet-exa"]);
        send(&mut app, Message::ToggleFavorite("starcraft2"));
        send(&mut app, Message::ToggleFavorite("bnet-exa"));

        // Emptied is not the same as never filled, also after a restart.
        let saved = Settings::load(&app.paths.settings);
        assert_eq!(saved.favorites, Some(Vec::new()));
        let mut again = App::new(saved, app.paths.clone());
        again.client_window = Some(window::Id::unique());
        open_client(&mut again);
        again.installs = app.installs.clone();
        loaded(&mut again, catalog_with_games());
        send(&mut again, Message::LibraryRefreshed(offline()));
        assert!(ids(&again).is_empty());
    }

    #[test]
    fn games_of_the_publishers_catalog_have_pages() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        loaded(&mut app, catalog_with_games());
        let play = Target::Play { product: Some("exa".to_owned()) };
        send(&mut app, Message::Follow(play));
        assert_eq!((app.page, app.title.id, app.product()), (Page::Game, "bnet-exa", "exa"));
        assert!(app.pages.contains_key("page-exa"));
        assert_eq!(app.primary("exa").label, "Install");

        // One that is not out can neither be located nor looked up.
        send(&mut app, Message::SelectTitle("bnet-soon"));
        assert_eq!(app.primary(app.product()), model::coming_soon());
        send(&mut app, Message::Locate);
        assert!(!app.locating);
        assert!(app.live.keys().all(|(product, _)| product != app.product()));

        // Shown again after a restart, as soon as there is a catalog.
        let saved = Settings::load(&app.paths.settings);
        let mut again = App::new(saved, app.paths.clone());
        loaded(&mut again, catalog_with_games());
        assert_eq!((again.page, again.title.id), (Page::Home, "bnet-soon"));
    }

    #[test]
    fn the_library_is_searched_and_sorted_by_last_launch() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        loaded(&mut app, catalog_with_games());
        send(&mut app, Message::ShowCollection(Collection::All));
        let ids = |app: &App| -> Vec<_> {
            app.covers().iter().map(|entry| entry.title.id).collect()
        };
        assert_eq!(app.sort(), Sort::Featured);
        assert_eq!(ids(&app)[..2], ["bnet-exa", "bnet-soon"]);
        send(&mut app, Message::SelectSort(Sort::LastPlayed));
        assert_eq!(ids(&app)[..2], ["bnet-exa", "bnet-soon"]);
        let started = Message::Launch {
            product: "fenristest".to_owned(),
            event: LaunchEvent::Started,
        };
        send(&mut app, started);
        assert_eq!(ids(&app)[..2], ["diablo4", "bnet-exa"]);
        assert!(Settings::load(&app.paths.settings).last_played["diablo4"] > 0);
        // One that did not start was not played.
        let failed = Message::Launch {
            product: "s2".to_owned(),
            event: LaunchEvent::Failed("example".to_owned()),
        };
        send(&mut app, failed);
        assert_eq!(app.settings.last_played.len(), 1);

        send(&mut app, Message::SelectSort(Sort::Name));
        assert_eq!(ids(&app)[0], "bnet-soon");
        app.installs.insert("fenris".to_owned(), present("1.0"));
        let named = ids(&app);
        send(&mut app, Message::OnlyNotOwned(true));
        assert!(!ids(&app).contains(&"diablo4"), "it is owned");
        assert!(!ids(&app).is_empty() && app.offers_not_owned());
        // The filter keeps the order.
        let left: Vec<_> = named.iter().filter(|id| ids(&app).contains(id)).collect();
        assert_eq!(left, ids(&app).iter().collect::<Vec<_>>());
        send(&mut app, Message::OnlyGamePass(true));
        assert!(ids(&app).is_empty(), "the test catalog has none in Game Pass");
        send(&mut app, Message::OnlyGamePass(false));
        app.installs.clear();
        send(&mut app, Message::ShowCollection(Collection::Installed));
        assert!(!app.offers_not_owned(), "it has only those of the player");
        assert!(app.covers().is_empty());
        // The player's own games keep an order of their own.
        assert_eq!(app.sort(), Sort::LastPlayed);
        send(&mut app, Message::Search("quest".to_owned()));
        assert_eq!(ids(&app), ["bnet-exa"]);
        send(&mut app, Message::ShowCollection(Collection::Installed));
        assert!(app.search.is_empty());
    }

    #[test]
    fn the_pictures_of_games_that_a_filter_shows_are_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        loaded(&mut app, catalog_with_games());
        app.settings.only_game_pass = true;
        send(&mut app, Message::ShowCollection(Collection::All));
        assert!(app.covers().is_empty(), "the test catalog has none in Game Pass");
        send(&mut app, Message::OnlyGamePass(false));
        let covers: Vec<Key> = app.covers().iter().filter_map(|entry| app.cover(entry)).collect();
        assert!(!covers.is_empty());
        // Asked for already, so not again.
        assert!(app.gallery.request(&covers, unix_now()).is_empty());
    }

    #[test]
    fn a_changed_battle_tag_shows_for_the_same_account_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let profile = |id, tag: &str| openbnet_account::Profile {
            account_id: Some(id),
            battle_tag: Some(tag.to_owned()),
        };
        let shown = |app: &App| app.account.as_ref().unwrap().profile.battle_tag.clone();
        // Also when the profile shown did not know its id yet.
        send(&mut app, Message::ProfileRead(Some(profile(42, "Renamed#5678"))));
        assert_eq!(shown(&app).as_deref(), Some("Renamed#5678"));
        send(&mut app, Message::ProfileRead(Some(profile(43, "Stranger#1"))));
        send(&mut app, Message::ProfileRead(None));
        assert_eq!(shown(&app).as_deref(), Some("Renamed#5678"));
    }

    #[test]
    fn account_pages_are_those_of_the_accounts_region() {
        let code = AccountPage::RedeemCode.url(Region::Eu);
        assert_eq!(
            code,
            "https://nydus.battle.net/App/enUS/client/account/claim-code?targetRegion=EU"
        );
        assert!(AccountPage::Gifts.url(Region::Us).ends_with("/inventory/ui?targetRegion=US"));
    }

    #[test]
    fn web_pages_keep_their_pane_until_the_account_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let offline = || Err(AccountError::Other("offline".to_owned()));
        send(&mut app, Message::LibraryRefreshed(offline()));
        // Without a GPU the browser shows it, and the tab says so.
        app.shaders = Some(false);
        let shop = Message::ShowPage(Page::Web(WebPage::Shop));
        send(&mut app, shop.clone());
        assert!(app.no_pane().is_some() && !app.web.is_open());
        if !openbnet_pane::is_installed() {
            return;
        }

        app.shaders = Some(true);
        send(&mut app, shop.clone());
        assert!(app.web.is_open());
        app.web.back = true;
        assert!(app.turns_page(Step::Back).is_none(), "still opening");
        // Elsewhere and back: the same one.
        send(&mut app, Message::ShowPage(Page::Home));
        send(&mut app, shop.clone());
        assert!(app.web.back);

        // Links into the shop go there, others to the browser.
        send(&mut app, Message::ShowPage(Page::Home));
        let url = |url: &str| Message::Follow(Target::Url(url.to_owned()));
        send(&mut app, url("https://news.example/"));
        assert_eq!(app.page, Page::Home);
        send(&mut app, url("https://shop.battle.net/product/example"));
        assert_eq!(app.page, Page::Web(WebPage::Shop));
        // An event has its own tab while there is one.
        let event = events::anniversary();
        send(&mut app, url(&event.url));
        assert_eq!(app.page, Page::Web(WebPage::Shop));
        let always = content::Period { from: 0, until: u64::MAX };
        let mut presentations = Arc::unwrap_or_clone(catalog(&["fenris"]));
        presentations.events = vec![(event, vec![always])];
        app.presentations = Some(Arc::new(presentations));
        send(&mut app, url(&event.url));
        assert_eq!(app.page, Page::Web(WebPage::Promotion(event)));

        // The account's pages from its menu show in the client too, and the
        // shop's tab still begins at the shop.
        let code = AccountPage::RedeemCode;
        send(&mut app, Message::OpenAccountPage(code));
        assert_eq!(app.page, Page::Web(WebPage::Account(code)));
        assert_eq!(app.web.tab, Some(WebPage::Account(code)));
        send(&mut app, Message::ShowPage(Page::Web(WebPage::Shop)));
        assert_eq!(app.web.tab, Some(WebPage::Shop));

        // Out of sight for long enough.
        app.web.hide(1);
        send(&mut app, Message::Tick);
        assert!(!app.web.is_open());
        send(&mut app, shop);
        assert!(app.web.is_open());
        send(&mut app, Message::Renewed(Ok(())));
        // Leaving the shop looked at the library again, which uses the
        // session until it is done.
        while app.account.as_ref().unwrap().refreshing {
            send(&mut app, Message::LibraryRefreshed(offline()));
        }
        assert!(app.account.as_ref().unwrap().can_sign_out());
        send(&mut app, Message::SignOut);
        assert!(app.flow.signing_out() && !app.web.is_open());
        assert_eq!(app.page, Page::Home);
    }

    #[test]
    fn versions_not_published_in_the_region_are_known() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("diablo4"));
        let region = app.settings.region;
        let product = "fenristest".to_owned();
        assert!(app.live.contains_key(&(product.clone(), region)), "asked for");
        assert!(app.is_published(&product));
        send(&mut app, Message::LiveLoaded { product, region, result: Ok(None) });
        assert!(!app.is_published("fenristest"));
        // Elsewhere it may be.
        let other = if region == Region::Eu { Region::Us } else { Region::Eu };
        let _ = app.use_region(other);
        assert!(app.is_published("fenristest"));
    }

    #[test]
    fn the_region_is_the_one_of_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        assert_eq!(app.settings.region, Region::Us);
        let library = |licenses| Library {
            fetched_at: 3,
            entries: Vec::new(),
            skipped: Vec::new(),
            licenses,
        };
        let europe = vec![license("WoW", "WoW1", "EU"), license("WoW", "WoW2", "PTR")];
        app.account.as_mut().unwrap().refreshing = true;
        send(&mut app, Message::LibraryRefreshed(Ok(library(europe))));
        assert_eq!(app.settings.region, Region::Eu);
        // One that does not tell leaves it as it was.
        app.account.as_mut().unwrap().refreshing = true;
        send(&mut app, Message::LibraryRefreshed(Ok(library(Vec::new()))));
        assert_eq!(app.settings.region, Region::Eu);
    }

    #[test]
    fn updates_show_on_the_button_and_the_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.installs = [("fenris".to_owned(), PathBuf::from("/games/example"))].into();
        app.installs.insert("fenris".to_owned(), Installed::Checking);
        let checked = |version| {
            Message::InstallsChecked(vec![("fenris".to_owned(), present(version))])
        };
        send(&mut app, checked("2.5.1"));
        assert_eq!(app.live_version("fenris"), Some(&Live::Loading));
        assert!(!app.has_update("fenris"));
        live(&mut app, "fenris", Ok("2.5.2"));
        assert!(app.has_update("fenris"));
        assert_eq!(app.primary("fenris").label, "Update");
        let card = app.hover_card(catalog::title("diablo4").unwrap());
        assert_eq!(card.details.unwrap().button.label, "Update");

        // A failed check does not unlearn it.
        live(&mut app, "fenris", Err("offline"));
        assert!(app.has_update("fenris"));

        // The tab shows the test realm, which is not installed.
        send(&mut app, Message::SelectVersion("fenristest"));
        assert_eq!(app.hover_card(app.title).details, None);

        // The official client updated it.
        send(&mut app, checked("2.5.2"));
        assert!(!app.has_update("fenris"));
        // Read before the game was located elsewhere: no longer true.
        app.settings.installs.insert("fenris".to_owned(), PathBuf::from("/other"));
        send(&mut app, checked("2.0"));
        assert_eq!(app.installs["fenris"], present("2.5.2"));
    }

    #[test]
    fn the_button_is_ready_again_however_a_game_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.installs.insert("fenris".to_owned(), present("1.0"));
        for end in [
            LaunchEvent::Failed("no umu".to_owned()),
            LaunchEvent::Exited(Ok(0)),
            LaunchEvent::Exited(Ok(1)),
            LaunchEvent::Exited(Err("lost".to_owned())),
        ] {
            send(&mut app, Message::Play("fenris"));
            assert_eq!(app.primary("fenris").label, "Launching…");
            let launch = |event| Message::Launch {
                product: "fenris".to_owned(),
                event,
            };
            send(&mut app, launch(LaunchEvent::Started));
            assert_eq!(app.primary("fenris").label, "Stop");
            // No checkpoint window over the game.
            assert!(app.store.checkpoints_held());
            send(&mut app, launch(end));
            assert_eq!(app.primary("fenris").label, "Play");
            assert!(!app.store.checkpoints_held());
        }
        // Nothing to start.
        send(&mut app, Message::Play("wow"));
        assert!(app.launching.is_empty());
    }

    /// World of Warcraft, installed, with a license chosen, and Battle.net's
    /// services on, which sign games in.
    fn warcraft(dir: &std::path::Path) -> App {
        let mut app = app(dir);
        app.settings.client.online_services = true;
        open_client(&mut app);
        let library = Library {
            fetched_at: 2,
            entries: Vec::new(),
            skipped: Vec::new(),
            licenses: vec![license("WoW", "WoW1", "US"), license("WoW", "WoW2", "US")],
        };
        send(&mut app, Message::LibraryRefreshed(Ok(library)));
        app.installs.insert("wow".to_owned(), present("1.0"));
        let second = license("WoW", "WoW2", "US").key;
        app.settings.licenses.insert("wow".to_owned(), second);
        app
    }

    #[test]
    fn the_editor_runs_beside_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let launch = |key: &str, event| Message::Launch { product: key.to_owned(), event };
        send(&mut app, Message::SelectTitle("starcraft2"));
        assert_eq!(app.product(), "s2");
        // Not without the game it comes with.
        assert_eq!(app.installed_editor("s2"), None);
        send(&mut app, Message::SelectEditor("s2"));
        assert!(!app.shows_editor("s2"));
        assert_eq!(app.installed_editor("d3"), None);

        app.installs.insert("s2".to_owned(), present("1.0"));
        let editor = app.installed_editor("s2").map(|editor| editor.name);
        assert_eq!(editor, Some("StarCraft II: Map Editor"));
        // Chosen in the version menu, the button is the editor's.
        send(&mut app, Message::SelectEditor("s2"));
        assert!(app.shows_editor("s2"));
        assert!(app.licenses().is_empty());
        let key = model::editor_key("s2");
        send(&mut app, Message::Play("s2"));
        send(&mut app, Message::Play("s2"));
        assert_eq!(app.starts, vec![(key.clone(), None)]);
        assert_eq!(app.primary("s2").label, "Launching…");
        let folder = std::path::Path::new("/games/example");
        send(&mut app, launch(&key, LaunchEvent::Folder(programs(folder, "editor"))));
        send(&mut app, launch(&key, LaunchEvent::Started));
        assert_eq!(app.primary("s2").label, "Stop");
        // The game, chosen again, starts beside it.
        send(&mut app, Message::SelectVersion("s2"));
        assert!(!app.shows_editor("s2"));
        assert_eq!(app.primary("s2").label, "Play");
        send(&mut app, Message::Play("s2"));
        assert_eq!(app.starts.last().map(|(product, _)| product.as_str()), Some("s2"));
        send(&mut app, launch("s2", LaunchEvent::Folder(programs(folder, "game"))));
        send(&mut app, launch("s2", LaunchEvent::Started));
        // Each Stop is for its own.
        send(&mut app, Message::Stop("s2"));
        assert_eq!(app.launching.get("s2"), Some(&Launching::Stopping));
        assert_eq!(app.launching.get(&key), Some(&Launching::Running));
        send(&mut app, launch("s2", LaunchEvent::Exited(Ok(0))));
        send(&mut app, Message::SelectEditor("s2"));
        assert_eq!(app.primary("s2").label, "Stop");
        send(&mut app, Message::Stop("s2"));
        assert_eq!(app.launching.get(&key), Some(&Launching::Stopping));
        send(&mut app, launch(&key, LaunchEvent::Exited(Ok(0))));
        assert!(app.launching.is_empty() && app.game_programs.is_empty());
        assert_eq!(app.primary("s2").label, "Play");
    }

    fn programs(folder: &std::path::Path, tag: &str) -> openbnet_runner::running::Programs {
        openbnet_runner::running::Programs { folder: folder.to_owned(), tag: tag.to_owned() }
    }

    #[test]
    fn another_game_account_plays_beside_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let token = || GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        let launch = |key: &str, event| Message::Launch { product: key.to_owned(), event };
        let choose = |app: &mut App, name: &str| {
            app.settings.licenses.insert("wow".to_owned(), license("WoW", name, "US").key);
        };
        // On WoW2, as chosen.
        press_play(&mut app, Found::Token("/helper.exe".into(), token()));
        let folder = std::path::Path::new("/games/wow");
        send(&mut app, launch("wow", LaunchEvent::Folder(programs(folder, "first"))));
        send(&mut app, launch("wow", LaunchEvent::Started));
        assert_eq!(app.primary("wow").label, "Stop");
        // Another account: it can start as well.
        choose(&mut app, "WoW1");
        assert_eq!(app.primary("wow").label, "Play");
        send(&mut app, Message::Play("wow"));
        assert_eq!(app.primary("wow").label, "Launching…");
        let (handoff, license_of) = app.handoff("wow").unwrap();
        let found = Found::Token("/helper.exe".into(), token());
        send(&mut app, Message::LoginFound("wow", handoff, license_of, found));
        let (_, Some(login)) = &app.starts[1] else { panic!("not signed in") };
        assert_eq!(login.license.name, "WoW1");
        let second = model::instance_key("wow", &license("WoW", "WoW1", "US").key);
        assert_eq!(app.launching.get(&second), Some(&Launching::Starting));
        send(&mut app, launch(&second, LaunchEvent::Folder(programs(folder, "second"))));
        send(&mut app, launch(&second, LaunchEvent::Started));
        assert_eq!(app.primary("wow").label, "Stop");
        choose(&mut app, "WoW2");
        assert_eq!(app.primary("wow").label, "Stop");
        // Not a third time on the same one.
        send(&mut app, Message::Play("wow"));
        assert_eq!(app.starts.len(), 2);
        // Stop is for the account chosen: the other goes on.
        send(&mut app, Message::Stop("wow"));
        assert_eq!(app.launching.get("wow"), Some(&Launching::Stopping));
        assert_eq!(app.launching.get(&second), Some(&Launching::Running));
        send(&mut app, launch("wow", LaunchEvent::Exited(Ok(0))));
        assert_eq!(app.primary("wow").label, "Play");
        assert!(app.is_running("wow") && app.in_game());
        choose(&mut app, "WoW1");
        assert_eq!(app.primary("wow").label, "Stop");
        send(&mut app, Message::Stop("wow"));
        assert_eq!(app.launching.get(&second), Some(&Launching::Stopping));
        send(&mut app, launch(&second, LaunchEvent::Exited(Ok(0))));
        assert!(app.launching.is_empty() && app.game_programs.is_empty());
    }

    #[test]
    fn a_game_account_plays_in_one_world_of_warcraft_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        app.installs.insert("wowf".to_owned(), present("1.0"));
        let key = |name: &str| license("WoW", name, "US").key;
        let choose = |app: &mut App, product: &str, name: &str| {
            app.settings.licenses.insert(product.to_owned(), key(name));
        };
        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        press_play(&mut app, Found::Token("/helper.exe".into(), token.clone()));
        let launch = |event| Message::Launch { product: "wow".to_owned(), event };
        send(&mut app, launch(LaunchEvent::Started));
        // WoW2 plays World of Warcraft: not WoW: Forever as well.
        choose(&mut app, "wowf", "WoW2");
        assert_eq!(app.primary("wowf").press, None);
        send(&mut app, Message::Play("wowf"));
        assert!(!app.is_running("wowf"));
        // WoW1 can.
        choose(&mut app, "wowf", "WoW1");
        assert_eq!(app.primary("wowf").press, Some(Press::Play));
        send(&mut app, Message::Play("wowf"));
        let (handoff, license_of) = app.handoff("wowf").unwrap();
        let found = Found::Token("/helper.exe".into(), token);
        send(&mut app, Message::LoginFound("wowf", handoff, license_of, found));
        let (product, Some(login)) = &app.starts[1] else { panic!("not signed in") };
        assert_eq!((product.as_str(), login.license.name.as_str()), ("wowf", "WoW1"));
        // Once the other has ended, WoW2 is free again.
        send(&mut app, launch(LaunchEvent::Exited(Ok(0))));
        choose(&mut app, "wowf", "WoW2");
        assert_eq!(app.primary("wowf").label, "Play");
        assert_eq!(app.primary("wowf").press, Some(Press::Play));
    }

    #[test]
    fn play_waits_for_the_licenses_after_signing_in() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        for answered in [true, false] {
            let account = app.account.as_mut().unwrap();
            let library = account.library.take().unwrap();
            let _ = app.refresh_library();
            send(&mut app, Message::Play("wow"));
            assert_eq!(app.primary("wow").label, "Launching…");
            assert!(app.starts.is_empty());
            let result = if answered { Ok(library) } else { Err(AccountError::SignedOut) };
            send(&mut app, Message::LibraryRefreshed(result));
            assert!(app.play_later.is_none());
            // Without an answer the game still starts, with its own login.
            assert_eq!(app.starts.len(), usize::from(!answered));
            app.launching.clear();
        }
    }

    #[test]
    fn diablo4_is_signed_in_on_its_only_license() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        assert!(!app.signs_in("fenris"), "not owned");
        let mut diablo = license("Fen", "", "GLOBAL");
        diablo.title = Some("diablo4".to_owned());
        let library = Library {
            fetched_at: 3,
            entries: Vec::new(),
            skipped: Vec::new(),
            licenses: vec![license("WoW", "WoW1", "US"), diablo],
        };
        app.account.as_mut().unwrap().library = Some(library);
        assert_eq!(app.handoff("fenris").unwrap().0, Handoff::DiabloIv);
        assert!(!app.signs_in("fenristest"), "test realms have accounts of their own");
        assert_eq!(app.handoff("wow").unwrap().0, Handoff::WorldOfWarcraft);
    }

    #[test]
    fn diablo2_is_played_in_the_region_chosen_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let mut diablo = license("OSI", "", "GLOBAL");
        diablo.title = Some("diablo2r".to_owned());
        let library = app.account.as_mut().unwrap().library.as_mut().unwrap();
        library.licenses.push(diablo);
        send(&mut app, Message::SelectTitle("diablo2r"));
        assert_eq!(app.told_region(), None, "not installed");
        app.installs.insert("osi".to_owned(), present("1.0"));

        // The account's, until another is chosen.
        app.settings.region = Region::Tw;
        assert_eq!(app.told_region(), Some(Region::Kr));
        app.settings.region = Region::Us;
        assert_eq!(app.handoff("osi").unwrap().1.region, "US");
        send(&mut app, Message::SelectRegion(Region::Eu));
        assert_eq!(app.told_region(), Some(Region::Eu));
        assert_eq!(app.handoff("osi").unwrap().1.region, "EU");
        assert_eq!(Settings::load(&app.paths.settings).game_regions["osi"], Region::Eu);
        // It is nobody else's, not even the test realm's.
        assert_eq!(app.settings.region, Region::Us);
        assert_eq!(app.game_region("osit"), Some(Region::Us));
        assert_eq!((app.game_region("d2"), app.game_region("wow")), (None, None));
        // Without Battle.net's services, nothing tells the game.
        let (title, _) = app.shelf.title_for_product("osi").unwrap();
        let by_hand = |app: &App| app.launch_request(title, "osi", PathBuf::new(), None).by_hand;
        assert!(!by_hand(&app));
        app.settings.client.online_services = false;
        assert_eq!(app.told_region(), None);
        assert!(by_hand(&app), "nor does it get arguments");
        app.settings.client.online_services = true;
        send(&mut app, Message::SelectVersion("d2"));
        send(&mut app, Message::SelectRegion(Region::Kr));
        assert!(!app.settings.game_regions.contains_key("d2"));
    }

    #[test]
    fn the_originals_are_not_played_as_their_remasters() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let remaster = |program, title: &str| {
            let title = Some(title.to_owned());
            openbnet_account::License { title, ..license(program, "", "GLOBAL") }
        };
        let library = app.account.as_mut().unwrap().library.as_mut().unwrap();
        library.licenses.push(remaster("W1R", "warcraft1r"));
        library.licenses.push(remaster("W2R", "warcraft2r"));
        let entry = |title: &str| openbnet_account::Owned {
            title: Some(title.to_owned()),
            name: "Example".to_owned(),
            evidence: openbnet_account::Evidence::GameAccount,
            status: None,
            region: None,
        };
        library.entries.extend([entry("warcraft1r"), entry("warcraft2r"), entry("diablo")]);
        assert_eq!(app.handoff("w2r").unwrap().1.program, "W2R");
        // Diablo is played on classic Battle.net.
        for old in ["w2bn", "war1", "drtl", "drtl2", "d2"] {
            assert!(app.handoff(old).is_none() && !app.signs_in(old), "{old}");
        }
        // Each has versions of its own, and an update is only for one.
        app.installs.insert("w2r".to_owned(), present("1.0.2.3117"));
        app.installs.insert("w2bn".to_owned(), present("2.0.2"));
        let live = |app: &mut App, product: &str, version: &str| {
            let lookup = (product.to_owned(), app.settings.region);
            app.live.insert(lookup, Live::Ready(version.to_owned()));
        };
        live(&mut app, "w2r", "1.0.2.3117");
        live(&mut app, "w2bn", "2.0.2");
        assert!(app.updates().is_empty());
        live(&mut app, "w2bn", "2.0.3");
        assert_eq!(app.updates(), ["w2bn"]);
        live(&mut app, "w2bn", "2.0.2");
        live(&mut app, "w2r", "1.0.3.1");
        assert_eq!(app.updates(), ["w2r"]);
        // It was a version of the remaster once, and may have been shown last.
        app.settings.variants.insert("warcraft2r".to_owned(), "w2bn".to_owned());
        send(&mut app, Message::SelectTitle("warcraft2r"));
        assert_eq!(app.product(), "w2r");
        send(&mut app, Message::SelectTitle("bnet-w2"));
        assert_eq!(app.product(), "w2bn");
        assert!(app.collection(Collection::Mine).iter().any(|it| it.title.id == "bnet-w2"));
    }

    #[test]
    fn a_game_with_ricochet_cannot_be_installed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let game = openbnet_content::Game {
            id: "NINA".to_owned(),
            name: "An Outside Game".to_owned(),
            products: vec!["nina".to_owned()],
            ..Default::default()
        };
        app.shelf.update(&[game], |_| None);
        let primary = app.primary("nina");
        assert_eq!((primary.label, primary.press), ("Not Compatible", None));
        let _ = app.update(Message::Install("nina"));
        assert!(app.install.is_none());
        // Not even when Game Pass includes it.
        let game = openbnet_content::Game {
            id: "NINA".to_owned(),
            name: "An Outside Game".to_owned(),
            products: vec!["nina".to_owned()],
            game_pass: true,
            ..Default::default()
        };
        app.shelf.update(&[game], |_| None);
        app.game_pass.insert(shelf::intern(&shelf::outside_id("NINA")), GamePass::Given);
        assert_eq!(app.primary("nina").press, None);
        let _ = app.update(Message::Install("nina"));
        assert!(app.install.is_none());
    }

    #[test]
    fn ownership_goes_before_game_pass_and_without_it_game_pass_decides() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let game = openbnet_content::Game {
            id: "ARK".to_owned(),
            name: "An Outside Game".to_owned(),
            products: vec!["ark".to_owned()],
            game_pass: true,
            ..Default::default()
        };
        app.shelf.update(&[game], |_| None);
        let owned = |evidence| openbnet_account::Owned {
            title: None,
            name: "An Outside Game™".to_owned(),
            evidence,
            status: Some("Good".to_owned()),
            region: Some("GLOBAL".to_owned()),
        };
        let library = |entries| Library {
            fetched_at: 3,
            entries,
            skipped: Vec::new(),
            licenses: Vec::new(),
        };
        // In Game Pass, which says so whoever has it.
        assert!(app.shows_game_pass("ark"));
        // Playing it through Game Pass made a game account.
        let played = vec![owned(openbnet_account::Evidence::GameAccount)];
        app.account.as_mut().unwrap().library = Some(library(played.clone()));
        assert!(app.shows_game_pass("ark"));
        // Not bought, and without Game Pass: it cannot be installed.
        assert_eq!(app.primary("ark").press, None);
        let id = shelf::intern(&shelf::outside_id("ARK"));
        send(&mut app, Message::GamePassChecked(id, GamePass::Refused));
        assert_eq!(app.primary("ark").press, None);
        send(&mut app, Message::GamePassChecked(id, GamePass::Given));
        assert_eq!(app.primary("ark").press, Some(Press::Install));
        assert!(app.only_through_game_pass("ark") && app.shows_game_pass("ark"));
        // Bought, it no longer says so.
        let mut bought = played;
        bought.push(owned(openbnet_account::Evidence::Purchase));
        app.account.as_mut().unwrap().library = Some(library(bought));
        assert!(app.shows_game_pass("ark") && !app.only_through_game_pass("ark"));
        app.game_pass.clear();
        assert_eq!(app.primary("ark").press, Some(Press::Install), "owned goes before Game Pass");
    }

    #[test]
    fn a_game_in_game_pass_is_installed_and_signed_in_without_a_license() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let game = |game_pass| openbnet_content::Game {
            id: "ARK".to_owned(),
            name: "An Outside Game".to_owned(),
            products: vec!["ark".to_owned()],
            game_pass,
            ..Default::default()
        };
        app.shelf.update(&[game(false)], |_| None);
        assert_eq!(app.primary("ark").press, None, "the account does not have it");
        assert!(app.handoff("ark").is_none());

        app.shelf.update(&[game(true)], |_| None);
        assert_eq!(app.primary("ark").press, None, "nothing says the account may play it");
        // Battle.net's services are off, so the login server is not asked.
        let id = shelf::intern(&shelf::outside_id("ARK"));
        app.settings.client.online_services = false;
        send(&mut app, Message::SelectTitle(id));
        assert!(app.game_pass.is_empty());
        // With them on, it is, once.
        app.settings.client.online_services = true;
        send(&mut app, Message::SelectTitle(id));
        assert_eq!(app.game_pass.get(id), Some(&GamePass::Asking));

        send(&mut app, Message::GamePassChecked(id, GamePass::Refused));
        assert_eq!(app.primary("ark").press, None, "the login server refused");
        send(&mut app, Message::GamePassChecked(id, GamePass::Given));
        assert_eq!(app.primary("ark").press, Some(Press::Install));
        assert!(app.only_through_game_pass("ark") && app.button_hint("ark").is_none());
        let (handoff, license) = app.handoff("ark").unwrap();
        assert_eq!((handoff.program().as_str(), license.region.as_str()), ("ARK", "GLOBAL"));
        // Its page has Install, not the shop's choice of products.
        assert_eq!(app.product(), "ark");
        assert!(app.starter().is_none());
        // Once installed it is still signed in: that it is there does not
        // make it the account's own.
        app.installs.insert("ark".to_owned(), present("1.0"));
        assert_eq!(app.primary("ark").press, Some(Press::Play));
        assert!(app.only_through_game_pass("ark") && app.handoff("ark").is_some());
    }

    #[test]
    fn a_game_of_the_publishers_catalog_is_signed_in_on_its_license() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let game = openbnet_content::Game {
            id: "LAZR".to_owned(),
            name: "An Outside Game".to_owned(),
            products: vec!["lazr".to_owned(), "lazr-test".to_owned()],
            ..Default::default()
        };
        app.shelf.update(&[game], |_| None);
        assert!(app.handoff("lazr").is_none());
        let library = app.account.as_mut().unwrap().library.as_mut().unwrap();
        library.licenses.push(license("LAZR", "", "US"));
        let (handoff, license) = app.handoff("lazr").unwrap();
        assert_eq!((handoff.program().as_str(), license.region.as_str()), ("LAZR", "US"));
        assert!(app.could_sign_in("lazr") && !app.could_sign_in("lazr-test"));

        // One of no region, as Call of Duty's are, is played in the client's.
        app.settings.region = Region::Eu;
        let library = app.account.as_mut().unwrap().library.as_mut().unwrap();
        library.licenses.last_mut().unwrap().region.clear();
        let (_, license) = app.handoff("lazr").unwrap();
        assert_eq!(license.region, "EU");
    }

    /// Presses Play; openbnet has the helper but maybe no token.
    fn press_play(app: &mut App, found: Found) {
        send(app, Message::Play("wow"));
        assert_eq!(app.primary("wow").label, "Launching…");
        assert!(app.starts.is_empty(), "not before it is known how");
        let (handoff, license) = app.handoff("wow").unwrap();
        send(app, Message::LoginFound("wow", handoff, license, found));
    }

    fn no_token() -> Found {
        Found::NoToken("/helper.exe".into())
    }

    #[test]
    fn a_game_with_a_token_starts_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        press_play(&mut app, Found::Token("/helper.exe".into(), token.clone()));
        let (product, Some(login)) = &app.starts[0] else {
            panic!("not signed in");
        };
        assert_eq!((product.as_str(), login.license.name.as_str()), ("wow", "WoW2"));
        assert!(login.token == token && app.game_sign_in.is_none());
        let message = format!("{:?}", Message::GameSignedIn(Ok(token)));
        assert!(!message.contains("EXAMPLE-TOKEN"));

        // Unless the user does not want that.
        app.launching.clear();
        assert!(app.signs_in("wow"));
        send(&mut app, Message::PlayWithoutLogin("wow"));
        assert_eq!(app.starts[1], ("wow".to_owned(), None));
    }

    #[test]
    fn a_game_without_a_token_asks_to_sign_in_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        let _ = app.refresh_library();
        press_play(&mut app, no_token());
        assert_eq!(app.primary("wow").label, "Sign in to World of Warcraft");
        // The refresh uses the session, so the window waits for it.
        assert!(!app.game_sign_in.as_ref().unwrap().open);
        refuse_library(&mut app);
        assert!(app.game_sign_in.as_ref().unwrap().open);
        // And nothing else uses the session from now on.
        send(&mut app, Message::SignInAgain);
        let _ = app.refresh_library();
        send(&mut app, Message::SignOut);
        app.last_renewal = None;
        send(&mut app, Message::Tick);
        let account = app.account.as_ref().unwrap();
        assert!(account.needs_sign_in && !account.refreshing && !account.renewing);
        assert!(app.client_window.is_some() && !app.flow.signing_out());

        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        send(&mut app, Message::GameSignedIn(Ok(token)));
        assert_eq!(app.starts.len(), 1);
        assert!(app.starts[0].1.is_some());
        let account = app.account.as_ref().unwrap();
        assert!(!account.needs_sign_in && account.refreshing);
        assert!(app.toasts.is_empty());
    }

    #[test]
    fn a_game_sign_in_drops_the_page_of_the_old_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        app.web.restart(WebPage::Shop);
        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        press_play(&mut app, no_token());
        assert!(app.web.is_open());
        send(&mut app, Message::GameSignedIn(Ok(token)));
        assert!(!app.web.is_open());
    }

    #[test]
    fn a_game_sign_in_that_fails_starts_nothing() {
        for (error, says) in [
            (AccountError::BrowserClosed, None),
            (AccountError::Cancelled, None),
            (AccountError::OtherAccount, Some("different Battle.net account")),
            (AccountError::Other("offline".to_owned()), Some("offline")),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = warcraft(dir.path());
            press_play(&mut app, no_token());
            let sent = app.notices.len();
            send(&mut app, Message::GameSignedIn(Err(error)));
            assert!(app.starts.is_empty() && app.game_sign_in.is_none());
            assert_eq!(app.primary("wow").label, "Play");
            assert!(app.account.as_ref().unwrap().can_sign_out());
            assert_eq!(app.notices.len() - sent, usize::from(says.is_some()));
            if let Some(says) = says {
                assert!(app.notices[sent].contains(says), "{}", app.notices[sent]);
            }
        }
    }

    #[test]
    fn a_token_that_cannot_be_read_starts_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        press_play(&mut app, Found::Failed("the keyring is locked".to_owned()));
        assert!(app.starts.is_empty() && app.game_sign_in.is_none());
        assert_eq!(app.primary("wow").label, "Play");
        assert!(app.notices[0].contains("keyring is locked"));
        assert!(app.signs_in("wow"));
    }

    #[test]
    fn a_game_without_a_login_starts_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        press_play(&mut app, Found::NotGiven);
        assert!(app.game_sign_in.is_none(), "the user is signed in");
        assert_eq!(app.starts, [("wow".to_owned(), None)]);
        assert!(app.notices[0].contains("log in inside the game"));
    }

    #[test]
    fn a_game_sign_in_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        press_play(&mut app, no_token());
        let cancel = app.game_sign_in.as_ref().unwrap().cancel.clone();
        send(&mut app, Message::CancelGameSignIn);
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(app.primary("wow").label, "Play");
        assert!(!app.account.as_ref().unwrap().can_sign_out(), "still closing");
        // It was done just before: the token is kept but nothing starts.
        let token = GameToken::parse("EXAMPLE-TOKEN-FOR-ONE-LAUNCH").unwrap();
        send(&mut app, Message::GameSignedIn(Ok(token)));
        assert!(app.starts.is_empty() && app.game_sign_in.is_none());

        // While it waits for its turn, there is no window to wait for.
        press_play(&mut app, no_token());
        assert!(!app.game_sign_in.as_ref().unwrap().open);
        send(&mut app, Message::CancelGameSignIn);
        refuse_library(&mut app);
        assert!(app.game_sign_in.is_none());
    }

    #[test]
    fn without_battle_net_s_services_a_game_asks_for_the_login_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        app.settings.client.online_services = false;
        // It would be signed in, which the game's page says.
        assert!(app.could_sign_in("wow") && !app.signs_in("wow"));
        send(&mut app, Message::Play("wow"));
        // At once, and nobody was asked for a token.
        assert_eq!(app.starts, [("wow".to_owned(), None)]);
        assert!(app.game_sign_in.is_none());
    }

    #[test]
    fn battle_net_s_services_are_off_until_the_user_has_read_what_they_mean() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let on = |app: &App| (app.settings.client.online_services, app.store.uses_services());
        assert_eq!(on(&app), (false, false));
        assert!(!app.may_connect());

        // The box only asks.
        let tick = |on| Message::ClientOption(ClientOption::OnlineServices(on));
        send(&mut app, tick(true));
        assert!(app.services_asked && on(&app) == (false, false));
        for refuse in [Message::ConfirmServices(false), Message::Escape] {
            send(&mut app, refuse);
            assert!(!app.services_asked && on(&app) == (false, false));
            send(&mut app, tick(true));
        }
        send(&mut app, Message::ConfirmServices(true));
        assert!(!app.services_asked && on(&app) == (true, true));
        assert!(app.may_connect());
        assert!(Settings::load(&app.paths.settings).client.online_services, "saved");
        // An answer nobody asked for switches nothing on.
        send(&mut app, tick(false));
        send(&mut app, Message::ConfirmServices(true));
        assert_eq!(on(&app), (false, false));

        // Off needs no question, and takes what they showed along.
        send(&mut app, tick(true));
        send(&mut app, Message::ConfirmServices(true));
        app.friends = Some(Vec::new());
        app.friends_need_sign_in = true;
        send(&mut app, tick(false));
        assert_eq!(on(&app), (false, false));
        assert!(app.friends.is_none() && !app.friends_need_sign_in && !app.may_connect());
        assert!(!Settings::load(&app.paths.settings).client.online_services);

        // "Reset to Defaults" is off as well.
        send(&mut app, tick(true));
        send(&mut app, Message::ConfirmServices(true));
        send(&mut app, Message::ResetSettings);
        assert_eq!(on(&app), (false, false));
    }

    #[test]
    fn a_sign_in_somewhere_else_leaves_it_to_the_user_to_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let elsewhere = || Message::Social(link::Update::SignedInElsewhere);
        send(&mut app, elsewhere());
        assert!(!app.signed_in_elsewhere, "not with the services off");
        app.settings.client.online_services = true;
        app.friends = Some(Vec::new());
        send(&mut app, elsewhere());
        assert!(app.signed_in_elsewhere && app.elsewhere_asked);
        assert!(app.link.is_none() && app.friends.is_none());
        // Closing the question is staying offline.
        send(&mut app, Message::Escape);
        assert!(app.signed_in_elsewhere && !app.elsewhere_asked);
        send(&mut app, Message::GoOnline);
        assert!(!app.signed_in_elsewhere);
        send(&mut app, elsewhere());
        send(&mut app, Message::StayOffline);
        assert!(app.signed_in_elsewhere && !app.elsewhere_asked);
        app.disconnect();
        assert!(!app.signed_in_elsewhere, "gone with the account");
    }

    #[test]
    fn a_login_the_server_does_not_take_asks_to_sign_in_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        // Not while the services are off: nothing was asked then.
        send(&mut app, Message::Social(link::Update::SignedOut));
        assert!(!app.friends_need_sign_in);
        app.settings.client.online_services = true;
        send(&mut app, Message::Social(link::Update::SignedOut));
        assert!(app.friends_need_sign_in && app.link.is_none());
    }

    #[test]
    fn the_client_opens_once_the_login_server_took_the_login() {
        let start = |services: bool| {
            let dir = tempfile::tempdir().unwrap();
            let mut app = app(dir.path());
            app.settings.client.online_services = services;
            app.client_window = None;
            let profile = Some(someone("Example#1"));
            send(&mut app, Message::AccountLoaded(Ok(SavedAccount { profile, library: None })));
            send(&mut app, Message::SessionChecked(Ok(())));
            (dir, app)
        };
        assert!(start(false).1.client_window.is_some(), "nothing to wait for");

        // Refused: the sign-in page, and the client never opened.
        let (_dir, mut app) = start(true);
        assert!(app.client_window.is_none() && app.login_window.is_some());
        send(&mut app, Message::Social(link::Update::SignedOut));
        assert!(app.client_window.is_none() && app.login_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
        send(&mut app, Message::LoginWaited);
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
        // Signed in to the site only, as the login server was out of reach:
        // the panel says so, rather than asking again and again.
        let result = Ok(someone("Example#1"));
        send(&mut app, Message::SignInFinished { surface: Surface::Window, result });
        assert!(app.client_window.is_some());
        send(&mut app, Message::Social(link::Update::SignedOut));
        assert!(app.client_window.is_some() && app.friends_need_sign_in);

        // Taken, or no answer, which says nothing about the login.
        for answer in [
            Message::Social(link::Update::SignedIn),
            Message::Social(link::Update::Unreachable),
            Message::LoginWaited,
        ] {
            let (_dir, mut app) = start(true);
            send(&mut app, answer);
            assert!(app.client_window.is_some() && app.login_window.is_none());
        }
        // Switched off in the settings of the login window meanwhile.
        let (_dir, mut app) = start(true);
        app.settings.client.online_services = false;
        let _ = app.apply_services();
        assert!(app.client_window.is_some());
    }

    #[test]
    fn games_openbnet_cannot_sign_in_start_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        press_play(&mut app, Found::NoHelper);
        assert_eq!(app.starts, [("wow".to_owned(), None)]);
        assert!(app.notices.iter().any(|text| text.contains("openbnet-gamelogin.exe")));
        assert!(!app.signs_in("wow"));

        let mut app = warcraft(dir.path());
        press_play(&mut app, no_token());
        let error = AccountError::NoWindow("no display".to_owned());
        send(&mut app, Message::GameSignedIn(Err(error)));
        assert_eq!(app.starts, [("wow".to_owned(), None)]);

        // No license is known, or the game has no such login.
        let mut app = warcraft(dir.path());
        app.account.as_mut().unwrap().library = None;
        send(&mut app, Message::Play("wow"));
        app.installs.insert("fenris".to_owned(), present("1.0"));
        send(&mut app, Message::Play("fenris"));
        assert_eq!(app.starts, [("wow".to_owned(), None), ("fenris".to_owned(), None)]);
    }

    #[test]
    fn a_refused_login_is_announced() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = warcraft(dir.path());
        app.launching.insert("wow".to_owned(), Launching::Running);
        let launch = |event| Message::Launch { product: "wow".to_owned(), event };
        send(&mut app, launch(LaunchEvent::Refused(Handoff::WorldOfWarcraft)));
        assert!(app.is_running("wow"));
        assert_eq!(app.notices, ["World of Warcraft did not accept its login"]);
        send(&mut app, launch(LaunchEvent::Exited(Ok(0))));
        assert_eq!(app.primary("wow").label, "Play");
    }

    #[test]
    fn announcements_are_new_until_seen_and_there_until_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let card = |index| HomeCard {
            card: banner(index),
            game: None,
            icon: None,
        };
        let shown = |app: &App| -> Vec<String> {
            app.whats_new().map(|card| card.card.id.clone()).collect()
        };
        send(&mut app, Message::WhatsNewLoaded(Ok(vec![card(1), card(2)])));
        assert!(app.has_unseen_news());
        assert!(app.pictures().iter().any(|key| key.image == image("banner-2")));
        send(&mut app, Message::ToggleMenu(Menu::WhatsNew));
        assert!(!app.has_unseen_news());
        assert_eq!(shown(&app), ["1", "2"]);
        send(&mut app, Message::ClearWhatsNew);
        assert!(shown(&app).is_empty());
        send(&mut app, Message::CloseMenu);

        // One more comes and one goes.
        send(&mut app, Message::WhatsNewLoaded(Ok(vec![card(3), card(2)])));
        assert_eq!(shown(&app), ["3"]);
        assert!(app.has_unseen_news());
        let saved = Settings::load(&app.paths.settings);
        assert!(saved.cleared_news.iter().eq(["2"]) && saved.seen_news.iter().eq(["2"]));
        send(&mut app, Message::WhatsNewLoaded(Err("offline".to_owned())));
        assert_eq!(shown(&app), ["3"]);
    }

    #[test]
    fn a_game_shows_its_own_alert() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.presentations = Some(catalog(&["fenris", "wow"]));
        let loaded = |product: &str, result| Message::AlertLoaded {
            address: format!("alert-{product}"),
            result,
        };
        send(&mut app, loaded("fenris", Ok(Some("Maintenance at 5".to_owned()))));
        send(&mut app, loaded("wow", Ok(None)));
        send(&mut app, Message::SelectTitle("diablo4"));
        assert_eq!(app.alert(), Some("Maintenance at 5"));
        send(&mut app, loaded("fenris", Err("offline".to_owned())));
        assert_eq!(app.alert(), Some("Maintenance at 5"));
        send(&mut app, loaded("fenris", Ok(None)));
        assert_eq!(app.alert(), None);
    }

    #[test]
    fn notices_the_desktop_does_not_show_become_toasts() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let failed = |text: &str| {
            let notice = Notice::new(Tone::Error, text);
            Message::Notified(Outcome::Failed(notice, "no service".to_owned()))
        };
        send(&mut app, failed("one"));
        send(&mut app, failed("two"));
        assert_eq!(app.toasts.len(), 2);
        let first = app.toasts[0].id;
        send(&mut app, Message::CloseToast(first));
        assert_eq!(app.toasts[0].notice.text, "two");
        // Its timer runs out after it was closed by hand.
        send(&mut app, Message::CloseToast(first));
        assert_eq!(app.toasts.len(), 1);
    }

    fn someone(battle_tag: &str) -> Profile {
        Profile {
            account_id: None,
            battle_tag: Some(battle_tag.to_owned()),
        }
    }

    /// The site refuses the session once more than it may.
    fn refuse_library(app: &mut App) {
        app.account.as_mut().unwrap().refused = model::REFUSALS - 1;
        send(app, Message::LibraryRefreshed(Err(AccountError::SignedOut)));
    }

    /// As at a start with a saved account, whose library is refreshing.
    fn open_client(app: &mut App) {
        let library = Library {
            fetched_at: 1,
            entries: Vec::new(),
            skipped: Vec::new(),
            licenses: Vec::new(),
        };
        let saved = SavedAccount {
            profile: Some(someone("Example#1")),
            library: Some(library),
        };
        app.client_window = None;
        send(app, Message::AccountLoaded(Ok(saved)));
        assert!(app.client_window.is_none() && app.login_window.is_some());
        send(app, Message::SessionChecked(Ok(())));
        if app.settings.client.online_services {
            send(app, Message::Social(link::Update::SignedIn));
        }
        assert!(app.client_window.is_some() && app.login_window.is_none());
        assert!(app.account.as_ref().unwrap().refreshing);
    }

    #[test]
    fn the_session_is_renewed_when_nothing_else_uses_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.client.online_services = true;
        open_client(&mut app);
        let offline = || Err(AccountError::Other("offline".to_owned()));
        send(&mut app, Message::LibraryRefreshed(offline()));
        let renewing = |app: &App| app.account.as_ref().unwrap().renewing;

        app.last_renewal = Some(unix_now());
        send(&mut app, Message::Tick);
        assert!(!renewing(&app), "not due");
        app.last_renewal = Some(unix_now() - updates::KEEP_ALIVE_EVERY);
        send(&mut app, Message::Tick);
        assert!(renewing(&app));
        send(&mut app, Message::SignOut);
        assert!(!app.flow.signing_out());
        send(&mut app, Message::Renewed(Err(AccountError::Other("offline".to_owned()))));
        assert!(!renewing(&app));
        assert!(app.toasts.is_empty());

        // Again at the next ticks, and now the site refuses it. The client
        // stays until that is certain.
        for _ in 0..model::REFUSALS {
            assert!(app.client_window.is_some());
            send(&mut app, Message::Tick);
            assert!(renewing(&app));
            send(&mut app, Message::Renewed(Err(AccountError::SignedOut)));
        }
        assert!(app.account.as_ref().unwrap().needs_sign_in);
        assert!(app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
        app.last_renewal = None;
        send(&mut app, Message::Tick);
        assert!(!renewing(&app), "needs a sign-in first");
    }

    #[test]
    fn the_client_only_shows_while_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.client.online_services = true;
        let finished = |result| Message::SignInFinished {
            surface: Surface::Window,
            result,
        };
        open_client(&mut app);
        app.page = Page::Web(WebPage::Shop);
        refuse_library(&mut app);
        assert!(app.client_window.is_none() && app.login_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);

        // The same account keeps its library while that is refreshed.
        send(&mut app, finished(Ok(someone("Example#1"))));
        let account = app.account.clone().unwrap();
        assert!(account.refreshing && account.library.is_some() && !account.needs_sign_in);
        assert!(app.client_window.is_some() && app.page == Page::Web(WebPage::Shop));

        // Another one starts without.
        refuse_library(&mut app);
        send(&mut app, finished(Ok(someone("Other#2"))));
        let account = app.account.as_ref().unwrap();
        assert_eq!(account.profile, someone("Other#2"));
        assert!(account.refreshing && account.library.is_none());

        // Not signing in ends openbnet.
        refuse_library(&mut app);
        send(&mut app, finished(Err(AccountError::BrowserClosed)));
        assert!(app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::Exiting);
    }

    #[test]
    fn offline_an_ended_session_leaves_the_client_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        assert!(!app.settings.client.online_services);
        open_client(&mut app);
        send(&mut app, Message::LibraryRefreshed(Err(AccountError::Other("offline".to_owned()))));
        for _ in 0..model::REFUSALS {
            app.last_renewal = Some(unix_now() - updates::KEEP_ALIVE_EVERY);
            send(&mut app, Message::Tick);
            send(&mut app, Message::Renewed(Err(AccountError::SignedOut)));
        }
        let account = app.account.as_ref().unwrap();
        assert!(account.needs_sign_in, "refused {}", account.refused);
        assert!(app.client_window.is_some() && app.login_window.is_none());
        assert!(!app.signed_in(), "nothing asks the site any more");
        // "Log In" in the menu still signs in again.
        send(&mut app, Message::SignInAgain);
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
    }

    #[test]
    fn offline_a_session_that_ended_meanwhile_still_opens_the_client() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = self::app(dir.path());
        app.client_window = None;
        let saved = SavedAccount { profile: Some(someone("Example#1")), library: None };
        send(&mut app, Message::AccountLoaded(Ok(saved.clone())));
        send(&mut app, Message::SessionChecked(Err(AccountError::Lapsed)));
        assert!(app.client_window.is_some() && app.login_window.is_none());
        assert!(app.account.as_ref().unwrap().needs_sign_in);

        // Signed out on purpose, it asks for a sign-in.
        let dir = tempfile::tempdir().unwrap();
        let mut app = self::app(dir.path());
        app.client_window = None;
        send(&mut app, Message::AccountLoaded(Ok(saved.clone())));
        send(&mut app, Message::SessionChecked(Err(AccountError::SignedOut)));
        assert!(app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);

        // With the services on, a lapsed one too.
        let dir = tempfile::tempdir().unwrap();
        let mut app = self::app(dir.path());
        app.settings.client.online_services = true;
        app.client_window = None;
        send(&mut app, Message::AccountLoaded(Ok(saved)));
        send(&mut app, Message::SessionChecked(Err(AccountError::Lapsed)));
        assert!(app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
    }

    #[test]
    fn a_refused_session_at_the_start_never_shows_the_client() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.client.online_services = true;
        app.client_window = None;
        let saved = SavedAccount {
            profile: Some(someone("Example#1")),
            library: None,
        };
        send(&mut app, Message::AccountLoaded(Ok(saved)));
        assert_eq!(app.flow.login(), Some(&model::Login::Checking));
        let offline = AccountError::Other("offline".to_owned());
        send(&mut app, Message::SessionChecked(Err(offline)));
        assert!(app.login_window.is_some() && app.client_window.is_none());
        send(&mut app, Message::Retry);
        assert_eq!(app.flow.login(), Some(&model::Login::Checking));
        send(&mut app, Message::SessionChecked(Err(AccountError::SignedOut)));
        assert!(app.login_window.is_none() && app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
    }

    #[test]
    fn a_running_game_is_stopped_from_its_button() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let product = || "fenris".to_owned();
        // Not before it is known where its programs are.
        app.launching.insert(product(), Launching::Running);
        send(&mut app, Message::Stop("fenris"));
        assert_eq!(app.launching.get("fenris"), Some(&Launching::Running));
        let folder = LaunchEvent::Folder(programs(&dir.path().join("nothing-runs-here"), "a"));
        send(&mut app, Message::Launch { product: product(), event: folder });
        send(&mut app, Message::Stop("fenris"));
        assert_eq!(app.launching.get("fenris"), Some(&Launching::Stopping));
        assert_eq!(app.primary("fenris").press, None);
        // Pressing again does nothing more; the end of the game frees it.
        send(&mut app, Message::Stop("fenris"));
        let ended = LaunchEvent::Exited(Ok(0));
        send(&mut app, Message::Launch { product: product(), event: ended });
        assert!(app.launching.get("fenris").is_none() && app.game_programs.is_empty());
    }

    #[test]
    fn a_running_game_keeps_the_client_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.client.online_services = true;
        open_client(&mut app);
        app.launching.insert("fenris".to_owned(), Launching::Running);
        refuse_library(&mut app);
        assert!(app.client_window.is_some());
        let product = "fenris".to_owned();
        let event = LaunchEvent::Exited(Ok(0));
        send(&mut app, Message::Launch { product, event });
        assert!(app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
    }

    #[test]
    fn logging_out_forgets_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let offline = AccountError::Other("offline".to_owned());
        send(&mut app, Message::LibraryRefreshed(Err(offline)));
        send(&mut app, Message::SignOut);
        assert!(app.flow.signing_out());
        send(&mut app, Message::SessionDeleted(Ok(())));
        assert!(app.account.is_none() && app.client_window.is_none());
        assert_eq!(app.flow.phase, model::Phase::SigningIn);
    }

    #[test]
    fn each_game_keeps_its_proton_and_launch_options() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let choice = Some("GE-Proton11-17".to_owned());
        let options = "A=1 mangohud %command%";
        send(&mut app, Message::SelectTitle("wow"));
        send(&mut app, Message::ToggleMenu(Menu::Setting(SettingList::Proton("wow"))));
        send(&mut app, Message::OverrideProton("wow", choice.clone()));
        assert_eq!(app.menu, None);
        // Saved once the typing stops.
        send(&mut app, Message::LaunchOptions("wow", "A".to_owned()));
        send(&mut app, Message::LaunchOptions("wow", options.to_owned()));
        send(&mut app, Message::SaveLaunchOptions(1));
        assert!(Settings::load(&app.paths.settings).launch_options.is_empty());
        send(&mut app, Message::SaveLaunchOptions(2));

        send(&mut app, Message::SelectTitle("diablo4"));
        assert_eq!(app.launch_options(app.title.id), "");
        let saved = Settings::load(&app.paths.settings);
        assert_eq!(saved.proton, None);
        assert_eq!(saved.proton_overrides.get("wow"), choice.as_ref());
        assert_eq!(saved.launch_options["wow"], options);
        assert_eq!((saved.proton_overrides.len(), saved.launch_options.len()), (1, 1));

        send(&mut app, Message::SelectTitle("wow"));
        assert_eq!(app.launch_options(app.title.id), options);
        send(&mut app, Message::LaunchOptions("wow", String::new()));
        send(&mut app, Message::OverrideProton("wow", None));
        let saved = Settings::load(&app.paths.settings);
        assert!(saved.proton_overrides.is_empty() && saved.launch_options.is_empty());
    }

    #[test]
    fn lord_of_destruction_has_the_settings_of_diablo_ii() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = self::app(dir.path());
        for product in ["d2", "d2lod"] {
            app.installs.insert(product.to_owned(), present("1.14.3"));
        }
        let shown: Vec<_> = app.installed_games().iter().map(|game| game.product).collect();
        assert!(shown.contains(&"d2") && !shown.contains(&"d2lod"), "{shown:?}");
        send(&mut app, Message::OpenGameSettings("d2lod"));
        assert_eq!(app.games_open, ["d2"].into());
        send(&mut app, Message::LaunchOptions("d2", "-w %command%".to_owned()));
        let (title, _) = app.shelf.title_for_product("d2lod").unwrap();
        let request = app.launch_request(title, "d2lod", "/games/Diablo II".into(), None);
        assert_eq!(request.launch_options, "-w %command%");

        // Those it had of its own become Diablo II's, unless that has some.
        let mut settings = Settings::default();
        settings.launch_options.insert("d2lod".to_owned(), "-3dfx %command%".to_owned());
        settings.proton_overrides.insert("d2lod".to_owned(), "GE-Proton-Example".to_owned());
        settings.proton_overrides.insert("d2".to_owned(), "GE-Proton-Other".to_owned());
        settings.migrate();
        assert_eq!(settings.launch_options["d2"], "-3dfx %command%");
        assert_eq!(settings.proton_overrides["d2"], "GE-Proton-Other");
        assert!(!settings.launch_options.contains_key("d2lod"));
        assert!(!settings.proton_overrides.contains_key("d2lod"));
    }

    #[test]
    fn arguments_switched_off_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::UseLaunchOptions("wow", true));
        assert!(app.options_on.contains("wow"));
        send(&mut app, Message::LaunchOptions("wow", "A=1 %command%".to_owned()));
        send(&mut app, Message::UseLaunchOptions("wow", false));
        assert!(app.settings.launch_options.is_empty() && app.options_on.is_empty());
        send(&mut app, Message::UseLaunchOptions("wow", true));
        assert_eq!(app.settings.launch_options["wow"], "A=1 %command%");
        assert!(app.settings.launch_options_off.is_empty());
    }

    #[test]
    fn a_game_s_language_is_changed_by_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let state = Installed::Present {
            root: "/games/fenris".into(),
            version: "1".to_owned(),
            unfinished: None,
        };
        app.installs.insert("fenris".to_owned(), state);
        let german = Languages::both("deDE");
        // Not before it is known which the game has.
        send(&mut app, Message::SetLanguages("fenris", german.clone()));
        assert!(app.downloads.entries().is_empty());
        let known = backend::GameLanguages {
            installed: Some(Languages::both("enUS")),
            offered: vec!["enUS".to_owned(), "deDE".to_owned()],
            ..Default::default()
        };
        send(&mut app, Message::GameLanguages("fenris".to_owned(), known));
        send(&mut app, Message::SetLanguages("fenris", Languages::both("enUS")));
        assert!(app.downloads.entries().is_empty(), "what it has already");
        send(&mut app, Message::SetLanguages("fenris", german.clone()));
        assert_eq!(app.downloads.fakes[0].0.languages, Some(german.clone()));
        assert_eq!(app.languages_of("fenris"), Some(german));
        assert!(!app.may_change_languages("fenris"));
        // Nor is it taken out of the queue because the version is current.
        let _ = app.forget_updates();
        assert_eq!(app.downloads.entries().len(), 1);
    }

    fn present_at(root: &str) -> Installed {
        Installed::Present { root: root.into(), version: "1".to_owned(), unfinished: None }
    }

    #[test]
    fn the_log_is_there_once_a_game_has_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("diablo4"));
        assert_eq!(app.log(), None);
        let log = model::log_path(&app.paths.data_dir, app.title);
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "example").unwrap();
        assert_eq!(app.log(), Some(log.clone()));
        app.menu = Some(Menu::Options);
        send(&mut app, Message::OpenLog(log));
        assert_eq!(app.menu, None);
    }

    #[test]
    fn an_installation_is_modified() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.installs.insert("fenris".to_owned(), present_at("/games/fenris"));
        send(&mut app, Message::Modify("fenris"));
        assert!(app.modify.is_none(), "not before it is known what there is");
        let known = backend::GameLanguages {
            installed: Some(Languages::both("enUS")),
            offered: vec!["enUS".to_owned(), "deDE".to_owned()],
            packs: vec![(installer::tests::pack(true), true)],
            shared: false,
        };
        send(&mut app, Message::GameLanguages("fenris".to_owned(), known));
        send(&mut app, Message::Modify("fenris"));
        send(&mut app, Message::StartModify);
        assert!(app.modify.is_some() && app.downloads.entries().is_empty(), "nothing changed");
        send(&mut app, Message::ChoosePack(0, false));
        send(&mut app, Message::PackSizes { product: "fenris", sizes: Some(vec![70]) });
        assert_eq!(app.modify.as_ref().unwrap().packs.change(), (0, 70));
        send(&mut app, Message::StartModify);
        let order = &app.downloads.fakes[0].0;
        assert_eq!(order.packs, Some([("hires".to_owned(), false)].into()));
        assert_eq!((&order.languages, order.root.to_str()), (&None, Some("/games/fenris")));
        assert!(app.modify.is_none() && !app.may_modify("fenris") && !app.may_remove("fenris"));
        let _ = app.forget_updates();
        assert_eq!(app.downloads.entries().len(), 1);
    }

    #[test]
    fn a_dlc_that_the_account_has_is_ticked() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.installs.insert("fenris".to_owned(), present_at("/games/fenris"));
        let named = |text: &str| [("default".to_owned(), text.to_owned())].into();
        let dlc = |title: &str| Pack {
            tags: vec![title.to_owned()],
            is_default: false,
            is_licensed: true,
            titles: named(title),
            blurbs: BTreeMap::new(),
        };
        let known = backend::GameLanguages {
            installed: Some(Languages::both("enUS")),
            offered: vec!["enUS".to_owned()],
            packs: vec![(dlc("Saga: Isles"), false), (dlc("Saga: Depths"), false)],
            shared: false,
        };
        send(&mut app, Message::GameLanguages("fenris".to_owned(), known));
        send(&mut app, Message::Modify("fenris"));
        let wanted = |app: &App| -> Vec<bool> {
            app.modify.as_ref().unwrap().packs.choices.iter().map(|it| it.wanted).collect()
        };
        assert_eq!(wanted(&app), [false, false], "not before the shop says so");
        let card = ShopCard {
            owned: true,
            owned_editions: vec!["Saga".to_owned(), "Saga: Isles".to_owned()],
            ..ShopCard::default()
        };
        let asked = app.mine.account;
        let cards = || Ok([("saga-isles".to_owned(), card.clone())].into());
        send(&mut app, Message::ShopCardsLoaded { asked, result: cards() });
        assert_eq!(wanted(&app), [true, false], "only the one with its name");
        send(&mut app, Message::ChoosePack(0, false));
        send(&mut app, Message::ShopCardsLoaded { asked, result: cards() });
        assert_eq!(wanted(&app), [false, false], "the user's choice stays");
    }

    #[test]
    fn a_shop_that_refuses_the_session_has_it_checked_soon() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let asked = app.mine.account;
        let failed = |refused| {
            let message = "the shop did not accept the sign-in".to_owned();
            Message::ShopCardsLoaded { asked, result: Err(backend::ShopError { message, refused }) }
        };
        // Down, or slow: the session waits for its turn.
        app.last_renewal = Some(1);
        send(&mut app, failed(false));
        assert_eq!(app.last_renewal, Some(1));
        // Refused: the next tick finds out whether the session has ended,
        // and nothing says so before that.
        send(&mut app, failed(true));
        assert_eq!(app.last_renewal, None);
        assert!(app.account.as_ref().is_some_and(|account| !account.needs_sign_in));
    }

    #[test]
    fn a_game_is_taken_off_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let add = |app: &mut App, product: &str| {
            app.settings.installs.insert(product.to_owned(), "/games/one".into());
            app.installs.insert(product.to_owned(), present_at("/games/one"));
        };
        add(&mut app, "fenris");
        app.launching.insert("fenris".to_owned(), Launching::Running);
        send(&mut app, Message::AskRemove("fenris"));
        assert!(app.remove.is_none(), "it runs");
        app.launching.clear();
        send(&mut app, Message::AskRemove("fenris"));
        assert!(!app.remove.as_ref().unwrap().delete, "files are deleted only if asked for");
        send(&mut app, Message::Remove);
        assert!(app.settings.installs.is_empty() && app.installs.is_empty());
        assert_eq!(app.primary("fenris").press, Some(Press::Install));

        // With its files, nothing else may happen there meanwhile.
        add(&mut app, "wow");
        add(&mut app, "wowt");
        send(&mut app, Message::AskRemove("wow"));
        send(&mut app, Message::DeleteFiles(true));
        send(&mut app, Message::Remove);
        assert_eq!(app.primary("wow").label, "Deleting");
        assert!(!app.may_remove("wowt") && app.folders_in_use() == [PathBuf::from("/games/one")]);
        let removed = |product, result| Message::Removed { product, root: "/games/one".into(), result };
        send(&mut app, removed("wow", Err("no".to_owned())));
        assert!(app.settings.installs.contains_key("wow") && app.may_remove("wow"));
        send(&mut app, removed("wow", Ok(true)));
        assert!(app.notices.last().unwrap().contains("/games/one"));
        assert!(!app.settings.installs.contains_key("wow"));
        assert!(app.settings.installs.contains_key("wowt"));

        // The expansion's files are the game's.
        add(&mut app, "d2");
        add(&mut app, "d2lod");
        send(&mut app, removed("d2lod", Ok(false)));
        assert!(!app.settings.installs.contains_key("d2") && !app.installs.contains_key("d2lod"));
    }

    #[test]
    fn the_window_goes_to_the_tray_and_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let _ = app.act(Action::OpenClient);
        app.flow.phase = model::Phase::Client { signing_out: false };
        assert!(app.client_window.is_some());
        app.settings.client.on_close = OnClose::Tray;
        // Without a tray, nothing could bring it back.
        send(&mut app, Message::TrayChecked(false));
        send(&mut app, Message::CloseWindow(Window::Client));
        assert!(app.client_window.is_some() && !app.hidden);
        send(&mut app, Message::TrayChecked(true));
        let id = app.client_window.unwrap();
        send(&mut app, Message::CloseRequested(id));
        assert!(app.client_window.is_none() && app.hidden);
        send(&mut app, Message::WindowClosed(id));
        assert_ne!(app.flow.phase, model::Phase::Exiting);
        send(&mut app, Message::Tray(crate::tray::Event::Open));
        assert!(app.client_window.is_some() && !app.hidden);
    }

    #[test]
    fn a_game_s_start_may_close_the_client() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let _ = app.act(Action::OpenClient);
        app.flow.phase = model::Phase::Client { signing_out: false };
        let _ = app.after_launch();
        assert_ne!(app.flow.phase, model::Phase::Exiting);
        app.settings.client.on_launch = OnLaunch::Exit;
        app.settings.client.countdown = true;
        let _ = app.after_launch();
        assert_eq!(app.closing, Some(CLOSING_SECONDS));
        send(&mut app, Message::ClosingTick);
        send(&mut app, Message::StayOpen);
        send(&mut app, Message::ClosingTick);
        assert_ne!(app.flow.phase, model::Phase::Exiting, "the user kept it open");
        app.settings.client.countdown = false;
        let _ = app.after_launch();
        assert_eq!(app.flow.phase, model::Phase::Exiting);
    }

    #[test]
    fn the_avatar_chosen_goes_to_the_server_and_shows_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        app.account.as_mut().unwrap().profile.account_id = Some(42);
        // Without the login server it cannot be changed.
        send(&mut app, Message::OpenAvatarPicker);
        assert!(app.avatar_picker.is_none());
        let (sender, asked) = std::sync::mpsc::channel();
        app.link = Some(sender);
        app.friends = Some(Vec::new());
        assert!(app.may_change_avatar());

        let manifest = br#"{"avatarUrl":"/static/avatar/hashed/{avatarId}.jpg",
            "avatarHashes":{"1":"00000000000000000000000000000001",
                "20":"00000000000000000000000000000020","21":"00000000000000000000000000000021",
                "662":"00000000000000000000000000000662"},
            "avatarMetaData":{"21":{"name":"Made up"}},
            "avatarCollection":{"wow":["21","20"],"bnet":["662"],"app":["1"]}}"#;
        let manifest = crate::avatars::Manifest::parse(manifest).unwrap();
        send(&mut app, Message::AvatarManifest(Ok(std::sync::Arc::new(manifest))));
        send(&mut app, Message::OpenAvatarPicker);
        let picker = app.avatar_picker.clone().unwrap();
        // Every game, Battle.net's own first; and the default avatar first.
        let codes: Vec<&str> = picker.games.iter().map(|game| game.code.as_str()).collect();
        assert_eq!(codes, ["", "bnet", "wow"]);
        assert_eq!(app.avatars_to_choose(), [1, 662, 21, 20]);
        send(&mut app, Message::AvatarFilter(Some("wow".to_owned())));
        assert_eq!(app.avatars_to_choose(), [1, 21, 20]);
        send(&mut app, Message::AvatarFilter(Some(String::new())));
        assert_eq!(app.avatars_to_choose(), [1, 662, 21, 20]);

        send(&mut app, Message::ChooseAvatar(21));
        assert!(matches!(asked.try_recv(), Ok(link::Request::SetAvatar(21))));
        send(&mut app, Message::Social(link::Update::AvatarSet(21)));
        assert_eq!(app.avatars.of(42), Some(21));
        // The default one is none.
        send(&mut app, Message::Social(link::Update::AvatarSet(1)));
        assert_eq!(app.avatars.of(42), None);
        send(&mut app, Message::WindowClosed(picker.window));
        assert!(app.avatar_picker.is_none());
    }

    #[test]
    fn typing_is_told_once_and_only_if_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let (sender, asked) = std::sync::mpsc::channel();
        app.link = Some(sender);
        let room = chat::Room::Whisper(7);
        app.settings.social.share_typing = false;
        app.tell_typing(room, true);
        app.tell_typing(room, false);
        assert!(asked.try_recv().is_err());
        app.settings.social.share_typing = true;
        app.tell_typing(room, true);
        app.tell_typing(room, true);
        app.tell_typing(room, false);
        app.tell_typing(room, false);
        let told: Vec<bool> = asked
            .try_iter()
            .map(|request| matches!(request, link::Request::Typing { typing: true, .. }))
            .collect();
        assert_eq!(told, [true, false]);
    }

    #[test]
    fn the_proton_choice_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::ToggleMenu(Menu::App));
        send(&mut app, Message::OpenSettings);
        assert!(app.settings_open && app.menu.is_none());
        let choice = Some("GE-Proton11-25".to_owned());
        send(&mut app, Message::SelectProton(choice.clone()));
        assert_eq!(Settings::load(&app.paths.settings).proton, choice);
        send(&mut app, Message::SelectProton(None));
        assert_eq!(Settings::load(&app.paths.settings).proton, None);
        send(&mut app, Message::Escape);
        assert!(!app.settings_open);
    }

    #[test]
    fn an_expansion_changes_the_art_until_signing_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let image = |name: &str| {
            Some(ImageRef::Catalog { hash: name.to_owned(), name: name.to_owned() })
        };
        let mut presentations = Arc::unwrap_or_clone(catalog(&["fenris"]));
        presentations.products.get_mut("fenris").unwrap().editions = vec![Edition {
            id: "FenX2".to_owned(),
            logo: None,
            background: image("own"),
        }];
        app.presentations = Some(Arc::new(presentations));
        send(&mut app, Message::SelectTitle("diablo4"));
        let (general, logo) = (app.art().clone(), app.logo().clone());
        let answer = |owned| {
            let card = ShopCard { owned, ..ShopCard::default() };
            Ok(HashMap::from([(EXPANSIONS[0].1[0].to_owned(), card)]))
        };
        let asked = app.mine.account;
        send(&mut app, Message::ShopCardsLoaded { asked, result: answer(true) });
        assert_eq!((app.art(), app.logo()), (&image("own"), &logo));
        assert!(Settings::load(&app.paths.settings).expansions.contains("FenX2"));
        // Nothing said about it changes nothing.
        send(&mut app, Message::ShopCardsLoaded { asked, result: Ok(HashMap::new()) });
        assert_eq!(app.art(), &image("own"));
        send(&mut app, Message::ShopCardsLoaded { asked, result: answer(false) });
        assert_eq!(app.art(), &general);
    }

    #[test]
    fn reign_of_the_warlock_changes_the_logo() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let logo = Some(ImageRef::Catalog { hash: "x".to_owned(), name: "x".to_owned() });
        let (id, cards) = EXPANSIONS[1];
        let mut presentations = Arc::unwrap_or_clone(catalog(&["osi"]));
        presentations.products.get_mut("osi").unwrap().editions =
            vec![Edition { id: id.to_owned(), logo: logo.clone(), background: None }];
        app.presentations = Some(Arc::new(presentations));
        send(&mut app, Message::SelectTitle("diablo2r"));
        let art = app.art().clone();
        assert_ne!(app.logo(), &logo);
        let card = ShopCard { owned: true, ..ShopCard::default() };
        let result = Ok(HashMap::from([(cards[0].to_owned(), card)]));
        let asked = app.mine.account;
        send(&mut app, Message::ShopCardsLoaded { asked, result });
        assert_eq!((app.logo(), app.art()), (&logo, &art));
    }

    #[test]
    fn the_home_page_is_the_publishers_where_it_can_be() {
        if !openbnet_pane::is_installed() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        assert_eq!((app.page, app.web_page()), (Page::Home, None));
        send(&mut app, Message::Shaders(true));
        assert_eq!(app.web_page(), Some(WebPage::Home));
        assert!(app.web.is_open());
        // A link to the shop changes the tab, and so does the way back.
        let number = app.web.number();
        let arrive = |app: &mut App, url: &str| {
            let event = openbnet_pane::Event::Url(url.to_owned());
            send(app, Message::Web(number, WebEvent::Pane(event)));
        };
        arrive(&mut app, "https://us.shop.battle.net/en-us/product/example");
        assert_eq!(app.page, Page::Web(WebPage::Shop));
        arrive(&mut app, "https://content-ui.battle.net/v2/en-us/phoenix/homepage");
        assert_eq!(app.page, Page::Home);
        // Openbnet's own stands in for one that does not load.
        let failed = openbnet_pane::Event::Failed("offline".to_owned());
        send(&mut app, Message::Web(number, WebEvent::Pane(failed)));
        assert_eq!((app.page, app.web_page()), (Page::Home, None));
    }

    #[test]
    fn a_game_one_does_not_have_shows_its_page_in_the_shop() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        send(&mut app, Message::LibraryRefreshed(Err(AccountError::Other("x".to_owned()))));
        let mut presentations = Arc::unwrap_or_clone(catalog(&["w1r"]));
        let url = "https://us.shop.battle.net/en-us/embedded/product/example?autoRegion=true";
        presentations.products.get_mut("w1r").unwrap().starter = content::Starter {
            product: Some("example".to_owned()),
            url: Some(url.to_owned()),
            items: Vec::new(),
        };
        app.presentations = Some(Arc::new(presentations));
        app.shaders = Some(true);
        let title = catalog::title("warcraft1r").unwrap();
        send(&mut app, Message::SelectTitle(title.id));
        assert!(app.mine.products.contains("example"), "the click asks");
        assert!(app.has_game(title).is_none() && app.is_finding_out());
        assert!(!app.may_have("w1r") && app.starter().is_none());

        let answer = |app: &mut App, owned| {
            app.mine.waiting = 1;
            let card = ShopCard { owned, ..ShopCard::default() };
            let result = Ok(HashMap::from([("example".to_owned(), card)]));
            send(app, Message::ShopCardsLoaded { asked: app.mine.account, result });
        };
        answer(&mut app, false);
        assert_eq!(app.has_game(title), Some(false));
        assert!(app.starter().is_some() && !app.is_finding_out());
        if openbnet_pane::is_installed() {
            assert_eq!(app.web_page(), Some(WebPage::Game(url)));
            assert!(app.web.is_open());
            // It stays on the game's page, but the checkout gets the window.
            let _ = app.follow_pane(url);
            assert_eq!(app.page, Page::Game);
            let _ = app.follow_pane("https://us.checkout.battle.net/shop/checkout/buy/1");
            assert_eq!(app.page, Page::Web(WebPage::Shop));
            // Back from there.
            let _ = app.follow_pane(url);
            assert_eq!((app.page, app.title.id), (Page::Game, title.id));
        }
        // Bought: it is there without the library knowing its name.
        answer(&mut app, true);
        assert_eq!((app.has_game(title), app.web_page()), (Some(true), None));
        assert!(app.may_have("w1r") && app.starter().is_none());
        let mine = app.collection(Collection::Mine);
        assert!(mine.iter().any(|entry| entry.title.id == title.id));
    }

    #[test]
    fn a_visit_to_the_shop_has_the_account_looked_at_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let offline = || Err(AccountError::Other("offline".to_owned()));
        send(&mut app, Message::LibraryRefreshed(offline()));
        let is_refreshing = |app: &App| app.account.as_ref().unwrap().refreshing;
        let asked = |app: &mut App| {
            app.mine.products.insert("saga-2".to_owned());
            app.mine.cards.insert("saga-2".to_owned(), ShopCard::default());
        };
        assert!(!is_refreshing(&app));

        // Between other pages nothing happens.
        asked(&mut app);
        send(&mut app, Message::SelectTitle("diablo4"));
        send(&mut app, Message::ShowPage(Page::Library));
        assert!(!is_refreshing(&app) && app.mine.products.contains("saga-2"));

        app.page = Page::Web(WebPage::Shop);
        send(&mut app, Message::SelectTitle("diablo4"));
        assert!(is_refreshing(&app) && !app.mine.products.contains("saga-2"));
        assert!(app.mine.cards.contains_key("saga-2"), "stays until the answer");

        // One that started before the second visit may lack what was bought.
        app.page = Page::Web(WebPage::Shop);
        send(&mut app, Message::ShowPage(Page::Library));
        assert!(app.library_due);
        send(&mut app, Message::LibraryRefreshed(offline()));
        assert!(is_refreshing(&app) && !app.library_due);
        send(&mut app, Message::LibraryRefreshed(offline()));
        assert!(!is_refreshing(&app));

        // Once more a little later, and then no more.
        app.second_look = Some(unix_now());
        send(&mut app, Message::Tick);
        assert!(is_refreshing(&app) && app.second_look.is_none());
        send(&mut app, Message::LibraryRefreshed(offline()));

        // The same after coming back from the browser.
        app.shop_outside = true;
        send(&mut app, Message::Focused);
        assert!(is_refreshing(&app) && !app.shop_outside);
    }

    #[test]
    fn offers_of_an_earlier_account_do_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let owned = || {
            let card = ShopCard { owned: true, ..ShopCard::default() };
            Ok(HashMap::from([("offer".to_owned(), card)]))
        };
        let asked = app.mine.account;
        send(&mut app, Message::ShopCardsLoaded { asked, result: owned() });
        assert!(app.mine.cards["offer"].owned);
        app.mine.forget();
        send(&mut app, Message::ShopCardsLoaded { asked, result: owned() });
        assert!(app.mine.cards.is_empty());
    }

    /// Diablo IV, installed, with an update.
    fn outdated(dir: &std::path::Path) -> App {
        let mut app = app(dir);
        app.settings.installs = [("fenris".to_owned(), PathBuf::from("/games/example"))].into();
        app.installs.insert("fenris".to_owned(), present("1.0"));
        live(&mut app, "fenris", Ok("2.0"));
        app
    }

    fn fake(app: &App) -> crate::downloads::tests::Fake {
        app.downloads.fakes.last().unwrap().1.clone()
    }

    #[test]
    fn an_update_runs_pauses_and_ends() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = outdated(dir.path());
        assert_eq!(app.primary("fenris").press, Some(Press::Update));
        send(&mut app, Message::Update("fenris"));
        let order = &app.downloads.fakes[0].0;
        assert_eq!((order.product.as_str(), order.region), ("fenris", app.settings.region));
        assert_eq!(order.root, PathBuf::from("/games/example"));
        assert_eq!(app.primary("fenris"), Primary { label: "Updating", press: None });
        // Nothing else touches the files meanwhile.
        send(&mut app, Message::Play("fenris"));
        assert!(app.starts.is_empty() && app.launching.is_empty());

        let job = fake(&app);
        job.set(crate::downloads::tests::loading());
        send(&mut app, Message::TurnDownloads);
        send(&mut app, Message::PauseDownload("fenris"));
        assert!(job.is_told_to_stop());
        assert_eq!(app.primary("fenris"), Primary { label: "Play", press: None });
        assert!(app.button_hint("fenris").unwrap().contains("being changed"));
        job.state(openbnet_install::State::Paused);
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.primary("fenris").press, Some(Press::Play));
        assert_eq!(Settings::load(&app.paths.settings).downloads[0].downloaded, 5_000_000_000);

        // The next start of openbnet.
        let settings = Settings::load(&app.paths.settings);
        let mut app = App::new(settings, app.paths.clone());
        app.installs.insert("fenris".to_owned(), present("1.0"));
        let entry = app.downloads.get("fenris").unwrap();
        assert_eq!((entry.stage(), entry.percent()), (Stage::Paused, 25));
        send(&mut app, Message::ResumeDownload("fenris"));
        fake(&app).state(openbnet_install::State::Done);
        send(&mut app, Message::TurnDownloads);
        assert!(app.downloads.entries().is_empty());
        let saved = crate::downloads::tests::saved("fenris", Kind::Update);
        send(&mut app, Message::Downloaded(saved, present("2.0")));
        assert_eq!(app.installs["fenris"], present("2.0"));
        assert_eq!(app.notices.last().unwrap(), "Updated to version 2.0.");
        assert!(Settings::load(&app.paths.settings).downloads.is_empty());
    }

    #[test]
    fn an_update_waits_for_games_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = outdated(dir.path());
        // Another version, in the same folder.
        app.installs.insert("fenrisdemo".to_owned(), present("1.0"));
        app.launching.insert("fenrisdemo".to_owned(), Launching::Running);
        send(&mut app, Message::Update("fenris"));
        assert!(app.downloads.fakes.is_empty());
        assert!(app.waits_for_game(app.downloads.get("fenris").unwrap()));
        app.launching.clear();
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.downloads.fakes.len(), 1);
        assert!(app.changing("fenrisdemo").is_some(), "so it cannot start now");
    }

    #[test]
    fn updates_done_elsewhere_leave_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = outdated(dir.path());
        send(&mut app, Message::Update("fenris"));
        send(&mut app, Message::PauseDownloads);
        fake(&app).state(openbnet_install::State::Paused);
        send(&mut app, Message::TurnDownloads);
        let checked = Message::InstallsChecked(vec![("fenris".to_owned(), present("1.0"))]);
        send(&mut app, checked);
        assert!(app.downloads.get("fenris").is_some());
        let checked = Message::InstallsChecked(vec![("fenris".to_owned(), present("2.0"))]);
        send(&mut app, checked);
        assert!(app.downloads.get("fenris").is_none());
        // "Start all" finds updates that are not in the queue.
        live(&mut app, "fenris", Ok("3.0"));
        send(&mut app, Message::StartDownloads);
        assert_eq!(app.downloads.get("fenris").unwrap().stage(), Stage::Preparing);
    }

    #[test]
    fn a_running_download_is_removed_only_when_the_user_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = outdated(dir.path());
        send(&mut app, Message::Update("fenris"));
        assert_eq!(app.downloads.get("fenris").unwrap().stage(), Stage::Preparing);
        send(&mut app, Message::RemoveDownload("fenris"));
        assert_eq!(app.removing_download, Some("fenris"), "asked first");
        for keep in [Message::ConfirmRemoveDownload(false), Message::Escape] {
            send(&mut app, Message::RemoveDownload("fenris"));
            send(&mut app, keep);
            assert!(app.removing_download.is_none() && app.downloads.get("fenris").is_some());
        }
        send(&mut app, Message::RemoveDownload("fenris"));
        send(&mut app, Message::ConfirmRemoveDownload(true));
        assert!(app.downloads.get("fenris").is_none());
        // One that only waits goes at once.
        send(&mut app, Message::Update("fenris"));
        send(&mut app, Message::PauseDownloads);
        fake(&app).state(openbnet_install::State::Paused);
        send(&mut app, Message::TurnDownloads);
        send(&mut app, Message::RemoveDownload("fenris"));
        assert!(app.removing_download.is_none() && app.downloads.get("fenris").is_none());
    }

    #[test]
    fn with_automatic_updates_the_queue_goes_on_at_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = outdated(dir.path());
        send(&mut app, Message::Update("fenris"));
        send(&mut app, Message::PauseDownloads);
        fake(&app).state(openbnet_install::State::Paused);
        send(&mut app, Message::TurnDownloads);
        let stage = |app: &App| app.downloads.get("fenris").unwrap().stage();
        assert_eq!(stage(&app), Stage::Paused);
        app.settings.downloading.updates = settings::AutoUpdates::Never;
        let _ = app.begin_downloads();
        assert_eq!(stage(&app), Stage::Paused, "not without automatic updates");
        app.settings.downloading.updates = settings::AutoUpdates::Latest;
        let _ = app.begin_downloads();
        assert!(stage(&app).is_active(), "{:?}", stage(&app));
    }

    #[test]
    fn a_game_is_installed_where_the_user_says() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::SelectTitle("diablo4"));
        assert_eq!(app.primary("fenris").press, Some(Press::Install));
        send(&mut app, Message::Install("fenris"));
        send(&mut app, Message::StartInstall);
        assert!(app.install.is_some(), "not before it is known what it needs");
        app.settings.locale = Some("deDE".to_owned());
        let facts = installer::tests::facts(false);
        send(&mut app, Message::InstallFacts { product: "fenris", result: Ok(facts) });
        let dialog = app.install.as_ref().unwrap();
        assert!(dialog.folder.ends_with("Games/Battle.net/Example Game"));
        assert_eq!(dialog.locale, "deDE");
        send(&mut app, Message::FolderChosen(Some("/big".into())));
        let folder = PathBuf::from("/big/Example Game");
        let place = || Place { free: Some(1 << 40), holds: installer::Holds::Nothing };
        // A look at the folder before that one.
        send(&mut app, Message::PlaceChecked("/other".into(), place()));
        assert!(!app.install.as_ref().unwrap().can_start());
        send(&mut app, Message::PlaceChecked(folder.clone(), place()));
        send(&mut app, Message::SelectLocale("ptBR".to_owned()));
        send(&mut app, Message::StartInstall);
        let order = &app.downloads.fakes[0].0;
        assert_eq!((&order.root, order.locale.as_str()), (&folder, "ptBR"));
        assert!(app.install.is_none());
        assert_eq!(app.primary("fenris").label, "Installing");

        fake(&app).state(openbnet_install::State::Failed("no space left".to_owned()));
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.notices.last().unwrap(), "no space left");
        assert_eq!(app.primary("fenris").press, Some(Press::Continue));
        send(&mut app, Message::CancelDownload("fenris"));
        assert!(app.notices.last().unwrap().contains("/big/Example Game"));
        assert_eq!(app.primary("fenris").press, Some(Press::Install));
    }

    #[test]
    fn the_classic_games_are_installed_by_their_own_installer() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        send(&mut app, Message::SelectTitle("diablo2"));
        app.presentations = Some(catalog(&["osi"]));
        // Its page is made from the shop's, and that of the expansion once
        // it is installed.
        assert_eq!(app.content_id(), Some("shop:diablo-ii"));
        assert_eq!(app.news(), News::Loading);
        let art = |name: &str| ImageRef::Web { url: format!("https://images.example/{name}") };
        for (product, name) in [("d2", "game"), ("d2lod", "expansion")] {
            let feature = Card { title: name.to_owned(), ..Card::default() };
            let found = content::Product {
                url: format!("https://us.shop.battle.net/en-us/product/{name}"),
                art: Some(art(name)),
                icon: None,
                page: content::Page {
                    features: vec![("Features".to_owned(), vec![feature])],
                    ..content::Page::default()
                },
            };
            let result = Ok(found);
            send(&mut app, Message::ShopProductLoaded { product, result, cached: false });
        }
        assert_eq!(app.art(), &Some(art("game")));
        let logo = |product| ImageRef::Web { url: classic::find(product).unwrap().logo.to_owned() };
        assert_eq!(app.logo(), &Some(logo("d2")));
        assert!(matches!(app.news(), News::Page { page, .. } if page.features[0].1[0].title == "game"));
        let entry = app.shelf.get("diablo2").unwrap().clone();
        assert_eq!(app.cover(&entry).map(|key| key.image), Some(art("game")));
        app.installs.insert("d2lod".to_owned(), present("1.14.3"));
        assert_eq!((app.art(), app.content_id()), (&Some(art("expansion")), Some("shop:diablo-ii-lord-of-destruction")));
        assert_eq!(app.logo(), &Some(logo("d2lod")));
        app.installs.remove("d2lod");
        // Only with a key of its own, whatever else the account has.
        let library = |names: &[&str], skipped: &[&str]| openbnet_account::Library {
            fetched_at: 1,
            entries: names
                .iter()
                .map(|name| openbnet_account::Owned {
                    title: None,
                    name: (*name).to_owned(),
                    evidence: openbnet_account::Evidence::ClassicGame,
                    status: None,
                    region: None,
                })
                .collect(),
            skipped: skipped.iter().map(|part| (*part).to_owned()).collect(),
            licenses: Vec::new(),
        };
        let has = |app: &mut App, library| {
            let profile = Profile { account_id: None, battle_tag: None };
            app.account = Some(AccountState::new(profile, library));
        };
        for (library, hint) in [
            (None, "could not be loaded"),
            (Some(library(&[], &["classic games: HTTP status 500"])), "could not be loaded"),
            (Some(library(&["Diablo II: Resurrected"], &[])), "does not have this game"),
        ] {
            has(&mut app, library);
            assert_eq!(app.primary("d2").press, None);
            assert!(app.button_hint("d2").unwrap().contains(hint));
            send(&mut app, Message::Install("d2"));
            assert!(app.install.is_none());
        }
        has(&mut app, Some(library(&["Diablo®\u{a0}II"], &[])));
        assert!(app.button_hint("d2lod").unwrap().contains("does not have this game"));
        has(&mut app, Some(library(&["Diablo II", "Diablo II: Lord of Destruction"], &[])));
        assert_eq!(app.primary("d2").press, Some(Press::Install));
        assert_eq!(app.primary("d2lod").press, None);
        assert!(app.button_hint("d2lod").unwrap().contains("Install Diablo II first"));
        assert!(app.live.keys().all(|(product, _)| classic::find(product).is_none()));

        app.settings.locale = Some("koKR".to_owned());
        send(&mut app, Message::Install("d2"));
        let facts = |product| Facts::classic(classic::find(product).unwrap());
        send(&mut app, Message::InstallFacts { product: "d2", result: Ok(facts("d2")) });
        assert_eq!(app.install.as_ref().unwrap().locale, "koKR");
        // The expansion that the account has a key for, ticked.
        let choices = &app.install.as_ref().unwrap().packs.choices;
        assert_eq!(choices.len(), 1);
        assert!(choices[0].wanted && choices[0].pack.tags == ["d2lod"]);
        send(&mut app, Message::ChoosePack(0, false));
        let root = dir.path().join("Diablo II");
        send(&mut app, Message::FolderChosen(Some(dir.path().into())));
        let place = Place { free: Some(1 << 40), holds: installer::Holds::Nothing };
        send(&mut app, Message::PlaceChecked(root.clone(), place));
        send(&mut app, Message::StartInstall);
        std::fs::create_dir_all(root.join(classic::DOWNLOAD)).unwrap();
        std::fs::write(root.join(classic::DOWNLOAD).join(classic::TOME), "").unwrap();
        fake(&app).state(openbnet_install::State::Done);
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.primary("d2"), Primary { label: "Installing", press: None });
        send(&mut app, Message::KeyFound { product: "d2", key: None });
        assert_eq!(app.key_dialog.as_ref().unwrap().product, "d2");
        // Later, without another download.
        send(&mut app, Message::Escape);
        assert!(app.key_dialog.is_none());
        send(&mut app, Message::Install("d2"));
        assert!(app.install.is_none());
        send(&mut app, Message::KeyFound { product: "d2", key: None });
        send(&mut app, Message::KeyTyped("2468".to_owned()));
        send(&mut app, Message::UseKey);
        assert!(app.key_dialog.as_ref().unwrap().wrong);
        send(&mut app, Message::KeyTyped("2468BC-DFGHJK-MNPRTV-WXZ2-4678".to_owned()));
        send(&mut app, Message::UseKey);
        assert!(app.key_dialog.is_none());
        assert_eq!(app.primary("d2"), Primary { label: "Installing", press: None });
        send(&mut app, Message::SetUp { product: "d2", result: Err("no space left".to_owned()) });
        assert!(app.notices.last().unwrap().contains("no space left"));
        // The account's own needs no question.
        send(&mut app, Message::Install("d2"));
        let key = classic::cd_key("2468BCDFGHJKMNPRTVWXZ24678");
        send(&mut app, Message::KeyFound { product: "d2", key });
        assert!(app.key_dialog.is_none());
        assert_eq!(app.primary("d2"), Primary { label: "Installing", press: None });
        assert!(!std::fs::read_to_string(&app.paths.settings).unwrap().contains("2468"));
        let result = Ok(present("1.14.1.68"));
        send(&mut app, Message::SetUp { product: "d2", result });
        assert_eq!(app.primary("d2").press, Some(Press::Play));
        // The game is the account's with its key, and that says nothing about
        // the remaster.
        assert_eq!(app.has_game(app.title), Some(true));
        assert!(app.has_game(catalog::title("diablo2r").unwrap()) != Some(true));
        assert!(app.handoff("d2").is_none());
        let saved = Settings::load(&app.paths.settings);
        assert_eq!(saved.installs["d2"], PathBuf::from("/games/example"));
        assert_eq!(saved.installers["d2"].locale, "koKR");

        // The expansion follows the game's language, not the last one chosen.
        app.settings.locale = Some("deDE".to_owned());
        assert_eq!(app.primary("d2lod").press, Some(Press::Install));
        send(&mut app, Message::Install("d2lod"));
        send(&mut app, Message::InstallFacts { product: "d2lod", result: Ok(facts("d2lod")) });
        let dialog = app.install.as_ref().unwrap();
        assert_eq!(dialog.locale, "koKR");
        assert!(dialog.fixed && dialog.folder == std::path::Path::new("/games/example"));
        send(&mut app, Message::Escape);

        app.launching.insert("fenris".to_owned(), Launching::Running);
        assert_eq!(app.primary("d2").press, Some(Press::Play));
        app.launching.insert("d2lod".to_owned(), Launching::Installing);
        assert_eq!(app.primary("d2").press, None);
        assert!(app.button_hint("d2").unwrap().contains("Close Diablo II: Lord of Destruction first"));
        app.launching.clear();
        send(&mut app, Message::Play("d2"));
        assert_eq!(app.starts.last().unwrap(), &("d2".to_owned(), None));
    }

    #[test]
    fn an_expansion_is_a_part_of_its_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let library = |names: &[&str]| openbnet_account::Library {
            fetched_at: 1,
            entries: names
                .iter()
                .map(|name| openbnet_account::Owned {
                    title: None,
                    name: (*name).to_owned(),
                    evidence: openbnet_account::Evidence::ClassicGame,
                    status: None,
                    region: None,
                })
                .collect(),
            skipped: Vec::new(),
            licenses: Vec::new(),
        };
        let has = |app: &mut App, names: &[&str]| {
            let profile = Profile { account_id: None, battle_tag: None };
            app.account = Some(AccountState::new(profile, Some(library(names))));
        };
        let root = dir.path().join("Diablo II");
        app.installs.insert("d2".to_owned(), present_at(root.to_str().unwrap()));
        has(&mut app, &["Diablo II"]);
        assert!(!app.is_modifiable("d2"), "without a key for the expansion");
        let facts = Facts::classic(classic::find("d2").unwrap());
        app.install = Some(installer::Dialog::new("d2"));
        send(&mut app, Message::InstallFacts { product: "d2", result: Ok(facts) });
        assert!(app.install.as_ref().unwrap().packs.choices.is_empty(), "offered to owners only");
        app.install = None;

        has(&mut app, &["Diablo II", "Diablo II: Lord of Destruction"]);
        assert!(app.may_modify("d2"));
        send(&mut app, Message::Modify("d2"));
        let choices = &app.modify.as_ref().unwrap().packs.choices;
        assert!(choices.len() == 1 && choices[0].wanted && !choices[0].had);
        send(&mut app, Message::StartModify);
        // As a download of the game.
        assert!(app.downloads.get("d2lod").is_none());
        let saved = app.downloads.saved();
        assert_eq!(saved.iter().map(|it| it.product.as_str()).collect::<Vec<_>>(), ["d2"]);
        assert_eq!(saved[0].packs, Some([("d2lod".to_owned(), true)].into()));
        assert_eq!(saved[0].root, root);
        assert!(!app.is_modifiable("d2"), "on its way");
        // The game is there, so the expansion is installed at once.
        let expansion = classic::find("d2lod").unwrap();
        std::fs::create_dir_all(expansion.download_in(&root)).unwrap();
        std::fs::write(expansion.download_in(&root).join(classic::TOME), "").unwrap();
        fake(&app).state(openbnet_install::State::Done);
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.launching.get("d2lod"), Some(&Launching::Installing));
        assert!(!app.settings.installers["d2"].expansion);
        // If that stopped, the download is set up from Modify Install.
        send(&mut app, Message::KeyFound { product: "d2lod", key: None });
        send(&mut app, Message::CloseKey);
        assert!(app.downloads.saved().is_empty() && app.is_modifiable("d2"));
        send(&mut app, Message::Modify("d2"));
        send(&mut app, Message::StartModify);
        assert!(app.downloads.saved().is_empty(), "not downloaded again");
        assert_eq!(app.launching.get("d2lod"), Some(&Launching::Installing));
    }

    #[test]
    fn the_expansion_ticked_on_install_follows_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        let owned = |name: &str| openbnet_account::Owned {
            title: None,
            name: name.to_owned(),
            evidence: openbnet_account::Evidence::ClassicGame,
            status: None,
            region: None,
        };
        let library = openbnet_account::Library {
            fetched_at: 1,
            entries: vec![owned("Diablo II"), owned("Diablo II: Lord of Destruction")],
            skipped: Vec::new(),
            licenses: Vec::new(),
        };
        let profile = Profile { account_id: None, battle_tag: None };
        app.account = Some(AccountState::new(profile, Some(library)));
        send(&mut app, Message::Install("d2"));
        let facts = Facts::classic(classic::find("d2").unwrap());
        send(&mut app, Message::InstallFacts { product: "d2", result: Ok(facts) });
        let root = dir.path().join("Diablo II");
        send(&mut app, Message::FolderChosen(Some(dir.path().into())));
        let place = Place { free: Some(1 << 40), holds: installer::Holds::Nothing };
        send(&mut app, Message::PlaceChecked(root.clone(), place));
        assert!(app.install.as_ref().unwrap().packs.choices[0].wanted);
        send(&mut app, Message::StartInstall);
        // One download, of both installers.
        let saved = app.downloads.saved();
        assert_eq!(saved.iter().map(|it| it.product.as_str()).collect::<Vec<_>>(), ["d2"]);
        assert_eq!(saved[0].packs, Some([("d2lod".to_owned(), true)].into()));
        let (game, expansion) = (classic::find("d2").unwrap(), classic::find("d2lod").unwrap());
        for classic in [game, expansion] {
            std::fs::create_dir_all(classic.download_in(&root)).unwrap();
            std::fs::write(classic.download_in(&root).join(classic::TOME), "").unwrap();
        }
        fake(&app).state(openbnet_install::State::Done);
        send(&mut app, Message::TurnDownloads);
        assert!(app.downloads.get("d2lod").is_none() && app.downloads.get("d2").is_none());
        assert!(app.settings.installers["d2"].expansion, "{:?}", app.settings.installers);
        let key = classic::cd_key("2468BCDFGHJKMNPRTVWXZ24678");
        send(&mut app, Message::KeyFound { product: "d2", key: key.clone() });
        std::fs::remove_dir_all(game.download_in(&root)).unwrap();
        let installed = present_at(root.to_str().unwrap());
        let told = app.notices.len();
        send(&mut app, Message::SetUp { product: "d2", result: Ok(installed.clone()) });
        assert!(app.downloads.get("d2lod").is_none(), "it was downloaded with the game");
        // The game is still being installed, with its expansion now.
        assert_eq!(app.launching.get("d2lod"), Some(&Launching::Installing));
        assert_eq!(app.primary("d2").label, "Installing");
        assert_eq!(app.notices.len(), told, "not ready yet");
        send(&mut app, Message::KeyFound { product: "d2lod", key });
        // Its unpacking began: nothing stands in its way.
        assert_eq!(app.launching.get("d2lod"), Some(&Launching::Installing));
        std::fs::remove_dir_all(expansion.download_in(&root)).unwrap();
        send(&mut app, Message::SetUp { product: "d2lod", result: Ok(installed) });
        assert!(app.is_present("d2lod") && app.launching.is_empty());
        assert_ne!(app.primary("d2").label, "Installing");
        assert_eq!(app.notices.len(), told + 1);
    }

    #[test]
    fn versions_of_one_game_share_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.installs.insert("wow".to_owned(), present("1.0"));
        send(&mut app, Message::Install("wow_classic"));
        let facts = installer::tests::facts(true);
        send(&mut app, Message::InstallFacts { product: "wow_classic", result: Ok(facts) });
        let dialog = app.install.as_ref().unwrap();
        assert!(dialog.fixed && dialog.folder == std::path::Path::new("/games/example"));
        send(&mut app, Message::Escape);
        assert!(app.install.is_none());
    }

    #[test]
    fn only_games_of_the_account_can_be_installed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        open_client(&mut app);
        assert_eq!(app.primary("fenris"), Primary { label: "Install", press: None });
        assert!(app.button_hint("fenris").unwrap().contains("does not have"));
        send(&mut app, Message::Install("fenris"));
        assert!(app.install.is_none());
        assert_eq!(app.primary("pro").press, Some(Press::Install), "free to play");
    }

    #[test]
    fn closing_the_client_pauses_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = outdated(dir.path());
        send(&mut app, Message::Update("fenris"));
        let _ = app.act(Action::CloseClient);
        assert!(fake(&app).is_told_to_stop());
        assert_eq!(app.settings.downloads.len(), 1);
    }

    #[test]
    fn an_update_the_official_client_paused_is_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.installs.insert("fenris".to_owned(), "/games/d4".into());
        let check = |app: &mut App, playable| {
            let unfinished = Some(Unfinished {
                playable,
                done: 68,
                total: 100,
                available: 40,
                optimal: 60,
                at: std::time::UNIX_EPOCH,
            });
            let state = Installed::Present {
                root: "/games/d4".into(),
                version: "2".to_owned(),
                unfinished,
            };
            app.live.insert(("fenris".to_owned(), app.settings.region), Live::Ready("2".into()));
            send(app, Message::InstallsChecked(vec![("fenris".to_owned(), state)]));
        };
        check(&mut app, true);
        assert_eq!(app.downloads.get("fenris").unwrap().stage(), Stage::Paused);
        assert_eq!(app.primary("fenris").press, Some(Press::Play));
        check(&mut app, false);
        assert_eq!(app.primary("fenris").press, Some(Press::Continue));
    }
}

/// Settings › Notifications, and how what the social side raises goes by
/// it and by a group's own settings.
#[cfg(test)]
mod notify_tests {
    use super::*;
    use crate::alerts::{Category, Column, Decision, Who};
    use crate::friends::{Friend, Status};

    fn app(dir: &std::path::Path) -> App {
        let paths = Paths {
            settings: dir.join("settings.json"),
            data_dir: dir.join("data"),
            cache_dir: dir.join("cache"),
        };
        let mut app = App::new(Settings::default(), paths);
        app.client_window = Some(window::Id::unique());
        app
    }

    fn send(app: &mut App, message: Message) {
        let _ = app.update(message);
    }

    fn friend(id: &str, online: bool, favorite: bool) -> Friend {
        Friend {
            id: id.to_owned(),
            battle_tag: format!("Pat{id}#1234"),
            status: if online { Status::Online } else { Status::Offline(None) },
            activity: None,
            game: None,
            favorite,
            since: None,
            note: None,
            real_id: false,
            full_name: None,
        }
    }

    fn shown(friends: Vec<Friend>) -> Message {
        Message::Social(link::Update::Shown { friends, notifications: notifications::Notifications::new() })
    }

    const BOTH: Decision = Decision { toast: true, sound: true };
    const NONE: Decision = Decision { toast: false, sound: false };

    #[test]
    fn a_status_tells_which_world_of_warcraft_it_is() {
        assert_eq!(wow_flavour("Forever - A Place"), Some("wow-forever"));
        assert_eq!(wow_flavour("Classic - A Place"), Some("wow-classic"));
        assert_eq!(wow_flavour("Mists of Pandaria Classic - A Place"), Some("wow-classic"));
        assert_eq!(wow_flavour("Burning Crusade Anniversary"), Some("wow-classic"));
        assert_eq!(wow_flavour("A Place - Forever Classic"), None);
        assert_eq!(wow_flavour("Main Menu"), None);
    }

    #[test]
    fn what_a_friend_does_in_a_game_shows_once_its_texts_are_loaded() {
        use openbnet_social::presence::{Game, RichPresence};
        use sha2::Digest;
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let wow = u32::from_be_bytes(*b"\0WoW");
        let key = RichPresence { program: wow, stream: 5, id: 3 };
        let mut playing = friend("1", true, false);
        playing.activity = Some("World of Warcraft".to_owned());
        playing.game = Some(Game { program: wow, rich_presence: Some(key), doing: None });
        let idle = friend("2", true, false);
        send(&mut app, shown(vec![playing.clone(), idle.clone()]));
        // The game shows by its icon; its name stands until the texts came.
        assert_eq!(app.game_of(&playing).map(|title| title.name), Some("World of Warcraft"));
        assert_eq!(app.doing(&playing), None);
        assert_eq!(playing.line(0, app.doing(&playing)), "World of Warcraft");

        // The server says where the game's texts are; then they load.
        let texts = b"<Locale><e id=\"3\">Main Menu</e><e id=\"4\">Round {0}</e></Locale>";
        let handle = openbnet_social::resources::ContentHandle {
            region: 0,
            usage: u32::from_be_bytes(*b"exam"),
            hash: sha2::Sha256::digest(texts).to_vec(),
            url: None,
        };
        let file = crate::rich_presence::File::new(wow, 5, &handle).unwrap();
        send(&mut app, Message::Social(link::Update::StatusTexts(file.clone())));
        assert_eq!(app.doing(&playing), None);
        let table = std::sync::Arc::new(crate::rich_presence::parse(texts).unwrap());
        send(&mut app, Message::StatusTexts { file: file.clone(), result: Ok(table) });
        assert_eq!(app.doing(&playing), Some("Main Menu"));
        assert_eq!(playing.line(0, app.doing(&playing)), "Main Menu");

        // A text that wants values stays the game's name; so does one the
        // file lacks, and a file that did not load.
        for id in [4, 99] {
            let rich_presence = Some(RichPresence { id, ..key });
            playing.game = Some(Game { program: wow, rich_presence, doing: None });
            assert_eq!(playing.line(0, app.doing(&playing)), "World of Warcraft");
        }
        // The server's finished line goes before the list's text: it has
        // what the game filled in.
        let told = Some("Forever - A Place".to_owned());
        playing.game = Some(Game { program: wow, rich_presence: Some(key), doing: told.clone() });
        assert_eq!(app.doing(&playing), Some("Forever - A Place"));
        assert_eq!(app.game_of(&playing).map(|title| title.id), Some("wow-forever"));
        playing.game = Some(Game { program: wow, rich_presence: None, doing: told });
        assert_eq!(playing.line(0, app.doing(&playing)), "Forever - A Place");
        send(&mut app, Message::StatusTexts { file, result: Err("expected by this test".to_owned()) });
        playing.game = Some(Game { program: wow, rich_presence: Some(key), doing: None });
        assert_eq!(app.doing(&playing), None);
        // One who plays nothing has neither a game nor a text.
        assert_eq!((app.game_of(&idle), app.doing(&idle)), (None, None));
        // A game openbnet does not know has no icon, and still its text.
        let unknown = u32::from_be_bytes(*b"ZZZZ");
        playing.game = Some(Game { program: unknown, rich_presence: None, doing: None });
        assert_eq!(app.game_of(&playing), None);
    }

    #[test]
    fn friends_coming_online_follow_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, shown(vec![friend("1", false, true), friend("2", false, false)]));
        // The first list names no one.
        assert!(app.alerted.is_empty());
        send(&mut app, shown(vec![friend("1", true, true), friend("2", true, false)]));
        // "Favorites" by default.
        assert_eq!(app.alerted, [(Category::FriendOnline, BOTH), (Category::FriendOnline, NONE)]);

        app.alerted.clear();
        send(&mut app, Message::NotifyCell(Category::FriendOffline, Column::Toast, Who::All));
        assert_eq!(app.saved_shown, Some(app.saved_count));
        send(&mut app, shown(vec![friend("1", false, true), friend("2", false, false)]));
        let toast_only = Decision { toast: true, sound: false };
        assert_eq!(app.alerted, [(Category::FriendOffline, toast_only), (Category::FriendOffline, toast_only)]);
        // Saved with the settings.
        assert_eq!(Settings::load(&dir.path().join("settings.json")).notify.row(Category::FriendOffline).toast, Who::All);
    }

    #[test]
    fn a_mention_goes_by_the_groups_bell_then_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let mention = || {
            Message::Social(link::Update::Mentioned {
                group: 5,
                channel: 6,
                name: "Someone#1234".to_owned(),
                text: "hi".to_owned(),
            })
        };
        send(&mut app, mention());
        assert_eq!(app.alerted, [(Category::Mention, BOTH)]);

        // The channel's bell: "Mentions Only" still tells, "None" does not.
        let settings = chat::Notifications::default().with(6, chat::Notify::Mentions);
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings: settings.clone() }));
        send(&mut app, mention());
        assert_eq!(app.alerted.len(), 2);
        let settings = settings.with(6, chat::Notify::Nothing);
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings }));
        send(&mut app, mention());
        assert_eq!(app.alerted.len(), 2);

        // The group's "Enable notifications" off: nothing either.
        let mut settings = chat::Notifications::default();
        settings.enabled = false;
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings }));
        send(&mut app, mention());
        assert_eq!(app.alerted.len(), 2);

        // Allowed by the group, then the page: toasts off leaves the sound.
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings: Default::default() }));
        send(&mut app, Message::NotifyOption(NotifyOption::Toasts, false));
        send(&mut app, mention());
        assert_eq!(app.alerted[2], (Category::Mention, Decision { toast: false, sound: true }));
    }

    #[test]
    fn a_channel_not_shown_goes_under_the_bell_as_its_group_allows() {
        use notifications::Id;
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let channel = |id, name: &str| chat::Channel {
            id,
            name: name.to_owned(),
            description: String::new(),
            everyone: true,
            lines: Vec::new(),
            unread: false,
            loaded: true,
            voice: true,
        };
        app.chats.groups.push(chat::Group {
            id: 5,
            name: "Raiders".to_owned(),
            message: None,
            description: String::new(),
            channels: vec![channel(6, "General"), channel(7, "toots")],
            members: Vec::new(),
            role: 4,
            privacy: chat::Privacy::default(),
            multichat: false,
            invited: Vec::new(),
        });
        let unread = |channel| {
            Message::Social(link::Update::Unread(chat::Room::Channel { group: 5, channel }))
        };
        let card = |app: &App, channel| {
            app.notifications.list().iter().find(|shown| shown.id == Id::Channel { group: 5, channel }).cloned()
        };

        send(&mut app, unread(6));
        let shown = card(&app, 6).expect("a notification for the channel");
        assert_eq!((shown.title.as_str(), shown.text.as_str()), ("Raiders", "General"));
        assert!(app.chats.group(5).unwrap().channels[0].unread);
        assert!(app.settings.notifications.iter().any(|(id, ..)| id == "channel:5:6"), "kept for the next run");

        // "Mentions" or "Nothing" on the channel, or the group's
        // notifications off: no notification.
        let settings = chat::Notifications::default().with(7, chat::Notify::Mentions);
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings: settings.clone() }));
        send(&mut app, unread(7));
        assert!(card(&app, 7).is_none());
        let settings = settings.with(7, chat::Notify::Nothing);
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings }));
        send(&mut app, unread(7));
        assert!(card(&app, 7).is_none());
        let off = chat::Notifications { enabled: false, ..chat::Notifications::default() };
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings: off }));
        send(&mut app, unread(6));
        send(&mut app, Message::Social(link::Update::GroupNotifications { group: 5, settings: Default::default() }));

        // "View": off the bell, and the channel open.
        send(&mut app, Message::ViewNotification(Id::Channel { group: 5, channel: 6 }));
        assert!(card(&app, 6).is_none());
        assert_eq!(app.chats.open, Some(chat::Room::Channel { group: 5, channel: 6 }));
        assert!(app.chats.window.is_some());

        // The channel shown: its messages are read there, nothing raised.
        send(&mut app, unread(6));
        assert!(card(&app, 6).is_none());

        // Another channel, then "Group Notification Settings" in its "…".
        send(&mut app, unread(7));
        assert!(card(&app, 7).is_some());
        send(&mut app, Message::NotificationMore(Some(Id::Channel { group: 5, channel: 7 })));
        send(&mut app, Message::BellGroupSettings(5));
        assert!(app.notification_more.is_none());
        assert!(matches!(app.chats.dialog, Some(chat::Dialog::Notifications { group: 5, .. })));
        assert!(card(&app, 7).is_some(), "it stays until dismissed");
    }

    #[test]
    fn nobody_signs_in_before_the_first_questions_are_answered() {
        use crate::setup::Event as Ask;
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.client_window = None;
        assert!(!app.settings.set_up);
        let _ = app.ask_setup();
        let window = app.setup_window.unwrap();
        let saved = SavedAccount { profile: Some(Profile { account_id: None, battle_tag: Some("Example#1".to_owned()) }), library: None };
        send(&mut app, Message::AccountLoaded(Ok(saved)));
        assert_eq!(app.flow.phase, model::Phase::Starting);
        assert!(app.login_window.is_none() && app.account.is_none());

        for event in [Ask::Next, Ask::Services(true), Ask::ServicesUnderstood(true), Ask::Next] {
            send(&mut app, Message::Setup(event));
        }
        send(&mut app, Message::Setup(Ask::Voice(true)));
        send(&mut app, Message::Setup(Ask::VoiceUnderstood(true)));
        send(&mut app, Message::Setup(Ask::Next));
        send(&mut app, Message::Setup(Ask::Layout(Layout::Official)));
        assert!(!look::is_own(), "shown at once");
        // Nothing is kept yet.
        assert!(!app.store.uses_services() && !app.settings.client.online_services);
        assert!(!app.settings.set_up && app.calling.loading.is_none());

        send(&mut app, Message::Setup(Ask::Next));
        assert!(app.setup.is_none() && app.setup_window.is_none());
        assert!(app.store.uses_services() && app.calling.loading.is_some());
        assert!(app.login_window.is_some() && app.account.is_some(), "it goes on by itself");
        let kept = Settings::load(&app.paths.settings);
        assert!(kept.set_up && kept.client.online_services);
        assert_eq!(kept.client.layout, Layout::Official);
        assert!(!kept.voice.enabled, "not before its library is here");
        send(&mut app, Message::Call(calling::Event::Installed(Ok(()))));
        assert!(Settings::load(&app.paths.settings).voice.enabled);
        // That window's end is no news any more.
        send(&mut app, Message::WindowClosed(window));
        assert_ne!(app.flow.phase, model::Phase::Exiting);
    }

    #[test]
    fn what_was_on_is_switched_off_by_the_first_questions() {
        use crate::setup::Event as Ask;
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.settings.client.online_services = true;
        app.settings.voice.enabled = true;
        app.store.use_services(true);
        let _ = app.ask_setup();
        for event in [Ask::Services(false), Ask::ServicesUnderstood(true), Ask::Next, Ask::Next] {
            send(&mut app, Message::Setup(event));
        }
        send(&mut app, Message::Setup(Ask::Next));
        assert!(app.setup.is_none() && !app.store.uses_services());
        let kept = Settings::load(&app.paths.settings);
        assert!(kept.set_up && !kept.client.online_services && !kept.voice.enabled);
    }

    #[test]
    fn the_interface_size_is_kept_and_the_windows_keep_theirs() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        assert_eq!(app.scale_factor(window::Id::unique()), 1.0);
        let (id, _) = app.open_window(own_window(
            Size::new(1280.0, 800.0),
            Size::new(1024.0, 640.0),
            true,
        ));
        send(&mut app, Message::Resized(id, Size::new(1300.0, 820.0)));
        send(&mut app, Message::ClientOption(ClientOption::Size(150)));
        assert_eq!(app.scale_factor(id), 1.5);
        assert_eq!(Settings::load(&app.paths.settings).client.size, Some(150));
        // In the units of the views: iced makes them larger on screen.
        let shape = Shape { size: Size::new(1300.0, 820.0), min: Some(Size::new(1024.0, 640.0)) };
        assert_eq!(app.shapes.get(&id), Some(&shape));
        send(&mut app, Message::ClientOption(ClientOption::Size(100)));
        assert_eq!(app.settings.client.size, None);
        send(&mut app, Message::WindowClosed(id));
        assert!(!app.shapes.contains_key(&id));
    }

    #[test]
    fn the_layout_changes_at_once_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        assert!(look::is_own());
        send(&mut app, Message::ClientOption(ClientOption::Layout(Layout::Official)));
        assert!(!look::is_own());
        assert_eq!(app.settings.client.layout, Layout::Official);
        // With the next start too.
        look::set(Layout::OpenBattlenet);
        let saved = Settings::load(&app.paths.settings);
        assert_eq!(saved.client.layout, Layout::Official);
        let _ = App::new(saved, app.paths.clone());
        assert!(!look::is_own());
        send(&mut app, Message::OpenAppSettings);
        send(&mut app, Message::ResetSettings);
        assert!(look::is_own());
    }

    #[test]
    fn reset_asks_first_and_restores_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        send(&mut app, Message::OpenNotifySettings(Some(crate::alerts::Section::Chats)));
        assert!(app.settings_open);
        assert_eq!(app.settings_page, SettingsPage::Notifications);
        assert!(app.notify_open.contains(&crate::alerts::Section::Chats));
        send(&mut app, Message::NotifyOption(NotifyOption::Sounds, false));
        // The slider does not move with the sounds off.
        send(&mut app, Message::NotifyVolume(20));
        assert_eq!(app.settings.notify.volume, 100);
        send(&mut app, Message::ResetSettings);
        assert!(app.reset_asked && !app.settings.notify.sounds);
        send(&mut app, Message::ConfirmReset(false));
        assert!(!app.reset_asked && !app.settings.notify.sounds);
        send(&mut app, Message::ResetSettings);
        // Escape closes the question, not the settings.
        send(&mut app, Message::Escape);
        assert!(!app.reset_asked && app.settings_open);
        send(&mut app, Message::ResetSettings);
        send(&mut app, Message::ConfirmReset(true));
        assert_eq!(app.settings.notify, crate::alerts::Settings::default());

        send(&mut app, Message::NotifyFoldAll);
        assert!(app.notify_open.is_empty());
        send(&mut app, Message::NotifyFoldAll);
        assert_eq!(app.notify_open.len(), 4);
    }

    #[test]
    fn whispers_are_chats() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let line = |own: bool| chat::Line {
            author: if own { 1 } else { 9 },
            name: "Pat".to_owned(),
            own,
            text: "hello".to_owned(),
            time: 1,
            sending: false,
            gifs: Vec::new(),
        };
        let lines = |own| Message::Social(link::Update::Lines {
            room: chat::Room::Whisper(9),
            lines: vec![line(own)],
            history: false,
        });
        send(&mut app, lines(false));
        send(&mut app, lines(false));
        send(&mut app, lines(true));
        let categories: Vec<Category> = app.alerted.iter().map(|(category, _)| *category).collect();
        assert_eq!(categories, [Category::NewChat, Category::IncomingMessage, Category::OutgoingMessage]);
        // Defaults: a new chat shows and sounds; later ones only sound;
        // one's own makes no sound.
        assert_eq!(app.alerted[0].1, BOTH);
        assert_eq!(app.alerted[1].1, Decision { toast: false, sound: true });
        assert_eq!(app.alerted[2].1, NONE);
    }
}
