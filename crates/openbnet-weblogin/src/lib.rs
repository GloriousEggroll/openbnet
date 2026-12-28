// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs a web browser with a throw-away profile and reads back where its
//! pages are and which cookies it holds.
//!
//! This is the mechanism behind signing in: the user types their password
//! into the provider's own page in a real browser, and the launcher only
//! ever sees the session cookies that result. Nothing in this crate knows
//! about any particular website.

mod bidi;
mod cdp;
mod detect;
pub mod embedded;
mod process;
mod requests;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::process::BrowserProcess;
pub use crate::requests::{Answer, Requests, SharedRequests};

/// Names the browser to use, overriding detection.
const BROWSER_VARIABLE: &str = "OPENBNET_BROWSER";

/// How long a browser may take from start until it answers commands.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

/// How long one command may take.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// How long [`Window::close`] gives the browser to quit before killing it.
const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// How often start-up checks for Firefox's server file.
const STARTUP_POLL: Duration = Duration::from_millis(100);

/// A cookie as the browser holds it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Host the cookie belongs to; a leading `.` means sub-domains too.
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// Seconds since the Unix epoch; `None` for a session cookie.
    pub expires: Option<i64>,
    /// `SameSite` policy (`none`, `lax`, `strict`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

/// Cookie values are credentials, so they never appear in debug output.
impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookie")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .field("expires", &self.expires)
            .field("same_site", &self.same_site)
            .finish()
    }
}

/// Which protocol a browser speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Chrome DevTools Protocol.
    Chromium,
    /// WebDriver BiDi.
    Firefox,
    /// openbnet's own sign-in window; see [`embedded`].
    Embedded,
}

/// An installed browser this crate can drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    /// Name for messages, e.g. `Firefox`.
    pub name: String,
    pub family: Family,
    pub program: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenOptions {
    /// Page to open.
    pub url: String,
    /// Directory for the browser profile. Created if missing; the caller
    /// owns it and decides when to delete it.
    pub profile_dir: PathBuf,
    /// No visible window. For tests.
    pub headless: bool,
    /// What the window is for, shown in its title. Only openbnet's own
    /// sign-in window has one to set.
    pub title: Option<String>,
    /// Cookies to place in the view before loading `url`. Only openbnet's own
    /// sign-in window uses these; it still keeps nothing on disk.
    pub cookies: Vec<Cookie>,
    /// Optional device identifier seeded into `localStorage["BDP.global"]` on
    /// Battle.net account pages in the embedded sign-in window. Passed over
    /// the private stdin pipe, never CLI args, and never written to disk.
    pub device_id: Option<String>,
}

/// What a sign-in flow needs to observe. A trait so that flow can be tested
/// without a browser.
pub trait Pages {
    /// URLs of the open pages. [`Error::Closed`] once the browser is gone.
    fn urls(&mut self) -> Result<Vec<String>, Error>;

    /// Every cookie in the profile.
    fn cookies(&mut self) -> Result<Vec<Cookie>, Error>;

    /// Whether the user wants to stay signed in, as of the last
    /// [`Pages::cookies`]. Only openbnet's own window knows.
    fn remember(&self) -> bool {
        true
    }
}

/// A running browser with its own profile. Dropping it ends the browser.
pub struct Window {
    // Declared first so it is dropped first: the browser is killed before
    // the connection to it goes away.
    process: BrowserProcess,
    connection: Connection,
    /// [`COMMAND_TIMEOUT`]; a field so tests can shorten it.
    command_timeout: Duration,
    remember: bool,
}

enum Connection {
    Cdp(cdp::Connection),
    Bidi(bidi::Connection),
    Embedded(embedded::Connection),
}

/// A message from the browser, in either protocol.
#[derive(Debug)]
pub(crate) enum Incoming {
    /// The answer to command `id`: its result, or the browser's error text.
    Reply {
        id: u64,
        outcome: Result<serde_json::Value, String>,
    },
    Event,
}

