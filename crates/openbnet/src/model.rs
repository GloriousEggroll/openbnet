// SPDX-License-Identifier: GPL-3.0-or-later
//! Launcher state that the view only reads, and the rules that turn it into
//! what the game page shows. Kept free of iced so the rules are testable
//! without a window.

use std::path::{Path, PathBuf};

use openbnet_account::{Library, License, Profile};
use openbnet_core::catalog::{self, LIVE, Title, Variant};
use openbnet_core::classic;
use openbnet_core::install::{Install, Unfinished};
use openbnet_core::product_config::{Binary, ProductConfig};
use openbnet_core::ribbit::Region;
use openbnet_runner::Launch;
use openbnet_runner::options::Options;

use crate::handoff::Handoff;
use crate::updates::update_available;

/// The live build of one product in one region.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Live {
    Loading,
    Ready(String),
    /// The version service has no build for the region.
    Unpublished,
    Failed(String),
}

/// What openbnet knows about the installation of one product.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    /// A remembered installation is being re-read at startup.
    Checking,
    Present {
        root: PathBuf,
        version: String,
        /// What the official client has begun there and not ended.
        unfinished: Option<Unfinished>,
    },
    /// A remembered installation no longer holds the product (folder gone,
    /// drive not mounted, ...).
    Missing { root: PathBuf },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Launching {
    #[default]
    Idle,
    /// The user is to sign in to the game before it can start.
    SigningIn(Handoff),
    /// Fetching the product config and starting umu.
    Starting,
    /// The game's own installer is open.
    Installing,
    Running,
    /// The user asked it to end.
    Stopping,
    /// Its files are being deleted.
    Removing,
}

/// The entry in [`App::launching`](crate::app::App) of `product` playing on
/// another game account, `license`, than its first instance.
pub fn instance_key(product: &str, license: &str) -> String {
    format!("{product}/{license}")
}

/// The product of an entry in [`App::launching`](crate::app::App).
pub fn product_of(key: &str) -> &str {
    key.split_once('/').map_or(key, |(product, _)| product)
}

/// The map editor that is installed with a game. The game's version menu
/// has it as a version of its own, whose Play starts it beside the game, in
/// its prefix, signed in to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Editor {
    pub product: &'static str,
    /// In the version menu.
    pub name: &'static str,
    /// Where the game's files list it, for a game whose configuration does
    /// not name it.
    path: &'static str,
}

pub const EDITORS: &[Editor] = &[
    Editor {
        product: "s2",
        name: "StarCraft II: Map Editor",
        path: "Support64/SC2Editor_x64.exe",
    },
    Editor {
        product: "w3",
        name: "Warcraft III: World Editor",
        path: "x86_64/World Editor.exe",
    },
    Editor {
        product: "w2r",
        name: "Warcraft II: Remastered: Map Editor",
        path: "x86/Warcraft II Map Editor.exe",
    },
    Editor {
        product: "w2bn",
        name: "Warcraft II: Battle.net Edition: Map Editor",
        path: "Warcraft II Map Editor.exe",
    },
];

/// The editor of `product`, if it comes with one.
pub fn editor(product: &str) -> Option<&'static Editor> {
    EDITORS.iter().find(|editor| editor.product == product)
}

/// The entry in [`App::launching`](crate::app::App) of the editor of
/// `product`.
pub fn editor_key(product: &str) -> String {
    instance_key(product, "editor")
}

/// The editor's program: as the configuration names it, with the arguments
/// it gives, or where the game's files have it.
pub fn editor_binary(editor: &Editor, config: &ProductConfig) -> Binary {
    config.binaries.get("editor").cloned().unwrap_or_else(|| Binary {
        relative_path: PathBuf::from(editor.path),
        launch_arguments: Vec::new(),
    })
}

/// What pressing the big button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Play,
    Update,
    /// Opens the dialog about installing.
    Install,
    /// Goes on with an install that was paused.
    Continue,
    /// Ends the game that runs.
    Stop,
}

/// The big button on the game page, also on the card under a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Primary {
    pub label: &'static str,
    /// `None` while it is disabled.
    pub press: Option<Press>,
}

pub fn primary(
    installed: Option<&Installed>,
    live: Option<&Live>,
    launching: Launching,
) -> Primary {
    let (label, press) = match (launching, installed) {
        (Launching::Running, _) => (t!("Stop"), Some(Press::Stop)),
        (Launching::Stopping, _) => (t!("Stopping…"), None),
        (Launching::SigningIn(handoff), _) => (handoff.prompt(), None),
        (Launching::Installing, _) => (t!("Installing"), None),
        (Launching::Removing, _) => (t!("Deleting"), None),
        (Launching::Starting, _) => (t!("Launching…"), None),
        (Launching::Idle, Some(Installed::Present { .. })) => {
            if update_available(installed, live) {
                (t!("Update"), Some(Press::Update))
            } else {
                (t!("Play"), Some(Press::Play))
            }
        }
        (Launching::Idle, Some(Installed::Checking)) => (t!("Play"), None),
        (Launching::Idle, Some(Installed::Missing { .. }) | None) => {
            (t!("Install"), Some(Press::Install))
        }
    };
    Primary { label, press }
}

/// The button of a game that is only announced.
pub fn coming_soon() -> Primary {
    Primary { label: t!("Coming Soon"), press: None }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Good,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub tone: Tone,
    pub text: String,
}

fn status(tone: Tone, text: impl Into<String>) -> Status {
    Status {
        tone,
        text: text.into(),
    }
}

/// An entry of a dropdown menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry<T> {
    Separator,
    Item {
        label: String,
        selected: bool,
        value: T,
    },
}

/// How a version of a game is called in the version menu: as the publisher's
/// catalog names it, if known.
pub fn version_label(title: &Title, variant: &Variant, published: Option<&str>) -> String {
    match published {
        Some(name) if !name.trim().is_empty() => name.trim().to_owned(),
        _ if variant.label == LIVE => title.name.to_owned(),
        _ => variant.label.to_owned(),
    }
}

/// The version menu of `title`, with separators between the groups.
/// `published` gives the publisher's name of a product, and `offered` says
/// whether the chosen region has it.
pub fn version_menu<'a>(
    title: &Title,
    current: &str,
    published: impl Fn(&str) -> Option<&'a str>,
    offered: impl Fn(&str) -> bool,
) -> Vec<MenuEntry<&'static str>> {
    let mut entries = Vec::new();
    let mut group = None;
    let listed = |variant: &&Variant| {
        variant.product == current
            || offered(variant.product) && !classic::is_expansion(variant.product)
    };
    for variant in title.variants.iter().filter(listed) {
        if group.is_some_and(|group| group != variant.group) {
            entries.push(MenuEntry::Separator);
        }
        group = Some(variant.group);
        // A fallback name is that of the title showing the version.
        let home = catalog::title_for_product(variant.product).map_or(title, |(home, _)| home);
        entries.push(MenuEntry::Item {
            label: version_label(home, variant, published(variant.product)),
            selected: variant.product == current,
            value: variant.product,
        });
    }
    entries
}

/// The variant to show on `title`: the one last chosen there, or the
/// default. `remembered` may be a variant that is shown on another title.
pub fn remembered_variant(title: &Title, remembered: Option<&str>) -> &'static Variant {
    // An expansion is a part of its game, not a version of its own.
    let remembered =
        remembered.map(|product| classic::find(product).and_then(|it| it.needs).unwrap_or(product));
    remembered
        .and_then(|product| title.variant(product))
        .filter(|variant| title.is_home_of(variant))
        .unwrap_or_else(|| title.default_variant())
}

/// The one game with several accounts to choose from, by library id and by
/// program code.
const MULTI_ACCOUNT_TITLE: &str = "wow";
const MULTI_ACCOUNT_PROGRAM: &str = "WoW";

/// Warcraft II: Battle.net Edition. It is of the time before Battle.net
/// accounts, like the games in `openbnet_core::classic`, and takes no login.
pub const WARCRAFT_II: &str = "w2bn";

/// Whether `product` cannot be signed in with a Battle.net account. Diablo,
/// as old as these, can.
pub fn takes_no_login(product: &str) -> bool {
    matches!(auto_login(product), Some(AutoLogin::Classic | AutoLogin::SinglePlayer))
}

/// How a game is signed in, as tested with each: what the tag above Play
/// says. `None` for those not tested yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoLogin {
    /// It has no offline mode, and signs in only through the launch.
    Required,
    /// It also has a Battle.net login of its own.
    Optional,
    /// It is played on classic Battle.net, with an account of its own.
    Classic,
    /// It has no online play.
    SinglePlayer,
    /// Its anti-cheat, Ricochet, does not run on Linux: not to be installed.
    Ricochet,
}

