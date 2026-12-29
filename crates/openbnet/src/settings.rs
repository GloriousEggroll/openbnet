// SPDX-License-Identifier: GPL-3.0-or-later
//! Launcher settings, persisted as JSON in the user's config directory.
//!
//! The file is only ever a convenience: a missing or unreadable file yields
//! the defaults so the launcher always starts.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use openbnet_core::catalog;
use openbnet_core::ribbit::Region;
use openbnet_runner::proton::{self, LATEST_GE, Proton};
use serde::{Deserialize, Serialize};

use crate::downloads::Saved;
use crate::look::Layout;
use crate::shelf::Sort;

pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where the account plays, as its library last told.
    pub region: Region,
    /// Id of the title whose page was shown last.
    pub selected_title: Option<String>,
    /// Selected variant (product code) by title id.
    pub variants: BTreeMap<String, String>,
    /// Game account to play on (`openbnet_account::License::key`) by product
    /// code. An entry stays when the library does not have the license (any
    /// more), in case it comes back.
    pub licenses: BTreeMap<String, String>,
    /// Where to play the games that let one choose (`model::regions`), by
    /// product code. The others, and those not in here, go by `region`.
    pub game_regions: BTreeMap<String, Region>,
    /// Installation root by product code.
    pub installs: BTreeMap<String, PathBuf>,
    /// Name of the Proton to run games with (`openbnet_runner::proton`);
    /// `None` leaves the choice to openbnet.
    pub proton: Option<String>,
    /// The same for single games, by title id. They go before `proton`.
    pub proton_overrides: BTreeMap<String, String>,
    /// The latest release of GE-Proton found, such as `GE-Proton11-19`: the
    /// default, see `openbnet_runner::proton::choose`.
    pub latest_proton: Option<String>,
    /// What to start games with, by title id
    /// (`openbnet_runner::options::Options`).
    pub launch_options: BTreeMap<String, String>,
    /// Title ids in the favorites bar, in order. `None` until the bar was
    /// filled with the player's games, or edited.
    pub favorites: Option<Vec<String>>,
    /// When each title was last started from here, in seconds since the Unix
    /// epoch, by title id.
    pub last_played: BTreeMap<String, u64>,
    /// Order of the player's own games in the library.
    pub sort: Sort,
    /// That of all others; `None` is the publisher's.
    pub general_sort: Option<Sort>,
    /// Whether the library lists, of all games and the search results, only
    /// those the player does not have.
    pub only_not_owned: bool,
    /// Whether the library lists only games included with Xbox Game Pass.
    pub only_game_pass: bool,
    /// Whether the links above a game's page are icons without words.
    pub icon_links: bool,
    /// What the account shows its friends.
    pub presence: crate::friends::Presence,
    /// The friends panel is folded away to the window's edge.
    pub social_collapsed: bool,
    /// The bar at the left of openbnet's own layout shows icons only.
    pub side_collapsed: bool,
    /// The lists of friends that are folded.
    pub folded_groups: std::collections::BTreeSet<crate::friends::Group>,
    /// Up to when each notification under the bell was seen and dismissed,
    /// in seconds since the Unix epoch, by its id.
    pub notification_marks: std::collections::BTreeMap<String, (u64, u64)>,
    /// The conversations under the bell: their id, who it is with, and when
    /// the last message came. The server only tells of unread ones, and
    /// they stay until the user takes them off.
    pub notifications: Vec<(String, String, u64)>,
    /// The user said to be old enough for what is shown on the home page.
    pub of_age: bool,
    /// Announcements under "What's New" that were on screen, and those the
    /// user cleared, as long as the publisher has them.
    pub seen_news: BTreeSet<String>,
    pub cleared_news: BTreeSet<String>,
    /// Games being installed and updated.
    pub downloads: Vec<Saved>,
    /// Settings › Downloads.
    pub downloading: DownloadSettings,
    /// The build that was downloaded ahead of its release, or that the user
    /// did not want, by product code.
    pub downloaded_ahead: BTreeMap<String, String>,
    /// The version of an automatic update that the user called off.
    pub skipped_updates: BTreeMap<String, String>,
    /// Where games are that the user took off the list without deleting
    /// them: they are not put back by themselves.
    pub left_out: BTreeMap<String, PathBuf>,
    /// What was downloaded of the games in `openbnet_core::classic`, by
    /// product code.
    pub installers: BTreeMap<String, Installer>,
    /// Language of the game installed last, such as `enUS`.
    pub locale: Option<String>,
    /// Expansions the account has that change how their game looks
    /// (`openbnet_content::Edition::id`).
    pub expansions: BTreeSet<String>,
    /// What "Additional command line arguments" held when it was switched
    /// off, by title id: back when it is switched on.
    pub launch_options_off: BTreeMap<String, String>,
    /// The questions of the first start were answered ([`crate::setup`]).
    pub set_up: bool,
    /// Settings › App.
    pub client: ClientSettings,
    /// Settings › Friends & Chat.
    pub social: SocialSettings,
    /// Settings › Voice Chat.
    pub voice: crate::voice::VoiceSettings,
    /// The friends list is in a window of its own.
    pub friends_undocked: bool,
    /// Settings › Notifications.
    pub notify: crate::alerts::Settings,
}

