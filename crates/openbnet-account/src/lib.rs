// SPDX-License-Identifier: GPL-3.0-or-later
//! Account layer of openbnet: signing in, keeping the session, and reading
//! the library of owned games.
//!
//! Signing in happens on the official page, shown in openbnet's own sign-in
//! window or in the user's browser; this crate never sees a password. What
//! it keeps is the resulting session cookies, which are a credential and are
//! stored readable by the owner only.

use openbnet_core::classic::{CdKey, Classic};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};

use openbnet_weblogin::{Browser, OpenOptions};
use serde::{Deserialize, Serialize};

use crate::client::LoginServer;
use crate::http::{Http, Web};
use crate::parse::ApiState;
use crate::signin::SystemClock;
use crate::store::{Session, Store};

mod bgs;
mod client;
mod cookies;
mod game_token;
mod http;
mod keyring;
mod library;
mod parse;
mod rating;
mod shop;
mod signin;
mod site;
mod store;

pub use bgs::ServerCall;
pub use game_token::GameToken;
pub use rating::{Rating, rating};
pub use shop::ShopCard;
pub use crate::http::USER_AGENT;
pub use crate::parse::{decode_fourcc, product_for_code, title_for_title_id};

/// A connection to the login server, signed in as the client. Answers to
/// calls come from [`LoginConnection::call`]; what the server sends of its
/// own accord, from [`LoginConnection::next_call`].
pub struct LoginConnection {
    connection: bgs::Connection,
    account: Option<u64>,
}

impl LoginConnection {
    /// The game accounts the sign-in named, each as its two numbers.
    pub fn game_accounts(&self) -> &[(u64, u64)] {
        &self.connection.game_accounts
    }

    /// The code the server disconnected the client with, if it did.
    pub fn goodbye(&self) -> Option<u64> {
        self.connection.goodbye
    }

    /// The number of the account, as the server told it.
    pub fn account(&self) -> Option<u64> {
        self.account
    }

    /// A login for one launch of the game `program`, like
    /// [`Account::game_token`] but without signing in again: the server ends
    /// this connection when the client signs in on another.
    pub fn game_token(&mut self, program: &str) -> Result<GameToken, Error> {
        self.connection.game_token(program)
    }

    /// Sends a request to `method` of `service` and waits for its answer.
    pub fn call(&mut self, service: u32, method: u32, body: &[u8]) -> Result<Vec<u8>, Error> {
        self.connection.call(service, method, body)
    }

    /// Sends a request that the server does not answer, such as a call of a
    /// method whose answer is `NO_RESPONSE`.
    pub fn send(&mut self, service: u32, method: u32, body: &[u8]) -> Result<(), Error> {
        self.connection.send(service, method, body).map(|_| ())
    }

    /// The next call the server made, if one comes within about fifteen
    /// seconds. Call it again and again while the connection is wanted: it
    /// also answers the server's checks that the client is still there, and
    /// after some seconds of silence says so of its own accord.
    pub fn next_call(&mut self) -> Result<Option<ServerCall>, Error> {
        self.connection.next_call()
    }

    /// [`LoginConnection::next_call`], waiting no longer than `wait`.
    pub fn next_call_within(
        &mut self,
        wait: std::time::Duration,
    ) -> Result<Option<ServerCall>, Error> {
        self.connection.next_call_within(wait)
    }

    /// Whether the connection still works: false once the server closed it,
    /// disconnected the client, stopped answering, or the network failed.
    /// Then sign in again with [`Account::login_connection`].
    pub fn is_open(&self) -> bool {
        self.connection.is_open()
    }
}

/// Where the account site sends a browser to sign in.
pub const LOGIN_URL: &str = "https://account.battle.net/oauth2/authorization/account-settings";

/// Who is signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub account_id: Option<u64>,
    pub battle_tag: Option<String>,
}

impl Profile {
    /// Whether both are the same account, as far as can be told: by the
    /// account id if both have one, otherwise by BattleTag.
    pub fn same_account(&self, other: &Profile) -> bool {
        match (self.account_id, other.account_id) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => self.battle_tag.is_some() && self.battle_tag == other.battle_tag,
        }
    }
}

/// Why an entry counts as owned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Evidence {
    /// The account has a game account for the title.
    GameAccount,
    /// A classic game registered with a key.
    ClassicGame,
    /// Found in the purchase history.
    Purchase,
}

/// One thing the account owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owned {
    /// Catalog title id (`openbnet_core::catalog::Title::id`) when the entry
    /// is a title openbnet knows; `None` for anything else.
    pub title: Option<String>,
    /// Name as the account site gives it.
    pub name: String,
    pub evidence: Evidence,
    /// Status of the game account as the site reports it, unmodified.
    pub status: Option<String>,
    pub region: Option<String>,
}

/// What [`Library::skipped`] calls the list of games registered with a key.
const CLASSIC_GAMES: &str = "classic games";

/// The account's games, as of `fetched_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    /// Seconds since the Unix epoch.
    pub fetched_at: u64,
    pub entries: Vec<Owned>,
    /// Parts of the account that could not be read in this fetch, each as
    /// `what: why`. When this is not empty, `entries` may be missing games.
    #[serde(default)]
    pub skipped: Vec<String>,
    /// The account's game accounts. Empty in a library cached by a version
    /// that did not keep them, until the next refresh.
    #[serde(default)]
    pub licenses: Vec<License>,
}

/// One game account of the signed-in person: the license to play one game
/// in one region. Most games give an account a single unnamed license;
/// World of Warcraft allows several, each with a name of its own, and the
/// player picks which one to play on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct License {
    /// Program code of the game, as in the official catalog: `WoW`, `Fen`,
    /// `Pro`…
    pub program: String,
    /// Catalog title id (`openbnet_core::catalog::Title::id`) when the game
    /// is one openbnet knows.
    pub title: Option<String>,
    /// The license's own name, such as `WoW1`. Empty for games that do not
    /// name them.
    pub name: String,
    /// The region as the site labels it: `US`, `EU`, `PTR`, `GLOBAL`…
    pub region: String,
    /// The game's name as the site gives it, edition included.
    pub game: String,
    /// Status as the site reports it, unmodified: `Good`, `Trial`…
    pub status: Option<String>,
    /// Identifies this license among the account's, for remembering which
    /// one was chosen. Opaque; stable across refreshes.
    pub key: String,
}

impl License {
    /// Whether this is a free trial ("Starter Edition") license.
    pub fn is_trial(&self) -> bool {
        self.status
            .as_deref()
            .is_some_and(|status| status.eq_ignore_ascii_case("trial"))
    }

    /// The region code the official catalog's rules use for this license:
    /// the site's label, except that test realms are `XX` there.
    pub fn catalog_region(&self) -> String {
        let region = self.region.to_ascii_uppercase();
        if region == "PTR" { "XX".to_owned() } else { region }
    }

    /// What the license includes beyond the base game, for telling licenses
    /// apart: `Starter Edition` for a trial, otherwise the expansion the
    /// site names after the game (`Game: Game: Expansion`), if any.
    pub fn edition(&self) -> Option<String> {
        if self.is_trial() {
            return Some("Starter Edition".to_owned());
        }
        let plain: String = self
            .game
            .chars()
            .filter(|mark| !matches!(mark, '®' | '™' | '©'))
            .collect();
        let mut parts = plain.split(": ").map(str::trim);
        let (game, repeated) = (parts.next()?, parts.next()?);
        let edition = parts.collect::<Vec<_>>().join(": ");
        (game == repeated && !edition.is_empty()).then_some(edition)
    }

    /// `NAME (US)`, the way the official client lists a license.
    pub fn label(&self) -> String {
        match (self.name.is_empty(), self.region.is_empty()) {
            (false, false) => format!("{} ({})", self.name, self.region),
            (false, true) => self.name.clone(),
            (true, _) => self.region.clone(),
        }
    }

    /// `NAME (US) - Edition`, or [`License::label`] when there is no
    /// edition to show.
    pub fn label_with_edition(&self) -> String {
        match self.edition() {
            Some(edition) => format!("{} - {edition}", self.label()),
            None => self.label(),
        }
    }
}

impl Library {
    /// The licenses for the game with program code `program`, in the order
    /// to list them.
    pub fn licenses_for<'a>(&'a self, program: &'a str) -> impl Iterator<Item = &'a License> {
        self.licenses
            .iter()
            .filter(move |license| license.program == program)
    }

    /// Whether a game registered with a key fits `is_it`, going by its name.
    /// `None` if the site did not give the list of those.
    pub fn has_key_for(&self, is_it: impl Fn(&str) -> bool) -> Option<bool> {
        let mut classics =
            self.entries.iter().filter(|entry| entry.evidence == Evidence::ClassicGame);
        let is_known = !self.skipped.iter().any(|part| part.starts_with(CLASSIC_GAMES));
        is_known.then(|| classics.any(|entry| is_it(&entry.name)))
    }

