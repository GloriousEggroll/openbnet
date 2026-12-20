// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests made by the web view of the `openbnet-webview` helper, without
//! a window. See [`crate::embedded`] for what is said to it.

use std::collections::HashMap;
use std::fmt;
use std::io::Write;
use std::process::{ChildStdin, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::process::BrowserProcess;
use crate::{Browser, CallError, Cookie, Error, STARTUP_TIMEOUT, embedded};

/// One request, including any redirects, may take this long in total.
const TIMEOUT: Duration = Duration::from_secs(30);

/// What a site answered.
#[derive(Clone, Deserialize)]
pub struct Answer {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: String,
}

/// The body may hold personal data, so only its size is shown.
impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answer")
            .field("status", &self.status)
            .field("content_type", &self.content_type)
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// A web view that is nowhere to be seen. It keeps nothing on disk, and is
/// gone once this is dropped.
pub struct Requests {
    // Dropped first, so the helper is gone before the connection to it.
    process: BrowserProcess,
    connection: embedded::Connection,
}

impl Requests {
    /// Starts the helper, found as [`Browser::embedded`] does.
    pub fn start() -> Result<Requests, Error> {
        let program = Browser::embedded()?.program;
        let mut command = Command::new(&program);
        command.arg("--requests");
        let (process, pipes) = BrowserProcess::spawn_piped(command, &program)?;
        let connection = embedded::Connection::start(pipes, &process, STARTUP_TIMEOUT)?;
        Ok(Requests { process, connection })
    }

    /// Makes `cookies` the only ones the view has.
    pub fn fill(&mut self, cookies: &[Cookie]) -> Result<(), Error> {
        self.call("fill", json!({ "cookies": cookies })).map(|_| ())
    }

    /// Every cookie the view has now.
    pub fn cookies(&mut self) -> Result<Vec<Cookie>, Error> {
        embedded::cookies(self.call("cookies", json!({}))?).map_err(Error::Protocol)
    }

    /// Goes to `url` and wherever it leads, and returns that page. Fails if
    /// it is longer than `limit` bytes.
    pub fn visit(&mut self, url: &str, limit: u64) -> Result<Answer, Error> {
        answer(self.call("visit", json!({ "url": url, "limit": limit }))?)
    }

    /// Asks for `url` the way a page of its site does, sending `json` if
    /// there is any.
    pub fn fetch(&mut self, url: &str, json: Option<&str>, limit: u64) -> Result<Answer, Error> {
        answer(self.call("fetch", json!({ "url": url, "json": json, "limit": limit }))?)
    }

    fn call(&mut self, command: &str, params: Value) -> Result<Value, Error> {
        let process = &self.process;
        let reply = self.connection.call(command, params, TIMEOUT, &|| process.has_exited());
        reply.map_err(|error| match error {
            CallError::Gone => Error::Closed,
            CallError::TimedOut => {
                Error::Protocol(format!("no answer within {} s", TIMEOUT.as_secs()))
            }
            CallError::Failed(message) => Error::Protocol(message),
        })
    }
}

fn answer(mut reply: Value) -> Result<Answer, Error> {
    // The parser's own message may quote the answer.
    serde_json::from_value(reply["answer"].take())
        .map_err(|_| Error::Protocol("malformed answer".to_owned()))
}

/// Who waits for which answer; `None` once there will be no more.
type Waiting = Arc<Mutex<Option<HashMap<u64, Sender<Result<Value, String>>>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`Requests`] for things that are the same for everyone, such as pictures:
/// many threads may ask at once. It starts without cookies.
pub struct SharedRequests {
    // Held for its end: dropping it ends the helper.
    _process: BrowserProcess,
    commands: Mutex<ChildStdin>,
    waiting: Waiting,
    next_id: AtomicU64,
    /// There is one view that goes to pages.
    visiting: Mutex<()>,
}

impl SharedRequests {
    pub fn start() -> Result<SharedRequests, Error> {
        let Requests { process, connection } = Requests::start()?;
        let (commands, lines) = connection.split();
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let answered = waiting.clone();
        thread::spawn(move || {
            for line in lines {
                if let embedded::Line::Reply { id, outcome } = embedded::decode(&line)
                    && let Some(asker) = lock(&answered).as_mut().and_then(|all| all.remove(&id))
                {
                    let _ = asker.send(outcome);
                }
            }
            // Dropping the senders tells those who still wait.
            lock(&answered).take();
        });
        Ok(SharedRequests {
            _process: process,
            commands: Mutex::new(commands),
            waiting,
            next_id: AtomicU64::new(1),
            visiting: Mutex::new(()),
        })
    }

    /// Asks for `url` the way a page of its site does. Returns the status
    /// and the body. [`Error::Closed`] once the helper is gone.
    pub fn fetch(&self, url: &str, limit: u64, wait: Duration) -> Result<(u16, Vec<u8>), Error> {
        self.ask("fetch", url, limit, wait)
    }

    /// Goes to `url` and wherever it leads, one page at a time.
    pub fn visit(&self, url: &str, limit: u64, wait: Duration) -> Result<(u16, Vec<u8>), Error> {
        let _turn = lock(&self.visiting);
        self.ask("visit", url, limit, wait)
    }

    fn ask(
        &self,
        command: &str,
        url: &str,
        limit: u64,
        wait: Duration,
    ) -> Result<(u16, Vec<u8>), Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, reply) = mpsc::channel();
        lock(&self.waiting).as_mut().ok_or(Error::Closed)?.insert(id, sender);
        let params = json!({ "url": url, "limit": limit, "raw": true });
        let sent = lock(&self.commands).write_all(&embedded::encode(id, command, params));
        let reply = match sent {
            Ok(()) => reply.recv_timeout(wait),
            Err(_) => Err(mpsc::RecvTimeoutError::Disconnected),
        };
        let reply = reply.map_err(|error| {
            if let Some(waiting) = lock(&self.waiting).as_mut() {
                waiting.remove(&id);
            }
            match error {
                mpsc::RecvTimeoutError::Disconnected => Error::Closed,
                mpsc::RecvTimeoutError::Timeout => {
                    Error::Protocol(format!("no answer within {} s", wait.as_secs()))
                }
            }
        })?;
        let answer = answer(reply.map_err(Error::Protocol)?)?;
        let body = STANDARD.decode(answer.body);
        let body = body.map_err(|_| Error::Protocol("malformed answer".to_owned()))?;
        Ok((answer.status, body))
    }
}
