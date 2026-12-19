// SPDX-License-Identifier: GPL-3.0-or-later
//! Blocking work the UI runs on tokio's blocking pool: network lookups,
//! reading installations, starting games, the account, and the publisher's
//! content.
//!
//! Results cross back into the UI as `Clone` messages, so errors are turned
//! into display strings here.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use iced::futures::channel::oneshot;
use openbnet_account::{Account, GameToken, Library, Profile, ShopCard};
use openbnet_content::{Catalog, Content, Game, Home, HomeCard, Period, Presentation};
use openbnet_core::catalog::{TITLES, Title};
use openbnet_core::cdn::fetch_product_config;
use openbnet_core::install::{Install, Languages, unfinished};
use openbnet_core::ribbit::{Region, Ribbit};
use openbnet_core::transport::HttpTransport;
use openbnet_runner::options::Options;
use openbnet_runner::{Umu, UmuSource};

use crate::events::{self, Event};
use crate::handoff::{self, Game as Running, Handoff, Login};
use crate::installer::{Facts, Holds, Place};
use crate::media::{self, Key, Picture};
use crate::model::{self, AccountError, Installed, Located, PlanError, Surface};
use crate::shelf;

/// Runs `job` on the blocking pool. A job that panics becomes an error
/// instead of taking the UI down.
pub async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(job)
        .await
        .unwrap_or_else(|error| Err(format!("internal error: {error}")))
}

/// Like [`blocking`], for work that must not hold up quitting: the runtime
/// waits for its blocking pool when it ends, but not for this.
pub async fn detached<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("openbnet-content".to_owned())
        .spawn(move || {
            // Nobody listens any more when openbnet is quitting.
            let _ = sender.send(job());
        })
        .map_err(|error| format!("could not start a thread: {error}"))?;
    // The sender is dropped without a word when the job panics.
    receiver
        .await
        .unwrap_or_else(|_| Err("internal error".to_owned()))
}