pub fn auto_login(product: &str) -> Option<AutoLogin> {
    if openbnet_core::classic::find(product).is_some() {
        return Some(AutoLogin::Classic);
    }
    Some(match product {
        "lazr" | "viper" | "zeus" | "wlby" | "rtro" | "w2r" | "w1r" | "gryphon" | "fenris"
        | "osi" | "osit" | "anbs" | "anbs-ptr" | "hsb" => AutoLogin::Required,
        // Xbox Game Pass games: whether or not the account also owns them.
        "ark" | "aris" | "scor" | "aqua" | "lbra" => AutoLogin::Required,
        "w3" | "s1" | "s2" | "pro" | "prott" | "hero" | "d3" | "wowf" => AutoLogin::Optional,
        _ if product.starts_with("wow") => AutoLogin::Optional,
        WARCRAFT_II | "drtl" => AutoLogin::Classic,
        // Also Cyberpunk 2077 and The Witcher 3: Wild Hunt, which do not use
        // Battle.net's login.
        "war1" | "drtl2" | "malb" | "lyra" => AutoLogin::SinglePlayer,
        "auks" | "btlr" | "pinta" | "nina" | "fore" | "odin" => AutoLogin::Ricochet,
        _ => return None,
    })
}

/// Where `product` can be played, for games that let one choose: as in the
/// official client, only Diablo II: Resurrected and its test realm.
pub fn regions(product: &str) -> &'static [Region] {
    match product {
        "osi" | "osit" => &[Region::Us, Region::Eu, Region::Kr],
        _ => &[],
    }
}

/// What the menu calls one of [`regions`].
pub fn region_name(region: Region) -> &'static str {
    match region {
        Region::Us => t!("Americas"),
        Region::Eu => t!("Europe"),
        Region::Kr | Region::Tw => t!("Asia"),
    }
}

/// Catalog region of licenses for test realms.
const TEST_REGION: &str = "XX";

/// The game accounts that can be used with `variant` of `title`, in the
/// order to list them. Empty when there is nothing to choose: for other
/// games, and for libraries cached before licenses were kept.
pub fn licenses<'a>(
    library: Option<&'a Library>,
    title: &Title,
    variant: &Variant,
) -> Vec<&'a License> {
    let Some(library) = library.filter(|_| title.library_id == MULTI_ACCOUNT_TITLE) else {
        return Vec::new();
    };
    library
        .licenses_for(MULTI_ACCOUNT_PROGRAM)
        .filter(|license| (license.catalog_region() == TEST_REGION) == variant.test)
        .collect()
}

/// The license for a `title` that an account has at most one of.
pub fn only_license<'a>(
    library: &'a Library,
    title: &Title,
    variant: &Variant,
) -> Option<&'a License> {
    let is_single = !variant.test && title.library_id != MULTI_ACCOUNT_TITLE;
    let mut licenses = library.licenses.iter();
    licenses.find(|license| is_single && license.title.as_deref() == Some(title.library_id))
}

/// The region that most of the account's licenses are for; `None` if they do
/// not tell. Full ones count before trials.
pub fn home_region(library: &Library) -> Option<Region> {
    let count = |region: Region, trials: bool| {
        let here = library.licenses.iter().filter(|license| {
            license.is_trial() == trials && license.region.eq_ignore_ascii_case(region.code())
        });
        here.count()
    };
    let score = |region: Region| (count(region, false), count(region, true));
    // Of equals, `max_by_key` takes the last.
    let best = Region::ALL.into_iter().rev().max_by_key(|region| score(*region))?;
    (score(best) != (0, 0)).then_some(best)
}

/// Which of `licenses` is selected: the remembered one while it exists,
/// otherwise a full license over a trial, then one of the player's region,
/// then the first.
pub fn selected_license<'a>(
    licenses: &[&'a License],
    remembered: Option<&str>,
    region: Region,
) -> Option<&'a License> {
    licenses
        .iter()
        .find(|license| remembered == Some(license.key.as_str()))
        .or_else(|| {
            licenses.iter().min_by_key(|license| {
                let elsewhere = !license.region.eq_ignore_ascii_case(region.code());
                (license.is_trial(), elsewhere)
            })
        })
        .copied()
}

/// A license as the account menu of `title` lists it. Only the title of the
/// current game tells expansions apart; a free trial is one in all of them.
pub fn license_label(title: &Title, license: &License) -> String {
    let label = if license.is_trial() {
        format!("{} - {}", license.label(), t!("Starter Edition"))
    } else if title.id == MULTI_ACCOUNT_TITLE {
        license.label_with_edition()
    } else {
        license.label()
    };
    if label.is_empty() { t!("Unnamed account").to_owned() } else { label }
}

/// Heading over the version and account dropdowns; `None` when there are
/// neither. A game of one version has a version menu for its editor.
pub fn picker_heading(has_versions: bool, has_licenses: bool) -> Option<&'static str> {
    match (has_versions, has_licenses) {
        (_, true) => Some(t!("GAME VERSION & ACCOUNT")),
        (true, false) => Some(t!("GAME VERSION")),
        (false, false) => None,
    }
}

/// Said by the account dropdown where the choice cannot be handed to the
/// game.
pub const LICENSE_NOTE: &str = mark!("Pick it again on the game's login screen.");

/// One installed version of a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundVersion {
    pub product: &'static str,
    pub version: String,
}

/// What a folder picked with "Locate the game" turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Located {
    /// The game is there, in one or more versions.
    Found {
        root: PathBuf,
        /// All versions in the folder, in catalog order. Not empty.
        versions: Vec<FoundVersion>,
        /// The version to show: the wanted one if the folder has it.
        show: &'static str,
    },
    /// A `.build.info` exists but only lists other games, by product code.
    OtherProducts(Vec<String>),
    Nothing,
}

/// Looks for `title`, which `product` belongs to, in `install`. A folder that holds
/// the same game in another version is as good: the player pointed openbnet
/// at their game, so it adopts what is there.
pub fn interpret_locate(install: Option<&Install>, title: &Title, product: &str) -> Located {
    let Some(install) = install else {
        return Located::Nothing;
    };
    let versions: Vec<FoundVersion> = title
        .variants
        .iter()
        .filter_map(|variant| {
            install.build(variant.product).map(|build| FoundVersion {
                product: variant.product,
                version: build.version.clone(),
            })
        })
        .collect();
    if let Some(show) = version_to_show(title, product, &versions) {
        return Located::Found {
            root: install.root.clone(),
            versions,
            show,
        };
    }
    let mut products: Vec<String> = Vec::new();
    for build in &install.builds {
        if !build.product.is_empty() && !products.contains(&build.product) {
            products.push(build.product.clone());
        }
    }
    Located::OtherProducts(products)
}

/// The wanted version if it was found; else a live version over a test
/// realm, one of the same title over others, and a title's default first.
fn version_to_show(
    title: &Title,
    wanted: &str,
    versions: &[FoundVersion],
) -> Option<&'static str> {
    versions
        .iter()
        .min_by_key(|found| {
            let home = catalog::title_for_product(found.product);
            (
                found.product != wanted,
                home.is_some_and(|(_, variant)| variant.test),
                home.is_none_or(|(home, _)| home.id != title.id),
                home.map_or(title.default, |(home, _)| home.default) != found.product,
            )
        })
        .map(|found| found.product)
}

/// Whether a located version replaces what is known about it. The version
/// the player gets to see does; one that merely shares the folder does not
/// replace an installation that works elsewhere.
pub fn adopts(shown: bool, known: Option<&Installed>) -> bool {
    shown || !matches!(known, Some(Installed::Present { .. }))
}

/// The message after a successful "Locate the game". `name` gives the name of
/// a product.
pub fn found_message(
    root: &Path,
    versions: &[FoundVersion],
    name: impl Fn(&str) -> String,
) -> String {
    let names: Vec<String> = versions
        .iter()
        .map(|found| format!("{} {}", name(found.product), found.version))
        .collect();
    t!("Found {games} at {folder}.", games = names.join(", "), folder = root.display())
}

/// Display name of a product code of openbnet's own catalog (see
/// [`crate::shelf::Shelf::product_name`] for all): the title, plus the variant when the
/// title has several; the raw code for products not in the catalog. Versions
/// shared between titles have names of their own, only test realms need the
/// game's name with them.
pub fn product_name(product: &str) -> String {
    match catalog::title_for_product(product) {
        // An expansion is a part of the game, and goes by its own name.
        Some((_, variant)) if classic::is_expansion(product) => variant.label.to_owned(),
        Some((_, variant)) if variant.home.is_some() => {
            if variant.test {
                format!("World of Warcraft {}", variant.label)
            } else {
                variant.label.to_owned()
            }
        }
        Some((title, variant)) if title.variants.len() > 1 => {
            if variant.label == LIVE {
                title.name.to_owned()
            } else {
                format!("{} ({})", title.name, variant.label)
            }
        }
        Some((title, _)) => title.name.to_owned(),
        None => product.to_owned(),
    }
}

/// What the Proton and launch options of `product` are kept under: the
/// title, as its versions are one game, or the product if it is another.
/// An expansion, Lord of Destruction, is started as its game is, with those
/// of Diablo II.
pub fn settings_id<'a>(title: &'a Title, product: &'a str) -> &'a str {
    match classic::find(product) {
        Some(classic) => classic.needs.unwrap_or(classic.product),
        None => title.id,
    }
}

