// SPDX-License-Identifier: GPL-3.0-or-later
//! The friends panel: the status the account shows, the friends and how they
//! are grouped, and what is said about each, as in the official client.

use openbnet_social::presence::{Game, program_code};
use serde::{Deserialize, Serialize};

/// What the account shows its friends, chosen under its name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    #[default]
    Online,
    Away,
    Busy,
    /// Signed in, but shown to friends as offline.
    AppearOffline,
}

impl Presence {
    pub const ALL: [Presence; 4] =
        [Presence::Online, Presence::Away, Presence::Busy, Presence::AppearOffline];

    /// In the menu.
    pub fn choice(self) -> &'static str {
        match self {
            Presence::Online => t!("Online"),
            Presence::Away => t!("Away"),
            Presence::Busy => t!("Busy"),
            Presence::AppearOffline => t!("Appear Offline"),
        }
    }

    /// Under the account's name.
    pub fn shown(self) -> &'static str {
        match self {
            Presence::AppearOffline => t!("Appear Offline"),
            other => other.choice(),
        }
    }
}

/// What a friend is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
// Until the friends service tells it.
#[cfg_attr(not(test), allow(dead_code))]
pub enum Status {
    Online,
    /// Since this moment, in seconds since the Unix epoch.
    Away(Option<u64>),
    Busy,
    /// Last seen at this moment.
    Offline(Option<u64>),
}