    /// Whether any entry is the catalog title `title_id`.
    pub fn owns(&self, title_id: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.title.as_deref() == Some(title_id))
    }
}

/// Where the user signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// openbnet's own sign-in window (the `openbnet-webview` helper).
    Window,
    /// The user's web browser, with a throw-away profile.
    Browser,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the login server: {0}")]
    LoginServer(String),

    #[error("not signed in")]
    NotSignedIn,

    /// The user has not chosen to use the login server, see
    /// [`Account::use_services`]. Nothing was sent.
    #[error("Battle.net's social and login services are switched off in the settings")]
    ServicesOff,

    /// [`Surface::Window`] was asked for and could not be opened: the
    /// helper is not installed or did not start. Nothing was shown to the
    /// user, so falling back to [`Surface::Browser`] is safe.
    #[error("the built-in sign-in window is not available: {0}")]
    NoWindow(String),

    #[error("the saved session is no longer accepted; sign in again")]
    SessionExpired,

    /// The shop did not take the account site's session. That alone says
    /// nothing for sure about the session: [`Account::keep_alive`] does.
    #[error("the shop did not accept the sign-in; trying again later")]
    ShopRefused,

    #[error("that is a different Battle.net account; sign in to the game with the same one")]
    OtherAccount,

    #[error("sign-in was cancelled")]
    Cancelled,

    #[error("the browser window was closed before sign-in finished")]
    BrowserClosed,

    #[error("sign-in was not finished in time")]
    TimedOut,

    #[error(transparent)]
    Browser(openbnet_weblogin::Error),

    #[error("request to {url} failed: {message}")]
    Http { url: String, message: String },

    #[error("unexpected {what} from the account site: {detail}")]
    Format { what: &'static str, detail: String },

    /// The keyring is locked and the user did not unlock it, or was not
    /// asked because nothing they did needed it.
    #[error("the desktop's keyring is locked")]
    KeyringLocked,

    #[error("the desktop's keyring failed: {0}")]
    Keyring(String),

    /// Credentials are kept nowhere else, so nobody can sign in.
    #[error(
        "OpenBattlenet needs a desktop keyring, such as GNOME Keyring or KDE Wallet, to keep \
         your sign-in, and none is running."
    )]
    NoKeyring,

    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The account's data under the launcher's data directory, with the
/// credentials in the desktop's keyring.
#[derive(Debug, Clone)]
pub struct Account {
    dir: PathBuf,
    keyring: bool,
    /// Whether this program made the stored session.
    fresh: Arc<AtomicBool>,
    /// Whether the login server is used, see [`Account::use_services`].
    services: Arc<AtomicBool>,
    /// See [`Account::hold_off`].
    held_off: Arc<AtomicBool>,
    /// See [`Account::hold_checkpoints`].
    checkpoints_held: Arc<AtomicBool>,
    /// See [`Account::use_tokens_from`].
    open: Arc<Mutex<Option<TokenSource>>>,
}

/// Gets a token for a program from a connection that is open.
#[derive(Clone)]
struct TokenSource(Arc<dyn Fn(&str) -> Option<Result<GameToken, String>> + Send + Sync>);

impl std::fmt::Debug for TokenSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenSource(..)")
    }
}

/// The login server as the user has it: the real one, or not used.
impl LoginServer for Account {
    fn in_use(&self) -> bool {
        self.uses_services()
    }

    fn held_off(&self) -> bool {
        self.held_off.load(Ordering::Relaxed)
    }

    fn open_token(&self, program: &str) -> Option<Result<GameToken, String>> {
        let open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        open.and_then(|source| source.0(program))
    }

    fn checkpoint(&self, page: String) -> Result<GameToken, Error> {
        self.checkpoint_now(page)
    }

    fn tokens(
        &self,
        login: &GameToken,
        programs: &[&str],
        check: client::Check,
    ) -> Result<client::Tokens, Error> {
        if self.uses_services() {
            client::Online.tokens(login, programs, check)
        } else {
            client::Unused.tokens(login, programs, check)
        }
    }
}

impl Error {
    /// Whether the login server answered, and said no. Nothing is wrong with
    /// the connection or the login then: some games have no account to sign
    /// in to before the player has been in them.
    pub fn is_refusal(&self) -> bool {
        matches!(self, Error::LoginServer(message) if message.contains("refused with code"))
    }
}

impl Account {
    /// Uses `<data_dir>/account`, and the desktop's keyring (Secret Service)
    /// for credentials, which are kept nowhere else: without a keyring, a
    /// sign-in is not kept. Touches nothing until a method needs to.
    ///
    /// Methods that need credentials may ask the user to unlock the keyring
    /// and wait for it, so do not call them on a user interface's thread.
    pub fn new(data_dir: &Path) -> Account {
        Account {
            dir: data_dir.join("account"),
            keyring: true,
            fresh: Arc::default(),
            services: Arc::default(),
            open: Arc::default(),
            held_off: Arc::default(),
            checkpoints_held: Arc::default(),
        }
    }

    /// Like [`Account::new`], but never uses the keyring. For tests, which
    /// must not touch the one of whoever runs them.
    pub fn in_files(data_dir: &Path) -> Account {
        Account {
            dir: data_dir.join("account"),
            keyring: false,
            fresh: Arc::default(),
            services: Arc::default(),
            open: Arc::default(),
            held_off: Arc::default(),
            checkpoints_held: Arc::default(),
        }
    }

    /// Whether to use Blizzard's login server, the one the official client
    /// connects to: for friends, chat and the rest of
    /// [`Account::login_connection`], for signing games in, for opening
    /// pages in the browser signed in, and for a new session of the account
    /// site when the old one has lapsed. Blizzard's license agreement does
    /// not allow programs of others to connect to it, so it is the user's
    /// choice, and off until they make it.
    ///
    /// While it is off, nothing connects to that server: signing in is on
    /// the account site alone, [`Account::game_token`] and
    /// [`Account::signed_in_address`] find nothing, and the two that need
    /// it are [`Error::ServicesOff`]. A login stored before stays, unused.
    /// It holds for every copy of this `Account`.
    pub fn use_services(&self, on: bool) {
        self.services.store(on, Ordering::Relaxed);
    }

    /// Whether to leave the login server to another client of the account:
    /// signing in would end that one's connection. While on, nothing signs
    /// in by itself, and what needs it fails with [`Error::LoginServer`].
    /// What the user starts still does: [`Account::login_connection`] and
    /// the sign-in windows. Holds for every copy of this `Account`.
    pub fn hold_off(&self, on: bool) {
        self.held_off.store(on, Ordering::Relaxed);
    }

    /// Whether to keep the login server's checkpoint pages from opening a
    /// window by themselves, as while a game runs. What needs one then fails
    /// with [`Error::LoginServer`], which keeps the stored login: it is asked
    /// for again later. Holds for every copy of this `Account`.
    pub fn hold_checkpoints(&self, on: bool) {
        self.checkpoints_held.store(on, Ordering::Relaxed);
    }

    /// Whether [`Account::hold_checkpoints`] is on.
    pub fn checkpoints_held(&self) -> bool {
        self.checkpoints_held.load(Ordering::Relaxed)
    }

    /// A checkpoint page shown in openbnet's own window, unless held.
    fn checkpoint_now(&self, page: String) -> Result<GameToken, Error> {
        if self.checkpoints_held.load(Ordering::Relaxed) {
            let waits = "the login server's page waits until the game ends";
            return Err(Error::LoginServer(waits.to_owned()));
        }
        let store = self.store().quiet();
        let now = http::unix_now();
        let mut notes = Vec::new();
        let seed = store
            .session()
            .ok()
            .flatten()
            .map(|session| {
                let stored = login_cookie_summary(&session.cookies, now);
                if !stored.is_empty() {
                    notes.push(format!("stored login cookies: {stored}"));
                }
                seed_cookies(session.cookies, now, true)
            })
            .unwrap_or_default();
        let device_id = checkpoint_device_id(&store)?;
        let result = complete_checkpoint(
            page,
            seed,
            device_id,
            &AtomicBool::new(false),
            &mut |line| notes.push(line),
        );
        notes.push(match &result {
            Ok(_) => "checkpoint completed".to_owned(),
            Err(error) => format!("failed: {error}"),
        });
        if let Some(data_dir) = self.dir.parent() {
            let logs = data_dir.join("logs");
            let _ = std::fs::create_dir_all(&logs);
            let text = notes.join("\n") + "\n";
            let _ = store::write_private(&logs, "checkpoint.log", text.as_bytes());
        }
        let (token, found) = result?;
        if !found.is_empty() {
            let _turn = saving();
            if let Ok(Some(mut session)) = store.session() {
                let before = session.cookies.clone();
                cookies::keep_login_cookies(&mut session.cookies, &found, http::unix_now());
                if session.cookies != before
                    && let Err(error) = store.save_session(&session)
                {
                    eprintln!("openbnet: could not save checkpoint cookies: {error}");
                }
            }
        }
        Ok(token)
    }