/// Why a command got no result.
pub(crate) enum CallError {
    /// The connection is closed.
    Gone,
    TimedOut,
    Failed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "no supported web browser was found; set OPENBNET_BROWSER to the path of a \
         Firefox- or Chromium-based browser"
    )]
    NoBrowser,

    #[error("{0} is not a supported browser (a Firefox- or Chromium-based one is needed)")]
    Unsupported(PathBuf),

    #[error("the built-in sign-in window (the openbnet-webview program) is not installed")]
    NoWebview,

    #[error("could not start {program}: {source}")]
    Launch { program: PathBuf, source: io::Error },

    #[error("the browser did not become controllable: {0}")]
    Connect(String),

    #[error("the browser window was closed")]
    Closed,

    #[error("unexpected reply from the browser: {0}")]
    Protocol(String),

    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Browser {
    /// openbnet's own sign-in window: the `openbnet-webview` helper, found
    /// as [`embedded`] describes. [`Error::NoWebview`] when it is not
    /// installed.
    ///
    /// [`OpenOptions::profile_dir`] is not used with it (the view keeps
    /// nothing on disk), and [`OpenOptions::headless`] keeps its window
    /// hidden.
    pub fn embedded() -> Result<Browser, Error> {
        let program = embedded::find(
            std::env::var_os(embedded::WEBVIEW_VARIABLE).as_deref(),
            std::env::current_exe().ok().as_deref(),
            std::env::var_os("PATH").as_deref(),
        )?;
        Ok(Browser {
            name: "openbnet sign-in window".to_owned(),
            family: Family::Embedded,
            program,
        })
    }

    /// The browser to use: the one `OPENBNET_BROWSER` names, else the
    /// desktop's default browser, else the first well-known one on `PATH`.
    ///
    /// An `OPENBNET_BROWSER` that names no usable browser is an error rather
    /// than a reason to fall back, so a typo does not silently pick another
    /// browser. An empty value counts as unset.
    pub fn detect() -> Result<Browser, Error> {
        let path = std::env::var_os("PATH");
        if let Some(value) = std::env::var_os(BROWSER_VARIABLE).filter(|value| !value.is_empty()) {
            return Browser::from_variable(&value, path.as_deref());
        }
        if let Some(browser) = detect::default_browser(path.as_deref()) {
            return Ok(browser);
        }
        detect::well_known(path.as_deref()).ok_or(Error::NoBrowser)
    }

    /// The browser an `OPENBNET_BROWSER` value names: a path, or a program
    /// name looked up on `path`.
    fn from_variable(value: &OsStr, path: Option<&OsStr>) -> Result<Browser, Error> {
        let program = match value.to_str() {
            Some(text) if !text.contains('/') => detect::find_in_path(text, path).ok_or_else(|| Error::Launch {
                program: PathBuf::from(value),
                source: io::Error::new(io::ErrorKind::NotFound, "not found in PATH"),
            })?,
            _ => PathBuf::from(value),
        };
        Browser::from_program(&program)
    }

    /// Classifies the browser at `program`: by its file name when that is a
    /// well-known browser, else by what `program --version` prints.
    pub fn from_program(program: &Path) -> Result<Browser, Error> {
        if !detect::is_executable_file(program) {
            return Err(Error::Launch {
                program: program.to_path_buf(),
                source: io::Error::new(io::ErrorKind::NotFound, "no executable file there"),
            });
        }
        let browser = |name: String, family| Browser {
            name,
            family,
            program: program.to_path_buf(),
        };
        let file_name = program.file_name().and_then(OsStr::to_str).unwrap_or_default();
        if let Some((name, family)) = detect::classify_name(file_name) {
            return Ok(browser(name.to_owned(), family));
        }
        detect::version_output(program)
            .and_then(|output| detect::classify_version(&output))
            .map(|(name, family)| browser(name, family))
            .ok_or_else(|| Error::Unsupported(program.to_path_buf()))
    }

    /// Starts the browser on `options.url` and connects to it.
    ///
    /// The profile is the browser's own, separate from the user's normal
    /// one, and the browser is started as a new instance so that one that is
    /// already running is not handed the page instead.
    pub fn open(&self, options: &OpenOptions) -> Result<Window, Error> {
        // Otherwise the browser would read the URL as a command-line flag.
        if options.url.starts_with('-') {
            return Err(Error::Launch {
                program: self.program.clone(),
                source: io::Error::new(io::ErrorKind::InvalidInput, "the URL must not start with '-'"),
            });
        }
        // The sign-in window keeps nothing on disk, so it gets no profile.
        if self.family == Family::Embedded {
            return self.open_embedded(options, STARTUP_TIMEOUT);
        }
        // The profile will hold session cookies: private to the user.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&options.profile_dir)?;
        match self.family {
            Family::Chromium => self.open_chromium(options),
            Family::Firefox => self.open_firefox(options),
            Family::Embedded => unreachable!("handled above"),
        }
    }

    /// Starts the sign-in window and waits up to `startup` for it to say it
    /// is ready. A parameter so tests need not wait the full time.
    fn open_embedded(&self, options: &OpenOptions, startup: Duration) -> Result<Window, Error> {
        let mut command = Command::new(&self.program);
        command.args(embedded::arguments(options));
        // Dropped (and so killed) on every error below.
        let (process, pipes) = BrowserProcess::spawn_piped(command, &self.program)?;
        let mut connection = embedded::Connection::start(pipes, &process, startup)?;
        if !options.cookies.is_empty() || options.device_id.is_some() {
            let mut params = json!({ "cookies": &options.cookies });
            if let Some(device_id) = &options.device_id {
                params["device_id"] = json!(device_id);
            }
            connection
                .call(
                    "fill",
                    params,
                    COMMAND_TIMEOUT,
                    &|| process.has_exited(),
                )
                .map_err(|error| startup_error(error, "the sign-in window"))?;
        }
        Ok(Window {
            process,
            connection: Connection::Embedded(connection),
            command_timeout: COMMAND_TIMEOUT,
            remember: true,
        })
    }

    fn open_chromium(&self, options: &OpenOptions) -> Result<Window, Error> {
        let (browser_reads, commands) = io::pipe()?;
        let (events, browser_writes) = io::pipe()?;
        let mut command = Command::new(&self.program);
        command.args(cdp::arguments(options));
        cdp::attach_pipe(&mut command, &browser_reads, &browser_writes);
        let process = BrowserProcess::spawn(command, &self.program)?;
        // Only the browser may hold these ends, or its exit would never
        // show up as end-of-file.
        drop((browser_reads, browser_writes));

        let mut connection = cdp::Connection::new(commands, events);
        connection
            .call("Browser.getVersion", json!({}), STARTUP_TIMEOUT)
            .map_err(|error| startup_error(error, "the debugging pipe"))?;
        Ok(Window {
            process,
            connection: Connection::Cdp(connection),
            command_timeout: COMMAND_TIMEOUT,
            remember: true,
        })
    }

    fn open_firefox(&self, options: &OpenOptions) -> Result<Window, Error> {
        fs::write(options.profile_dir.join("user.js"), bidi::USER_JS)?;
        // A file left by an earlier run would point at a dead port.
        let server_file = bidi::server_file(options);
        match fs::remove_file(&server_file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }

        let mut command = Command::new(&self.program);
        command.args(bidi::arguments(options));
        let process = BrowserProcess::spawn(command, &self.program)?;

        let deadline = Instant::now() + STARTUP_TIMEOUT;
        let address = loop {
            // Firefox writes the file in one go once the server listens,
            // but a read can still catch it half-written; retry until then.
            if let Ok(contents) = fs::read_to_string(&server_file)
                && let Ok(address) = bidi::server_address(&contents)
            {
                break address;
            }
            if process.has_exited() {
                return Err(Error::Connect("the browser exited during start-up".to_owned()));
            }
            if Instant::now() >= deadline {
                return Err(Error::Connect(format!(
                    "the browser did not report its WebDriver BiDi port within {} s",
                    STARTUP_TIMEOUT.as_secs()
                )));
            }
            thread::sleep(STARTUP_POLL);
        };

        let left = deadline.saturating_duration_since(Instant::now()).max(COMMAND_TIMEOUT);
        let mut connection = bidi::Connection::connect(address, left).map_err(Error::Connect)?;
        connection
            .call("session.new", json!({ "capabilities": {} }), left)
            .map_err(|error| startup_error(error, "the WebDriver BiDi connection"))?;
        Ok(Window {
            process,
            connection: Connection::Bidi(connection),
            command_timeout: COMMAND_TIMEOUT,
            remember: true,
        })
    }
}