/// What the publisher's catalog says.
#[derive(Debug, Clone, Default)]
pub struct Presentations {
    /// How each product is presented, by product code. A game that is only
    /// announced has its title id for one.
    pub products: HashMap<String, Presentation>,
    pub games: Vec<Game>,
    /// Tabs that are there for a time, and when.
    pub events: Vec<(&'static Event, Vec<Period>)>,
    /// When the home page has "Recommended on Sale".
    pub sales_section: Vec<Period>,
}

fn presentations(catalog: &Catalog) -> Presentations {
    let games = catalog.games();
    let known = TITLES.iter().flat_map(Title::own_variants).map(|variant| variant.product);
    let listed = games.iter().flat_map(|game| &game.products).map(String::as_str);
    let mut products: HashMap<String, Presentation> = known
        .chain(listed)
        .filter_map(|product| Some((product.to_owned(), catalog.product(product)?)))
        .collect();
    for game in games.iter().filter(|game| game.products.is_empty()) {
        products.insert(shelf::outside_id(&game.id), shelf::announced(game));
    }
    Presentations {
        products,
        events: events::events(catalog.promotions(), &games, crate::app::unix_now()),
        sales_section: catalog.sales_section().to_vec(),
        games,
    }
}

pub fn cached_presentations(content: &Content) -> Option<Presentations> {
    content.cached_catalog().map(|catalog| presentations(&catalog))
}

pub fn fetch_presentations(content: &Content, region: Region) -> Result<Presentations, String> {
    content
        .catalog(region)
        .map(|catalog| presentations(&catalog))
        .map_err(|error| error.to_string())
}

/// `sale`: the shop page of the sale whose items go in "Recommended on
/// Sale", while there is that row.
pub fn fetch_home(content: &Content, sale: Option<&str>) -> Result<Home, String> {
    let (home, on_sale) = std::thread::scope(|scope| {
        let on_sale = scope.spawn(|| sale.map(|url| content.sale_offers(url)));
        (content.home(), on_sale.join().ok().flatten())
    });
    let mut home = home.map_err(|error| error.to_string())?;
    home.on_sale = on_sale.unwrap_or_default();
    Ok(home)
}

pub fn cached_home(content: &Content) -> Option<Home> {
    let mut home = content.cached_home()?;
    home.on_sale = content.cached_sale_offers();
    Some(home)
}

pub fn fetch_whats_new(content: &Content) -> Result<Vec<HomeCard>, String> {
    content.whats_new().map_err(|error| error.to_string())
}

pub fn picture(content: &Content, key: &Key) -> Result<Picture, String> {
    let image = content.image(&key.image).map_err(|error| error.to_string())?;
    media::decode(image, key.slot)
}

/// Opens an address in the user's browser and waits for the opener to end,
/// so it leaves no zombie behind. `xdg-open` goes through the desktop portal
/// where it has to.
///
/// Where there is no portal it may run the browser itself and only end with
/// it, so how it ended says something about opening only early on.
pub fn open_url(url: &str) -> Result<(), String> {
    if !crate::news::is_safe_url(url) {
        return Err("the address is not a plain https address".to_owned());
    }
    xdg_open(url.as_ref())
}

/// Opens a log in the user's text editor, like [`open_url`].
pub fn open_log(path: &Path) -> Result<(), String> {
    // Absolute, so it cannot be taken for an option.
    if !path.is_absolute() || !path.is_file() {
        return Err(format!("{} does not exist", path.display()));
    }
    xdg_open(path.as_os_str())
}

fn xdg_open(what: &OsStr) -> Result<(), String> {
    let started = Instant::now();
    let status = Command::new("xdg-open")
        .arg(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("xdg-open could not be started: {error}"))?;
    if status.success() || started.elapsed() > Duration::from_secs(20) {
        Ok(())
    } else {
        Err(format!("xdg-open ended with {status}"))
    }
}

/// The version name of the build currently published for `product`; `None` if
/// the region has none.
pub fn live_version(
    transport: &HttpTransport,
    product: &str,
    region: Region,
) -> Result<Option<String>, String> {
    match Ribbit::new(transport.clone(), region).version(product) {
        Ok(record) => Ok(Some(record.versions_name)),
        Err(openbnet_core::Error::NoBuild { .. }) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

pub fn locate(dir: &Path, title: &Title, product: &str) -> Result<Located, String> {
    let install = Install::locate(dir).map_err(|error| error.to_string())?;
    Ok(model::interpret_locate(install.as_ref(), title, product))
}

/// Re-reads remembered installations, so one that disappeared since the
/// last run is not offered for playing.
pub fn revalidate(installs: Vec<(String, PathBuf)>) -> Vec<(String, Installed)> {
    installs
        .into_iter()
        .map(|(product, root)| {
            let state = match Install::detect(&root) {
                Ok(Some(install)) => match install.build(&product) {
                    Some(build) => Installed::Present {
                        unfinished: unfinished(&root, &product),
                        root,
                        version: build.version.clone(),
                    },
                    None => Installed::Missing { root },
                },
                Ok(None) | Err(_) => Installed::Missing { root },
            };
            (product, state)
        })
        .collect()
}

/// What the publisher says about installing `product`.
pub fn install_facts(
    transport: &HttpTransport,
    product: &str,
    region: Region,
) -> Result<Facts, String> {
    let ribbit = Ribbit::new(transport.clone(), region);
    let config = ribbit.version(product).and_then(|version| {
        let cdn = ribbit.cdn(product)?;
        fetch_product_config(transport, &cdn, &version.product_config)
    });
    config.map(Facts::new).map_err(|error| error.to_string())
}

/// The languages of an installed game, and those it could have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameLanguages {
    /// `None` when its folder does not say.
    pub installed: Option<Languages>,
    /// Empty when the publisher could not be asked.
    pub offered: Vec<String>,
}

pub fn game_languages(
    transport: &HttpTransport,
    product: &str,
    root: &Path,
    region: Region,
) -> GameLanguages {
    let install = Install::detect(root).ok().flatten();
    let build = install.as_ref().and_then(|install| install.build(product));
    GameLanguages {
        installed: build.and_then(|build| build.languages()),
        offered: install_facts(transport, product, region).map_or_else(
            |error| {
                eprintln!("openbnet: the languages of {product} are not known: {error}");
                Vec::new()
            },
            |facts| facts.locales,
        ),
    }
}

/// Looks at a folder that a game may be installed to.
pub fn look_at_place(folder: &Path, product: &str) -> Place {
    let holds = match Install::detect(folder) {
        Ok(Some(install)) if install.build(product).is_some() => Holds::Game,
        Ok(Some(_)) => Holds::Other,
        _ => {
            let first = std::fs::read_dir(folder).ok().and_then(|mut entries| entries.next());
            if first.is_some() { Holds::Other } else { Holds::Nothing }
        }
    };
    Place { free: openbnet_install::free_space(folder), holds }
}

/// The `umu-run` openbnet will use, as the settings show it. The only place
/// the UI asks the runner to resolve umu outside a launch.
pub fn describe_umu(data_dir: &Path) -> Result<String, String> {
    let umu = Umu::resolve(data_dir).map_err(|error| error.to_string())?;
    Ok(match umu.source {
        UmuSource::System => format!("{} (system)", umu.path.display()),
        UmuSource::Bundled => format!("bundled {}", openbnet_runner::bundled_version()),
    })
}

/// What is saved from the last session, read without the network.
#[derive(Debug, Clone)]
pub struct SavedAccount {
    pub profile: Option<Profile>,
    pub library: Option<Library>,
}

pub fn saved_account(account: &Account) -> SavedAccount {
    SavedAccount {
        profile: account.saved_profile(),
        library: account.cached_library(),
    }
}

fn account_error(error: openbnet_account::Error) -> AccountError {
    use openbnet_account::Error;
    match error {
        Error::NotSignedIn | Error::SessionExpired => AccountError::SignedOut,
        Error::Cancelled => AccountError::Cancelled,
        Error::BrowserClosed => AccountError::BrowserClosed,
        Error::NoWindow(reason) => AccountError::NoWindow(reason),
        Error::OtherAccount => AccountError::OtherAccount,
        other => AccountError::Other(other.to_string()),
    }
}

/// Folds a job that panicked into the account error.
pub fn flatten<T>(result: Result<Result<T, AccountError>, String>) -> Result<T, AccountError> {
    result.unwrap_or_else(|error| Err(AccountError::Other(error)))
}

/// Opens the sign-in page on `surface` and waits for the user, for up to
/// the account crate's time limit.
pub fn sign_in(
    account: &Account,
    surface: Surface,
    cancel: &AtomicBool,
) -> Result<Profile, AccountError> {
    let surface = match surface {
        Surface::Window => openbnet_account::Surface::Window,
        Surface::Browser => openbnet_account::Surface::Browser,
    };
    account.sign_in(surface, cancel).map_err(account_error)
}

/// Shows the sign-in window for a game and waits for the user.
pub fn sign_in_to_game(
    account: &Account,
    handoff: Handoff,
    cancel: &AtomicBool,
) -> Result<GameToken, AccountError> {
    account
        .sign_in_to_game(&handoff.program(), handoff.name(), cancel)
        .map_err(account_error)
}

pub fn refresh_library(account: &Account) -> Result<Library, AccountError> {
    account.refresh_library().map_err(account_error)
}

/// Whether the saved session still works.
pub fn resume(account: &Account) -> Result<(), AccountError> {
    account.resume().map_err(account_error)
}

pub fn keep_alive(account: &Account) -> Result<(), AccountError> {
    account.keep_alive().map_err(account_error)
}

/// The shop's products as the account sees them, by card ID.
pub fn shop_cards(
    account: &Account,
    ids: &[String],
    products: &[String],
) -> Result<HashMap<String, ShopCard>, String> {
    account.shop_cards(ids, products).map_err(|error| error.to_string())
}

pub fn sign_out(account: &Account) -> Result<(), String> {
    account.sign_out().map_err(|error| error.to_string())
}

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("{}", t!("the installation at {folder} no longer contains this game", folder = .0.display()))]
    NotInstalled(PathBuf),
    #[error(transparent)]
    Core(#[from] openbnet_core::Error),
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error(transparent)]
    Runner(#[from] openbnet_runner::Error),
    #[error(transparent)]
    Options(#[from] openbnet_runner::options::Unclosed),
}

pub struct LaunchRequest {
    pub title: &'static Title,
    pub product: String,
    pub region: Region,
    pub root: PathBuf,
    pub data_dir: PathBuf,
    /// The game's own choice, and the global one.
    pub own_proton: Option<String>,
    pub proton: Option<String>,
    /// As the user wrote them, see [`Options::parse`].
    pub launch_options: String,
    /// For signing the game in.
    pub login: Option<Login>,
}

/// Looks up how the installed product is started and starts it through umu.
pub fn launch(transport: &HttpTransport, request: LaunchRequest) -> Result<Running, LaunchError> {
    let options = Options::parse(&request.launch_options)?;
    let install = Install::detect(&request.root)?
        .filter(|install| install.build(&request.product).is_some())
        .ok_or_else(|| LaunchError::NotInstalled(request.root.clone()))?;

    let ribbit = Ribbit::new(transport.clone(), request.region);
    let version = ribbit.version(&request.product)?;
    let cdn = ribbit.cdn(&request.product)?;
    let config = fetch_product_config(transport, &cdn, &version.product_config)?;

    let mut launch = model::plan_launch(
        request.title,
        &request.product,
        &install,
        &config,
        &request.data_dir,
        &openbnet_runner::proton::proton_path(
            request.own_proton.as_deref(),
            request.proton.as_deref(),
        ),
    )?;
    launch.options = options;
    let umu = Umu::resolve(&request.data_dir)?;
    let languages = install.build(&request.product).and_then(|build| build.languages());
    let languages = languages.as_ref();
    Ok(handoff::start(&umu, launch, &request.product, &request.data_dir, languages, request.login)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_jobs_report_back_even_when_they_panic() {
        use iced::futures::executor::block_on;
        assert_eq!(block_on(detached(|| Ok(7))), Ok(7));
        let panicked: Result<(), String> = block_on(detached(|| panic!("expected by this test")));
        assert_eq!(panicked, Err("internal error".to_owned()));
    }

    #[test]
    fn unsafe_addresses_are_not_opened() {
        assert!(open_url("file:///etc/passwd").is_err());
        assert!(open_url("--help").is_err());
        assert!(open_log(Path::new("--help")).is_err());
        assert!(open_log(Path::new("/nowhere/game.log")).is_err());
    }

    /// Talks to the public version service; run with `--ignored`.
    #[test]
    #[ignore = "needs network"]
    fn live_lookup() {
        let version = live_version(&HttpTransport::new(), "wow", Region::Eu).unwrap().unwrap();
        assert!(version.contains('.'), "{version}");
    }

    /// Says for every product of the publisher's catalog whether it is
    /// published and which program starts it. Starts nothing.
    #[test]
    #[ignore = "needs network"]
    fn programs_of_all_games() {
        let dir = tempfile::tempdir().unwrap();
        let content = Content::new(dir.path());
        let transport = HttpTransport::new();
        let ribbit = Ribbit::new(transport.clone(), Region::Us);
        for game in fetch_presentations(&content, Region::Us).unwrap().games {
            for product in &game.products {
                let program = ribbit.version(product).and_then(|version| {
                    let cdn = ribbit.cdn(product)?;
                    fetch_product_config(&transport, &cdn, &version.product_config)
                });
                match program {
                    Ok(config) => {
                        let program = config.game().map(|game| config.path_in_install(game));
                        println!("{} | {} | {product} | {program:?}", game.id, game.name);
                    }
                    Err(error) => println!("{} | {} | {product} | {error}", game.id, game.name),
                }
            }
        }
    }
}
