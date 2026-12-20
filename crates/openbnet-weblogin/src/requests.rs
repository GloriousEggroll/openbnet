// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests made by the web view of the `openbnet-webview` helper, without
//! a window. See [`crate::embedded`] for what is said to it.

use std::fmt;
use std::process::Command;
use std::time::Duration;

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