/// The product whose section under Settings › Game Settings has the settings
/// of `product`: that of its game, for an expansion.
pub fn settings_section(product: &'static str) -> &'static str {
    classic::find(product).and_then(|classic| classic.needs).unwrap_or(product)
}

/// The message shown after "Locate the game" did not find the wanted product.
/// `name` gives the name of a product.
pub fn locate_message(
    located: &Located,
    wanted: &str,
    name: impl Fn(&str) -> String,
) -> Option<String> {
    let is_classic = classic::find(wanted).is_some();
    let wanted = name(wanted);
    match located {
        Located::Nothing if is_classic => {
            Some(t!("{wanted} was not found there. Pick the folder that contains Diablo II.exe.", wanted = wanted))
        }
        Located::Found { .. } => None,
        Located::OtherProducts(products) if products.is_empty() => Some(t!("That folder has a .build.info, but it does not say which game it holds, \
             so it cannot be used for {wanted}.", wanted = wanted)),
        Located::OtherProducts(products) => {
            let mut names: Vec<String> = Vec::new();
            for product in products {
                let name = name(product);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            Some(t!("That folder holds {games}, not {wanted}.", games = names.join(", "), wanted = wanted))
        }
        Located::Nothing => Some(t!("No installation found there. Pick the {wanted} folder that contains .build.info.", wanted = wanted)),
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("{}", t!(
        "Battle.net does not say which program {game} starts with, so OpenBattlenet cannot start it",
        game = .0
    ))]
    NoGameBinary(String),
}

/// Paths and options for starting `title` from `install`.
pub fn plan_launch(
    title: &Title,
    product: &str,
    install: &Install,
    config: &ProductConfig,
    data_dir: &Path,
    proton: &str,
) -> Result<Launch, PlanError> {
    let game = config
        .game()
        .ok_or_else(|| PlanError::NoGameBinary(product.to_owned()))?;
    Ok(Launch {
        exe: config.program_in(&install.root, game),
        args: game.launch_arguments.clone(),
        proton: proton.to_owned(),
        game_id: openbnet_runner::game_id(product),
        prefix: game_prefix(product),
        log: Some(log_path(data_dir, title)),
        options: Options::default(),
    })
}

/// Where every game has a prefix of its own.
pub const PREFIXES: &str = "Games/openbattlenet";

/// The prefix of `product`: `~/Games/openbattlenet/<product>-<name>`, such as
/// `fenris-diablo-iv`. The two Diablo II share one, as they share a folder.
/// None in tests, which must not touch the user's prefixes.
pub fn game_prefix(product: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(Path::new(&home).join(PREFIXES).join(prefix_name(product)))
}

/// What a prefix was called before its game's title had another name: the
/// classic Diablo II was a version of Diablo II: Resurrected.
pub fn former_prefix(name: &str) -> Option<&'static str> {
    (name == "d2-diablo-ii").then_some("d2-diablo-ii-resurrected")
}

fn prefix_name(product: &str) -> String {
    let product = classic::find(product).and_then(|classic| classic.needs).unwrap_or(product);
    let name = catalog::title_for_product(product).map_or("", |(title, _)| title.name);
    let mut folder = product.to_ascii_lowercase();
    for word in name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()) {
        folder.push('-');
        folder.push_str(&word.to_ascii_lowercase());
    }
    folder
}

/// The game's own arguments when it is handed a login: those that the
/// configuration names for that come first, as the official client has them.
pub fn signed_in_arguments(config: &ProductConfig, own: Vec<String>) -> Vec<String> {
    let sso = config.sso_arguments.iter().filter(|argument| !own.contains(argument));
    let mut all: Vec<String> = sso.cloned().collect();
    all.extend(own);
    all
}

/// What is left of `product`'s own launch arguments where it is started as
/// if by hand. That is nothing, unless its program is a starter for any game,
/// such as DOSBox: then they name the one to start.
pub fn arguments_by_hand(product: &str, own: Vec<String>) -> Vec<String> {
    if product == "d3" {
        return vec!["-launch".to_owned()];
    }
    let names_a_file = own.iter().any(|argument| !argument.starts_with('-'));
    if names_a_file { own } else { Vec::new() }
}

/// Titles that are one game to the account share a log: they were one title
/// here before.
pub fn log_path(data_dir: &Path, title: &Title) -> PathBuf {
    data_dir.join("logs").join(format!("{}.log", title.library_id))
}

/// How an account call failed, as far as the UI cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountError {
    /// No session is stored, or the site no longer accepts it.
    SignedOut,
    /// At the start: a session is stored, and the site no longer accepts
    /// it. Without Battle.net's services the client opens anyway, signed
    /// out; else it is [`AccountError::SignedOut`].
    Lapsed,
    /// Sign-in was stopped through its cancel flag.
    Cancelled,
    /// The user closed the sign-in window (openbnet's own or the browser).
    BrowserClosed,
    /// openbnet's own sign-in window could not be opened; nothing was shown.
    NoWindow(String),
    /// The user signed in to a game with another account than openbnet's.
    OtherAccount,
    /// Anything else, as display text.
    Other(String),
}

impl AccountError {
    /// The error as a sentence fragment for the login window.
    pub fn describe(&self) -> String {
        match self {
            AccountError::SignedOut | AccountError::Lapsed => {
                t!("the session was not accepted").to_owned()
            }
            AccountError::Cancelled => t!("sign-in was cancelled").to_owned(),
            AccountError::BrowserClosed => {
                t!("the sign-in window was closed before sign-in finished").to_owned()
            }
            AccountError::NoWindow(reason) => {
                t!("the built-in sign-in window is not available: {reason}", reason = reason)
            }
            AccountError::OtherAccount => t!("that is a different Battle.net account").to_owned(),
            AccountError::Other(text) => text.clone(),
        }
    }
}

/// Where sign-in happens. Mirrors `openbnet_account::Surface`, which the
/// backend maps it to, so the flow below stays a plain value type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// openbnet's own sign-in window (a separate helper program).
    Window,
    /// The user's web browser.
    Browser,
}

/// What the login window shows. Its main use is the check of the saved
/// session at the start; the sign-in page itself comes in openbnet's own
/// sign-in window, which is not an iced window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Login {
    /// The site is asked whether it still accepts the saved session.
    Checking,
    /// The site could not be asked.
    CheckFailed { error: String },
    /// openbnet's own sign-in window could not be opened; offers the
    /// browser instead. `reason` says why, for the curious.
    Unavailable { reason: String },
    /// Sign-in runs in the user's browser. `reason` is kept to go back to
    /// [`Login::Unavailable`] when it is cancelled.
    Waiting { reason: String, cancelling: bool },
    /// A sign-in attempt failed.
    Failed { error: String },
}

/// Where the application is: which window is open and what runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Phase {
    /// Reading the saved account. No window.
    #[default]
    Starting,
    /// openbnet's own sign-in window is open. No iced window.
    SigningIn,
    /// The login window is open.
    Login(Login),
    /// The client window is open.
    Client {
        /// The user logs out: the local session is being deleted.
        signing_out: bool,
    },
    /// The application is ending.
    Exiting,
}

/// The windows the flow knows about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Client,
    Login,
    /// The questions of the first start.
    Setup,
    /// Patch notes, which belong to the client.
    Notes,
    /// Chats and groups.
    Chats,
    /// A conversation with this friend in a window of its own.
    Popout(u64),
    /// "Add a Friend".
    AddFriend,
    /// "Select an Avatar".
    AvatarPicker,
    /// A profile: a friend's, or the account's own.
    Profile,
    /// "Friends of …": a friend's friends.
    FriendsOf,
    /// The friends list, undocked into a window of its own.
    Friends,
    /// "Sent Friend Requests".
    SentRequests,
}

/// Something that happened, fed to [`Flow::handle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The startup read of the saved account finished. `saved`: there is one.
    Loaded { saved: bool },
    /// The site answered, or not, whether it accepts the saved session.
    Checked(Result<(), AccountError>),
    /// A sign-in ended. Only whether it succeeded matters here; the profile
    /// stays with the caller.
    SignInFinished {
        surface: Surface,
        result: Result<(), AccountError>,
    },
    /// "Sign in with your browser" in the login window.
    UseBrowser,
    /// "Cancel" while the browser sign-in runs.
    Cancel,
    /// "Try again" after a failed attempt or check.
    Retry,
    /// "Quit" in the login window, "Exit" in the client's menu.
    Quit,
    /// The session has ended, or could not be checked and the user does not
    /// want to wait for that.
    SignInAgain,
    /// "Sign out" in the client.
    SignOut,
    /// Deleting the local session finished.
    SessionDeleted(Result<(), String>),
    /// The user closed one of openbnet's windows.
    WindowClosed(Window),
}

/// What the application has to do next, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    OpenClient,
    CloseClient,
    /// Opens the login window, showing [`Flow::login`].
    OpenLogin,
    CloseLogin,
    /// Asks the site whether it accepts the saved session.
    CheckSession,
    StartSignIn(Surface),
    /// Sets the cancel flag of the running sign-in.
    CancelSignIn,
    /// Deletes the stored session and cached library.
    DeleteSession,
    /// A message for the client window.
    Notice(Status),
    Exit,
}

