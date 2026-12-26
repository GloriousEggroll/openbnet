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
use openbnet_core::classic::{self, CdKey, Classic};
use openbnet_core::cdn::fetch_product_config;
use openbnet_core::install::{Install, Languages, has_pack, unfinished};
use openbnet_core::product_config::{Pack, RegistryKey, RegistryValue};
use openbnet_core::ribbit::{Region, Ribbit};
use openbnet_core::transport::HttpTransport;
use openbnet_runner::login::windows_path;
use openbnet_runner::options::Options;
use openbnet_runner::prefix::{outside, registry_texts};
use openbnet_runner::{Launch, Umu, UmuSource};

use crate::events::{self, Event};
use crate::handoff::{self, Game as Running, Handoff, Login};
use crate::installer::{Facts, Holds, Place};
use crate::media::{self, Key, Picture};
use crate::model::{self, AccountError, FoundVersion, Installed, Located, PlanError, Surface};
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
    if classic::find(product).is_some() {
        return Ok(locate_classic(dir, product));
    }
    let install = Install::locate(dir).map_err(|error| error.to_string())?;
    Ok(model::interpret_locate(install.as_ref(), title, product))
}

/// The expansion is in the game's folder, so one look finds both.
fn locate_classic(dir: &Path, product: &str) -> Located {
    let versions: Vec<FoundVersion> = classic::ALL
        .iter()
        .filter_map(|classic| {
            Some(FoundVersion { product: classic.product, version: classic.version_in(dir)? })
        })
        .collect();
    match versions.iter().find(|found| found.product == product) {
        Some(found) => Located::Found { root: dir.to_owned(), show: found.product, versions },
        None => Located::Nothing,
    }
}

/// Re-reads remembered installations, so one that disappeared since the
/// last run is not offered for playing.
pub fn revalidate(installs: Vec<(String, PathBuf)>) -> Vec<(String, Installed)> {
    installs
        .into_iter()
        .map(|(product, root)| {
            if let Some(classic) = classic::find(&product) {
                return (product, classic_state(classic, root));
            }
            let state = match Install::detect(&root) {
                Ok(Some(install)) => match install.build(&product) {
                    Some(build) => {
                        openbnet_install::complete(&install);
                        Installed::Present {
                            unfinished: unfinished(&root, &product),
                            root,
                            version: build.version.clone(),
                        }
                    }
                    None => Installed::Missing { root },
                },
                Ok(None) | Err(_) => Installed::Missing { root },
            };
            (product, state)
        })
        .collect()
}

fn classic_state(classic: &Classic, root: PathBuf) -> Installed {
    match classic.version_in(&root) {
        Some(version) => Installed::Present { root, version, unfinished: None },
        None => Installed::Missing { root },
    }
}

/// The build of `product` that can be downloaded ahead of its release, if the
/// publisher offers one that is newer than the latest.
pub fn build_ahead(transport: &HttpTransport, product: &str, region: Region) -> Option<String> {
    let ribbit = Ribbit::new(transport.clone(), region);
    // Most products do not have the table, which is an error here.
    let ahead = ribbit.background(product).ok().flatten()?;
    let latest = ribbit.version(product).ok()?;
    (ahead.build_id > latest.build_id && ahead.build_config != latest.build_config)
        .then_some(ahead.build_config)
}

/// What the publisher says about installing `product`.
pub fn install_facts(
    transport: &HttpTransport,
    product: &str,
    region: Region,
) -> Result<Facts, String> {
    if let Some(classic) = classic::find(product) {
        return Ok(Facts::classic(classic));
    }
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
    /// Optional parts of the game, and whether they are installed.
    pub packs: Vec<(Pack, bool)>,
    /// Other products are in the same folder.
    pub shared: bool,
}

pub fn game_languages(
    transport: &HttpTransport,
    product: &str,
    root: &Path,
    region: Region,
) -> GameLanguages {
    // Their language is that of their installer.
    if classic::find(product).is_some() {
        return GameLanguages::default();
    }
    let install = Install::detect(root).ok().flatten();
    let build = install.as_ref().and_then(|install| install.build(product));
    let (offered, packs) = install_facts(transport, product, region).map_or_else(
        |error| {
            eprintln!("openbnet: the languages of {product} are not known: {error}");
            Default::default()
        },
        |facts| (facts.locales, facts.packs),
    );
    let has = |pack: &Pack| build.is_some_and(|build| has_pack(&build.tags, &pack.tags));
    GameLanguages {
        installed: build.and_then(|build| build.languages()),
        offered,
        packs: packs
            .into_iter()
            .map(|pack| {
                let has = has(&pack);
                (pack, has)
            })
            .collect(),
        shared: install.as_ref().is_some_and(|install| install.builds.len() > 1),
    }
}