/// A downloaded game that has an installer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installer {
    /// The game's folder.
    pub root: PathBuf,
    pub locale: String,
    /// Its expansion is installed after it.
    #[serde(default)]
    pub expansion: bool,
}

/// The interface sizes to choose from, in percent.
pub const SIZES: [u16; 7] = [100, 110, 125, 150, 175, 200, 250];

/// Settings › App, as in the official client.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientSettings {
    /// openbnet's own look, or one after the official client.
    pub layout: Layout,
    /// "INTERFACE SIZE", in percent of the size the desktop gives; `None`
    /// is 100. Not in the official client, which takes the desktop's.
    pub size: Option<u16>,
    /// Such as `enUS`, which it is when not chosen.
    pub language: Option<String>,
    pub on_launch: OnLaunch,
    /// Counts down before closing for a game.
    pub countdown: bool,
    pub on_close: OnClose,
    /// Starts with the computer.
    pub autostart: bool,
    /// And then without its window.
    pub autostart_hidden: bool,
    pub start_page: StartPage,
    pub several_instances: bool,
    /// "Connect to Battle.net's social and login services": whether
    /// openbnet uses the login server the official client connects to, for
    /// friends, chat, groups, the bell, the account's status and signing
    /// games in. Not in the official client, which is allowed to. Off until
    /// the user chooses it, knowing what Blizzard's license agreement says.
    pub online_services: bool,
}

impl ClientSettings {
    pub fn language(&self) -> &str {
        self.language.as_deref().unwrap_or("enUS")
    }

    /// The interface size to offer: one of [`SIZES`], as a saved one that
    /// is not is taken for the nearest.
    pub fn size(&self) -> u16 {
        let wanted = self.size.unwrap_or(100);
        SIZES.into_iter().min_by_key(|size| size.abs_diff(wanted)).unwrap_or(100)
    }
}

/// Settings › Downloads, as in the official client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadSettings {
    /// "Default install directory"; `None` is openbnet's own choice.
    pub folder: Option<PathBuf>,
    /// "Scan for Battle.net games in the background every time …".
    pub scan: bool,
    /// "Automatically create a desktop icon for games during installation",
    /// and one in the application menu.
    pub icons: bool,
    pub menu_icons: bool,
    /// "Pause downloads and updates when I launch a game".
    pub pause_in_game: bool,
    /// "Notify me when games automatically begin updating".
    pub notify: bool,
    pub updates: AutoUpdates,
    /// For [`AutoUpdates::PerGame`], by product code.
    pub games: BTreeMap<String, OwnUpdates>,
    /// "Latest Updates" and "Pre-release Content", in KB/s.
    pub limit: RateLimit,
    pub ahead_limit: RateLimit,
    /// "Only auto-update games between these hours".
    pub hours: Hours,
}

impl Default for DownloadSettings {
    fn default() -> DownloadSettings {
        DownloadSettings {
            folder: None,
            scan: true,
            icons: true,
            menu_icons: true,
            pause_in_game: true,
            notify: true,
            updates: AutoUpdates::default(),
            games: BTreeMap::new(),
            limit: RateLimit::default(),
            ahead_limit: RateLimit::default(),
            hours: Hours::default(),
        }
    }
}

