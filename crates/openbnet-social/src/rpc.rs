// SPDX-License-Identifier: GPL-3.0-or-later
//! What the parts need of the connection to the login server.

use std::collections::VecDeque;

pub use openbnet_account::ServerCall;
use openbnet_account::{Error, LoginConnection};

/// Requests to the login server. Services are known by number: the FNV-1a
/// hash of their full name, see [`crate::proto::service`].
pub trait Rpc {
    /// Sends a request to `method` of `service` and waits for its answer.
    fn call(&mut self, service: u32, method: u32, body: &[u8]) -> Result<Vec<u8>, Error>;
}

impl Rpc for LoginConnection {
    fn call(&mut self, service: u32, method: u32, body: &[u8]) -> Result<Vec<u8>, Error> {
        LoginConnection::call(self, service, method, body)
    }
}

/// A made-up server for tests: answers in the order given, and remembers
/// what it was asked.
#[derive(Default)]
pub struct FakeServer {
    /// Each request: service, method and body.
    pub asked: Vec<(u32, u32, Vec<u8>)>,
    pub answers: VecDeque<Result<Vec<u8>, Error>>,
}

impl FakeServer {
    pub fn answering(answers: impl IntoIterator<Item = Vec<u8>>) -> FakeServer {
        FakeServer { asked: Vec::new(), answers: answers.into_iter().map(Ok).collect() }
    }
}

impl Rpc for FakeServer {
    fn call(&mut self, service: u32, method: u32, body: &[u8]) -> Result<Vec<u8>, Error> {
        self.asked.push((service, method, body.to_vec()));
        self.answers.pop_front().unwrap_or_else(|| Ok(Vec::new()))
    }
}