    /// Where to ask for tokens before signing in for one: the open
    /// [`Account::login_connection`], which the server ends when the client
    /// signs in on another. `source` gets a program's code, may wait, and
    /// answers `None` when no connection is open: only then is another
    /// opened. An error is why the open one gave none. Holds for every copy
    /// of this `Account`, until the next.
    pub fn use_tokens_from(
        &self,
        source: impl Fn(&str) -> Option<Result<GameToken, String>> + Send + Sync + 'static,
    ) {
        let mut open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *open = Some(TokenSource(Arc::new(source)));
    }

    /// What [`Account::use_services`] was told last.
    pub fn uses_services(&self) -> bool {
        self.services.load(Ordering::Relaxed)
    }

    fn server(&self) -> &dyn LoginServer {
        self
    }

    /// The profile saved at the last sign-in, if a session is stored. Does
    /// not use the network or the keyring, so the session may since have
    /// expired.
    pub fn saved_profile(&self) -> Option<Profile> {
        self.store().profile()
    }

    /// The library as it was last fetched. Does not use the network.
    pub fn cached_library(&self) -> Option<Library> {
        self.store().library()
    }

    /// Shows the sign-in page on `surface` and waits until the user has signed
    /// in there, then stores the session. Returns early with
    /// [`Error::Cancelled`] once `cancel` is set, [`Error::BrowserClosed`]
    /// if the user closes the window, or [`Error::TimedOut`].
    ///
    /// With [`Surface::Window`], the sign-in counts for the games too, unless
    /// the login server cannot be reached or is not used
    /// ([`Account::use_services`]): then it is one of the account site alone. [`Error::NoWindow`] means the
    /// window could not be opened at all. With [`Surface::Browser`], the
    /// browser runs with a throw-away profile that is deleted however this
    /// returns. See [`DUMP_ENV`] for the diagnostic dump.
    pub fn sign_in(&self, surface: Surface, cancel: &AtomicBool) -> Result<Profile, Error> {
        let dump = dump_dir();
        let store = self.store();
        store.ensure_dir()?;
        store.remove_browser_profiles()?;
        if surface == Surface::Window && self.uses_services() {
            match bgs::reach("us") {
                Ok(()) => {
                    let signed_in = self.sign_in_as_client(None, &[], cancel);
                    return signed_in.map(|(profile, _)| profile);
                }
                // The site alone is better than nothing.
                Err(error) => eprintln!("openbnet: signing in to the site only: {error}"),
            }
        }

        // Declared before the window so that, on every path, it is removed
        // only after the browser using it has gone.
        let profile_dir;
        let (browser, mut window) = match surface {
            Surface::Window => {
                profile_dir = None;
                open_window(Browser::embedded())?
            }
            Surface::Browser => {
                let browser = Browser::detect().map_err(signin::browser_error)?;
                let dir = TempProfile(store.new_browser_profile()?);
                let window = browser
                    .open(&OpenOptions {
                        url: LOGIN_URL.to_owned(),
                        profile_dir: dir.0.clone(),
                        headless: false,
                        title: None,
                        cookies: Vec::new(),
                        device_id: None,
                    })
                    .map_err(signin::browser_error)?;
                profile_dir = Some(dir);
                (browser, window)
            }
        };
        let mut trace: Vec<String> = vec![format!(
            "surface: {surface:?}; {} ({:?}) at {}",
            browser.name,
            browser.family,
            browser.program.display()
        )];
        let waited = signin::wait(
            &mut window,
            &Web::default(),
            &SystemClock,
            cancel,
            http::unix_now(),
            &mut |line| trace.push(line),
        );
        let remember = openbnet_weblogin::Pages::remember(&window);
        trace.extend(
            window
                .diagnostics()
                .into_iter()
                .map(|line| format!("sign-in window: {line}")),
        );
        let _ = window.close();
        drop(profile_dir);
        if let Some(dir) = &dump {
            site::dump_lines(dir, "sign-in.txt", &trace);
        }

        let (cookies, state) = waited?;
        let profile = finish_sign_in(&store, &Web::default(), cookies, state, dump.as_deref())?;
        client::forget_login(&store)?;
        store.set_brief(!remember)?;
        self.fresh.store(true, Ordering::Relaxed);
        Ok(profile)
    }

    /// Fetches the library with the stored session, renewing the session
    /// first if the site no longer accepts it, and caches the result.
    ///
    /// Game accounts must be fetched; classic games and purchase history
    /// are added when they can be and listed in [`Library::skipped`] when
    /// not. See [`DUMP_ENV`] for the diagnostic dump.
    pub fn refresh_library(&self) -> Result<Library, Error> {
        self.noting("library", |http| {
            let dump = dump_dir();
            refresh_library(&self.store(), http, self.server(), dump.as_deref(), unix_seconds())
        })
    }

    /// An address that opens `page`, a page of Battle.net, in the user's
    /// browser signed in as the account, as the official client opens its
    /// pages: with a token the login server makes for this once. `None`
    /// without a stored login or one the server takes. The address holds the
    /// token: never log or show it.
    pub fn signed_in_address(&self, page: &str) -> Result<Option<String>, Error> {
        signed_in_address(&self.store().quiet(), self.server(), page)
    }

    /// A connection to the login server, signed in as the client with the
    /// stored login, for friends, status and notifications. The same
    /// connection the official client keeps open. [`Error::SessionExpired`]
    /// without a login the server takes, [`Error::ServicesOff`] while the
    /// server is not used.
    pub fn login_connection(&self) -> Result<LoginConnection, Error> {
        if !self.uses_services() {
            return Err(Error::ServicesOff);
        }
        let store = self.store().quiet();
        let login = client::login(&store)?.ok_or(Error::SessionExpired)?;
        let mut connection = bgs::Connection::open("us")?;
        let mut renewed = None;
        let mut verdict = connection.sign_in(&login)?;
        if let bgs::Verdict::Checkpoint(page) = verdict {
            let token = match self.checkpoint_now(page) {
                Ok(token) => token,
                Err(Error::NoWindow(_) | Error::BrowserClosed | Error::Cancelled) => {
                    return Err(Error::SessionExpired);
                }
                Err(error) => return Err(error),
            };
            verdict = connection.sign_in_after_checkpoint("us", &token)?;
            renewed = Some(token);
        }
        match verdict {
            bgs::Verdict::SignedIn(account) => {
                if let Some(renewed) = renewed
                    && let Err(error) = client::save_login(&store, &renewed)
                {
                    eprintln!("openbnet: could not save the renewed login: {error}");
                }
                Ok(LoginConnection { connection, account })
            }
            _ => Err(Error::SessionExpired),
        }
    }

    /// Reads the BattleTag again, which changes when the user changes it on
    /// the account's site, and saves it. Returns the profile as saved.
    pub fn refresh_profile(&self) -> Result<Profile, Error> {
        refresh_profile(&self.store().quiet(), &Web::default(), self.server())
    }

    /// Uses the stored session once, so that it does not lapse: the site
    /// renews a session only while it is fresh, for about half an hour.
    /// Saves the cookies the site rotates. Cheap; meant to be called every
    /// few minutes, though not while another method that uses the session
    /// runs, because both would save what they ended up with.
    ///
    /// [`Error::SessionExpired`] means that signing in again is needed; any
    /// other error says nothing about the session. Never asks to unlock the
    /// keyring: [`Error::KeyringLocked`] is the answer then.
    pub fn keep_alive(&self) -> Result<(), Error> {
        self.noting("renewal", |http| keep_alive(&self.store().quiet(), http, self.server()))
    }

    /// Like [`Account::keep_alive`], for when openbnet starts: whether the
    /// stored session can be used. May ask to unlock the keyring.
    ///
    /// A session of an earlier run that the user did not want to keep is
    /// [`Error::NotSignedIn`], and gone.
    pub fn resume(&self) -> Result<(), Error> {
        let store = self.store();
        if store.is_brief() && !self.fresh.load(Ordering::Relaxed) {
            if let Some(session) = store.session()? {
                store.save_session(&Session { cookies: Vec::new(), ..session })?;
            }
            client::forget_login(&store)?;
            return Err(Error::NotSignedIn);
        }
        self.noting("start", |http| keep_alive(&store, http, self.server()))
    }