fn startup_error(error: CallError, channel: &str) -> Error {
    Error::Connect(match error {
        CallError::Gone => format!("the browser closed {channel} during start-up"),
        CallError::TimedOut => format!("no answer within {} s", STARTUP_TIMEOUT.as_secs()),
        CallError::Failed(message) => message,
    })
}

impl Pages for Window {
    fn remember(&self) -> bool {
        self.remember
    }

    fn urls(&mut self) -> Result<Vec<String>, Error> {
        match self.connection {
            Connection::Cdp(_) => {
                let result = self.call("Target.getTargets", json!({}))?;
                cdp::page_urls(result).map_err(Error::Protocol)
            }
            Connection::Bidi(_) => {
                let result = self.call("browsingContext.getTree", json!({ "maxDepth": 0 }))?;
                bidi::context_urls(result).map_err(Error::Protocol)
            }
            Connection::Embedded(_) => {
                let reply = self.call("urls", json!({}))?;
                embedded::urls(reply).map_err(Error::Protocol)
            }
        }
    }

    fn cookies(&mut self) -> Result<Vec<Cookie>, Error> {
        match self.connection {
            Connection::Cdp(_) => {
                let result = self.call("Storage.getCookies", json!({}))?;
                cdp::cookies(result).map_err(Error::Protocol)
            }
            Connection::Bidi(_) => {
                let result = self.call("storage.getCookies", json!({}))?;
                bidi::cookies(result).map_err(Error::Protocol)
            }
            Connection::Embedded(_) => {
                let reply = self.call("cookies", json!({}))?;
                self.remember = embedded::remember(&reply);
                embedded::cookies(reply).map_err(Error::Protocol)
            }
        }
    }
}