impl DownloadSettings {
    /// What happens by itself to `product`, if it was played `recently`.
    pub fn wanted(&self, product: &str, recently: bool) -> OwnUpdates {
        let own = self.own(product);
        let counts = recently || self.updates == AutoUpdates::PerGame;
        OwnUpdates { update: own.update && counts, ahead: own.ahead && counts }
    }

    /// What is chosen for `product`, by itself or with all others.
    pub fn own(&self, product: &str) -> OwnUpdates {
        match self.updates {
            AutoUpdates::Never => OwnUpdates { update: false, ahead: false },
            AutoUpdates::Latest => OwnUpdates { update: true, ahead: false },
            AutoUpdates::Ahead => OwnUpdates { update: true, ahead: true },
            AutoUpdates::PerGame => self.games.get(product).copied().unwrap_or_default(),
        }
    }

    /// Chooses for `product` alone. The others among `all` stay as they are.
    pub fn choose(&mut self, product: &str, own: OwnUpdates, all: impl Iterator<Item = String>) {
        if self.updates != AutoUpdates::PerGame {
            self.games = all.map(|one| (one.clone(), self.own(&one))).collect();
            self.updates = AutoUpdates::PerGame;
        }
        self.games.insert(product.to_owned(), own);
    }
}

/// "Automatic updates".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoUpdates {
    Never,
    Latest,
    /// With what is offered ahead of its release.
    #[default]
    Ahead,
    PerGame,
}

impl AutoUpdates {
    pub const ALL: [AutoUpdates; 4] =
        [AutoUpdates::Never, AutoUpdates::Latest, AutoUpdates::Ahead, AutoUpdates::PerGame];

    pub fn name(self) -> &'static str {
        match self {
            AutoUpdates::Never => t!("Never automatically apply updates"),
            AutoUpdates::Latest => t!("Apply latest updates for recently played games"),
            AutoUpdates::Ahead => {
                t!("Apply latest updates and download pre-release content for recently played games")
            }
            AutoUpdates::PerGame => t!("Game specific settings"),
        }
    }
}

/// What one game does by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnUpdates {
    pub update: bool,
    /// Downloads what is offered ahead of its release.
    pub ahead: bool,
}

impl Default for OwnUpdates {
    fn default() -> OwnUpdates {
        OwnUpdates { update: true, ahead: true }
    }
}

/// A limit in KB/s. The number stays while it is off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RateLimit {
    pub on: bool,
    pub rate: Option<u32>,
}

impl RateLimit {
    /// Bytes a second.
    pub fn bytes(self) -> Option<u64> {
        let rate = self.rate.filter(|rate| self.on && *rate > 0)?;
        Some(u64::from(rate) * 1000)
    }
}

/// A time of day, in minutes since midnight, which may go past midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hours {
    pub on: bool,
    pub from: u16,
    pub to: u16,
}

const DAY: u16 = 24 * 60;

impl Default for Hours {
    fn default() -> Hours {
        Hours { on: false, from: 2 * 60, to: 5 * 60 }
    }
}

impl Hours {
    /// How long it is. The whole day rather than nothing.
    pub fn length(self) -> u16 {
        match (self.to % DAY + DAY - self.from % DAY) % DAY {
            0 => DAY,
            length => length,
        }
    }

    /// Whether it is the time now, or there is no limit.
    pub fn include(self, now: u16) -> bool {
        !self.on || (now % DAY + DAY - self.from % DAY) % DAY < self.length()
    }

    /// Moves its begin or its end by `hours`, round the clock.
    pub fn step(&mut self, end: bool, hours: i16) {
        let side = if end { &mut self.to } else { &mut self.from };
        *side = (*side as i16 % DAY as i16 + hours * 60).rem_euclid(DAY as i16) as u16;
    }
}

/// What becomes of the client when a game starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnLaunch {
    #[default]
    KeepOpen,
    Minimize,
    Tray,
    Exit,
}

impl OnLaunch {
    pub const ALL: [OnLaunch; 4] =
        [OnLaunch::KeepOpen, OnLaunch::Minimize, OnLaunch::Tray, OnLaunch::Exit];