    /// The stored session's cookies, for showing Battle.net's own pages (the
    /// shop) signed in. Credentials: give them only to a view that keeps
    /// them to Blizzard's sites and stores nothing. Empty when signed out or
    /// the keyring stays locked.
    pub fn web_cookies(&self) -> Vec<openbnet_weblogin::Cookie> {
        let session = self.store().session().ok().flatten();
        session.map(|session| session.cookies).unwrap_or_default()
    }

    /// How the shop shows the products with these card IDs, and those with
    /// these names in the addresses of their pages, to this account; ones it
    /// has nothing to say about are missing. Saves cookies of the session
    /// that the sites renewed. Never asks to unlock the keyring.
    pub fn shop_cards(
        &self,
        ids: &[String],
        products: &[String],
    ) -> Result<HashMap<String, ShopCard>, Error> {
        shop_cards(&self.store().quiet(), &Web::default(), ids, products)
    }

    /// The CD key that the account has for `classic`, if any. Not for
    /// showing, logging or saving: only for the game's own files.
    pub fn cd_key(&self, classic: &Classic) -> Result<Option<CdKey>, Error> {
        let mut session = self.store().quiet().session()?.ok_or(Error::NotSignedIn)?;
        site::cd_key(&Web::default(), &mut session.cookies, classic)
    }

    /// A token that signs the game with program code `program` (`WoW`) in as
    /// this account, for handing to the game as it starts. It works once, so
    /// every launch needs a new one from the login server. `None` if the user
    /// has to sign in first, see [`Account::sign_in_to_game`], and while the
    /// login server is not used.
    pub fn game_token(&self, program: &str) -> Result<Option<GameToken>, Error> {
        client::token(&self.store(), self.server(), program)
    }

    /// Signs in to openbnet again in a window that says it is for the game
    /// `name`, and returns a token for it. Errors are those of
    /// [`Account::sign_in`] with [`Surface::Window`], and
    /// [`Error::OtherAccount`] when the user signed in as someone else.
    ///
    /// Replaces the stored session, so the rule in [`Account::keep_alive`]
    /// about not running next to other methods applies.
    pub fn sign_in_to_game(
        &self,
        program: &str,
        name: &str,
        cancel: &AtomicBool,
    ) -> Result<GameToken, Error> {
        if !self.uses_services() {
            return Err(Error::ServicesOff);
        }
        let title = format!("Sign in to {name}");
        let (_, mut tokens) = self.sign_in_as_client(Some(title), &[program], cancel)?;
        tokens.pop().ok_or(Error::SessionExpired)
    }

    /// One sign-in for the account site and the games. With a `title`, only
    /// as the account openbnet is signed in with. Also returns a token for
    /// each of `programs`.
    fn sign_in_as_client(
        &self,
        title: Option<String>,
        programs: &[&str],
        cancel: &AtomicBool,
    ) -> Result<(Profile, Vec<GameToken>), Error> {
        let mut notes = Vec::new();
        let result = self.client_window(title, programs, cancel, &mut |line| notes.push(line));
        notes.push(match &result {
            Ok(_) => "signed in".to_owned(),
            Err(error) => format!("failed: {error}"),
        });
        if let Some(data_dir) = self.dir.parent() {
            let logs = data_dir.join("logs");
            let _ = std::fs::create_dir_all(&logs);
            let text = notes.join("\n") + "\n";
            let _ = store::write_private(&logs, "sign-in.log", text.as_bytes());
        }
        result
    }

    /// Does what [`Account::sign_in_as_client`] says. `note` gets what
    /// happened, without anything secret.
    fn client_window(
        &self,
        title: Option<String>,
        programs: &[&str],
        cancel: &AtomicBool,
        note: &mut dyn FnMut(String),
    ) -> Result<(Profile, Vec<GameToken>), Error> {
        let store = self.store();
        let known = if title.is_some() { store.profile() } else { None };
        let mut remember = true;
        let device_id = store::new_uuid();
        let mut window_cookies: Vec<openbnet_weblogin::Cookie> = Vec::new();
        let mut show = |url: String, seed_existing: bool, note: &mut dyn FnMut(String)| {
            let seed = if seed_existing {
                seed_cookies(window_cookies.clone(), http::unix_now(), false)
            } else {
                Vec::new()
            };
            let known_as = Some(device_id.clone());
            let (_, mut window) =
                open_window_at(Browser::embedded(), url, title.clone(), seed, known_as)?;
            let token = game_token::wait(&mut window, &SystemClock, cancel, note);
            // Asking for the cookies brings the state of the box along.
            if token.is_ok()
                && let Ok(found) = openbnet_weblogin::Pages::cookies(&mut window)
            {
                remember = openbnet_weblogin::Pages::remember(&window);
                window_cookies.extend(found);
            }
            for line in window.diagnostics() {
                note(format!("window: {line}"));
            }
            let _ = window.close();
            token
        };
        let login = show(game_token::SIGN_IN_URL.to_owned(), false, note)?;

        let wanted = [&[client::PROGRAM], programs].concat();
        let mut login = login;
        let found = {
            let mut renewed = None;
            let found = client::Online.tokens(&login, &wanted, &mut |page| {
                note("the login server wants a page seen".to_owned());
                let token = show(page, true, note)?;
                renewed = Some(token.clone());
                Ok(token)
            })?;
            if let Some(renewed) = renewed {
                login = renewed;
            }
            found
        };
        note("the login server accepted the login".to_owned());
        let mut tokens = found.tokens;
        let ours = tokens.remove(0);
        let account = known.and_then(|profile| profile.account_id);
        if account.is_some() && found.account.is_some() && account != found.account {
            return Err(Error::OtherAccount);
        }
        let mut cookies = Vec::new();
        let state = client::open_site(&Web::default(), &ours, &mut cookies)?;
        note("the account site accepted it too".to_owned());
        // Keep account-site cookies from SSO ahead of sign-in window cookies so
        // the sign-in window's login cookies (bnet.extra, bnet.pam, web.id,
        // deviceTrackingId) stay authoritative.
        let mut merged = cookies;
        merged.extend(window_cookies);
        let login_names = login_cookie_summary(&merged, http::unix_now());
        if !login_names.is_empty() {
            note(format!("login cookies: {login_names}"));
        }
        let dump = dump_dir();
        let profile = finish_sign_in(&store, &Web::default(), merged, state, dump.as_deref())?;
        client::save_login(&store, &login)?;
        store.save_device_id(&device_id)?;
        store.set_brief(!remember)?;
        self.fresh.store(true, Ordering::Relaxed);
        Ok((profile, tokens))
    }

    /// Deletes the stored session, the cached library and any browser
    /// profile left over from signing in.
    ///
    /// This only forgets the session locally; the site is not told, so the
    /// session stays valid on the server until it expires there.
    pub fn sign_out(&self) -> Result<(), Error> {
        self.store().clear()
    }

    /// Runs `work`, and adds a line to `logs/session.log` if the session was
    /// refused: what was asked and how that ended, without anything secret.
    fn noting<T>(
        &self,
        what: &str,
        work: impl FnOnce(&dyn Http) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let web = Web::default();
        let http = http::Noted::new(&web);
        let result = work(&http);
        if let Err(error @ (Error::SessionExpired | Error::NotSignedIn)) = &result {
            // Whether a new session could have come from the stored login.
            let renewal = if !self.uses_services() {
                "off with Battle.net's services"
            } else if client::login(&self.store().quiet()).ok().flatten().is_none() {
                "no stored login, or the server no longer took it"
            } else {
                "the stored login gave no new session"
            };
            let line = format!(
                "{} {what}: {error} [{}; renewal through the login server: {renewal}]",
                unix_seconds(),
                http.notes(),
            );
            eprintln!("openbnet: {line}");
            if let Some(data_dir) = self.dir.parent() {
                add_line(&data_dir.join("logs"), &line);
            }
        }
        result
    }

    fn store(&self) -> Store {
        if self.keyring {
            Store::with_vault(self.dir.clone(), keyring::Keyring::new(&self.dir))
        } else {
            Store::files(self.dir.clone())
        }
    }
}

/// Adds `line` to the notes about refused sessions, of which the last ones
/// are kept.
fn add_line(logs: &Path, line: &str) {
    const KEPT: usize = 200;
    const NAME: &str = "session.log";
    let old = std::fs::read_to_string(logs.join(NAME)).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().chain([line]).collect();
    lines.drain(..lines.len().saturating_sub(KEPT));
    let _ = std::fs::create_dir_all(logs);
    let _ = store::write_private(logs, NAME, (lines.join("\n") + "\n").as_bytes());
}

