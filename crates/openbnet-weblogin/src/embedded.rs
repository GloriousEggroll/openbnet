// SPDX-License-Identifier: GPL-3.0-or-later
//! openbnet's own sign-in window: the `openbnet-webview` helper program.
//!
//! The helper shows one page in an embedded web view, in a window of its
//! own, and answers the same two questions a driven browser does: where the
//! page is and which cookies the view holds. It is a separate program so
//! that the web engine is not linked into the launcher and cannot take it
//! down.
//!
//! # Protocol
//!
//! The helper is started as
//!
//! ```text
//! openbnet-webview --url URL [--title TITLE] [--hidden] [--wait]
//! ```
//!
//! and talks over its standard input and output, which are pipes only the
//! two processes hold. Every message is one JSON object on one line.
//! Standard output carries nothing but protocol messages; diagnostics go to
//! standard error and never include cookie values or query strings.
//!
//! Start-up: once its window exists and the page has started loading, the
//! helper writes `{"ready":true,"engine":"WebKitGTK 2.54.3"}` (`engine` is
//! free text for messages). A helper that cannot start writes a reason to
//! standard error and exits with a non-zero status without `ready`.
//!
//! Commands, from the launcher, each with an `id` the reply repeats:
//!
//! | command                      | reply                                  |
//! |------------------------------|----------------------------------------|
//! | `{"id":1,"cmd":"urls"}`      | `{"id":1,"urls":["https://…"]}`        |
//! | `{"id":2,"cmd":"cookies"}`   | `{"id":2,"cookies":[COOKIE, …],"remember":true}` |
//! | `{"id":3,"cmd":"close"}`     | `{"id":3,"closed":true}`, then it exits |
//!
//! `COOKIE` is the JSON form of [`crate::Cookie`]: `name`, `value`,
//! `domain`, `path`, `secure`, `http_only` and `expires` (seconds since the
//! Unix epoch, or `null` for a session cookie). `cookies` returns every
//! cookie the view holds, including `HttpOnly` ones; `remember` is `false`
//! when the user has unticked "Keep me logged in" on the page. A command that fails
//! is answered with `{"id":N,"error":"text"}`; the text never contains a
//! cookie value. Lines without an `id` are ignored by the launcher.
//!
//! Endings: when the user closes the window, the helper exits with status
//! 0 and its output reaches end-of-file, which the launcher reports as
//! [`crate::Error::Closed`]. When the helper's input reaches end-of-file
//! (the launcher is gone) it exits too, so a sign-in window never outlives
//! the launcher.
//!
//! `--hidden` keeps the window from being shown; it is for tests.
//! `--wait` holds back showing the window and loading `URL` until one
//! `{"id":1,"cmd":"fill","cookies":[COOKIE, …]}` command arrives; it answers
//! `{"id":1,"filled":true}`, shows the window (unless `--hidden`), and loads
//! `URL`. A second `fill` in window mode is refused.
//!
//! # Requests without a window
//!
//! Started as `openbnet-webview --requests`, the helper shows nothing and
//! takes, besides `cookies` and `close`:
//!
//! | command | reply |
//! |---------|-------|
//! | `{"id":1,"cmd":"fill","cookies":[COOKIE, …]}` | `{"id":1,"filled":true}`: the view has these and no others |
//! | `{"id":2,"cmd":"visit","url":U,"limit":N}` | `{"id":2,"answer":ANSWER}`: it went to the page |
//! | `{"id":3,"cmd":"fetch","url":U,"json":J,"limit":N}` | `{"id":3,"answer":ANSWER}`: a page of the site asked for it |
//!
//! With `"raw":true`, `body` is in Base64, and `fetch` sends nothing. Such a
//! `fetch` may be asked for before the one before has its answer.
//! `json` is what to send, or `null` to send nothing. `ANSWER` has `status`,
//! `content_type` and `body`, which `limit` bounds.
//!
//! The view keeps nothing on disk: cookies and site data live in memory
//! and are gone when the helper exits.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::process::{BrowserProcess, Pipes};
use crate::{CallError, Cookie, Error, OpenOptions, detect};