impl Window {
    /// What openbnet's own sign-in window has reported about itself so far:
    /// pages it refused to load or could not load. Never cookie values or
    /// query strings. Empty for a driven browser.
    pub fn diagnostics(&self) -> Vec<String> {
        match &self.connection {
            Connection::Embedded(connection) => connection.diagnostics(),
            Connection::Cdp(_) | Connection::Bidi(_) => Vec::new(),
        }
    }

    /// Closes the browser and waits for it to exit. The profile directory
    /// is left in place.
    pub fn close(mut self) -> Result<(), Error> {
        if !self.process.has_exited() {
            // Asked first, so the browser writes its cookie store out and
            // the profile can be reused. Whatever the answer, it is killed
            // below if it is still there.
            let method = match self.connection {
                Connection::Cdp(_) => "Browser.close",
                Connection::Bidi(_) => "browser.close",
                Connection::Embedded(_) => "close",
            };
            let _ = self.send(method, json!({}), CLOSE_GRACE);
            self.process.wait_for_exit(CLOSE_GRACE);
        }
        self.process.kill_and_reap()?;
        Ok(())
    }

    /// Runs one command, telling a browser that has gone away apart from
    /// one that misbehaves.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Error> {
        if self.process.has_exited() {
            return Err(Error::Closed);
        }
        let timeout = self.command_timeout;
        self.send(method, params, timeout).map_err(|error| match error {
            CallError::Gone => Error::Closed,
            // A browser that is shutting down may fail or drop a command.
            _ if self.process.has_exited() => Error::Closed,
            CallError::TimedOut => Error::Protocol(format!(
                "no answer to {method} within {} s",
                timeout.as_secs()
            )),
            CallError::Failed(message) => Error::Protocol(format!("{method}: {message}")),
        })
    }

    fn send(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, CallError> {
        match &mut self.connection {
            Connection::Cdp(connection) => connection.call(method, params, timeout),
            Connection::Bidi(connection) => connection.call(method, params, timeout),
            Connection::Embedded(connection) => {
                let process = &self.process;
                connection.call(method, params, timeout, &|| process.has_exited())
            }
        }
    }
}