    pub fn name(self) -> &'static str {
        match self {
            OnLaunch::KeepOpen => t!("Keep OpenBattlenet open"),
            OnLaunch::Minimize => t!("Minimize OpenBattlenet"),
            OnLaunch::Tray => t!("Minimize OpenBattlenet to the system tray"),
            OnLaunch::Exit => t!("Exit OpenBattlenet completely"),
        }
    }
}

/// What the client window's X does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnClose {
    Tray,
    #[default]
    Exit,
}

impl OnClose {
    pub const ALL: [OnClose; 2] = [OnClose::Tray, OnClose::Exit];

    pub fn name(self) -> &'static str {
        match self {
            OnClose::Tray => t!("Minimize OpenBattlenet to the system tray"),
            OnClose::Exit => t!("Exit OpenBattlenet completely"),
        }
    }
}

/// What the client shows first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPage {
    #[default]
    Home,
    LastGame,
}

impl StartPage {
    pub const ALL: [StartPage; 2] = [StartPage::Home, StartPage::LastGame];

    pub fn name(self) -> &'static str {
        match self {
            StartPage::Home => t!("Home Page"),
            StartPage::LastGame => t!("Last Viewed Game Page"),
        }
    }
}

/// Settings › Friends & Chat, as in the official client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SocialSettings {
    /// "Hide friends' Real ID": BattleTags instead of real names.
    pub hide_real_id: bool,
    /// "Hide offline friends:" those offline more than 30 days, or `all`.
    pub hide_offline: bool,
    pub hide_offline_all: bool,
    /// "Alert me (by flashing) when I receive a chat message".
    pub flash: bool,
    /// "Filter mature language from chat".
    pub filter_language: bool,
    /// "Let others know when I am typing".
    pub share_typing: bool,
    /// "Display images and videos when posted as links to chat".
    pub show_media: bool,
    /// "Automatically create pop-out windows for new chats", and under it
    /// "Hide new chat windows when playing a Battle.net game".
    pub auto_popout: bool,
    pub hide_popouts_in_game: bool,
    /// The user's own GIPHY API key, for the GIF button; the environment's
    /// `OPENBNET_GIPHY_KEY` goes first. Not in the official client, which
    /// has a key of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub giphy_key: Option<String>,
}

impl Default for SocialSettings {
    fn default() -> SocialSettings {
        SocialSettings {
            hide_real_id: false,
            hide_offline: false,
            hide_offline_all: false,
            flash: true,
            filter_language: true,
            share_typing: true,
            show_media: true,
            auto_popout: false,
            hide_popouts_in_game: true,
            giphy_key: None,
        }
    }
}

impl Settings {
    /// Reads `path`; any problem (missing file, bad JSON) means defaults.
    pub fn load(path: &Path) -> Settings {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                eprintln!("openbnet: ignoring unreadable {}: {error}", path.display());
                Settings::default()
            }),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("openbnet: could not read {}: {error}", path.display());
                }
                Settings::default()
            }
        }
    }

    /// Moves choices saved by versions with a different catalog to where they
    /// belong now: World of Warcraft was one title with all its variants
    /// before it became three. Also, not having chosen a Proton used to be
    /// saved as umu's name for the latest one, and Lord of Destruction had
    /// a Proton and launch options of its own.
    pub fn migrate(&mut self) {
        if matches!(self.proton.as_deref(), Some("" | LATEST_GE)) {
            self.proton = None;
        }
        // Lord of Destruction had settings of its own; it has Diablo II's now.
        let kept = [&mut self.launch_options, &mut self.launch_options_off, &mut self.proton_overrides];
        for kept in kept {
            if let Some(value) = kept.remove("d2lod") {
                kept.entry("d2".to_owned()).or_insert(value);
            }
        }
        let moved: Vec<(String, String, &'static str)> = self
            .variants
            .iter()
            .filter_map(|(title, product)| {
                let (home, _) = catalog::title_for_product(product)?;
                (home.id != title).then(|| (title.clone(), product.clone(), home.id))
            })
            .collect();
        for (title, product, home) in moved {
            self.variants.remove(&title);
            self.variants.entry(home.to_owned()).or_insert(product);
            if self.selected_title.as_deref() == Some(title.as_str()) {
                self.selected_title = Some(home.to_owned());
            }
        }
    }

    /// Writes to a temporary file next to `path` and renames it over `path`,
    /// so a crash mid-write never leaves a truncated settings file behind.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;

        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(&json)?;
            file.sync_all()?;
        }
        fs::rename(&temporary, path)
    }
}