/// Environment variable naming a directory to write every raw response
/// body fetched while signing in or refreshing the library to, for fixing
/// the parsers when the site changes. These files hold personal data (the
/// BattleTag, game accounts, purchase history); they are written
/// owner-only. The session check (`/api/`, which includes the caller's IP
/// address) is never dumped.
///
/// Two plain-text notes are written next to them: `sign-in.txt`, what a
/// sign-in saw (the pages the browser was on, without query strings, and
/// what each session check said, with cookie names but never values), and
/// `failures.txt`, the parts of the library that could not be read.
pub const DUMP_ENV: &str = "OPENBNET_ACCOUNT_DUMP";

fn dump_dir() -> Option<PathBuf> {
    std::env::var_os(DUMP_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn unix_seconds() -> u64 {
    u64::try_from(http::unix_now()).unwrap_or(0)
}

/// Deletes a sign-in browser profile when dropped, so it goes on every
/// exit path: it holds the same credentials as the session file.
struct TempProfile(PathBuf);

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = store::remove_tree(&self.0);
    }
}

/// Cookies to seed into a sign-in/checkpoint window: account domains only,
/// unexpired, and without shop-specific cookies. With `persistent_only`,
/// session cookies (`expires: None`) are dropped as a restarted browser does.
fn seed_cookies(
    cookies: Vec<openbnet_weblogin::Cookie>,
    now: i64,
    persistent_only: bool,
) -> Vec<openbnet_weblogin::Cookie> {
    cookies::keep(cookies, now)
        .into_iter()
        .filter(|cookie| !is_shop_cookie(cookie) && (!persistent_only || cookie.expires.is_some()))
        .collect()
}

/// Redacted summary of login cookies (names, domains, paths, TTL and
/// `SameSite` policy only, never values) for `sign-in.log` and
/// `checkpoint.log`.
fn login_cookie_summary(cookies: &[openbnet_weblogin::Cookie], now: i64) -> String {
    let mut names: Vec<String> = cookies
        .iter()
        .filter(|c| cookies::is_login_cookie(c) && !c.expires.is_some_and(|at| at <= now))
        .map(|c| {
            let host = c.domain.trim_start_matches('.');
            let ttl = match c.expires {
                Some(at) => http::duration(at - now),
                None => "session".to_owned(),
            };
            match &c.same_site {
                Some(same_site) => format!("{}@{host}{} ({ttl}, {same_site})", c.name, c.path),
                None => format!("{}@{host}{} ({ttl})", c.name, c.path),
            }
        })
        .collect();
    names.sort();
    names.dedup();
    names.join(", ")
}

/// The id that checkpoints recognise this device by. A login from before
/// openbnet kept one gets it at its first checkpoint, where the login server
/// takes any and remembers it. Not being able to read or keep it is an error:
/// a checkpoint with another id costs the login.
fn checkpoint_device_id(store: &Store) -> Result<String, Error> {
    if let Some(id) = store.device_id()? {
        return Ok(id);
    }
    let id = store::new_uuid();
    store.save_device_id(&id)?;
    Ok(id)
}

/// Opens openbnet's own sign-in window on a checkpoint challenge page and
/// returns the new login token and resulting cookies once the page hands one
/// back.
fn complete_checkpoint(
    page: String,
    seed: Vec<openbnet_weblogin::Cookie>,
    device_id: String,
    cancel: &AtomicBool,
    note: &mut dyn FnMut(String),
) -> Result<(GameToken, Vec<openbnet_weblogin::Cookie>), Error> {
    let now = http::unix_now();
    let summary = login_cookie_summary(&seed, now);
    if summary.is_empty() {
        note(format!("seeded {} cookies (no login cookies)", seed.len()));
    } else {
        note(format!("seeded {} cookies ({summary})", seed.len()));
    }
    let (_, mut window) = open_window_at(Browser::embedded(), page, None, seed, Some(device_id))?;
    let token = game_token::wait(&mut window, &SystemClock, cancel, note);
    let found = if token.is_ok() {
        openbnet_weblogin::Pages::cookies(&mut window).unwrap_or_default()
    } else {
        Vec::new()
    };
    for line in window.diagnostics() {
        note(format!("window: {line}"));
    }
    let _ = window.close();
    token.map(|token| (token, found))
}

/// Opens openbnet's own sign-in window on [`LOGIN_URL`], given where the
/// helper was found. Everything that keeps the window from opening at all is
/// [`Error::NoWindow`], so the caller can offer the browser instead.
fn open_window(
    browser: Result<Browser, openbnet_weblogin::Error>,
) -> Result<(Browser, openbnet_weblogin::Window), Error> {
    open_window_at(browser, LOGIN_URL.to_owned(), None, Vec::new(), None)
}

/// [`open_window`] on another page, optionally seeded with `cookies` and a
/// `device_id`.
fn open_window_at(
    browser: Result<Browser, openbnet_weblogin::Error>,
    url: String,
    title: Option<String>,
    cookies: Vec<openbnet_weblogin::Cookie>,
    device_id: Option<String>,
) -> Result<(Browser, openbnet_weblogin::Window), Error> {
    let browser = browser.map_err(window_error)?;
    let window = browser
        .open(&OpenOptions {
            url,
            // Not used: the window keeps nothing on disk.
            profile_dir: PathBuf::new(),
            headless: false,
            title,
            cookies,
            device_id,
        })
        .map_err(window_error)?;
    Ok((browser, window))
}

/// What a failure to find or start the sign-in window means for the caller.
fn window_error(error: openbnet_weblogin::Error) -> Error {
    use openbnet_weblogin::Error as Web;
    match error {
        // The helper's own explanation (from its standard error), without
        // the wording that is about browsers.
        Web::Connect(reason) => Error::NoWindow(reason),
        error @ (Web::NoWebview | Web::Launch { .. }) => Error::NoWindow(error.to_string()),
        error => signin::browser_error(error),
    }
}

/// Completes a sign-in the browser finished: reads the profile and stores
/// the session in place of an earlier one. The library cached for another
/// account goes first, so that it is never taken for the new one's.
fn finish_sign_in(
    store: &Store,
    http: &dyn Http,
    cookies: Vec<openbnet_weblogin::Cookie>,
    state: ApiState,
    dump: Option<&Path>,
) -> Result<Profile, Error> {
    let mut cookies = cookies;
    let profile = site::profile(http, &mut cookies, state, dump);
    let replaced = store.profile();
    if replaced.is_some_and(|replaced| !replaced.same_account(&profile)) {
        store.remove_account_data()?;
    }
    store.save_session(&Session {
        profile: profile.clone(),
        cookies: cookies::keep(cookies, http::unix_now()),
    })?;
    Ok(profile)
}

/// Runs `work` with the stored session's cookies and saves what the site
/// changed about them, which happens on any exchange, successful or not.
fn with_session<T>(
    store: &Store,
    work: impl FnOnce(&mut Vec<openbnet_weblogin::Cookie>) -> Result<(ApiState, T), Error>,
) -> Result<T, Error> {
    let before = store
        .session()?
        .filter(|session| !session.cookies.is_empty())
        .ok_or(Error::NotSignedIn)?;

    let mut session = before.clone();
    let mut cookies = session.cookies.clone();
    let result = work(&mut cookies);
    if matches!(
        result,
        Err(Error::SessionExpired | Error::TimedOut | Error::BrowserClosed | Error::Cancelled)
    ) {
        // The next try starts from what worked before, not from what a site
        // that refused it or an unfinished checkpoint left of it.
        return result.map(|(_, value)| value);
    }

    let _turn = saving();
    // The shop or a checkpoint may have had cookies renewed meanwhile.
    let renewed = store.session()?.map(|session| session.cookies).unwrap_or_default();
    take_renewed(&mut cookies, &before.cookies, &renewed);
    cookies::add_missing_login_cookies(&mut cookies, &renewed, http::unix_now());
    site::update_cookies(&mut session, cookies, http::unix_now());
    if let Ok((state, _)) = &result
        && session.profile.account_id.is_none()
    {
        session.profile.account_id = state.account_id;
    }
    if session != before {
        store.save_session(&session)?;
    }
    result.map(|(_, value)| value)
}

/// One at a time changes the stored cookies.
fn saving() -> MutexGuard<'static, ()> {
    static SAVING: Mutex<()> = Mutex::new(());
    SAVING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Puts the new values of cookies that differ between `before` and `after`
/// into `cookies`, where those still are as `before`. None come or go.
fn take_renewed(
    cookies: &mut [openbnet_weblogin::Cookie],
    before: &[openbnet_weblogin::Cookie],
    after: &[openbnet_weblogin::Cookie],
) {
    for cookie in cookies.iter_mut().filter(|cookie| before.contains(cookie)) {
        let same = |other: &&openbnet_weblogin::Cookie| {
            other.name == cookie.name
                && other.path == cookie.path
                && other.domain.eq_ignore_ascii_case(&cookie.domain)
        };
        if let Some(new) = after.iter().find(same) {
            cookie.clone_from(new);
        }
    }
}