/// Login-first flow, as in the official client: the client window only shows
/// while somebody is signed in. Until then, and once the session has ended,
/// the login window or openbnet's own sign-in window is all the user sees.
/// Kept free of iced so every transition is testable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Flow {
    pub phase: Phase,
}

/// The client with nothing going on.
fn client() -> Phase {
    Phase::Client { signing_out: false }
}

fn sign_in_page() -> (Phase, Vec<Action>) {
    let actions = vec![Action::CloseLogin, Action::StartSignIn(Surface::Window)];
    (Phase::SigningIn, actions)
}

/// What the login window does with `event`, apart from closing.
fn login_step(login: Login, event: Event) -> (Phase, Vec<Action>) {
    use Action::*;
    match (login, event) {
        (Login::Checking, Event::Checked(result)) => match result {
            Ok(()) => (client(), vec![CloseLogin, OpenClient]),
            Err(AccountError::SignedOut) => sign_in_page(),
            // It may well be good: the user need not type a password only
            // because the network is not up yet.
            Err(error) => {
                let error = error.describe();
                (Phase::Login(Login::CheckFailed { error }), vec![])
            }
        },
        (Login::CheckFailed { .. }, Event::Retry) => {
            (Phase::Login(Login::Checking), vec![CheckSession])
        }
        (Login::CheckFailed { .. }, Event::SignInAgain) => sign_in_page(),
        (Login::Unavailable { reason }, Event::UseBrowser) => {
            let waiting = Login::Waiting {
                reason,
                cancelling: false,
            };
            (Phase::Login(waiting), vec![StartSignIn(Surface::Browser)])
        }
        // The state changes when the sign-in reports back, so a second
        // sign-in cannot start while the first is still winding down.
        (
            Login::Waiting {
                reason,
                cancelling: false,
            },
            Event::Cancel,
        ) => {
            let cancelling = Login::Waiting {
                reason,
                cancelling: true,
            };
            (Phase::Login(cancelling), vec![CancelSignIn])
        }
        (
            Login::Waiting { reason, .. },
            Event::SignInFinished {
                surface: Surface::Browser,
                result,
            },
        ) => match result {
            Ok(()) => (client(), vec![CloseLogin, OpenClient]),
            // Still in openbnet's own window, so offer the browser again
            // rather than giving up on signing in.
            Err(AccountError::BrowserClosed | AccountError::Cancelled) => {
                (Phase::Login(Login::Unavailable { reason }), vec![])
            }
            Err(error) => {
                let error = error.describe();
                (Phase::Login(Login::Failed { error }), vec![])
            }
        },
        // Starting over, as at startup without a session.
        (Login::Failed { .. }, Event::Retry) => sign_in_page(),
        (login, _) => (Phase::Login(login), vec![]),
    }
}

impl Flow {
    /// What the login window shows, when it is open.
    pub fn login(&self) -> Option<&Login> {
        match &self.phase {
            Phase::Login(login) => Some(login),
            _ => None,
        }
    }

    pub fn signing_out(&self) -> bool {
        self.phase == Phase::Client { signing_out: true }
    }

    /// Moves on from `event`. Events that do not fit the current phase (a
    /// late result, a second click) change nothing.
    pub fn handle(&mut self, event: Event) -> Vec<Action> {
        use Action::*;
        let phase = std::mem::take(&mut self.phase);
        let (phase, actions) = match (phase, event) {
            (Phase::Starting, Event::Loaded { saved: true }) => {
                (Phase::Login(Login::Checking), vec![OpenLogin, CheckSession])
            }
            (Phase::Starting, Event::Loaded { saved: false }) => {
                (Phase::SigningIn, vec![StartSignIn(Surface::Window)])
            }

            (
                Phase::SigningIn,
                Event::SignInFinished {
                    surface: Surface::Window,
                    result,
                },
            ) => match result {
                Ok(()) => (client(), vec![OpenClient]),
                // The user closed openbnet's own sign-in window: they chose
                // not to sign in.
                Err(AccountError::BrowserClosed | AccountError::Cancelled) => {
                    (Phase::Exiting, vec![Exit])
                }
                Err(AccountError::NoWindow(reason)) => {
                    (Phase::Login(Login::Unavailable { reason }), vec![OpenLogin])
                }
                Err(error) => {
                    let error = error.describe();
                    (Phase::Login(Login::Failed { error }), vec![OpenLogin])
                }
            },

            (Phase::Login(login), Event::Quit | Event::WindowClosed(Window::Login)) => {
                let mut actions = Vec::new();
                if matches!(login, Login::Waiting { .. }) {
                    actions.push(CancelSignIn);
                }
                actions.push(Exit);
                (Phase::Exiting, actions)
            }
            (Phase::Login(login), event) => login_step(login, event),

            (Phase::Client { .. }, Event::Quit | Event::WindowClosed(Window::Client)) => {
                (Phase::Exiting, vec![Exit])
            }
            (Phase::Client { signing_out: true }, Event::SessionDeleted(result)) => match result {
                Ok(()) => (
                    Phase::SigningIn,
                    vec![CloseClient, StartSignIn(Surface::Window)],
                ),
                Err(error) => {
                    let notice = status(Tone::Error, t!("Could not sign out: {error}", error = error));
                    (client(), vec![Notice(notice)])
                }
            },
            (Phase::Client { signing_out: false }, Event::SignOut) => {
                (Phase::Client { signing_out: true }, vec![DeleteSession])
            }
            (Phase::Client { signing_out: false }, Event::SignInAgain) => (
                Phase::SigningIn,
                vec![CloseClient, StartSignIn(Surface::Window)],
            ),

            (phase, _) => (phase, vec![]),
        };
        self.phase = phase;
        actions
    }
}

/// A session that worked a moment ago has ended once the site has refused it
/// this often in a row, a minute or so apart. Once can be a mishap of theirs.
pub const REFUSALS: u8 = 3;

/// The signed-in account and its library, as the client window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub profile: Profile,
    /// The last library fetched, possibly from the cache.
    pub library: Option<Library>,
    pub refreshing: bool,
    /// The session is being used in the background so it does not lapse.
    pub renewing: bool,
    /// The user is signing in to a game, which replaces the session.
    pub in_game_sign_in: bool,
    /// The site no longer accepts the session. What is known about the
    /// account stays, but nothing asks the site until the user signs in.
    pub needs_sign_in: bool,
    /// How often in a row the site has refused the session, see [`REFUSALS`].
    pub refused: u8,
}

impl AccountState {
    pub fn new(profile: Profile, library: Option<Library>) -> AccountState {
        AccountState {
            profile,
            library,
            refreshing: false,
            renewing: false,
            in_game_sign_in: false,
            needs_sign_in: false,
            refused: 0,
        }
    }

    /// The state after signing in again. The library is only that of the
    /// new session if it is the same account.
    pub fn signed_in_again(self, profile: Profile) -> AccountState {
        let library = self.library.filter(|_| self.profile.same_account(&profile));
        AccountState::new(profile, library)
    }

    /// Nothing else uses the session. Two at once would each save the
    /// cookies they ended up with, and either could write a session back
    /// that was deleted meanwhile.
    fn idle(&self) -> bool {
        !self.refreshing && !self.renewing && !self.in_game_sign_in
    }

    pub fn can_refresh(&self) -> bool {
        self.idle() && !self.needs_sign_in
    }

    pub fn can_sign_out(&self) -> bool {
        self.idle()
    }

    pub fn begin_refresh(&mut self) -> bool {
        let begins = self.can_refresh();
        self.refreshing |= begins;
        begins
    }

    pub fn begin_renewal(&mut self) -> bool {
        let begins = self.can_refresh();
        self.renewing |= begins;
        begins
    }

    /// Unlike the others, it also works with an expired session.
    pub fn begin_game_sign_in(&mut self) -> bool {
        let begins = self.idle();
        self.in_game_sign_in |= begins;
        begins
    }

    /// A sign-in that succeeded left a fresh session.
    pub fn game_sign_in_finished(&mut self, succeeded: bool) {
        self.in_game_sign_in = false;
        self.needs_sign_in &= !succeeded;
        if succeeded {
            self.refused = 0;
        }
    }

    /// Whether signing in again would get in nothing's way.
    pub fn can_sign_in_again(&self) -> bool {
        !self.in_game_sign_in
    }

    /// Only a session the site refuses matters: without a network, the next
    /// attempt may work.
    pub fn renewal_finished(&mut self, result: &Result<(), AccountError>) {
        let was_renewing = std::mem::take(&mut self.renewing);
        match result {
            Err(AccountError::SignedOut) if was_renewing => self.expired(),
            Ok(()) => self.refused = 0,
            Err(_) => {}
        }
    }