/// An entry of the list of Protons to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtonChoice {
    pub label: String,
    /// For [`Settings::proton`].
    pub value: Option<String>,
    pub selected: bool,
}

/// The default, named after what it stands for now, then every Proton that
/// is installed. A `choice` that is gone counts as the default, as it does
/// when a game starts. `latest` is the latest release of GE-Proton known.
pub fn proton_choices(
    installed: &[Proton],
    choice: Option<&str>,
    latest: Option<&str>,
) -> Vec<ProtonChoice> {
    let present = choice.filter(|choice| installed.iter().any(|proton| proton.name == *choice));
    let label = match proton::choose(installed, None, latest) {
        Some(default) => t!("Default ({name})", name = short_name(&default.name)),
        None => t!("GE-Proton (latest, downloaded on first launch)").to_owned(),
    };
    let default = ProtonChoice {
        label,
        value: None,
        selected: present.is_none(),
    };
    let others = installed.iter().map(|proton| ProtonChoice {
        label: short_name(&proton.name).to_owned(),
        value: Some(proton.name.clone()),
        selected: present == Some(proton.name.as_str()),
    });
    std::iter::once(default).chain(others).collect()
}

/// The entries for one game: the global choice, named after what it stands
/// for now, then every Proton that is installed. `choice` is the game's.
pub fn override_choices(
    installed: &[Proton],
    global: Option<&str>,
    choice: Option<&str>,
    latest: Option<&str>,
) -> Vec<ProtonChoice> {
    let mut choices = proton_choices(installed, choice, latest);
    choices[0].label = match proton::choose(installed, global, latest) {
        Some(global) => t!("Global ({name})", name = short_name(&global.name)),
        None => t!("Global (latest GE-Proton)").to_owned(),
    };
    choices
}

/// The chosen Proton's name when it is no longer installed.
pub fn missing_proton<'a>(installed: &[Proton], choice: Option<&'a str>) -> Option<&'a str> {
    choice.filter(|choice| installed.iter().all(|proton| proton.name != *choice))
}