/// Names the helper program, overriding the search.
pub const WEBVIEW_VARIABLE: &str = "OPENBNET_WEBVIEW";

/// The helper's file name.
pub const WEBVIEW_PROGRAM: &str = "openbnet-webview";

/// How often a wait checks whether the helper is still there. A helper
/// that exits does not always end its output at once: processes it started
/// (the web engine's own) can hold the pipe open a while longer.
const POLL: Duration = Duration::from_millis(100);

/// How long, once the helper has failed to start, its last words on
/// standard error are waited for.
const STDERR_GRACE: Duration = Duration::from_secs(1);

/// How much of the helper's standard error is kept: the last few lines,
/// each cut to a length that fits a message.
const STDERR_LINES: usize = 4;
/// How many lines are kept in all, for [`Connection::diagnostics`].
const KEPT_LINES: usize = 64;
/// What the helper starts its own messages with; anything else on its
/// standard error comes from the toolkit or the graphics driver.
const HELPER_PREFIX: &str = "openbnet-webview: ";
const STDERR_LINE_CHARS: usize = 300;

/// The same cut for `error` replies, which are shown in messages too.
const ERROR_CHARS: usize = 300;

/// Finds the helper: the program [`WEBVIEW_VARIABLE`] names (an error if
/// that is not an executable file, rather than a reason to look elsewhere;
/// an empty value counts as unset), else next to the running program or
/// one directory up (which is where Cargo puts it relative to examples and
/// tests), else `../libexec/openbnet/` relative to the running program,
/// else on `PATH`.
pub(crate) fn find(
    variable: Option<&std::ffi::OsStr>,
    current_exe: Option<&Path>,
    path: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, crate::Error> {
    if let Some(value) = variable.filter(|value| !value.is_empty()) {
        return from_variable(value, path);
    }
    let beside = current_exe.and_then(Path::parent).into_iter().flat_map(|dir| {
        [
            Some(dir.join(WEBVIEW_PROGRAM)),
            dir.parent().map(|up| up.join(WEBVIEW_PROGRAM)),
            dir.parent()
                .map(|up| up.join("libexec").join("openbnet").join(WEBVIEW_PROGRAM)),
        ]
        .into_iter()
        .flatten()
    });
    beside
        .chain(detect::find_in_path(WEBVIEW_PROGRAM, path))
        .find(|candidate| detect::is_executable_file(candidate))
        .ok_or(Error::NoWebview)
}

/// The helper a [`WEBVIEW_VARIABLE`] value names: a path, or (like
/// `OPENBNET_BROWSER`) a bare program name looked up on `path`.
fn from_variable(value: &OsStr, path: Option<&OsStr>) -> Result<PathBuf, Error> {
    let missing = |reason: &str| Error::Launch {
        program: PathBuf::from(value),
        source: io::Error::new(io::ErrorKind::NotFound, reason),
    };
    let is_name = value.to_str().is_some_and(|text| !text.contains('/'));
    if is_name {
        let name = value.to_str().unwrap_or_default();
        return detect::find_in_path(name, path).ok_or_else(|| missing("not found in PATH"));
    }
    let program = PathBuf::from(value);
    if detect::is_executable_file(&program) {
        Ok(program)
    } else {
        Err(missing("no executable file there"))
    }
}

/// The helper's command line, without the program.
pub(crate) fn arguments(options: &OpenOptions) -> Vec<String> {
    let mut args = vec!["--url".to_owned(), options.url.clone()];
    if options.headless {
        args.push("--hidden".to_owned());
    }
    if let Some(title) = &options.title {
        args.extend(["--title".to_owned(), title.clone()]);
    }
    if !options.cookies.is_empty() || options.device_id.is_some() {
        args.push("--wait".to_owned());
    }
    args
}

/// `params` is an object with what else `command` takes, or `{}`.
pub(crate) fn encode(id: u64, command: &str, mut params: Value) -> Vec<u8> {
    params["id"] = id.into();
    params["cmd"] = command.into();
    let mut bytes = params.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}

/// One line from the helper, as far as the launcher cares.
#[derive(Debug)]
pub(crate) enum Line {
    Ready,
    /// The answer to command `id`: the whole reply object, or the helper's
    /// error text.
    Reply {
        id: u64,
        outcome: Result<Value, String>,
    },
    /// Anything else: lines without an `id`, and lines that are not JSON
    /// objects at all. Skipped rather than fatal, so a helper that adds
    /// messages later does not break an older launcher.
    Other,
}

pub(crate) fn decode(line: &[u8]) -> Line {
    let Ok(Value::Object(mut message)) = serde_json::from_slice::<Value>(line) else {
        return Line::Other;
    };
    let Some(id) = message.get("id") else {
        return match message.get("ready") {
            Some(Value::Bool(true)) => Line::Ready,
            _ => Line::Other,
        };
    };
    let Some(id) = id.as_u64() else {
        return Line::Other;
    };
    match message.get("error") {
        None | Some(Value::Null) => Line::Reply {
            id,
            outcome: Ok(Value::Object(std::mem::take(&mut message))),
        },
        Some(error) => Line::Reply {
            id,
            outcome: Err(match error.as_str() {
                Some(text) => clean(text, ERROR_CHARS),
                None => "unknown error".to_owned(),
            }),
        },
    }
}

/// The page URLs in a `urls` reply.
pub(crate) fn urls(mut reply: Value) -> Result<Vec<String>, String> {
    serde_json::from_value(reply["urls"].take()).map_err(|_| "malformed urls reply".to_owned())
}

/// The cookie as the helper sends it. Only the fields the protocol names
/// are read; a missing `expires` counts as a session cookie and missing
/// flags as unset, and a fractional `expires` is accepted, so a helper is
/// not refused over details.
#[derive(Deserialize)]
struct HelperCookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    #[serde(default)]
    secure: bool,
    #[serde(default)]
    http_only: bool,
    #[serde(default)]
    expires: Option<f64>,
    #[serde(default)]
    same_site: Option<String>,
}