/// Whether a cookie is the shop's own, not the sign-in service's.
fn is_shop_cookie(cookie: &openbnet_weblogin::Cookie) -> bool {
    let host = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
    host == "shop.battle.net" || host.ends_with(".shop.battle.net")
}

/// Keeps the shop's session with the stored one, in the keyring, so that the
/// next question needs no sign-in at the shop: its cookies become those of
/// `after`.
fn keep_shop_session(
    cookies: &mut Vec<openbnet_weblogin::Cookie>,
    after: &[openbnet_weblogin::Cookie],
) {
    cookies.retain(|cookie| !is_shop_cookie(cookie));
    cookies.extend(after.iter().filter(|cookie| is_shop_cookie(cookie)).cloned());
}

/// [`shop::cards`] with the stored session. Signing in to the shop can renew
/// the long-lived sign-in cookie, and the old one may be worth nothing then.
fn shop_cards(
    store: &Store,
    http: &dyn Http,
    ids: &[String],
    products: &[String],
) -> Result<HashMap<String, ShopCard>, Error> {
    let before = store.session()?.ok_or(Error::NotSignedIn)?.cookies;
    let mut after = before.clone();
    let result = shop::cards(http, &mut after, ids, products);
    if matches!(result, Err(Error::ShopRefused)) {
        return result;
    }
    let _turn = saving();
    // Signed out meanwhile: there is nothing to add to.
    if let Ok(Some(mut session)) = store.session() {
        let stored = session.cookies.clone();
        take_renewed(&mut session.cookies, &before, &after);
        keep_shop_session(&mut session.cookies, &after);
        if session.cookies != stored
            && let Err(error) = store.save_session(&session)
        {
            eprintln!("openbnet: could not save the renewed session: {error}");
        }
    }
    result
}

fn keep_alive(store: &Store, http: &dyn Http, server: &dyn LoginServer) -> Result<(), Error> {
    with_session(store, |cookies| {
        client::ensure_session(store, http, server, cookies).map(|state| (state, ()))
    })
}

fn signed_in_address(
    store: &Store,
    server: &dyn LoginServer,
    page: &str,
) -> Result<Option<String>, Error> {
    let token = client::token(store, server, client::PROGRAM)?;
    Ok(token.map(|token| client::sso_address(&token, page)))
}

fn refresh_profile(store: &Store, http: &dyn Http, server: &dyn LoginServer) -> Result<Profile, Error> {
    let tag = with_session(store, |cookies| {
        let state = client::ensure_session(store, http, server, cookies)?;
        Ok((state, site::battle_tag(http, cookies, None)))
    })?;
    keep_battle_tag(store, tag)
}

/// Saves a BattleTag just read, and returns the profile as saved. Not read is
/// not the same as changed.
fn keep_battle_tag(store: &Store, tag: Option<String>) -> Result<Profile, Error> {
    let mut session = store.session()?.ok_or(Error::NotSignedIn)?;
    if let Some(tag) = tag
        && session.profile.battle_tag.as_ref() != Some(&tag)
    {
        session.profile.battle_tag = Some(tag);
        store.save_session(&session)?;
    }
    Ok(session.profile)
}