/// Builds of GE-Proton name the processor, which says nothing here.
pub fn short_name(name: &str) -> &str {
    name.strip_suffix("-x86_64").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interface_size_is_one_to_choose() {
        let mut client = ClientSettings::default();
        assert_eq!(client.size(), 100);
        client.size = Some(125);
        assert_eq!(client.size(), 125);
        // Written by hand, or offered no more.
        client.size = Some(130);
        assert_eq!(client.size(), 125);
        client.size = Some(900);
        assert_eq!(client.size(), 250);
        client.size = Some(0);
        assert_eq!(client.size(), 100);
    }

    fn protons(names: &[&str]) -> Vec<Proton> {
        names
            .iter()
            .map(|name| Proton {
                name: (*name).to_owned(),
                path: PathBuf::from("/protons").join(name),
            })
            .collect()
    }

    fn listed(names: &[&str], choice: Option<&str>) -> Vec<String> {
        proton_choices(&protons(names), choice, Some("GE-Proton11-19"))
            .into_iter()
            .map(|entry| {
                let mark = if entry.selected { "* " } else { "" };
                format!("{mark}{} = {}", entry.label, entry.value.as_deref().unwrap_or("-"))
            })
            .collect()
    }

    #[test]
    fn hours_may_go_past_midnight() {
        let mut hours = Hours::default();
        assert!(hours.include(720), "only when it is on");
        hours.on = true;
        assert_eq!((hours.length(), hours.include(119), hours.include(120)), (180, false, true));
        assert!(hours.include(299) && !hours.include(300));
        (0..3).for_each(|_| hours.step(false, -1));
        assert_eq!((hours.from, hours.length()), (23 * 60, 6 * 60));
        assert!(hours.include(23 * 60) && hours.include(0) && !hours.include(720));
        hours.to = hours.from;
        assert!(hours.include(720) && hours.length() == 24 * 60);
    }

    #[test]
    fn a_choice_for_one_game_leaves_the_others_as_they_are() {
        let mut settings = DownloadSettings { updates: AutoUpdates::Latest, ..Default::default() };
        assert!(settings.wanted("fenris", true).update && !settings.wanted("fenris", true).ahead);
        assert!(!settings.wanted("fenris", false).update, "not played lately");
        let off = OwnUpdates { update: false, ahead: false };
        let all = ["fenris", "wow"].map(str::to_owned);
        settings.choose("fenris", off, all.into_iter());
        assert_eq!(settings.updates, AutoUpdates::PerGame);
        assert_eq!(settings.wanted("fenris", true), off);
        assert_eq!(settings.wanted("wow", false), OwnUpdates { update: true, ahead: false });
        assert_eq!(settings.wanted("hsb", false), OwnUpdates::default(), "installed later");
    }

    #[test]
    fn a_limit_without_a_number_is_none() {
        let limit = |on, rate| RateLimit { on, rate }.bytes();
        assert_eq!(limit(true, Some(500)), Some(500_000));
        assert_eq!((limit(false, Some(500)), limit(true, None), limit(true, Some(0))), (None, None, None));
    }

    #[test]
    fn protons_are_listed_after_the_default() {
        let names = ["GE-Proton11-25-x86_64", "GE-Proton11-19-x86_64", "Proton 10.0"];
        let others = [
            "GE-Proton11-25 = GE-Proton11-25-x86_64",
            "GE-Proton11-19 = GE-Proton11-19-x86_64",
        ];
        let default = "* Default (GE-Proton11-19) = -";
        assert_eq!(
            listed(&names, None),
            [default, others[0], others[1], "Proton 10.0 = Proton 10.0"]
        );
        assert_eq!(
            listed(&names, Some("Proton 10.0")),
            [&default[2..], others[0], others[1], "* Proton 10.0 = Proton 10.0"]
        );
        // Gone: the default is what a game would get.
        assert_eq!(listed(&names, Some("GE-Proton9-1"))[0], default);
        // No release known yet: the newest installed.
        let unknown = proton_choices(&protons(&names), None, None);
        assert_eq!(unknown[0].label, "Default (GE-Proton11-25)");
        assert_eq!(missing_proton(&protons(&names), Some("GE-Proton9-1")), Some("GE-Proton9-1"));
        assert_eq!(missing_proton(&protons(&names), Some("Proton 10.0")), None);
        assert_eq!(missing_proton(&protons(&names), None), None);

        assert_eq!(
            listed(&[], None),
            ["* GE-Proton (latest, downloaded on first launch) = -"]
        );
    }

    #[test]
    fn a_game_can_have_a_proton_of_its_own() {
        let installed = protons(&["GE-Proton11-19-x86_64", "GE-Proton11-17-x86_64", "Proton 10.0"]);
        let latest = Some("GE-Proton11-19");
        let entries = override_choices(&installed, Some("Proton 10.0"), None, latest);
        assert_eq!((entries[0].label.as_str(), entries.len()), ("Global (Proton 10.0)", 4));
        assert!(entries[0].selected);
        let chosen = Some("GE-Proton11-17-x86_64");
        let entries = override_choices(&installed, None, chosen, latest);
        assert_eq!(entries[0].label, "Global (GE-Proton11-19)");
        let selected: Vec<_> = entries.iter().filter(|entry| entry.selected).collect();
        assert_eq!((selected.len(), selected[0].value.as_deref()), (1, chosen));
        // Gone: the global one is used.
        assert!(override_choices(&installed, None, Some("GE-Proton9-1"), latest)[0].selected);
        assert_eq!(override_choices(&[], None, None, latest)[0].label, "Global (latest GE-Proton)");
    }

    /// A file as written before there were favorites.
    #[test]
    fn settings_from_before_the_favorites_keep_everything() {
        let old = r#"{
            "region": "eu",
            "selected_title": "wow-classic",
            "variants": { "wow-classic": "wow_classic_era" },
            "licenses": { "wow": "2:1", "wowt": "98:7" },
            "installs": { "wow": "/games/wow", "fenris": "/games/d4" },
            "proton": "GE-Proton11-25"
        }"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, old).unwrap();
        let mut settings = Settings::load(&path);
        settings.migrate();
        let check = |settings: &Settings| {
            assert_eq!(settings.region, Region::Eu);
            assert_eq!(settings.selected_title.as_deref(), Some("wow-classic"));
            assert_eq!(settings.variants["wow-classic"], "wow_classic_era");
            assert_eq!(settings.licenses["wow"], "2:1");
            assert_eq!(settings.licenses["wowt"], "98:7");
            assert_eq!(settings.installs["wow"], PathBuf::from("/games/wow"));
            assert_eq!(settings.installs["fenris"], PathBuf::from("/games/d4"));
            assert_eq!(settings.proton.as_deref(), Some("GE-Proton11-25"));
            assert!(settings.last_played.is_empty());
        };
        check(&settings);
        // Not filled yet, unlike a bar that was emptied.
        assert_eq!(settings.favorites, None);
        settings.favorites = Some(Vec::new());
        settings.sort = Sort::Name;
        settings.save(&path).unwrap();
        let again = Settings::load(&path);
        check(&again);
        assert_eq!((again.favorites, again.sort), (Some(Vec::new()), Sort::Name));
    }

    #[test]
    fn migration_turns_the_old_proton_default_into_no_choice() {
        for (saved, migrated) in [
            (r#"{"proton":"GE-Proton"}"#, None),
            (r#"{"proton":""}"#, None),
            (r#"{"proton":null}"#, None),
            ("{}", None),
            (r#"{"proton":"GE-Proton11-25"}"#, Some("GE-Proton11-25")),
        ] {
            let mut settings: Settings = serde_json::from_str(saved).unwrap();
            settings.migrate();
            assert_eq!(settings.proton.as_deref(), migrated, "{saved}");
        }
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join(FILE_NAME);

        let mut settings = Settings {
            region: Region::Eu,
            selected_title: Some("wow".to_owned()),
            proton: Some("GE-Proton11-25".to_owned()),
            ..Settings::default()
        };
        settings
            .variants
            .insert("wow".to_owned(), "wow_classic".to_owned());
        settings
            .licenses
            .insert("wow_classic".to_owned(), "1:13".to_owned());
        settings
            .installs
            .insert("w3".to_owned(), PathBuf::from("/games/Warcraft III"));

        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        assert!(!dir.path().join("nested").join("settings.json.tmp").exists());
    }

    #[test]
    fn missing_file_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings::load(&dir.path().join(FILE_NAME));
        assert_eq!(settings, Settings::default());
        assert_eq!(settings.proton, None);
    }

    #[test]
    fn corrupt_file_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, b"{ \"region\": \"mars\", ").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());

        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    #[test]
    fn partial_file_keeps_known_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, br#"{ "region": "kr" }"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.region, Region::Kr);
        assert_eq!(settings.proton, None);
    }

    fn saved(selected: &str, variants: &[(&str, &str)]) -> Settings {
        Settings {
            selected_title: Some(selected.to_owned()),
            variants: variants
                .iter()
                .map(|(title, product)| ((*title).to_owned(), (*product).to_owned()))
                .collect(),
            ..Settings::default()
        }
    }

    #[test]
    fn migration_moves_a_variant_to_its_home_title() {
        let mut settings = saved("wow", &[("wow", "wow_classic_era"), ("warcraft3", "w3t")]);
        settings.migrate();
        let expected = saved(
            "wow-classic",
            &[("wow-classic", "wow_classic_era"), ("warcraft3", "w3t")],
        );
        assert_eq!(settings, expected);

        // Nothing left to do the second time.
        settings.migrate();
        assert_eq!(settings, expected);
    }

    #[test]
    fn migration_keeps_what_is_in_place() {
        for variants in [&[("wow", "wowt")][..], &[("wow", "unknown")], &[]] {
            let mut settings = saved("wow", variants);
            settings.migrate();
            assert_eq!(settings, saved("wow", variants));
        }

        // Another title was showing: only the variant moves.
        let mut settings = saved("diablo4", &[("wow", "wow_classic")]);
        settings.migrate();
        assert_eq!(settings, saved("diablo4", &[("wow-classic", "wow_classic")]));

        // The home title's own choice is newer and wins.
        let mut settings = saved(
            "wow",
            &[("wow", "wow_classic"), ("wow-classic", "wow_anniversary")],
        );
        settings.migrate();
        assert_eq!(settings, saved("wow-classic", &[("wow-classic", "wow_anniversary")]));
    }
}