/// Whether a `cookies` reply says that the sign-in is to be remembered.
pub(crate) fn remember(reply: &Value) -> bool {
    reply["remember"].as_bool().unwrap_or(true)
}

/// The cookies in a `cookies` reply.
pub(crate) fn cookies(mut reply: Value) -> Result<Vec<Cookie>, String> {
    // The serde error is not passed on: it may quote a cookie value.
    let cookies: Vec<HelperCookie> = serde_json::from_value(reply["cookies"].take())
        .map_err(|_| "malformed cookies reply".to_owned())?;
    Ok(cookies
        .into_iter()
        .map(|cookie| Cookie {
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie.expires.map(|seconds| seconds.floor() as i64),
            same_site: cookie.same_site,
        })
        .collect())
}

/// `text` on one line, without control characters, at most `limit`
/// characters long: it ends up in a message shown to the user.
fn clean(text: &str, limit: usize) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.trim();
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The last lines the helper wrote to standard error.
#[derive(Default)]
struct Tail {
    lines: VecDeque<String>,
    partial: Vec<u8>,
    finished: bool,
}

impl Tail {
    fn push(&mut self, data: &[u8]) {
        for (index, piece) in data.split(|&byte| byte == b'\n').enumerate() {
            if index > 0 {
                self.end_line();
            }
            // Bounded even for a line that never ends.
            let room = (STDERR_LINE_CHARS * 4).saturating_sub(self.partial.len());
            self.partial.extend_from_slice(&piece[..piece.len().min(room)]);
        }
    }