/// Looks at a folder that a game may be installed to.
pub fn look_at_place(folder: &Path, product: &str) -> Place {
    // What is left of an earlier download is used again.
    let classic = classic::find(product);
    let is_download = classic.is_some() && folder.join(classic::DOWNLOAD).exists();
    let holds = match Install::detect(folder) {
        _ if is_download => Holds::Nothing,
        _ if classic.is_some_and(|classic| classic.version_in(folder).is_some()) => Holds::Game,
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

/// How long the start waits for Battle.net to be found on the network.
const NETWORK_WAIT: Duration = Duration::from_secs(45);

/// Whether the saved session still works.
/// [`AccountError::Lapsed`] for a stored session the site refused.
///
/// Started with the desktop, openbnet can be up before the network is. A
/// session checked then may need the login server, which can ask for a
/// page in the sign-in window, and that is better not tried half-connected:
/// with a session stored, this first waits for a while until Battle.net's
/// address can be looked up.
pub fn resume(account: &Account) -> Result<(), AccountError> {
    if account.saved_profile().is_some() && !wait_for_name(SITE_HOST, NETWORK_WAIT) {
        eprintln!("openbnet: {SITE_HOST} could not be looked up; checking the session anyway");
    }
    account.resume().map_err(|error| match error {
        openbnet_account::Error::SessionExpired => AccountError::Lapsed,
        error => account_error(error),
    })
}

/// The account site's host, which checking a session starts with.
const SITE_HOST: &str = "account.battle.net";

/// Waits until `host` can be looked up, for up to `limit`. Whether it could.
fn wait_for_name(host: &str, limit: Duration) -> bool {
    use std::net::ToSocketAddrs;
    let until = Instant::now() + limit;
    let mut waited = false;
    loop {
        if (host, 443).to_socket_addrs().is_ok_and(|mut found| found.next().is_some()) {
            if waited {
                eprintln!("openbnet: the network is there now");
            }
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        if !waited {
            eprintln!("openbnet: waiting for the network before checking the session");
            waited = true;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

pub fn keep_alive(account: &Account) -> Result<(), AccountError> {
    account.keep_alive().map_err(account_error)
}

/// The shop's products as the account sees them, by card ID.
pub fn shop_cards(
    account: &Account,
    ids: &[String],
    products: &[String],
) -> Result<HashMap<String, ShopCard>, ShopError> {
    account.shop_cards(ids, products).map_err(|error| ShopError {
        refused: matches!(error, openbnet_account::Error::ShopRefused),
        message: error.to_string(),
    })
}

/// Why the account's offers did not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopError {
    pub message: String,
    /// The shop did not take the session, which may or may not have ended.
    pub refused: bool,
}

impl std::fmt::Display for ShopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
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
    #[error("{}", t!("No Proton is installed, and GE-Proton could not be installed: {error}", error = .0))]
    NoProton(String),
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
    /// The latest release of GE-Proton that is known, for the default.
    pub latest_proton: Option<String>,
    /// As the user wrote them, see [`Options::parse`].
    pub launch_options: String,
    /// Without Battle.net's services: start it as if by hand, with nothing
    /// but the user's own arguments.
    pub by_hand: bool,
    /// For signing the game in.
    pub login: Option<Login>,
    /// Start the game's editor instead, see [`model::Editor`].
    pub editor: bool,
}

/// Looks up how the installed product is started and starts it through umu.
pub fn launch(transport: &HttpTransport, request: LaunchRequest) -> Result<Running, LaunchError> {
    let options = Options::parse(&request.launch_options)?;
    if let Some(classic) = classic::find(&request.product) {
        let exe = classic::file_in(&request.root, classic::PROGRAM)
            .filter(|_| classic.version_in(&request.root).is_some())
            .ok_or_else(|| LaunchError::NotInstalled(request.root.clone()))?;
        let launch = classic_launch(exe, &request, options, proton_for(transport, &request)?);
        adopt_old_prefix(&launch);
        let umu = Umu::resolve(&request.data_dir)?;
        // In a new prefix, or after the game was moved.
        if launch.prefix().is_none_or(|prefix| !is_registered(&prefix, &request.root)) {
            let file = request.data_dir.join("launch/diablo2.reg");
            umu.import_registry(&launch, &registration(&request.root), &file)?;
        }
        return Ok(handoff::start(&umu, launch, &request.product, &request.root, &request.data_dir, None, None)?);
    }
    let install = Install::detect(&request.root)?
        .filter(|install| install.build(&request.product).is_some())
        .ok_or_else(|| LaunchError::NotInstalled(request.root.clone()))?;

    let ribbit = Ribbit::new(transport.clone(), request.region);
    let version = ribbit.version(&request.product)?;
    let cdn = ribbit.cdn(&request.product)?;
    let config = fetch_product_config(transport, &cdn, &version.product_config)?;
    match openbnet_install::mend(&request.root, &config) {
        Ok(true) => eprintln!("openbnet: wrote the index files of {} again", request.product),
        Ok(false) => {}
        // The game says itself whether it can use them.
        Err(error) => eprintln!("openbnet: could not look at the index files: {error}"),
    }

    let mut launch = model::plan_launch(
        request.title,
        &request.product,
        &install,
        &config,
        &request.data_dir,
        &proton_for(transport, &request)?,
    )?;
    launch.options = options;
    if let Some(editor) = model::editor(&request.product).filter(|_| request.editor) {
        let binary = model::editor_binary(editor, &config);
        launch.exe = config.program_in(&install.root, &binary);
        if !launch.exe.is_file() {
            return Err(LaunchError::NotInstalled(launch.exe));
        }
        launch.args = binary.launch_arguments;
        // The rest of them are the game's.
        launch.options.args.clear();
    } else if request.by_hand {
        launch.args = model::arguments_by_hand(&request.product, launch.args);
    } else if request.login.is_some() {
        launch.args = model::signed_in_arguments(&config, launch.args);
    }
    adopt_old_prefix(&launch);
    let umu = Umu::resolve(&request.data_dir)?;
    // In a new prefix, or where the game once ran without them.
    let is_there = |prefix: PathBuf| has_keys(&prefix, &config.registry);
    if !config.registry.is_empty() && !launch.prefix().is_some_and(is_there) {
        let file = request.data_dir.join(format!("launch/{}.reg", launch.game_id));
        let written = umu.import_registry(&launch, &keys_text(&config.registry), &file);
        // There may be a CD key in it.
        let _ = std::fs::remove_file(&file);
        written?;
    }
    let languages = install.build(&request.product).and_then(|build| build.languages());
    let languages = languages.as_ref();
    let LaunchRequest { product, root, data_dir, login, editor, .. } = &request;
    let login = login.clone().filter(|_| !editor);
    Ok(handoff::start(&umu, launch, product, root, data_dir, languages, login)?)
}

/// Moves the prefix that umu made for the game before it had one of its own,
/// `~/Games/umu/<id>`, or one that it had under an earlier name, to its own
/// place, so that its settings and saves stay with it. Only if nothing is
/// there yet, and nothing runs in the old one.
fn adopt_old_prefix(launch: &Launch) {
    let Some(own) = launch.own_prefix().filter(|own| !own.exists()) else { return };
    let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else { return };
    let umu = Path::new(&home).join("Games/umu").join(&launch.game_id);
    let name = own.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let renamed = model::former_prefix(name).map(|former| own.with_file_name(former));
    let is_folder = |old: &PathBuf| std::fs::symlink_metadata(old).is_ok_and(|it| it.is_dir());
    let Some(old) = renamed.into_iter().chain([umu]).find(is_folder) else { return };
    if openbnet_runner::prefix::is_in_use(&old) {
        return;
    }
    let moved = own.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
        std::fs::rename(&old, &own)
    });
    match moved {
        Ok(()) => eprintln!("openbnet: moved the prefix {} to {}", old.display(), own.display()),
        Err(error) => eprintln!("openbnet: could not move the prefix {}: {error}", old.display()),
    }
}

/// Deletes a game's own prefix, unless something runs in it. A link there is
/// taken away, not what it leads to.
pub fn remove_prefix(prefix: &PathBuf) {
    let Ok(found) = std::fs::symlink_metadata(prefix) else { return };
    if openbnet_runner::prefix::is_in_use(prefix) {
        eprintln!("openbnet: kept the prefix {}: something runs in it", prefix.display());
        return;
    }
    let removed = if found.is_dir() {
        std::fs::remove_dir_all(prefix)
    } else {
        std::fs::remove_file(prefix)
    };
    match removed {
        Ok(()) => eprintln!("openbnet: deleted the prefix {}", prefix.display()),
        Err(error) => {
            eprintln!("openbnet: could not delete the prefix {}: {error}", prefix.display());
        }
    }
}

/// The Proton to start the game with: as chosen, see
/// [`openbnet_runner::proton::choose`]. Where none is installed, the latest
/// GE-Proton is downloaded first.
fn proton_for(transport: &HttpTransport, request: &LaunchRequest) -> Result<String, LaunchError> {
    let own = request.own_proton.as_deref();
    let latest = request.latest_proton.as_deref();
    let global = request.proton.as_deref();
    if let Some(path) = openbnet_runner::proton::proton_path(own, global, latest) {
        return Ok(path);
    }
    eprintln!("openbnet: no Proton is installed; downloading the latest GE-Proton");
    let release = crate::ge_proton::latest(transport).map_err(LaunchError::NoProton)?;
    let installed = crate::ge_proton::install(transport, &release);
    let path = installed.map_err(LaunchError::NoProton)?;
    Ok(path.to_string_lossy().into_owned())
}

fn classic_launch(
    exe: PathBuf,
    request: &LaunchRequest,
    options: Options,
    proton: String,
) -> Launch {
    Launch {
        exe,
        args: Vec::new(),
        proton,
        game_id: openbnet_runner::game_id(classic::PREFIX),
        prefix: model::game_prefix(&request.product),
        log: Some(model::log_path(&request.data_dir, request.title)),
        options,
    }
}

/// The account's CD key for a game. `None` if it has none or cannot be asked.
pub fn account_key(account: &Account, classic: &Classic) -> Option<CdKey> {
    account.cd_key(classic).unwrap_or_else(|error| {
        eprintln!("openbnet: the account's CD key could not be read: {error}");
        None
    })
}

/// Unpacks a downloaded game into its folder, with the user's CD key.
pub fn set_up(classic: &Classic, root: PathBuf, cd_key: &CdKey) -> Result<Installed, String> {
    // Battle.net shows it to whoever else uses the key meanwhile.
    const OWNER: &str = "Player";
    openbnet_install::classic::set_up(classic, &root, cd_key.reveal(), OWNER)
        .map_err(|error| error.to_string())?;
    Ok(classic_state(classic, root))
}

/// Whether the prefix's registry says that the game is in `root`.
fn is_registered(prefix: &Path, root: &Path) -> bool {
    let root = std::fs::canonicalize(root);
    registry_texts(prefix, classic::REGISTRY_KEY, classic::REGISTRY_VALUE)
        .iter()
        .filter_map(|place| std::fs::canonicalize(outside(prefix, place)?).ok())
        .any(|place| root.as_ref().is_ok_and(|root| place == *root))
}

/// Whether the prefix's registry has the texts that `keys` say. Numbers are
/// left out: the games count on with theirs.
fn has_keys(prefix: &Path, keys: &[RegistryKey]) -> bool {
    keys.iter().all(|key| {
        key.values.iter().all(|(name, value)| {
            let wanted = match value {
                RegistryValue::Text(text) => text.clone(),
                RegistryValue::Texts(texts) => texts.join("\0"),
                RegistryValue::Number(_) => return true,
            };
            let found = registry_texts(prefix, &key.path, name);
            found.iter().any(|text| text.trim_end_matches('\0') == wanted)
        })
    })
}

/// `keys` as Windows' registry editor writes them.
fn keys_text(keys: &[RegistryKey]) -> String {
    let escaped = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let mut written = "Windows Registry Editor Version 5.00\r\n".to_owned();
    for key in keys {
        // All these games are 32-bit programs.
        let hive = match key.is_machine {
            true => "HKEY_LOCAL_MACHINE\\Software\\Wow6432Node",
            false => "HKEY_CURRENT_USER\\Software",
        };
        written += &format!("\r\n[{hive}\\{}]\r\n", key.path);
        for (name, value) in &key.values {
            let value = match value {
                RegistryValue::Text(text) => format!("\"{}\"", escaped(text)),
                RegistryValue::Number(number) => format!("dword:{number:08x}"),
                RegistryValue::Texts(texts) => {
                    // Each ends with a zero, and so does the list.
                    let all = texts.iter().flat_map(|text| text.encode_utf16().chain([0]));
                    let bytes = all.chain([0]).flat_map(u16::to_le_bytes);
                    let bytes: Vec<_> = bytes.map(|byte| format!("{byte:02x}")).collect();
                    format!("hex(7):{}", bytes.join(","))
                }
            };
            written += &format!("\"{}\"={value}\r\n", escaped(name));
        }
    }
    written
}

/// What the game's installer writes to the registry: where the game is, and
/// to show it with Direct3D, which else a test of the graphics decides.
fn registration(root: &Path) -> String {
    let folder = windows_path(root).replace('\\', "\\\\");
    let mut text = "Windows Registry Editor Version 5.00\r\n".to_owned();
    for hive in ["HKEY_LOCAL_MACHINE\\Software\\Wow6432Node", "HKEY_CURRENT_USER\\Software"] {
        let key = format!("{hive}\\{}", classic::REGISTRY_KEY);
        text += &format!(
            "\r\n[{key}]\r\n\"{}\"=\"{folder}\\\\\"\r\n\"GamePath\"=\"{folder}\\\\{}\"\r\n",
            classic::REGISTRY_VALUE,
            classic::PROGRAM,
        );
    }
    text += &format!("\r\n[HKEY_CURRENT_USER\\Software\\{}\\VideoConfig]\r\n", classic::REGISTRY_KEY);
    for (name, value) in
        [("DeviceDDraw", 0), ("DirectDrawDevice0", 1), ("dwFlags", 667), ("Render", 1)]
    {
        text += &format!("\"{name}\"=dword:{value:08x}\r\n");
    }
    text + "\"DeviceName\"=\"\"\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_waits_for_a_name_only_as_long_as_it_may() {
        assert!(wait_for_name("localhost", Duration::from_secs(5)));
        let start = Instant::now();
        assert!(!wait_for_name("openbnet.invalid", Duration::from_secs(3)));
        let waited = start.elapsed();
        assert!(waited >= Duration::from_secs(3) && waited < Duration::from_secs(20), "{waited:?}");
    }

    /// Writes what the first games need to the registry of a new prefix.
    #[test]
    #[ignore = "needs the network and Wine"]
    fn wine_reads_the_registry_keys_of_the_first_games() {
        let transport = HttpTransport::default();
        let ribbit = Ribbit::new(transport.clone(), Region::Us);
        let dir = tempfile::tempdir().unwrap();
        let wine = |arguments: &[&str]| {
            let mut command = std::process::Command::new(arguments[0]);
            command.args(&arguments[1..]).env("WINEPREFIX", dir.path());
            command.env("WINEDLLOVERRIDES", "mscoree,mshtml=").env("WINEDEBUG", "-all");
            command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
            assert!(command.status().unwrap().success(), "{arguments:?}");
        };
        for product in ["w2bn", "drtl"] {
            let version = ribbit.version(product).unwrap();
            let cdn = ribbit.cdn(product).unwrap();
            let config = fetch_product_config(&transport, &cdn, &version.product_config).unwrap();
            assert!(!config.registry.is_empty());
            assert!(!has_keys(dir.path(), &config.registry));
            let file = dir.path().join("keys.reg");
            let text: Vec<u8> = std::iter::once(0xfeff)
                .chain(keys_text(&config.registry).encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect();
            std::fs::write(&file, text).unwrap();
            wine(&["wine", "regedit.exe", "/S", &windows_path(&file)]);
            wine(&["wineserver", "-w"]);
            assert!(has_keys(dir.path(), &config.registry), "{product}");
        }
    }

    #[test]
    fn registry_keys_are_written_as_windows_has_them() {
        let key = |path: &str, name: &str, value| RegistryKey {
            is_machine: path == "Machine",
            path: path.to_owned(),
            values: vec![(name.to_owned(), value)],
        };
        let keys = [
            key("Demo\\A", "Servers", RegistryValue::Texts(vec!["1".to_owned(), "b".to_owned()])),
            key("Demo", "Say \"it\"", RegistryValue::Text("C:\\x".to_owned())),
            key("Machine", "Count", RegistryValue::Number(10)),
        ];
        assert_eq!(
            keys_text(&keys),
            "Windows Registry Editor Version 5.00\r\n\
             \r\n[HKEY_CURRENT_USER\\Software\\Demo\\A]\r\n\
             \"Servers\"=hex(7):31,00,00,00,62,00,00,00,00,00\r\n\
             \r\n[HKEY_CURRENT_USER\\Software\\Demo]\r\n\"Say \\\"it\\\"\"=\"C:\\\\x\"\r\n\
             \r\n[HKEY_LOCAL_MACHINE\\Software\\Wow6432Node\\Machine]\r\n\
             \"Count\"=dword:0000000a\r\n"
        );

        let dir = tempfile::tempdir().unwrap();
        assert!(!has_keys(dir.path(), &keys) && has_keys(dir.path(), &[]));
        let saved = |servers: &str| {
            let text = format!(
                "[Software\\\\Demo\\\\A] 1\n\"Servers\"=str(7):\"{servers}\"\n\n\
                 [Software\\\\Demo] 1\n\"Say \\\"it\\\"\"=\"C:\\\\x\"\n"
            );
            std::fs::write(dir.path().join("user.reg"), text).unwrap();
        };
        // The game's own servers, which it puts there if it finds none.
        saved("1\\0old\\0");
        assert!(!has_keys(dir.path(), &keys));
        saved("1\\0b\\0");
        assert!(has_keys(dir.path(), &keys), "numbers are the game's");
    }

    /// Starts the game in `OPENBNET_CLASSIC_DIR` the way Play does, and waits
    /// for the end of it. `WINEPREFIX` says where, so that it can be a new one.
    #[test]
    #[ignore = "needs an installed game, umu and a display"]
    fn a_classic_game_is_started() {
        let root = PathBuf::from(std::env::var_os("OPENBNET_CLASSIC_DIR").unwrap());
        let prefix = PathBuf::from(std::env::var_os("WINEPREFIX").unwrap());
        let product = std::env::var("OPENBNET_CLASSIC").unwrap();
        let data = tempfile::tempdir().unwrap();
        let request = LaunchRequest {
            title: openbnet_core::catalog::title_for_product(&product).unwrap().0,
            product,
            region: Region::Us,
            root: root.clone(),
            data_dir: data.path().to_owned(),
            own_proton: None,
            proton: std::env::var("PROTONPATH").ok(),
            latest_proton: None,
            launch_options: String::new(),
            by_hand: false,
            login: None,
            editor: false,
        };
        assert!(!is_registered(&prefix, &root));
        let running = launch(&HttpTransport::default(), request).unwrap();
        assert!(is_registered(&prefix, &root));
        println!("{:?}", running.wait().0);
    }

    #[test]
    fn the_classic_games_are_found_by_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path();
        let game = prefix.join("drive_c/Games/Old");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir(prefix.join("dosdevices")).unwrap();
        std::os::unix::fs::symlink("../drive_c", prefix.join("dosdevices/c:")).unwrap();
        let registry = "[Software\\\\Wow6432Node\\\\Blizzard Entertainment\\\\Diablo II] 1\n\
             \"InstallPath\"=\"C:\\\\Games\\\\Old\\\\\"\n";
        std::fs::write(prefix.join("system.reg"), registry).unwrap();
        for file in ["Diablo II.exe", "Game.exe", "d2data.mpq"] {
            std::fs::write(game.join(file), "").unwrap();
        }
        assert!(is_registered(prefix, &game));
        assert!(!is_registered(prefix, prefix));
        let text = registration(Path::new("/games/Diablo II"));
        assert!(text.contains("\"InstallPath\"=\"Z:\\\\games\\\\Diablo II\\\\\"\r\n"), "{text}");
        assert!(text.contains("\"dwFlags\"=dword:0000029b\r\n"));
        let root = game;
        let title = openbnet_core::catalog::title("diablo2r").unwrap();
        assert_eq!(locate(&root, title, "d2lod"), Ok(Located::Nothing));
        assert!(matches!(locate(&root, title, "d2"), Ok(Located::Found { show: "d2", .. })));
        let holds = |product| look_at_place(&root, product).holds;
        assert_eq!(holds("d2"), Holds::Game);
        std::fs::create_dir(root.join(classic::DOWNLOAD)).unwrap();
        assert_eq!(holds("d2"), Holds::Nothing);
    }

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
