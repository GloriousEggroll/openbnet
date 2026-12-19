// SPDX-License-Identifier: GPL-3.0-or-later
//! Rules of the icons in the favorites bar: where the arrows lead and what the card
//! under a tab says.

use openbnet_account::License;
use openbnet_core::catalog::{LIVE, Title, Variant};

use crate::model::{self, Primary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
}

/// The nearest installed game next to the tab `current`, in the order of
/// `tabs`. `None` also when `current` has no tab.
pub fn neighbour(
    tabs: &[&'static Title],
    current: &str,
    step: Step,
    installed: impl Fn(&Title) -> bool,
) -> Option<&'static Title> {
    let at = tabs.iter().position(|title| title.id == current)?;
    match step {
        Step::Back => tabs[..at].iter().rev().find(|title| installed(title)),
        Step::Forward => tabs[at + 1..].iter().find(|title| installed(title)),
    }
    .copied()
}

/// The card shown while the pointer is on a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    /// `None` for a game that is not installed: only its name shows.
    pub details: Option<Details>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub version: String,
    pub account: Option<String>,
    /// The product that the button is for.
    pub product: &'static str,
    pub button: Primary,
}

/// Letters of an account's name that fit on a card.
const ACCOUNT_LETTERS: usize = 13;

/// What the card of an installed game says. `published` is the publisher's
/// name of the version.
pub fn details(
    title: &Title,
    variant: &'static Variant,
    published: Option<&str>,
    license: Option<&License>,
    button: Primary,
) -> Details {
    Details {
        version: version_name(title, variant, published),
        account: license.map(|license| ellipsis(&license.label(), ACCOUNT_LETTERS)),
        product: variant.product,
        button,
    }
}

/// "Live" for the version that simply is the game; a name where there are
/// several to tell apart.
fn version_name(title: &Title, variant: &Variant, published: Option<&str>) -> String {
    let only = !variant.test && title.own_variants().filter(|variant| !variant.test).count() == 1;
    if only || variant.label == LIVE {
        LIVE.to_owned()
    } else {
        model::version_label(title, variant, published)
    }
}

/// `text`, cut off to at most `most` letters.
pub fn ellipsis(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(most.saturating_sub(1)).collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Press;
    use openbnet_core::catalog::{self, TITLES};

    fn step(current: &str, step: Step, installed: &[&str]) -> Option<&'static str> {
        let tabs: Vec<_> = TITLES.iter().collect();
        neighbour(&tabs, current, step, |title| installed.contains(&title.id)).map(|title| title.id)
    }

    #[test]
    fn arrows_go_through_the_installed_games() {
        let installed = ["wow-forever", "wow", "diablo4"];
        assert_eq!(step("wow", Step::Back, &installed), Some("wow-forever"));
        assert_eq!(step("wow", Step::Forward, &installed), Some("diablo4"));
        assert_eq!(step("wow-forever", Step::Back, &installed), None);
        assert_eq!(step("diablo4", Step::Forward, &installed), None);
        // From one that is not installed, the nearest on either side.
        assert_eq!(step("overwatch", Step::Back, &installed), Some("wow"));
        assert_eq!(step("overwatch", Step::Forward, &installed), Some("diablo4"));
        assert_eq!(step("arcade", Step::Back, &installed), Some("diablo4"));
        assert_eq!(step("arcade", Step::Forward, &installed), None);
        assert_eq!(step("wow", Step::Forward, &["wow"]), None);
        assert_eq!(step("wow", Step::Back, &[]), None);
        assert_eq!(step("nope", Step::Forward, &installed), None);

        // In the order of the tabs, whatever that is.
        let tabs = ["diablo4", "wow"].map(|id| catalog::title(id).unwrap());
        let after = |current| neighbour(&tabs, current, Step::Forward, |_| true);
        assert_eq!(after("diablo4").map(|title| title.id), Some("wow"));
        assert_eq!(after("wow"), None);
        assert_eq!(after("overwatch"), None);
    }

    fn version(product: &str, published: Option<&str>) -> String {
        let (title, variant) = catalog::title_for_product(product).unwrap();
        version_name(title, variant, published)
    }

    #[test]
    fn the_live_game_is_called_live_and_the_others_by_name() {
        assert_eq!(version("fenris", Some("Diablo IV")), "Live");
        assert_eq!(version("wow", Some("World of Warcraft")), "Live");
        assert_eq!(version("wowf", None), "Live");
        assert_eq!(version("w3", None), "Live");
        assert_eq!(version("fenristest", None), "Public Test Realm");
        assert_eq!(version("wowt", Some("PTR (Example 1.2)")), "PTR (Example 1.2)");
        assert_eq!(version("wow_classic", None), "Mists of Pandaria Classic");
        assert_eq!(version("w3-legacy-tft", None), "Warcraft III - Legacy TFT 1.29");
    }

    #[test]
    fn long_account_names_are_cut() {
        assert_eq!(ellipsis("EXAMPLE (US)", 13), "EXAMPLE (US)");
        assert_eq!(ellipsis("LONGEXAMPLENAME (US)", 13), "LONGEXAMPLEN…");
        assert_eq!(ellipsis("ÄÖÜ äöü ß", 5), "ÄÖÜ…");

        let (title, variant) = catalog::title_for_product("wow").unwrap();
        let license = License {
            program: "WoW".to_owned(),
            title: Some("wow".to_owned()),
            name: "LONGEXAMPLENAME".to_owned(),
            region: "US".to_owned(),
            game: String::new(),
            status: None,
            key: "1".to_owned(),
        };
        let button = Primary {
            label: "Play",
            press: Some(Press::Play),
        };
        let card = details(title, variant, None, Some(&license), button);
        assert_eq!(card.account.as_deref(), Some("LONGEXAMPLEN…"));
        assert_eq!((card.version.as_str(), card.product), ("Live", "wow"));
    }
}