    fn end_line(&mut self) {
        let line = clean(&String::from_utf8_lossy(&self.partial), STDERR_LINE_CHARS);
        self.partial.clear();
        if line.is_empty() {
            return;
        }
        if self.lines.len() == KEPT_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}

/// Collects the helper's standard error on a thread. The pipe has to be
/// drained for as long as the helper runs anyway, or a chatty helper (or
/// web engine) would block on it.
#[derive(Clone)]
struct Stderr(Arc<(Mutex<Tail>, Condvar)>);

impl Stderr {
    fn collect(mut stream: ChildStderr) -> Stderr {
        let stderr = Stderr(Arc::default());
        let shared = stderr.clone();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            loop {
                let read = match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                shared.lock().push(&buffer[..read]);
            }
            let mut tail = shared.lock();
            tail.end_line();
            tail.finished = true;
            shared.0.1.notify_all();
        });
        stderr
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Tail> {
        self.0.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The kept lines the helper wrote itself, without its prefix. Toolkit
    /// and driver chatter is left out: it is noise here, and it can name
    /// files in the user's home directory.
    fn own_lines(&self) -> Vec<String> {
        self.lock()
            .lines
            .iter()
            .filter_map(|line| line.strip_prefix(HELPER_PREFIX))
            .map(str::to_owned)
            .collect()
    }

    /// The last lines, once the helper has closed standard error or
    /// `timeout` has passed.
    fn last_words(&self, timeout: Duration) -> String {
        let tail = self.lock();
        let (tail, _) = self
            .0
            .1
            .wait_timeout_while(tail, timeout, |tail| !tail.finished)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut lines: Vec<String> = tail.lines.iter().cloned().collect();
        // A line still being written counts too.
        let partial = clean(&String::from_utf8_lossy(&tail.partial), STDERR_LINE_CHARS);
        if !partial.is_empty() {
            lines.push(partial);
        }
        let skip = lines.len().saturating_sub(STDERR_LINES);
        lines[skip..].join("; ")
    }
}

/// Lines from the helper's standard output, read by a thread so that a
/// wait for one can time out; disconnected at end-of-file.
fn read_lines(stdout: ChildStdout) -> Receiver<Vec<u8>> {
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = Vec::new();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            while line.last().is_some_and(|&byte| byte == b'\n' || byte == b'\r') {
                line.pop();
            }
            if !line.is_empty() && sender.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

/// The launcher's end of the conversation with a running helper.
pub(crate) struct Connection {
    commands: ChildStdin,
    lines: Receiver<Vec<u8>>,
    next_id: u64,
    stderr: Stderr,
}

impl Connection {
    /// Waits up to `startup` for the helper's `ready`. A helper that exits
    /// first is an [`Error::Connect`] carrying the end of its standard
    /// error, which says why (no display, missing libraries, ...).
    pub(crate) fn start(
        pipes: Pipes,
        process: &BrowserProcess,
        startup: Duration,
    ) -> Result<Connection, Error> {
        let stderr = Stderr::collect(pipes.stderr);
        let lines = read_lines(pipes.stdout);
        let deadline = Instant::now() + startup;
        let failed = || {
            // Its output can end a moment before it has exited.
            let exited = process.has_exited() || process.wait_for_exit(STDERR_GRACE);
            let words = stderr.last_words(STDERR_GRACE);
            Error::Connect(if !words.is_empty() {
                words
            } else if exited {
                "the sign-in window exited during start-up".to_owned()
            } else {
                "the sign-in window closed its output during start-up".to_owned()
            })
        };
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let words = stderr.last_words(Duration::ZERO);
                let mut message = format!(
                    "the sign-in window did not start within {} s",
                    startup.as_secs()
                );
                if !words.is_empty() {
                    message = format!("{message} ({words})");
                }
                return Err(Error::Connect(message));
            }
            match lines.recv_timeout(left.min(POLL)) {
                Ok(line) => {
                    if let Line::Ready = decode(&line) {
                        return Ok(Connection {
                            commands: pipes.stdin,
                            lines,
                            next_id: 1,
                            stderr,
                        });
                    }
                }
                Err(RecvTimeoutError::Timeout) if process.has_exited() => return Err(failed()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(failed()),
            }
        }
    }

    /// Its two ends, for one who sends more before the first has an answer.
    pub(crate) fn split(self) -> (ChildStdin, Receiver<Vec<u8>>) {
        (self.commands, self.lines)
    }

    /// What the helper itself has reported so far (pages it refused or
    /// could not load), oldest first. By the protocol these never hold
    /// cookie values or query strings.
    pub(crate) fn diagnostics(&self) -> Vec<String> {
        self.stderr.own_lines()
    }

    /// Runs `command` and returns the reply object. `exited` says whether
    /// the helper is gone, which ends the wait early.
    pub(crate) fn call(
        &mut self,
        command: &str,
        params: Value,
        timeout: Duration,
        exited: &dyn Fn() -> bool,
    ) -> Result<Value, CallError> {
        let id = self.next_id;
        self.next_id += 1;
        self.commands
            .write_all(&encode(id, command, params))
            .map_err(|error| match error.kind() {
                io::ErrorKind::BrokenPipe => CallError::Gone,
                _ => CallError::Failed(error.to_string()),
            })?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(CallError::TimedOut);
            }
            match self.lines.recv_timeout(left.min(POLL)) {
                Ok(line) => match decode(&line) {
                    Line::Reply { id: reply, outcome } if reply == id => {
                        return outcome.map_err(CallError::Failed);
                    }
                    // Late replies to commands that timed out, and lines
                    // without an id.
                    _ => {}
                },
                Err(RecvTimeoutError::Timeout) if exited() => return Err(CallError::Gone),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(CallError::Gone),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use serde_json::json;

    use super::*;

    fn program(path: &Path, mode: u32) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        path.to_path_buf()
    }

    /// `<root>/bin/openbnet` as the running program, and an empty `PATH`
    /// entry list unless a test adds one.
    fn layout() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let exe = program(&root.path().join("bin/openbnet"), 0o755);
        (root, exe)
    }