fn refresh_library(
    store: &Store,
    http: &dyn Http,
    server: &dyn LoginServer,
    dump: Option<&Path>,
    now: u64,
) -> Result<Library, Error> {
    let (found, tag) = with_session(store, |cookies| {
        let state = client::ensure_session(store, http, server, cookies)?;
        let found = match site::library_entries(http, cookies, dump) {
            // One list that is refused is not yet a session that is.
            Err(Error::SessionExpired) if site::check(http, cookies)?.authenticated => {
                return Err(Error::Http {
                    url: site::API_URL.to_owned(),
                    message: "the list of games was refused".to_owned(),
                });
            }
            found => found?,
        };
        // The BattleTag can have been changed on the account's site.
        Ok((state, (found, site::battle_tag(http, cookies, None))))
    })?;
    keep_battle_tag(store, tag)?;
    let library = Library {
        fetched_at: now,
        entries: found.entries,
        skipped: found.skipped,
        licenses: found.licenses,
    };
    store.save_library(&library)?;
    Ok(library)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::client::tests::FakeServer;
    use crate::site::tests::{FakeHttp, cookie};

    fn license(name: &str, region: &str, game: &str, status: &str) -> License {
        License {
            program: "WoW".to_owned(),
            title: Some("wow".to_owned()),
            name: name.to_owned(),
            region: region.to_owned(),
            game: game.to_owned(),
            status: Some(status.to_owned()),
            key: format!("{region}:{name}"),
        }
    }

    #[test]
    fn license_labels_follow_the_official_client() {
        let expansion = license(
            "EXAMPLE",
            "US",
            "Example Game\u{ae}: Example Game\u{ae}: Night\u{2122}",
            "Good",
        );
        assert_eq!(expansion.edition().as_deref(), Some("Night"));
        assert_eq!(expansion.label(), "EXAMPLE (US)");
        assert_eq!(expansion.label_with_edition(), "EXAMPLE (US) - Night");
        assert!(!expansion.is_trial());

        let trial = license("WoW3", "US", "Example Game\u{ae}", "Trial");
        assert!(trial.is_trial());
        assert_eq!(trial.label_with_edition(), "WoW3 (US) - Starter Edition");

        let plain = license("WoW1", "PTR", "Example Game\u{ae}", "Good");
        assert_eq!(plain.edition(), None);
        assert_eq!(plain.label_with_edition(), "WoW1 (PTR)");
        assert_eq!(plain.catalog_region(), "XX");
        assert_eq!(expansion.catalog_region(), "US");

        // A subtitle is not an edition: only `Game: Game: Edition` is.
        let subtitle = license("", "GLOBAL", "Example II: Reborn\u{2122}", "Good");
        assert_eq!(subtitle.edition(), None);
        assert_eq!(subtitle.label(), "GLOBAL");
    }

    #[test]
    fn a_library_cached_without_licenses_still_loads() {
        let old = r#"{"fetched_at":5,"entries":[]}"#;
        let library: Library = serde_json::from_str(old).unwrap();
        assert!(library.licenses.is_empty());
        assert!(library.skipped.is_empty());

        let mut library = library;
        library.licenses = vec![
            license("WoW1", "US", "Example Game", "Good"),
            License {
                program: "Fen".to_owned(),
                ..license("", "GLOBAL", "Other Game", "Good")
            },
        ];
        let names: Vec<_> = library.licenses_for("WoW").map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["WoW1"]);
        assert_eq!(library.licenses_for("Pro").count(), 0);
    }

    const GAMES: &str = "https://account.battle.net/api/games-and-subs";

    fn account() -> (tempfile::TempDir, Account) {
        let temp = tempfile::tempdir().unwrap();
        let account = Account::in_files(temp.path());
        (temp, account)
    }

    fn signed_in_session() -> Session {
        Session {
            profile: Profile {
                account_id: None,
                battle_tag: Some("Someone#1234".to_owned()),
            },
            cookies: vec![cookie("SESSIONID")],
        }
    }

    #[test]
    fn the_login_server_is_not_used_until_the_user_says_so() {
        let (_temp, account) = account();
        assert!(!account.uses_services());
        assert!(matches!(account.login_connection(), Err(Error::ServicesOff)));
        // While a game runs, a checkpoint page waits, and opens no window.
        account.hold_checkpoints(true);
        let page = "https://example.invalid/login/challenge".to_owned();
        assert!(matches!(account.checkpoint_now(page), Err(Error::LoginServer(_))));
        account.hold_checkpoints(false);
        let cancel = AtomicBool::new(false);
        let game = account.sign_in_to_game("WoW", "World of Warcraft", &cancel);
        assert!(matches!(game, Err(Error::ServicesOff)));
        assert_eq!(account.game_token("WoW").unwrap(), None);
        assert_eq!(account.signed_in_address("https://account.battle.net/").unwrap(), None);
        // Every copy follows, such as the one a connection runs with.
        let copy = account.clone();
        account.use_services(true);
        assert!(copy.uses_services());
        copy.use_services(false);
        assert!(!account.uses_services());
    }

    #[test]
    fn nothing_saved_reads_as_none() {
        let (_temp, account) = account();
        assert_eq!(account.saved_profile(), None);
        assert_eq!(account.cached_library(), None);
    }

    #[test]
    fn refresh_without_session_is_not_signed_in() {
        let (_temp, account) = account();
        let http = FakeHttp::default();
        assert!(matches!(
            refresh_library(&account.store(), &http, &FakeServer::default(), None, 1),
            Err(Error::NotSignedIn)
        ));
        assert!(http.urls().is_empty());
    }

    #[test]
    fn refresh_caches_library_and_saves_rotated_cookies() {
        let (_temp, account) = account();
        account.store().save_session(&signed_in_session()).unwrap();
        let http = FakeHttp {
            set_cookie: Some(cookie("ROTATED")),
            ..FakeHttp::default()
        };
        http.signed_in();
        http.reply(
            GAMES,
            200,
            "application/json",
            r#"{"gameAccounts":[{"titleId":21298,"localizedGameName":"StarCraft II"}]}"#,
        );
        let library = refresh_library(&account.store(), &http, &FakeServer::default(), None, 99).unwrap();
        assert_eq!(library.fetched_at, 99);
        assert!(library.owns("starcraft2"));
        assert!(!library.owns("wow"));
        assert_eq!(account.cached_library(), Some(library));

        let saved = account.store().session().unwrap().unwrap();
        let names: Vec<_> = saved.cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["SESSIONID", "ROTATED"]);
        assert_eq!(saved.profile.account_id, Some(77));
        assert_eq!(account.saved_profile(), Some(saved.profile));
    }

    #[test]
    fn expired_refresh_keeps_session_and_cache() {
        let (_temp, account) = account();
        account.store().save_session(&signed_in_session()).unwrap();
        let http = FakeHttp::default();
        http.signed_out();
        http.reply(LOGIN_URL, 200, "text/html", "<html></html>");
        assert!(matches!(
            refresh_library(&account.store(), &http, &FakeServer::default(), None, 1),
            Err(Error::SessionExpired)
        ));
        assert!(account.saved_profile().is_some());
        assert!(account.cached_library().is_none());
    }

    #[test]
    fn a_changed_battle_tag_is_read_again_and_kept() {
        let (_temp, account) = account();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        let http = FakeHttp::default();
        http.signed_in();
        let overview = "https://account.battle.net/api/overview";
        http.reply(overview, 200, "application/json", r#"{"battleTag":"Renamed#5678"}"#);
        let profile = refresh_profile(&store, &http, &FakeServer::default()).unwrap();
        assert_eq!(profile.battle_tag.as_deref(), Some("Renamed#5678"));
        assert_eq!(account.saved_profile(), Some(profile));

        // Unreadable: the one there was stays.
        http.reply(overview, 500, "text/plain", "");
        let profile = refresh_profile(&store, &http, &FakeServer::default()).unwrap();
        assert_eq!(profile.battle_tag.as_deref(), Some("Renamed#5678"));
    }

    #[test]
    fn keeping_alive_saves_rotated_cookies_and_fetches_nothing_else() {
        let (_temp, account) = account();
        let store = account.store();
        let http = FakeHttp {
            set_cookie: Some(cookie("ROTATED")),
            ..FakeHttp::default()
        };
        assert!(matches!(keep_alive(&store, &http, &FakeServer::default()), Err(Error::NotSignedIn)));
        assert!(http.urls().is_empty());

        store.save_session(&signed_in_session()).unwrap();
        http.signed_in();
        keep_alive(&store, &http, &FakeServer::default()).unwrap();
        let saved = store.session().unwrap().unwrap();
        let names: Vec<_> = saved.cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["SESSIONID", "ROTATED"]);
        assert_eq!(http.urls(), [site::API_URL]);
        assert!(account.cached_library().is_none());
    }

    #[test]
    fn keeping_alive_tells_a_lapsed_session_from_a_failed_request() {
        let (_temp, account) = account();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        let http = FakeHttp::default();
        http.signed_out();
        http.reply(LOGIN_URL, 200, "text/html", "<html></html>");
        assert!(matches!(keep_alive(&store, &http, &FakeServer::default()), Err(Error::SessionExpired)));

        // No network.
        let offline = FakeHttp::default();
        offline.fail(site::API_URL);
        assert!(matches!(keep_alive(&store, &offline, &FakeServer::default()), Err(Error::Http { .. })));
        assert!(account.saved_profile().is_some());
    }

    #[test]
    fn a_refused_session_stays_as_it_was_and_is_noted() {
        let (temp, account) = account();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        let http = FakeHttp { set_cookie: Some(cookie("VISITOR")), ..FakeHttp::default() };
        http.signed_out();
        http.reply(LOGIN_URL, 200, "text/html", "<html></html>");
        let noted = http::Noted::new(&http);
        let refused = keep_alive(&store, &noted, &FakeServer::default());
        assert!(matches!(refused, Err(Error::SessionExpired)));
        assert_eq!(store.session().unwrap(), Some(signed_in_session()));
        let notes = noted.notes();
        assert!(notes.contains("/account-settings: HTTP 200, cookies 2 (0 lasting)"), "{notes}");
        assert!(!notes.contains("secret") && !notes.contains("VISITOR"), "{notes}");

        let empty = account.noting("renewal", |_| Err::<(), _>(Error::NotSignedIn));
        assert!(empty.is_err());
        let log = std::fs::read_to_string(temp.path().join("logs/session.log")).unwrap();
        assert!(log.lines().count() == 1 && log.contains(" renewal: "), "{log}");
    }

    #[test]
    fn one_refused_list_does_not_end_the_session() {
        let (_temp, account) = account();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        let http = FakeHttp::default();
        http.signed_in();
        http.reply(GAMES, 403, "text/html", "<html></html>");
        let result = refresh_library(&store, &http, &FakeServer::default(), None, 1);
        assert!(matches!(result, Err(Error::Http { .. })));
    }

    #[test]
    fn cookies_renewed_by_two_at_once_are_all_kept() {
        let with = |name: &str, value: &str| openbnet_weblogin::Cookie {
            value: value.to_owned(),
            ..cookie(name)
        };
        let before = [with("a", "1"), with("b", "1"), with("c", "1")];
        // `c` is gone here, and the shop has one of its own.
        let after = [with("a", "2"), with("b", "2"), with("shop", "1")];
        let mut ours = vec![with("a", "1"), with("b", "3"), with("c", "1"), with("d", "1")];
        take_renewed(&mut ours, &before, &after);
        assert_eq!(ours, [with("a", "2"), with("b", "3"), with("c", "1"), with("d", "1")]);
    }

    #[test]
    fn the_shops_session_is_kept_with_the_others() {
        let on = |domain: &str, value: &str| openbnet_weblogin::Cookie {
            domain: domain.to_owned(),
            value: value.to_owned(),
            ..cookie(domain)
        };
        let mut ours = vec![on(".battle.net", "1"), on("us.shop.battle.net", "old")];
        let after = [on(".battle.net", "2"), on("us.shop.battle.net", "new"), on("x.com", "1")];
        keep_shop_session(&mut ours, &after);
        // Only the shop's come and go here.
        assert_eq!(ours, [on(".battle.net", "1"), on("us.shop.battle.net", "new")]);
    }

    #[test]
    fn a_login_cookie_the_shops_sign_in_renews_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().to_owned());
        let extra = |value: &str| openbnet_weblogin::Cookie {
            path: "/login".to_owned(),
            value: value.to_owned(),
            ..cookie("bnet.extra")
        };
        let mut session = signed_in_session();
        session.cookies.push(extra("old"));
        store.save_session(&session).unwrap();
        let http = FakeHttp { set_cookie: Some(extra("new")), ..FakeHttp::default() };
        http.reply(
            "https://us.shop.battle.net/api/user-next",
            200,
            "application/json",
            r#"{"id":"77"}"#,
        );
        shop_cards(&store, &http, &[], &[]).unwrap();
        assert_eq!(store.session().unwrap().unwrap().cookies, [cookie("SESSIONID"), extra("new")]);
    }

    #[test]
    fn finish_sign_in_stores_filtered_session() {
        let (_temp, account) = account();
        let http = FakeHttp::default();
        http.reply(
            "https://account.battle.net/api/overview",
            200,
            "application/json",
            r#"{"battleTag":"Someone#1234"}"#,
        );
        let foreign = openbnet_weblogin::Cookie {
            domain: "example.com".to_owned(),
            ..cookie("foreign")
        };
        let state = ApiState {
            authenticated: true,
            account_id: Some(9),
        };
        let profile = finish_sign_in(
            &account.store(),
            &http,
            vec![cookie("SESSIONID"), foreign],
            state,
            None,
        )
        .unwrap();
        assert_eq!(
            profile,
            Profile {
                account_id: Some(9),
                battle_tag: Some("Someone#1234".to_owned()),
            }
        );
        assert_eq!(account.saved_profile(), Some(profile));
        let saved = account.store().session().unwrap().unwrap();
        assert_eq!(saved.cookies, [cookie("SESSIONID")]);
    }

    #[test]
    fn the_library_goes_when_another_account_signs_in() {
        let (_temp, account) = account();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        let library = Library {
            fetched_at: 1,
            entries: Vec::new(),
            skipped: Vec::new(),
            licenses: Vec::new(),
        };
        store.save_library(&library).unwrap();
        let sign_in = |id, battle_tag: &str| {
            let http = FakeHttp::default();
            let overview = format!(r#"{{"battleTag":"{battle_tag}"}}"#);
            http.reply(
                "https://account.battle.net/api/overview",
                200,
                "application/json",
                &overview,
            );
            let state = ApiState {
                authenticated: true,
                account_id: Some(id),
            };
            finish_sign_in(&store, &http, vec![cookie("SESSIONID")], state, None).unwrap()
        };
        // Known by its BattleTag, then by its id under another BattleTag.
        sign_in(9, "Someone#1234");
        sign_in(9, "Renamed#1");
        assert_eq!(account.cached_library(), Some(library));

        let other = sign_in(10, "Renamed#1");
        assert_eq!(account.cached_library(), None);
        assert_eq!(account.saved_profile(), Some(other));
    }

    #[test]
    fn sign_out_is_idempotent_and_removes_browser_profiles() {
        let (_temp, account) = account();
        account.sign_out().unwrap();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        store
            .save_library(&Library {
                fetched_at: 1,
                entries: Vec::new(),
                skipped: Vec::new(),
                licenses: Vec::new(),
            })
            .unwrap();
        let stale = store.new_browser_profile().unwrap();
        fs::write(stale.join("Cookies"), b"x").unwrap();

        account.sign_out().unwrap();
        assert_eq!(account.saved_profile(), None);
        assert_eq!(account.cached_library(), None);
        assert!(!stale.exists());
        account.sign_out().unwrap();
    }

    #[test]
    fn temp_profile_is_removed_on_drop() {
        let (_temp, account) = account();
        let dir = account.store().new_browser_profile().unwrap();
        drop(TempProfile(dir.clone()));
        assert!(!dir.exists());
    }

    #[test]
    fn window_failures_before_it_opens_are_no_window() {
        use openbnet_weblogin::Error as Web;
        let reason = |error| match window_error(error) {
            Error::NoWindow(reason) => reason,
            other => panic!("{other:?}"),
        };
        assert!(reason(Web::NoWebview).contains("not installed"));
        let launch = Web::Launch {
            program: PathBuf::from("/opt/openbnet-webview"),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        };
        assert!(reason(launch).contains("/opt/openbnet-webview"));
        assert_eq!(reason(Web::Connect("cannot open display".to_owned())), "cannot open display");

        // Once open, the window fails like a browser does.
        assert!(matches!(window_error(Web::Closed), Error::BrowserClosed));
        assert!(matches!(
            window_error(Web::Protocol("x".to_owned())),
            Error::Browser(Web::Protocol(_))
        ));
    }

    #[test]
    fn a_window_that_cannot_open_is_no_window() {
        use std::os::unix::fs::PermissionsExt;

        assert!(matches!(
            open_window(Err(openbnet_weblogin::Error::NoWebview)),
            Err(Error::NoWindow(_))
        ));

        let dir = tempfile::tempdir().unwrap();
        let helper = |body: &str| {
            let draft = dir.path().join("draft");
            let path = dir.path().join("openbnet-webview");
            fs::write(&draft, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&draft, fs::Permissions::from_mode(0o755)).unwrap();
            // Copied into place by `cp`, so no handle of this process that
            // is open for writing it can leak into a child another test
            // thread forks, which would make exec fail ("text file busy").
            let copied = std::process::Command::new("cp").arg(&draft).arg(&path).status();
            assert!(copied.unwrap().success());
            Ok(Browser {
                name: "fake".to_owned(),
                family: openbnet_weblogin::Family::Embedded,
                program: path,
            })
        };
        match open_window(helper("echo 'Failed to open display' >&2; exit 1")) {
            Err(Error::NoWindow(reason)) => assert_eq!(reason, "Failed to open display"),
            other => panic!("{:?}", other.map(|_| "a window")),
        }
        let missing = Browser {
            name: "fake".to_owned(),
            family: openbnet_weblogin::Family::Embedded,
            program: dir.path().join("missing"),
        };
        assert!(matches!(open_window(Ok(missing)), Err(Error::NoWindow(_))));
    }

    #[test]
    fn owns_matches_title_ids_only() {
        let library = Library {
            fetched_at: 0,
            entries: vec![Owned {
                title: None,
                name: "wow".to_owned(),
                evidence: Evidence::ClassicGame,
                status: None,
                region: None,
            }],
            skipped: Vec::new(),
            licenses: Vec::new(),
        };
        assert!(!library.owns("wow"));
    }

    #[test]
    fn no_output_contains_a_cookie_value() {
        let session = signed_in_session();
        let secret = &session.cookies[0].value;
        let account = Account::in_files(Path::new("/data"));
        let errors = [
            Error::NotSignedIn,
            Error::SessionExpired,
            Error::Http {
                url: LOGIN_URL.to_owned(),
                message: "x".to_owned(),
            },
        ];
        let mut shown = format!("{session:?} {session:#?} {account:?}");
        for error in &errors {
            shown.push_str(&format!("{error} {error:?}"));
        }
        assert!(!shown.contains(secret.as_str()), "{shown}");
    }

    #[test]
    fn a_sign_in_that_is_not_kept_ends_with_the_program() {
        let (_temp, account) = account();
        let store = account.store();
        store.save_session(&signed_in_session()).unwrap();
        store.set_brief(true).unwrap();
        assert!(matches!(account.resume(), Err(Error::NotSignedIn)));
        assert!(account.web_cookies().is_empty());
        assert!(account.saved_profile().is_some(), "for the name on the login window");
        store.set_brief(false).unwrap();
        assert!(!store.is_brief());
    }

    #[test]
    fn checkpoints_keep_to_one_device_id() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().to_owned());
        // A login from before there was one.
        let first = checkpoint_device_id(&store).unwrap();
        assert_eq!(checkpoint_device_id(&store).unwrap(), first);
        // The next sign-in brings its own.
        let next = store::new_uuid();
        store.save_device_id(&next).unwrap();
        assert_eq!(checkpoint_device_id(&store).unwrap(), next);
    }

    #[test]
    fn with_session_keeps_stored_cookies_on_timed_out_and_merges_checkpoint_cookies() {
        let (_temp, account) = account();
        let store = account.store();
        let before = signed_in_session();
        store.save_session(&before).unwrap();

        let timed_out: Result<(), Error> = with_session(&store, |cookies| {
            cookies.clear();
            Err(Error::TimedOut)
        });
        assert!(matches!(timed_out, Err(Error::TimedOut)));
        assert_eq!(store.session().unwrap(), Some(before.clone()));

        let pam = openbnet_weblogin::Cookie {
            name: "bnet.pam".to_owned(),
            value: "secret-pam-value".to_owned(),
            domain: ".battle.net".to_owned(),
            path: "/login".to_owned(),
            secure: true,
            http_only: true,
            expires: None,
            same_site: None,
        };
        let state = ApiState { authenticated: true, account_id: Some(77) };
        with_session(&store, |cookies| {
            // Simulate checkpoint_now saving bnet.pam while work ran.
            let mut updated = before.clone();
            updated.cookies.push(pam.clone());
            store.save_session(&updated).unwrap();
            cookies.push(cookie("ROTATED"));
            Ok((state, ()))
        })
        .unwrap();

        let saved = store.session().unwrap().unwrap();
        let names: Vec<_> = saved.cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["SESSIONID", "ROTATED", "bnet.pam"]);

        let summary = login_cookie_summary(&saved.cookies, 0);
        assert_eq!(summary, "bnet.pam@battle.net/login (session)");
        assert!(!summary.contains("secret-pam-value"));

        let web_id = openbnet_weblogin::Cookie {
            name: "web.id".to_owned(),
            value: "secret-web-id".to_owned(),
            domain: ".battle.net".to_owned(),
            path: "/".to_owned(),
            secure: true,
            http_only: true,
            expires: Some(20 * 86_400),
            same_site: Some("none".to_owned()),
        };
        let seeded = seed_cookies(vec![pam, web_id], 0, true);
        assert_eq!(seeded.len(), 1);
        assert_eq!(seeded[0].name, "web.id");
        let summary = login_cookie_summary(&seeded, 0);
        assert_eq!(summary, "web.id@battle.net/ (20d, none)");
        assert!(!summary.contains("secret-web-id"));
    }
}