    pub fn refresh_finished(&mut self, result: Result<Library, AccountError>) {
        if !std::mem::take(&mut self.refreshing) {
            return;
        }
        match result {
            Ok(library) => {
                for part in &library.skipped {
                    eprintln!("openbnet: could not read all of the library: {part}");
                }
                self.library = Some(library);
                self.refused = 0;
            }
            Err(AccountError::SignedOut) => self.expired(),
            // Renewing the session needed a sign-in that did not happen.
            Err(AccountError::Cancelled | AccountError::BrowserClosed) => {
                eprintln!("openbnet: could not refresh the library: no new session");
            }
            Err(other) => {
                eprintln!("openbnet: could not refresh the library: {}", other.describe());
            }
        }
    }

    /// The site no longer takes the session: until the user signs in again.
    pub fn lapsed(&mut self) {
        self.refused = REFUSALS;
        self.needs_sign_in = true;
    }

    fn expired(&mut self) {
        self.refused = self.refused.saturating_add(1);
        self.needs_sign_in = self.refused >= REFUSALS;
    }

    /// Whether the site refused the session, but maybe not for good.
    pub fn in_doubt(&self) -> bool {
        self.refused > 0 && !self.needs_sign_in
    }
}

/// The name shown for a profile.
pub fn display_name(profile: &Profile) -> &str {
    profile.battle_tag.as_deref().unwrap_or(t!("Signed in"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use openbnet_account::Owned;
    use openbnet_core::product_config::Binary;

    fn present(version: &str) -> Installed {
        Installed::Present {
            root: PathBuf::from("/games/x"),
            version: version.to_owned(),
            unfinished: None,
        }
    }

    fn missing(root: &str) -> Installed {
        Installed::Missing {
            root: PathBuf::from(root),
        }
    }

    #[test]
    fn primary_button_rules() {
        let (installed, gone) = (present("1.0"), missing("/gone"));
        let button = |installed, live, launching| {
            let button = primary(installed, live, launching);
            (button.label, button.press)
        };
        let (newer, same) = (Live::Ready("1.1".into()), Live::Ready("1.0".into()));
        let idle = Launching::Idle;
        for live in [None, Some(&same), Some(&Live::Loading)] {
            assert_eq!(button(Some(&installed), live, idle), ("Play", Some(Press::Play)));
        }
        assert_eq!(
            button(Some(&installed), Some(&newer), idle),
            ("Update", Some(Press::Update))
        );
        // A game that runs can be ended, whatever else there is to say.
        assert_eq!(
            button(Some(&installed), Some(&newer), Launching::Running),
            ("Stop", Some(Press::Stop))
        );
        assert_eq!(button(Some(&installed), None, Launching::Stopping), ("Stopping…", None));
        assert_eq!(button(Some(&installed), None, Launching::Starting), ("Launching…", None));
        assert_eq!(button(None, Some(&newer), idle), ("Install", Some(Press::Install)));
        assert_eq!(button(Some(&gone), None, idle), ("Install", Some(Press::Install)));
        assert_eq!(button(Some(&Installed::Checking), None, idle), ("Play", None));
    }

    const BUILD_INFO: &str = "\
Branch!STRING:0|Active!DEC:1|Version!STRING:0|Product!STRING:0
us|1|5.5.4.71317|wow_classic
us|1|1.15.8.70000|wow_classic_era
eu|1|1.0|zzz
";

    fn found(product: &'static str, version: &str) -> FoundVersion {
        FoundVersion {
            product,
            version: version.to_owned(),
        }
    }

    fn install(rows: &[(&str, &str)]) -> Install {
        let mut text = "Active!DEC:1|Version!STRING:0|Product!STRING:0\n".to_owned();
        for (product, version) in rows {
            text.push_str(&format!("1|{version}|{product}\n"));
        }
        Install::parse(PathBuf::from("/games/x"), &text).unwrap()
    }

    fn locate(install: Option<&Install>, wanted: &str) -> Located {
        let (title, _) = catalog::title_for_product(wanted).unwrap();
        interpret_locate(install, title, wanted)
    }

    fn shown(rows: &[(&str, &str)], wanted: &str) -> Option<&'static str> {
        match locate(Some(&install(rows)), wanted) {
            Located::Found { show, .. } => Some(show),
            _ => None,
        }
    }

    #[test]
    fn locate_records_every_version_in_the_folder() {
        let install = Install::parse(PathBuf::from("/games/wow"), BUILD_INFO).unwrap();
        let versions = vec![
            found("wow_classic_era", "1.15.8.70000"),
            found("wow_classic", "5.5.4.71317"),
        ];
        // The wanted version is there.
        assert_eq!(
            locate(Some(&install), "wow_classic_era"),
            Located::Found {
                root: PathBuf::from("/games/wow"),
                versions: versions.clone(),
                show: "wow_classic_era",
            }
        );
        // It is not, but the game is.
        assert_eq!(
            locate(Some(&install), "wow"),
            Located::Found {
                root: PathBuf::from("/games/wow"),
                versions: versions.clone(),
                show: "wow_classic",
            }
        );
        assert_eq!(
            found_message(Path::new("/games/wow"), &versions, product_name),
            "Found World of Warcraft Classic 1.15.8.70000, Mists of Pandaria Classic 5.5.4.71317 \
             at /games/wow."
        );
    }

    #[test]
    fn locate_shows_the_best_version_when_the_wanted_one_is_missing() {
        assert_eq!(shown(&[("wowf", "1")], "wow"), Some("wowf"));
        assert_eq!(shown(&[("wowt", "1"), ("wowf", "1")], "wow"), Some("wowf"));
        assert_eq!(shown(&[("wowt", "1")], "wow_classic"), Some("wowt"));
        // The default of the title that was open, then others of it.
        let all = [("wow", "1"), ("wow_anniversary", "1"), ("wow_classic", "1")];
        assert_eq!(shown(&all, "wow_classic_era"), Some("wow_classic"));
        assert_eq!(shown(&all[..2], "wow_classic_era"), Some("wow_anniversary"));
        assert_eq!(shown(&[("w3t", "1")], "w3"), Some("w3t"));
    }

    #[test]
    fn locate_refuses_other_games() {
        let other = locate(Some(&install(&[("fenris", "2"), ("zzz", "1")])), "wow");
        assert_eq!(
            other,
            Located::OtherProducts(vec!["fenris".into(), "zzz".into()])
        );
        assert_eq!(
            locate_message(&other, "wow", product_name).unwrap(),
            "That folder holds Diablo IV, zzz, not World of Warcraft."
        );
        assert_eq!(shown(&[("wow", "1")], "fenris"), None);

        assert_eq!(locate(None, "wow"), Located::Nothing);
        assert!(
            locate_message(&Located::Nothing, "fenris", product_name)
                .unwrap()
                .contains("Diablo IV")
        );
    }

    #[test]
    fn a_shared_folder_does_not_replace_a_working_installation() {
        let missing = Installed::Missing {
            root: PathBuf::from("/gone"),
        };
        assert!(adopts(true, Some(&present("1"))));
        assert!(!adopts(false, Some(&present("1"))));
        assert!(adopts(false, Some(&missing)));
        assert!(adopts(false, None));
    }

    #[test]
    fn product_names() {
        assert_eq!(product_name("fenris"), "Diablo IV");
        assert_eq!(product_name("fenristest"), "Diablo IV (Public Test Realm)");
        assert_eq!(product_name("w3"), "Warcraft III: Reforged");
        assert_eq!(product_name("wowt"), "World of Warcraft PTR (Midnight)");
        assert_eq!(product_name("wow"), "World of Warcraft");
        assert_eq!(product_name("wow_anniversary"), "Burning Crusade Anniversary");
        assert_eq!(product_name("w3t"), "Warcraft III: Reforged (Public Test Realm)");
        assert_eq!(product_name("nope"), "nope");
        assert_eq!(product_name("osi"), "Diablo II: Resurrected");
        assert_eq!(product_name("d2"), "Diablo II");
        assert_eq!(product_name("d2lod"), "Diablo II: Lord of Destruction");
    }

    #[test]
    fn version_menu_has_separators_and_published_names() {
        let published = |product: &str| (product == "wowt").then_some("PTR (Example 1.2.3)");
        let classic = title("wow-classic");
        let shape: Vec<String> = version_menu(classic, "wow_classic", published, |_| true)
            .into_iter()
            .map(|entry| match entry {
                MenuEntry::Separator => "-".to_owned(),
                MenuEntry::Item { label, selected, .. } => {
                    if selected { format!("[{label}]") } else { label }
                }
            })
            .collect();
        assert_eq!(
            shape,
            [
                "PTR (WoW: Forever)",
                "PTR (MoP Classic)",
                "PTR (Classic Era)",
                "PTR (Example 1.2.3)",
                "PTR (Midnight, next)",
                "-",
                "Burning Crusade Anniversary",
                "World of Warcraft Classic",
                "[Mists of Pandaria Classic]",
                "-",
                "WoW: Forever",
                "-",
                "World of Warcraft",
            ]
        );
        // "Live" is not a name.
        let w3 = title("warcraft3");
        assert_eq!(version_label(w3, w3.default_variant(), None), "Warcraft III: Reforged");
        assert_eq!(version_label(w3, w3.variant("w3t").unwrap(), None), "Public Test Realm");
    }

    #[test]
    fn the_test_realm_is_listed_above_the_game() {
        let item = |label: &str, selected, value| MenuEntry::Item {
            label: label.to_owned(),
            selected,
            value,
        };
        assert_eq!(
            version_menu(title("diablo4"), "fenris", |_| None, |_| true),
            [
                item("Public Test Realm", false, "fenristest"),
                MenuEntry::Separator,
                item("Diablo IV", true, "fenris"),
            ]
        );
        assert_eq!(
            version_menu(title("warcraft3"), "w3-legacy-tft", |_| None, |_| true),
            [
                item("Public Test Realm", false, "w3t"),
                MenuEntry::Separator,
                item("Warcraft III - Legacy TFT 1.29", true, "w3-legacy-tft"),
                item("Warcraft III: Reforged", false, "w3"),
            ]
        );
    }

    #[test]
    fn versions_the_region_does_not_have_are_not_listed() {
        let listed = |current: &str, missing: &str| {
            version_menu(title("diablo4"), current, |_| None, |product| product != missing)
        };
        let [MenuEntry::Item { value, .. }] = listed("fenris", "fenristest")[..] else {
            panic!("one entry, no separator");
        };
        assert_eq!(value, "fenris");
        // The one showing always is.
        assert_eq!(listed("fenristest", "fenristest").len(), 3);
    }

    #[test]
    fn a_title_only_remembers_its_own_variants() {
        let shown = |id, remembered| remembered_variant(title(id), remembered).product;
        assert_eq!(shown("wow", None), "wow");
        assert_eq!(shown("wow", Some("wowt")), "wowt");
        assert_eq!(shown("wow", Some("wow_classic")), "wow");
        assert_eq!(shown("wow-classic", Some("wow_classic_era")), "wow_classic_era");
        assert_eq!(shown("wow-forever", Some("nope")), "wowf");
        assert_eq!(shown("warcraft3", Some("w3t")), "w3t");
    }

    fn license(name: &str, region: &str, status: &str) -> License {
        License {
            program: "WoW".to_owned(),
            title: Some("wow".to_owned()),
            name: name.to_owned(),
            region: region.to_owned(),
            game: "Example: Example: Night".to_owned(),
            status: Some(status.to_owned()),
            key: format!("{region}:{name}"),
        }
    }

    fn licensed() -> Library {
        Library {
            licenses: vec![
                license("Trial", "US", "Trial"),
                license("ONE", "EU", "Good"),
                license("ONE", "PTR", "Good"),
                license("TWO", "US", "Good"),
                License {
                    program: "Fen".to_owned(),
                    ..license("", "GLOBAL", "Good")
                },
            ],
            ..sample_library()
        }
    }

    #[test]
    fn licenses_fit_the_version() {
        let library = licensed();
        let keys = |id: &str, product: &str| -> Vec<&str> {
            let title = title(id);
            licenses(Some(&library), title, title.variant(product).unwrap())
                .into_iter()
                .map(|license| license.key.as_str())
                .collect()
        };
        for product in ["wow", "wow_classic", "wowf"] {
            assert_eq!(keys("wow", product), ["US:Trial", "EU:ONE", "US:TWO"]);
        }
        assert_eq!(keys("wow-forever", "wow_classic_beta"), ["PTR:ONE"]);
        assert!(keys("diablo4", "fenris").is_empty());

        // Cached before licenses were kept, or not loaded.
        let wow = title("wow");
        assert!(licenses(Some(&sample_library()), wow, wow.default_variant()).is_empty());
        assert!(licenses(None, wow, wow.default_variant()).is_empty());
    }

    #[test]
    fn most_full_licenses_decide_the_region() {
        let mut library = licensed();
        assert_eq!(home_region(&library), Some(Region::Us), "as many, and a trial more");
        library.licenses.retain(|license| license.key != "US:TWO");
        assert_eq!(home_region(&library), Some(Region::Eu), "a full one before a trial");
        library.licenses.retain(|license| license.key == "PTR:ONE");
        assert_eq!(home_region(&library), None);
    }

    #[test]
    fn license_default_and_memory() {
        let library = licensed();
        let wow = title("wow");
        let live = licenses(Some(&library), wow, wow.default_variant());
        let pick = |remembered, region| {
            selected_license(&live, remembered, region).map(|license| license.key.as_str())
        };
        assert_eq!(pick(None, Region::Us), Some("US:TWO"));
        assert_eq!(pick(None, Region::Eu), Some("EU:ONE"));
        // No full license in the region: the first full one, not the trial.
        assert_eq!(pick(None, Region::Kr), Some("EU:ONE"));
        assert_eq!(pick(Some("US:Trial"), Region::Eu), Some("US:Trial"));
        assert_eq!(pick(Some("gone"), Region::Us), Some("US:TWO"));
        assert_eq!(selected_license(&[], Some("US:TWO"), Region::Us), None);
    }

    #[test]
    fn license_labels_and_headings() {
        let full = license("ONE", "US", "Good");
        assert_eq!(license_label(title("wow"), &full), "ONE (US) - Night");
        assert_eq!(license_label(title("wow-classic"), &full), "ONE (US)");
        assert_eq!(license_label(title("wow-forever"), &full), "ONE (US)");
        let trial = License { status: Some("Trial".to_owned()), ..full.clone() };
        for id in ["wow", "wow-classic", "wow-forever"] {
            assert_eq!(license_label(title(id), &trial), "ONE (US) - Starter Edition");
        }
        let unnamed = license("", "", "Good");
        assert_eq!(license_label(title("wow-classic"), &unnamed), "Unnamed account");

        assert_eq!(picker_heading(true, true), Some("GAME VERSION & ACCOUNT"));
        assert_eq!(picker_heading(true, false), Some("GAME VERSION"));
        assert_eq!(picker_heading(false, true), Some("GAME VERSION & ACCOUNT"));
        assert_eq!(picker_heading(false, false), None);
    }

    fn config(shared: Option<&str>, game: bool) -> ProductConfig {
        let mut binaries = BTreeMap::new();
        if game {
            binaries.insert(
                "game".to_owned(),
                Binary {
                    relative_path: PathBuf::from("x86_64/Game.exe"),
                    launch_arguments: vec!["-launch".to_owned()],
                },
            );
        }
        ProductConfig {
            product: "w3".to_owned(),
            supported_locales: vec![],
            shared_subfolder: shared.map(PathBuf::from),
            install_dir_name: None,
            data_dir: "Data".into(),
            containerless: false,
            tags: Vec::new(),
            packs: Vec::new(),
            deletions: Vec::new(),
            registry: Vec::new(),
            required_space: None,
            binaries,
            sso_arguments: Vec::new(),
        }
    }

    #[test]
    fn an_editor_is_where_the_configuration_or_the_files_have_it() {
        for editor in EDITORS {
            assert!(catalog::title_for_product(editor.product).is_some(), "{}", editor.product);
        }
        assert_eq!(editor("s1"), None);
        let reforged = editor("w3").unwrap();
        let mut named = config(Some("_retail_"), true);
        let own = Binary {
            relative_path: PathBuf::from("x86_64/World Editor.exe"),
            launch_arguments: vec!["-launch".to_owned()],
        };
        named.binaries.insert("editor".to_owned(), own.clone());
        assert_eq!(editor_binary(reforged, &named), own);
        let unnamed = config(None, true);
        let found = editor_binary(editor("w2bn").unwrap(), &unnamed);
        assert_eq!(found.relative_path, PathBuf::from("Warcraft II Map Editor.exe"));
        assert!(found.launch_arguments.is_empty());
        assert_eq!(editor_key("s2"), "s2/editor");
        assert_eq!(product_of(&editor_key("s2")), "s2");
    }

    #[test]
    fn a_login_brings_the_argument_that_the_game_wants_for_it() {
        let mut heroes = config(None, true);
        heroes.sso_arguments = vec!["-sso=1".to_owned()];
        let own = vec!["-launch".to_owned()];
        assert_eq!(signed_in_arguments(&heroes, own.clone()), ["-sso=1", "-launch"]);
        let twice = vec!["-sso=1".to_owned()];
        assert_eq!(signed_in_arguments(&heroes, twice), ["-sso=1"]);
        assert_eq!(signed_in_arguments(&config(None, true), own), ["-launch"]);
    }

    #[test]
    fn launch_plan_paths() {
        let title = catalog::title("warcraft3").unwrap();
        let data = Path::new("/data/openbnet");

        let plain = Install::parse(PathBuf::from("/games/W3"), "Version!STRING:0\n1\n").unwrap();
        let retail = config(Some("_retail_"), true);
        let launch = plan_launch(title, "w3", &plain, &retail, data, "GE-Proton")
            .unwrap();
        assert_eq!(launch.exe, PathBuf::from("/games/W3/_retail_/x86_64/Game.exe"));
        assert_eq!(launch.args, ["-launch"]);
        assert_eq!(launch.log, Some(PathBuf::from("/data/openbnet/logs/warcraft3.log")));
        assert_eq!(launch.game_id, "umu-w3");
        assert_eq!(launch.proton, "GE-Proton");

        let wine = Install::parse(
            PathBuf::from("/home/u/bnet/drive_c/Games/W3"),
            "Version!STRING:0\n1\n",
        )
        .unwrap();
        let launch = plan_launch(title, "w3", &wine, &config(None, true), data, "p").unwrap();
        assert_eq!(launch.exe, PathBuf::from("/home/u/bnet/drive_c/Games/W3/x86_64/Game.exe"));

        assert_eq!(
            plan_launch(title, "w3", &plain, &config(None, false), data, "p"),
            Err(PlanError::NoGameBinary("w3".into()))
        );
    }

    #[test]
    fn started_by_hand_only_starters_get_arguments() {
        let left = |own: &[&str]| {
            arguments_by_hand("w3", own.iter().map(|one| one.to_string()).collect())
        };
        assert!(left(&["-nostreamline", "-sso", "-launch"]).is_empty());
        assert!(left(&["--dx11", "--start=Python"]).is_empty());
        for own in [&["-noconsole", "-conf", "dosbox.conf"][..], &["Example.exe"]] {
            assert_eq!(left(own), own);
        }
        assert_eq!(arguments_by_hand("d3", Vec::new()), ["-launch"]);
    }

    fn entry(title: Option<&str>, name: &str) -> Owned {
        Owned {
            title: title.map(str::to_owned),
            name: name.to_owned(),
            evidence: openbnet_account::Evidence::GameAccount,
            status: None,
            region: None,
        }
    }

    fn sample_library() -> Library {
        let mut wow = entry(Some("wow"), "World of Warcraft");
        wow.status = Some("Active".to_owned());
        wow.region = Some("Europe".to_owned());
        Library {
            fetched_at: 1_000,
            entries: vec![
                wow,
                entry(Some("diablo4"), "Diablo IV"),
                entry(Some("starcraft2"), "StarCraft II"),
                entry(None, "Diablo II"),
                entry(None, "Diablo II"),
                entry(Some("not-a-title"), "Something Else"),
            ],
            skipped: Vec::new(),
            licenses: Vec::new(),
        }
    }

    fn profile() -> Profile {
        Profile {
            account_id: Some(1),
            battle_tag: Some("Example#1234".to_owned()),
        }
    }

    fn title(id: &str) -> &'static Title {
        catalog::title(id).unwrap()
    }

    fn signed_in() -> AccountState {
        AccountState::new(profile(), Some(sample_library()))
    }

    #[test]
    fn refreshes_do_not_overlap() {
        let mut account = signed_in();
        assert!(account.begin_refresh());
        assert!(!account.begin_refresh());
        assert!(!account.can_sign_out());
        let mut newer = sample_library();
        newer.fetched_at = 2_000;
        account.refresh_finished(Ok(newer.clone()));
        assert!(!account.refreshing);
        assert!(account.can_sign_out());
        assert_eq!(account.library, Some(newer));
    }

    #[test]
    fn refresh_failure_keeps_library() {
        let mut account = signed_in();
        account.begin_refresh();
        account.refresh_finished(Err(AccountError::Other("offline".into())));
        assert!(!account.needs_sign_in);
        assert!(account.library.is_some());
    }

    #[test]
    fn an_expired_session_keeps_the_library_and_is_left_alone() {
        let mut account = signed_in();
        account.begin_refresh();
        account.refresh_finished(Err(AccountError::SignedOut));
        assert!(account.in_doubt() && account.library.is_some());
        // It was a mishap: counted from the start the next time.
        account.begin_renewal();
        account.renewal_finished(&Ok(()));
        assert!(!account.in_doubt());
        for _ in 0..REFUSALS {
            assert!(!account.needs_sign_in && account.begin_renewal());
            account.renewal_finished(&Err(AccountError::SignedOut));
        }
        assert!(account.needs_sign_in && account.library.is_some());
        // Nothing asks the site again, but logging out works.
        assert!(!account.begin_refresh() && !account.begin_renewal());
        assert!(account.can_sign_out());

        // A late result for a refresh no longer running changes nothing.
        let mut account = signed_in();
        account.refresh_finished(Err(AccountError::SignedOut));
        assert!(!account.needs_sign_in);
    }

    #[test]
    fn signing_in_again_keeps_the_library_of_the_same_account_only() {
        let mut expired = signed_in();
        expired.needs_sign_in = true;
        let same = expired.clone().signed_in_again(profile());
        assert_eq!(same, signed_in());
        let other = Profile {
            account_id: Some(99),
            battle_tag: Some("Other#1".to_owned()),
        };
        let other = expired.signed_in_again(other);
        assert_eq!(other.library, None);
        assert!(!other.needs_sign_in);
    }

    #[test]
    fn renewals_exclude_refreshes_and_signing_out() {
        let mut account = signed_in();
        assert!(account.begin_renewal());
        assert!(!account.begin_renewal());
        assert!(!account.begin_refresh());
        assert!(!account.refreshing);
        assert!(!account.can_sign_out());
        account.renewal_finished(&Ok(()));
        assert!(account.can_sign_out());

        assert!(account.begin_refresh());
        assert!(!account.begin_renewal());
        // A late renewal does not end the refresh, nor the session.
        let gone = Err(AccountError::SignedOut);
        account.renewal_finished(&gone);
        assert!(account.refreshing && !account.needs_sign_in);
        account.refresh_finished(Ok(sample_library()));

        // Failing for lack of a network shows nowhere.
        account.begin_renewal();
        let offline = Err(AccountError::Other("offline".into()));
        account.renewal_finished(&offline);
        assert!(!account.needs_sign_in);
        account.begin_renewal();
        account.renewal_finished(&gone);
        assert!(account.in_doubt());
    }

    fn flow(phase: Phase) -> Flow {
        Flow { phase }
    }

    fn window_finished(result: Result<(), AccountError>) -> Event {
        Event::SignInFinished {
            surface: Surface::Window,
            result,
        }
    }

    fn browser_finished(result: Result<(), AccountError>) -> Event {
        Event::SignInFinished {
            surface: Surface::Browser,
            result,
        }
    }

    fn unavailable() -> Phase {
        Phase::Login(Login::Unavailable {
            reason: "openbnet-webview not found".into(),
        })
    }

    fn waiting(cancelling: bool) -> Phase {
        Phase::Login(Login::Waiting {
            reason: "openbnet-webview not found".into(),
            cancelling,
        })
    }

    fn client(signing_out: bool) -> Phase {
        Phase::Client { signing_out }
    }

    /// Runs `event` from `phase`; returns the actions and the new phase.
    fn step(phase: Phase, event: Event) -> (Vec<Action>, Phase) {
        let mut flow = flow(phase);
        let actions = flow.handle(event);
        (actions, flow.phase)
    }

    #[test]
    fn a_saved_session_is_checked_before_the_client_opens() {
        let checking = || Phase::Login(Login::Checking);
        let to_sign_in = || {
            (
                vec![Action::CloseLogin, Action::StartSignIn(Surface::Window)],
                Phase::SigningIn,
            )
        };
        assert_eq!(
            step(Phase::Starting, Event::Loaded { saved: true }),
            (vec![Action::OpenLogin, Action::CheckSession], checking())
        );
        assert_eq!(
            step(checking(), Event::Checked(Ok(()))),
            (vec![Action::CloseLogin, Action::OpenClient], client(false))
        );
        // The site refuses it: back to the sign-in page.
        assert_eq!(step(checking(), Event::Checked(Err(AccountError::SignedOut))), to_sign_in());

        // No answer says nothing about it.
        let failed = || Phase::Login(Login::CheckFailed { error: "offline".into() });
        let offline = Err(AccountError::Other("offline".into()));
        assert_eq!(step(checking(), Event::Checked(offline)), (vec![], failed()));
        assert_eq!(step(failed(), Event::Retry), (vec![Action::CheckSession], checking()));
        assert_eq!(step(failed(), Event::SignInAgain), to_sign_in());

        for phase in [checking(), failed()] {
            assert_eq!(
                step(phase, Event::WindowClosed(Window::Login)),
                (vec![Action::Exit], Phase::Exiting)
            );
        }
        // An answer after that opens nothing.
        assert_eq!(step(Phase::Exiting, Event::Checked(Ok(()))), (vec![], Phase::Exiting));
    }

    #[test]
    fn startup_without_a_session_signs_in_in_the_own_window() {
        assert_eq!(
            step(Phase::Starting, Event::Loaded { saved: false }),
            (vec![Action::StartSignIn(Surface::Window)], Phase::SigningIn)
        );
        assert_eq!(Flow::default().phase, Phase::Starting);
    }

    #[test]
    fn own_window_outcomes() {
        assert_eq!(
            step(Phase::SigningIn, window_finished(Ok(()))),
            (vec![Action::OpenClient], client(false))
        );
        for closed in [AccountError::BrowserClosed, AccountError::Cancelled] {
            assert_eq!(
                step(Phase::SigningIn, window_finished(Err(closed))),
                (vec![Action::Exit], Phase::Exiting)
            );
        }
        assert_eq!(
            step(
                Phase::SigningIn,
                window_finished(Err(AccountError::NoWindow("openbnet-webview not found".into())))
            ),
            (vec![Action::OpenLogin], unavailable())
        );
        assert_eq!(
            step(
                Phase::SigningIn,
                window_finished(Err(AccountError::Other("sign-in was not finished in time".into())))
            ),
            (
                vec![Action::OpenLogin],
                Phase::Login(Login::Failed {
                    error: "sign-in was not finished in time".into()
                })
            )
        );
        let (actions, phase) = step(
            Phase::SigningIn,
            window_finished(Err(AccountError::SignedOut)),
        );
        assert_eq!(actions, [Action::OpenLogin]);
        assert!(matches!(phase, Phase::Login(Login::Failed { .. })));
    }

    #[test]
    fn browser_fallback() {
        assert_eq!(
            step(unavailable(), Event::UseBrowser),
            (vec![Action::StartSignIn(Surface::Browser)], waiting(false))
        );
        // Not twice at once.
        assert_eq!(step(waiting(false), Event::UseBrowser), (vec![], waiting(false)));

        assert_eq!(
            step(waiting(false), browser_finished(Ok(()))),
            (vec![Action::CloseLogin, Action::OpenClient], client(false))
        );
    }

    #[test]
    fn cancelling_the_browser_goes_back_to_the_choice() {
        assert_eq!(
            step(waiting(false), Event::Cancel),
            (vec![Action::CancelSignIn], waiting(true))
        );
        assert_eq!(step(waiting(true), Event::Cancel), (vec![], waiting(true)));
        // The sign-in reporting back is what changes the window, and a
        // closed browser does not end openbnet.
        for closed in [AccountError::Cancelled, AccountError::BrowserClosed] {
            assert_eq!(
                step(waiting(true), browser_finished(Err(closed))),
                (vec![], unavailable())
            );
        }
    }

    #[test]
    fn a_failed_attempt_offers_try_again_and_quit() {
        let (actions, phase) = step(
            waiting(false),
            browser_finished(Err(AccountError::Other("no browser found".into()))),
        );
        assert_eq!(actions, []);
        let failed = Phase::Login(Login::Failed {
            error: "no browser found".into(),
        });
        assert_eq!(phase, failed);

        assert_eq!(
            step(failed.clone(), Event::Retry),
            (
                vec![Action::CloseLogin, Action::StartSignIn(Surface::Window)],
                Phase::SigningIn
            )
        );
        assert_eq!(
            step(failed.clone(), Event::Quit),
            (vec![Action::Exit], Phase::Exiting)
        );
        // "Try again" is only offered after a failure.
        assert_eq!(step(unavailable(), Event::Retry), (vec![], unavailable()));
    }

    #[test]
    fn closing_the_login_window_exits() {
        assert_eq!(
            step(unavailable(), Event::WindowClosed(Window::Login)),
            (vec![Action::Exit], Phase::Exiting)
        );
        assert_eq!(
            step(unavailable(), Event::Quit),
            (vec![Action::Exit], Phase::Exiting)
        );
        // A browser sign-in still running is told to stop.
        assert_eq!(
            step(waiting(false), Event::WindowClosed(Window::Login)),
            (vec![Action::CancelSignIn, Action::Exit], Phase::Exiting)
        );
    }

    #[test]
    fn signing_out_closes_the_client_and_signs_in_again() {
        assert_eq!(
            step(client(false), Event::SignOut),
            (vec![Action::DeleteSession], client(true))
        );
        // Not twice at once, nor together with signing in again.
        for event in [Event::SignOut, Event::SignInAgain] {
            assert_eq!(step(client(true), event), (vec![], client(true)));
        }
        assert_eq!(
            step(client(true), Event::SessionDeleted(Ok(()))),
            (
                vec![Action::CloseClient, Action::StartSignIn(Surface::Window)],
                Phase::SigningIn
            )
        );
    }

    #[test]
    fn an_ended_session_closes_the_client() {
        assert_eq!(
            step(client(false), Event::SignInAgain),
            (
                vec![Action::CloseClient, Action::StartSignIn(Surface::Window)],
                Phase::SigningIn
            )
        );
    }

    #[test]
    fn a_failed_sign_out_stays_in_the_client() {
        let (actions, phase) = step(client(true), Event::SessionDeleted(Err("disk full".into())));
        assert_eq!(phase, client(false));
        let [Action::Notice(notice)] = actions.as_slice() else {
            panic!("{actions:?}");
        };
        assert_eq!(notice.tone, Tone::Error);
        assert_eq!(notice.text, "Could not sign out: disk full");
    }

    #[test]
    fn closing_the_client_exits() {
        for signing_out in [false, true] {
            assert_eq!(
                step(client(signing_out), Event::WindowClosed(Window::Client)),
                (vec![Action::Exit], Phase::Exiting)
            );
            assert_eq!(
                step(client(signing_out), Event::Quit),
                (vec![Action::Exit], Phase::Exiting)
            );
        }
    }

    #[test]
    fn events_out_of_place_change_nothing() {
        // A late sign-in result, or one for the other surface.
        assert_eq!(step(client(false), window_finished(Ok(()))), (vec![], client(false)));
        assert_eq!(
            step(Phase::SigningIn, browser_finished(Ok(()))),
            (vec![], Phase::SigningIn)
        );
        assert_eq!(
            step(waiting(false), window_finished(Ok(()))),
            (vec![], waiting(false))
        );
        // A close event for a window that is not the one open.
        assert_eq!(
            step(client(false), Event::WindowClosed(Window::Login)),
            (vec![], client(false))
        );
        assert_eq!(
            step(Phase::SigningIn, Event::WindowClosed(Window::Client)),
            (vec![], Phase::SigningIn)
        );
        assert_eq!(
            step(unavailable(), Event::WindowClosed(Window::Client)),
            (vec![], unavailable())
        );
        assert_eq!(
            step(client(false), Event::SessionDeleted(Ok(()))),
            (vec![], client(false))
        );
        assert_eq!(
            step(Phase::Exiting, Event::Loaded { saved: true }),
            (vec![], Phase::Exiting)
        );
        assert_eq!(
            step(client(false), Event::Loaded { saved: false }),
            (vec![], client(false))
        );
    }

    #[test]
    fn flow_accessors() {
        assert_eq!(
            flow(unavailable()).login(),
            Some(&Login::Unavailable {
                reason: "openbnet-webview not found".into()
            })
        );
        assert_eq!(flow(client(false)).login(), None);
        assert!(flow(client(true)).signing_out());
        assert!(!flow(client(false)).signing_out());
    }

    #[test]
    fn error_descriptions() {
        assert_eq!(
            AccountError::NoWindow("not installed".into()).describe(),
            "the built-in sign-in window is not available: not installed"
        );
        assert_eq!(AccountError::Other("timeout".into()).describe(), "timeout");
    }

    #[test]
    fn display_names() {
        assert_eq!(display_name(&profile()), "Example#1234");
        let unknown = Profile {
            account_id: None,
            battle_tag: None,
        };
        assert_eq!(display_name(&unknown), "Signed in");
    }

    #[test]
    fn the_tested_games_are_tagged() {
        use super::AutoLogin::*;
        let tags = [
            ("zeus", Some(Required)), ("hsb", Some(Required)), ("osit", Some(Required)),
            ("wow_anniversary", Some(Optional)), ("s1", Some(Optional)),
            ("d2lod", Some(Classic)), ("drtl", Some(Classic)), ("drtl2", Some(SinglePlayer)),
            ("auks", Some(Ricochet)), ("pinta", Some(Ricochet)), ("aris", Some(Required)),
            ("scor", Some(Required)), ("lyra", Some(SinglePlayer)), ("malb", Some(SinglePlayer)),
            ("ricochet-free", None),
        ];
        for (product, tag) in tags {
            assert_eq!(super::auto_login(product), tag, "{product}");
        }
        assert!(super::takes_no_login("war1") && !super::takes_no_login("zeus"));
    }

    #[test]
    fn an_expansion_is_no_version_of_its_own() {
        let title = catalog::title("diablo2").unwrap();
        let menu = super::version_menu(title, "d2", |_| None, |_| true);
        let values: Vec<&str> = menu
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item { value, .. } => Some(*value),
                MenuEntry::Separator => None,
            })
            .collect();
        assert!(values.contains(&"d2") && !values.contains(&"d2lod"), "{values:?}");
        assert_eq!(super::remembered_variant(title, Some("d2lod")).product, "d2");
    }

    #[test]
    fn every_game_has_a_prefix_of_its_own() {
        assert_eq!(super::prefix_name("fenris"), "fenris-diablo-iv");
        assert_eq!(super::prefix_name("w3"), "w3-warcraft-iii-reforged");
        // The expansion is in the folder of its game.
        assert_eq!(super::prefix_name("d2lod"), super::prefix_name("d2"));
        assert_eq!(super::prefix_name("d2"), "d2-diablo-ii");
        assert_eq!(super::former_prefix("d2-diablo-ii"), Some("d2-diablo-ii-resurrected"));
        assert_eq!(super::prefix_name("unknown"), "unknown");
        assert_eq!(super::game_prefix("fenris"), None, "not in tests");
    }
}