    #[test]
    fn the_variable_wins_and_must_name_an_executable() {
        let (root, exe) = layout();
        program(&root.path().join("bin").join(WEBVIEW_PROGRAM), 0o755);
        let chosen = program(&root.path().join("elsewhere/my-webview"), 0o755);
        assert_eq!(find(Some(chosen.as_os_str()), Some(&exe), None).unwrap(), chosen);

        // Not executable, missing, or a directory: an error, not a search.
        let plain = program(&root.path().join("elsewhere/plain"), 0o644);
        for bad in [plain, root.path().join("missing"), root.path().join("elsewhere")] {
            assert!(
                matches!(find(Some(bad.as_os_str()), Some(&exe), None),
                    Err(Error::Launch { program, .. }) if program == bad),
                "{bad:?}"
            );
        }

        // A bare name is looked up on PATH.
        let path = root.path().join("elsewhere");
        let path = Some(path.as_os_str());
        let name = OsStr::new("my-webview");
        assert_eq!(find(Some(name), Some(&exe), path).unwrap(), chosen);
        assert!(matches!(
            find(Some(OsStr::new("nonexistent-webview")), Some(&exe), path),
            Err(Error::Launch { .. })
        ));
    }

    #[test]
    fn an_empty_variable_counts_as_unset() {
        let (root, exe) = layout();
        let beside = program(&root.path().join("bin").join(WEBVIEW_PROGRAM), 0o755);
        assert_eq!(find(Some(OsStr::new("")), Some(&exe), None).unwrap(), beside);
    }

    #[test]
    fn looks_beside_the_program_first() {
        let (root, exe) = layout();
        let beside = program(&root.path().join("bin").join(WEBVIEW_PROGRAM), 0o755);
        program(&root.path().join(WEBVIEW_PROGRAM), 0o755);
        program(&root.path().join("libexec/openbnet").join(WEBVIEW_PROGRAM), 0o755);
        let on_path = root.path().join("path");
        program(&on_path.join(WEBVIEW_PROGRAM), 0o755);
        assert_eq!(find(None, Some(&exe), Some(on_path.as_os_str())).unwrap(), beside);
    }

    #[test]
    fn then_one_directory_up() {
        // Where Cargo puts it for examples (target/debug/examples/x).
        let (root, exe) = layout();
        program(&root.path().join("bin").join(WEBVIEW_PROGRAM), 0o644);
        let up = program(&root.path().join(WEBVIEW_PROGRAM), 0o755);
        program(&root.path().join("libexec/openbnet").join(WEBVIEW_PROGRAM), 0o755);
        assert_eq!(find(None, Some(&exe), None).unwrap(), up);
    }