impl Status {
    pub fn is_online(&self) -> bool {
        !matches!(self, Status::Offline(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Friend {
    /// Stays the same when the BattleTag changes.
    pub id: String,
    /// With its number, `Name#1234`.
    pub battle_tag: String,
    pub status: Status,
    /// What the friend plays or where, such as `Mobile` or a game's name.
    pub activity: Option<String>,
    /// The game they play, for its icon, and which text says what they do
    /// in it: see [`crate::rich_presence`].
    pub game: Option<Game>,
    pub favorite: bool,
    /// In seconds since the Unix epoch.
    pub since: Option<u64>,
    /// What the user wrote about them, to themself.
    pub note: Option<String>,
    /// A Real ID friend, rather than a BattleTag one.
    pub real_id: bool,
    /// Their real name, for a Real ID friend.
    pub full_name: Option<String>,
}

impl Friend {
    pub fn name(&self) -> &str {
        self.battle_tag.split_once('#').map_or(&self.battle_tag, |(name, _)| name)
    }

    pub fn number(&self) -> Option<&str> {
        self.battle_tag.split_once('#').map(|(_, number)| number)
    }

    /// The line under the name in the list. `doing` is what the friend does
    /// in their game, where that is known: it stands for the game's name, as
    /// in the official client, which shows the game by its icon.
    pub fn line(&self, now: u64, doing: Option<&str>) -> String {
        match (&self.status, doing.or(self.activity.as_deref())) {
            (Status::Offline(Some(seen)), _) => t!("Offline for {time}", time = span(now, *seen)),
            (Status::Offline(None), _) => t!("Offline").to_owned(),
            (_, Some(activity)) => activity.to_owned(),
            (Status::Away(_), None) => t!("Away").to_owned(),
            (Status::Busy, None) => t!("Busy").to_owned(),
            (Status::Online, None) => t!("Online").to_owned(),
        }
    }

    /// The status on the card that opens over a friend.
    pub fn card_line(&self, now: u64, doing: Option<&str>) -> String {
        match &self.status {
            Status::Away(Some(since)) => t!("Away for {time}", time = span(now, *since)),
            _ => self.line(now, doing),
        }
    }
}

/// How long ago `then` was, in the largest whole unit: `3 minutes`,
/// `2 months`.
pub fn span(now: u64, then: u64) -> String {
    let seconds = now.saturating_sub(then);
    let whole = |length: u64| Some(seconds / length).filter(|count| *count > 0);
    if let Some(count) = whole(365 * 86_400) {
        tn!(count, "1 year", "{count} years")
    } else if let Some(count) = whole(30 * 86_400) {
        tn!(count, "1 month", "{count} months")
    } else if let Some(count) = whole(7 * 86_400) {
        tn!(count, "1 week", "{count} weeks")
    } else if let Some(count) = whole(86_400) {
        tn!(count, "1 day", "{count} days")
    } else if let Some(count) = whole(3_600) {
        tn!(count, "1 hour", "{count} hours")
    } else {
        tn!((seconds / 60).max(1), "1 minute", "{count} minutes")
    }
}

/// The lists in the panel, each of which can be folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Group {
    Favorites,
    Friends,
}

impl Group {
    pub const ALL: [Group; 2] = [Group::Favorites, Group::Friends];

    pub fn name(self) -> &'static str {
        match self {
            Group::Favorites => t!("Favorites"),
            Group::Friends => t!("Friends"),
        }
    }

    pub fn holds(self, friend: &Friend) -> bool {
        match self {
            Group::Favorites => friend.favorite,
            Group::Friends => !friend.favorite,
        }
    }
}

/// The friends of `group` that match `filter`, ordered as: those playing a
/// known game (by game name, then friend name), those playing an unknown game
/// (by program code, then friend name), those online without a game (by name),
/// and those offline (by name). Also returns the count online and in all,
/// before filtering, as the heading shows them.
pub fn members<'a>(
    friends: &'a [Friend],
    group: Group,
    filter: &str,
    mut game_name: impl FnMut(&Friend) -> Option<&str>,
) -> (Vec<&'a Friend>, usize, usize) {
    let all: Vec<&Friend> = friends.iter().filter(|friend| group.holds(friend)).collect();
    let online = all.iter().filter(|friend| friend.status.is_online()).count();
    let total = all.len();
    let filter = filter.trim().to_lowercase();
    let mut shown: Vec<&Friend> = all
        .into_iter()
        .filter(|friend| filter.is_empty() || friend.battle_tag.to_lowercase().contains(&filter))
        .collect();
    shown.sort_by_cached_key(|friend| {
        let name = friend.name().to_lowercase();
        if !friend.status.is_online() {
            return (3u8, String::new(), name);
        }
        if let Some(title) = game_name(friend) {
            (0u8, title.to_lowercase(), name)
        } else if let Some(game) = &friend.game {
            (1u8, program_code(game.program).to_lowercase(), name)
        } else {
            (2u8, String::new(), name)
        }
    });
    (shown, online, total)
}

/// A date as the card says it: `September 10, 2019`.
pub fn date(seconds: u64) -> String {
    const MONTHS: [&str; 12] = [
        mark!("January"),
        mark!("February"),
        mark!("March"),
        mark!("April"),
        mark!("May"),
        mark!("June"),
        mark!("July"),
        mark!("August"),
        mark!("September"),
        mark!("October"),
        mark!("November"),
        mark!("December"),
    ];
    // Days to a civil date, after Howard Hinnant's algorithm.
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    t!("{month} {day}, {year}", month = crate::tr::text(MONTHS[(month - 1) as usize]), day = day, year = year)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_797_000_000;

    fn friend(tag: &str, status: Status, favorite: bool) -> Friend {
        Friend {
            id: tag.to_owned(),
            battle_tag: tag.to_owned(),
            status,
            activity: None,
            game: None,
            favorite,
            since: None,
            note: None,
            real_id: false,
            full_name: None,
        }
    }

    #[test]
    fn spans_use_the_largest_whole_unit() {
        assert_eq!(span(NOW, NOW - 10), "1 minute");
        assert_eq!(span(NOW, NOW - 3 * 60 - 5), "3 minutes");
        assert_eq!(span(NOW, NOW - 3_600), "1 hour");
        assert_eq!(span(NOW, NOW - 2 * 86_400), "2 days");
        assert_eq!(span(NOW, NOW - 65 * 86_400), "2 months");
        assert_eq!(span(NOW, NOW - 800 * 86_400), "2 years");
        // A clock that is behind does not make it negative.
        assert_eq!(span(NOW, NOW + 100), "1 minute");
    }

    #[test]
    fn the_lines_say_what_the_official_client_says() {
        let mut away = friend("Example#1861", Status::Away(Some(NOW - 180)), false);
        away.activity = Some("Mobile".to_owned());
        assert_eq!(away.line(NOW, None), "Mobile");
        assert_eq!(away.card_line(NOW, None), "Away for 3 minutes");
        // What they do in a game stands for the game's name.
        let mut playing = friend("Player#1", Status::Online, false);
        playing.activity = Some("Example Quest".to_owned());
        assert_eq!(playing.line(NOW, None), "Example Quest");
        assert_eq!(playing.line(NOW, Some("Main Menu")), "Main Menu");
        assert_eq!(playing.card_line(NOW, Some("Main Menu")), "Main Menu");
        // Not for one who is offline: an old text says nothing then.
        playing.status = Status::Offline(None);
        assert_eq!(playing.line(NOW, Some("Main Menu")), "Offline");
        assert_eq!((away.name(), away.number()), ("Example", Some("1861")));
        let gone = friend("Other#1786", Status::Offline(Some(NOW - 62 * 86_400)), false);
        assert_eq!(gone.line(NOW, None), "Offline for 2 months");
        assert_eq!(friend("Busy#1", Status::Busy, false).line(NOW, None), "Busy");
    }

    #[test]
    fn members_put_those_online_first_and_count_before_filtering() {
        let friends = [
            friend("zed#1", Status::Online, false),
            friend("Amy#2", Status::Offline(None), false),
            friend("bob#3", Status::Away(None), false),
            friend("Fav#4", Status::Online, true),
        ];
        let (shown, online, total) = members(&friends, Group::Friends, "", |_| None);
        let names: Vec<_> = shown.iter().map(|friend| friend.name()).collect();
        assert_eq!(names, ["bob", "zed", "Amy"]);
        assert_eq!((online, total), (2, 3));
        let (shown, online, total) = members(&friends, Group::Friends, " AM ", |_| None);
        assert_eq!(shown.len(), 1);
        assert_eq!((online, total), (2, 3));
        let (shown, ..) = members(&friends, Group::Favorites, "", |_| None);
        assert_eq!(shown[0].name(), "Fav");
    }

    #[test]
    fn members_put_those_playing_first_grouped_by_game() {
        let playing = |tag: &str, status: Status, code: &[u8; 4]| Friend {
            game: Some(Game {
                program: u32::from_be_bytes(*code),
                rich_presence: None,
                doing: None,
            }),
            ..friend(tag, status, false)
        };
        let friends = [
            friend("Aaron#1", Status::Online, false),
            playing("Zed#2", Status::Online, b"\0WoW"),
            playing("Amy#3", Status::Online, b"\0WoW"),
            playing("Ken#4", Status::Online, b"Fen\0"),
            playing("Pat#5", Status::Away(None), b"ZZZZ"),
            playing("Lee#6", Status::Online, b"AAAA"),
            playing("Off#7", Status::Offline(None), b"Fen\0"),
            friend("Ben#8", Status::Busy, false),
            friend("Abe#9", Status::Offline(None), false),
        ];
        let (shown, online, total) = members(&friends, Group::Friends, "", |friend| {
            match friend.name() {
                "Zed" | "Amy" => Some("WoW: Forever"),
                "Ken" | "Off" => Some("Diablo IV"),
                _ => None,
            }
        });
        let names: Vec<_> = shown.iter().map(|friend| friend.name()).collect();
        assert_eq!(names, ["Ken", "Amy", "Zed", "Lee", "Pat", "Aaron", "Ben", "Abe", "Off"]);
        assert_eq!((online, total), (7, 9));
    }

    #[test]
    fn dates_are_written_out() {
        assert_eq!(date(1_568_073_600), "September 10, 2019");
        assert_eq!(date(1_612_396_800), "February 4, 2021");
        assert_eq!(date(0), "January 1, 1970");
    }
}