    #[test]
    fn then_libexec() {
        let (root, exe) = layout();
        let libexec = program(&root.path().join("libexec/openbnet").join(WEBVIEW_PROGRAM), 0o755);
        let on_path = root.path().join("path");
        program(&on_path.join(WEBVIEW_PROGRAM), 0o755);
        assert_eq!(find(None, Some(&exe), Some(on_path.as_os_str())).unwrap(), libexec);
    }

    #[test]
    fn then_path_and_otherwise_not_installed() {
        let (root, exe) = layout();
        let empty = root.path().join("empty");
        fs::create_dir(&empty).unwrap();
        let on_path = root.path().join("path");
        let found = program(&on_path.join(WEBVIEW_PROGRAM), 0o755);
        let path = std::env::join_paths([&empty, &on_path]).unwrap();
        assert_eq!(find(None, Some(&exe), Some(&path)).unwrap(), found);
        // Without knowing where the running program is, PATH still works.
        assert_eq!(find(None, None, Some(&path)).unwrap(), found);

        assert!(matches!(find(None, Some(&exe), Some(empty.as_os_str())), Err(Error::NoWebview)));
        assert!(matches!(find(None, None, None), Err(Error::NoWebview)));
    }

    #[test]
    fn builds_the_command_line() {
        let mut options = OpenOptions {
            url: "https://example.test/login?x=1".into(),
            profile_dir: PathBuf::from("/unused"),
            headless: false,
            title: None,
            cookies: Vec::new(),
            device_id: None,
        };
        assert_eq!(arguments(&options), ["--url", "https://example.test/login?x=1"]);
        options.headless = true;
        assert_eq!(arguments(&options), ["--url", "https://example.test/login?x=1", "--hidden"]);
        options.device_id = Some("00000000-0000-4000-8000-000000000001".into());
        assert_eq!(
            arguments(&options),
            ["--url", "https://example.test/login?x=1", "--hidden", "--wait"]
        );
        options.device_id = None;
        options.cookies.push(Cookie {
            name: "n".into(),
            value: "v".into(),
            domain: ".example.test".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            expires: None,
            same_site: None,
        });
        assert_eq!(
            arguments(&options),
            ["--url", "https://example.test/login?x=1", "--hidden", "--wait"]
        );
    }

    #[test]
    fn encodes_one_line_per_command() {
        let bytes = encode(7, "cookies", json!({}));
        assert_eq!(bytes.last(), Some(&b'\n'));
        assert_eq!(bytes.iter().filter(|&&byte| byte == b'\n').count(), 1);
        let message: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(message, json!({"id": 7, "cmd": "cookies"}));
    }

    #[test]
    fn decodes_ready_replies_errors_and_noise() {
        assert!(matches!(decode(br#"{"ready":true,"engine":"WebKitGTK 2.54.3"}"#), Line::Ready));
        assert!(matches!(decode(br#"{"ready":true}"#), Line::Ready));
        match decode(br#"{"id":3,"urls":["a"],"new_field":{}}"#) {
            Line::Reply { id: 3, outcome: Ok(reply) } => assert_eq!(reply["urls"], json!(["a"])),
            other => panic!("{other:?}"),
        }
        match decode(br#"{"id":4,"error":"no\nview"}"#) {
            Line::Reply { id: 4, outcome: Err(text) } => assert_eq!(text, "no view"),
            other => panic!("{other:?}"),
        }
        match decode(br#"{"id":5,"error":{"code":1}}"#) {
            Line::Reply { id: 5, outcome: Err(text) } => assert_eq!(text, "unknown error"),
            other => panic!("{other:?}"),
        }
        // A null error is no error.
        assert!(matches!(decode(br#"{"id":6,"error":null,"closed":true}"#),
            Line::Reply { id: 6, outcome: Ok(_) }));
        for noise in [
            &br#"{"ready":false}"#[..],
            br#"{"event":"load","url":"x"}"#,
            br#"{"id":"x","urls":[]}"#,
            br#"{"id":-1,"urls":[]}"#,
            b"[1,2]",
            b"not json",
            b"",
        ] {
            assert!(matches!(decode(noise), Line::Other), "{}", String::from_utf8_lossy(noise));
        }
    }

    #[test]
    fn reads_urls() {
        let reply = json!({"id": 1, "urls": ["https://example.test/a", "about:blank"]});
        assert_eq!(urls(reply).unwrap(), ["https://example.test/a", "about:blank"]);
        assert!(urls(json!({"id": 1})).is_err());
        assert!(urls(json!({"id": 1, "urls": [1]})).is_err());
    }

    #[test]
    fn maps_cookies() {
        let reply = json!({"id": 2, "cookies": [
            {"name": "persist", "value": "abc", "domain": "127.0.0.1", "path": "/",
             "secure": false, "http_only": true, "expires": 1797000000, "same_site": "lax"},
            {"name": "sess", "value": "xyz", "domain": ".example.test", "path": "/p",
             "secure": true, "http_only": false, "expires": null},
            {"name": "frac", "value": "f", "domain": "d", "path": "/", "expires": 1797000000.75},
        ]});
        assert_eq!(cookies(reply).unwrap(), [
            Cookie {
                name: "persist".into(),
                value: "abc".into(),
                domain: "127.0.0.1".into(),
                path: "/".into(),
                secure: false,
                http_only: true,
                expires: Some(1797000000),
                same_site: Some("lax".into()),
            },
            Cookie {
                name: "sess".into(),
                value: "xyz".into(),
                domain: ".example.test".into(),
                path: "/p".into(),
                secure: true,
                http_only: false,
                expires: None,
                same_site: None,
            },
            Cookie {
                name: "frac".into(),
                value: "f".into(),
                domain: "d".into(),
                path: "/".into(),
                secure: false,
                http_only: false,
                expires: Some(1797000000),
                same_site: None,
            },
        ]);
        assert!(cookies(json!({"id": 2})).is_err());
    }

    #[test]
    fn malformed_cookie_errors_do_not_quote_values() {
        let reply = json!({"cookies": [{"name": "n", "value": "secret-value", "domain": "d",
            "path": "/", "expires": "secret-value"}]});
        assert!(!cookies(reply).unwrap_err().contains("secret-value"));
        let reply = json!({"cookies": [{"name": "n", "value": ["secret-value"]}]});
        assert!(!cookies(reply).unwrap_err().contains("secret-value"));
    }

    #[test]
    fn keeps_a_bounded_clean_tail_of_stderr() {
        let mut tail = Tail::default();
        for n in 0..10 {
            tail.push(format!("line {n}\n").as_bytes());
        }
        tail.push(b"\n\n  \nsplit ");
        tail.push(b"across\x1b[0m reads\n");
        tail.push(&[b'x'; 10_000]);
        tail.end_line();
        let lines: Vec<_> = tail.lines.iter().map(String::as_str).collect();
        assert_eq!(lines.len(), 12);
        assert_eq!(lines[8..11], ["line 8", "line 9", "split across [0m reads"]);
        assert_eq!(lines[11].chars().count(), STDERR_LINE_CHARS + 1);
        assert!(lines[11].ends_with('…'));

        for n in 0..200 {
            tail.push(format!("more {n}\n").as_bytes());
        }
        assert_eq!(tail.lines.len(), KEPT_LINES);
        assert_eq!(tail.lines.back().map(String::as_str), Some("more 199"));
    }

    #[test]
    fn diagnostics_are_the_helpers_own_lines_only() {
        let stderr = Stderr(Arc::default());
        stderr.lock().push(
            b"MESA: warning: some driver note\n\
              openbnet-webview: blocked data:\n\
              (openbnet-webview:1): Gtk-WARNING **: Theme parser error: /home/someone/gtk.css\n\
              openbnet-webview: https://example.test/x failed: timed out\n",
        );
        assert_eq!(
            stderr.own_lines(),
            ["blocked data:", "https://example.test/x failed: timed out"]
        );
    }
}
