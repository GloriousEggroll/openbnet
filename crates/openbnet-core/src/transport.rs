// SPDX-License-Identifier: GPL-3.0-or-later
//! HTTP access, behind a trait so protocol code can be tested offline.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use crate::{Error, Result};

pub trait Transport: Send + Sync {
    /// Fetches `url`. Fails when the body is larger than `limit` bytes, so a
    /// misbehaving server cannot make the client buffer without bound.
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>>;

    /// Fetches the `len` bytes of `url` from `offset` on: exactly that many,
    /// or it fails. A transport without support for parts loads the start of
    /// the body as well.
    fn get_range(&self, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        let end = range_end(url, offset, len)?;
        slice(url, &self.get(url, end)?, offset, end)
    }

    /// Fetches a web page of the publisher as a browser would: some first
    /// send it elsewhere to set cookies and then back. A transport without
    /// cookies fetches it plainly.
    fn get_page(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.get(url, limit)
    }

    /// Like [`Transport::get`], with a cookie that the file's server asks
    /// for. A transport without cookies fetches it plainly.
    fn get_with_cookie(&self, url: &str, _cookie: &str, limit: u64) -> Result<Vec<u8>> {
        self.get(url, limit)
    }
}

/// The position after the last byte of a range.
fn range_end(url: &str, offset: u64, len: u64) -> Result<u64> {
    offset.checked_add(len).filter(|_| len > 0).ok_or_else(|| Error::Http {
        url: url.to_owned(),
        message: "not a range".to_owned(),
    })
}

fn slice(url: &str, body: &[u8], start: u64, end: u64) -> Result<Vec<u8>> {
    let position = |value: u64| usize::try_from(value).unwrap_or(usize::MAX);
    let part = body.get(position(start)..position(end)).ok_or_else(|| Error::Http {
        url: url.to_owned(),
        message: format!("the body ends before byte {end}"),
    })?;
    Ok(part.to_vec())
}

impl<T: Transport + ?Sized> Transport for &T {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        (**self).get(url, limit)
    }

    fn get_range(&self, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        (**self).get_range(url, offset, len)
    }

    fn get_page(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        (**self).get_page(url, limit)
    }

    fn get_with_cookie(&self, url: &str, cookie: &str, limit: u64) -> Result<Vec<u8>> {
        (**self).get_with_cookie(url, cookie, limit)
    }
}

impl<T: Transport + ?Sized> Transport for Arc<T> {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        (**self).get(url, limit)
    }

    fn get_range(&self, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        (**self).get_range(url, offset, len)
    }

    fn get_page(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        (**self).get_page(url, limit)
    }

    fn get_with_cookie(&self, url: &str, cookie: &str, limit: u64) -> Result<Vec<u8>> {
        (**self).get_with_cookie(url, cookie, limit)
    }
}

/// How long to wait for a connection, and for the answer to a request.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a body may stand still. How long all of it takes depends on its
/// size and the line.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// For all of a body that arrives, but only just.
const BODY_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Says how fast bodies may arrive.
pub trait Pace: Send + Sync {
    /// Before a file is asked for: waits for its turn.
    fn begin(&self);
    /// After it came, or did not.
    fn end(&self);
    /// `bytes` have come: waits for as long as that should have taken. False
    /// when the rest is no longer wanted.
    fn take(&self, bytes: usize) -> bool;
}

/// A file that is being fetched at a [`Pace`].
struct Turn<'a>(&'a dyn Pace);

impl<'a> Turn<'a> {
    fn new(pace: &'a dyn Pace) -> Turn<'a> {
        pace.begin();
        Turn(pace)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Read at a time from a body that has a [`Pace`].
const PIECE: usize = 16 << 10;

/// Blocking HTTP(S) transport. Cheap to clone; clones share a connection pool.
#[derive(Clone)]
pub struct HttpTransport {
    agent: ureq::Agent,
    pace: Option<Arc<dyn Pace>>,
}

impl HttpTransport {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_resolve(Some(ANSWER_TIMEOUT))
            .timeout_connect(Some(ANSWER_TIMEOUT))
            .timeout_recv_response(Some(ANSWER_TIMEOUT))
            .timeout_per_read(Some(STALL_TIMEOUT))
            .timeout_recv_body(Some(BODY_TIMEOUT))
            .max_redirects(4)
            .user_agent(concat!("openbattlenet/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self { agent, pace: None }
    }

    /// The same, with bodies that come as `pace` lets them.
    pub fn paced(&self, pace: Arc<dyn Pace>) -> Self {
        Self { agent: self.agent.clone(), pace: Some(pace) }
    }

    /// Writes the body of `url`, at most `limit` long, to `out` as it
    /// comes, for a file too big to hold. It may take as long as it keeps
    /// coming. Returns how long it was.
    pub fn download(&self, url: &str, limit: u64, out: &mut dyn std::io::Write) -> Result<u64> {
        let failed = |message: String| Error::Http { url: url.to_owned(), message };
        let request = self.agent.get(url).config().timeout_recv_body(None).build();
        let mut response = request.call().map_err(|error| failed(error.to_string()))?;
        let mut body = response.body_mut().with_config().limit(limit).reader();
        std::io::copy(&mut body, out).map_err(|error| failed(error.to_string()))
    }

    fn turn(&self) -> Option<Turn<'_>> {
        self.pace.as_deref().map(Turn::new)
    }

    /// A request for a file. One that is slowed down may take any time.
    fn ask(&self, url: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        let request = self.agent.get(url);
        match self.pace {
            Some(_) => request.config().timeout_recv_body(None).build(),
            None => request,
        }
    }

    /// All of a body that is at most `limit` long.
    fn body(&self, body: &mut ureq::Body, limit: u64) -> std::result::Result<Vec<u8>, String> {
        let body = body.with_config().limit(limit);
        let Some(pace) = &self.pace else {
            return body.read_to_vec().map_err(|error| error.to_string());
        };
        let (mut reader, mut all, mut piece) = (body.reader(), Vec::new(), vec![0; PIECE]);
        loop {
            match reader.read(&mut piece) {
                Ok(0) => return Ok(all),
                Ok(read) => {
                    all.extend_from_slice(&piece[..read]);
                    if !pace.take(read) {
                        return Err("stopped".to_owned());
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.to_string()),
            }
        }
    }
}

impl Default for HttpTransport {
    fn default() -> Self {
        Self::new()
    }
}

/// How many times a web page may send the request elsewhere.
const PAGE_REDIRECTS: usize = 8;

/// Whether cookies set by `url` may go back to it: only the publisher's
/// own sites, over HTTPS.
fn keeps_cookies(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host == "battle.net" || host.ends_with(".battle.net")
}

/// `location` read against `url`, where it was given.
fn resolve(url: &str, location: &str) -> String {
    if location.starts_with("https://") || location.starts_with("http://") {
        return location.to_owned();
    }
    let origin_end = url.find("://").map_or(0, |at| at + 3);
    let host_end = url[origin_end..].find('/').map_or(url.len(), |at| origin_end + at);
    if location.starts_with('/') {
        format!("{}{location}", &url[..host_end])
    } else {
        let dir_end = url.rfind('/').filter(|&at| at >= host_end).unwrap_or(host_end);
        format!("{}/{location}", &url[..dir_end])
    }
}

impl Transport for HttpTransport {
    fn get_page(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let failed = |url: &str, message: String| Error::Http { url: url.to_owned(), message };
        // Kept for this page only: nothing about the user, just what the
        // site sets on the way.
        let mut cookies: Vec<(String, String)> = Vec::new();
        let mut at = url.to_owned();
        for _ in 0..=PAGE_REDIRECTS {
            if !keeps_cookies(&at) {
                return Err(failed(&at, "not a page of the publisher".to_owned()));
            }
            let mut request = self.agent.get(&at).config().max_redirects(0).build();
            if !cookies.is_empty() {
                let header: Vec<String> =
                    cookies.iter().map(|(name, value)| format!("{name}={value}")).collect();
                request = request.header("Cookie", header.join("; "));
            }
            let mut response =
                request.call().map_err(|error| failed(&at, error.to_string()))?;
            for set in response.headers().get_all("set-cookie") {
                let Some((name, value)) =
                    set.to_str().ok().and_then(|set| set.split(';').next()?.split_once('='))
                else {
                    continue;
                };
                cookies.retain(|(known, _)| known != name.trim());
                cookies.push((name.trim().to_owned(), value.trim().to_owned()));
            }
            if response.status().is_redirection() {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|location| location.to_str().ok())
                    .ok_or_else(|| failed(&at, "a redirect without a location".to_owned()))?;
                at = resolve(&at, location);
                continue;
            }
            return response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map_err(|error| failed(&at, error.to_string()));
        }
        Err(failed(url, "sent elsewhere too often".to_owned()))
    }

    fn get_with_cookie(&self, url: &str, cookie: &str, limit: u64) -> Result<Vec<u8>> {
        let failed = |message: String| Error::Http { url: url.to_owned(), message };
        let _turn = self.turn();
        // A redirect could take the cookie elsewhere.
        let request = self.ask(url).header("Cookie", cookie);
        let request = request.config().max_redirects(0).build();
        let mut response = request.call().map_err(|error| failed(error.to_string()))?;
        if response.status().as_u16() != 200 {
            return Err(failed(format!("HTTP {}", response.status())));
        }
        self.body(response.body_mut(), limit.saturating_add(1)).map_err(failed)
    }

    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let failed = |message: String| Error::Http { url: url.to_owned(), message };
        let _turn = self.turn();
        let mut response = self.ask(url).call().map_err(|error| failed(error.to_string()))?;
        self.body(response.body_mut(), limit).map_err(failed)
    }

    fn get_range(&self, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        let end = range_end(url, offset, len)?;
        let failed = |message: String| Error::Http { url: url.to_owned(), message };
        let range = format!("bytes={offset}-{}", end - 1);
        let _turn = self.turn();
        let request = self.ask(url).header("Range", range);
        let mut response = request.call().map_err(|error| failed(error.to_string()))?;
        // 200 would be all of the body, from its start.
        if response.status().as_u16() != 206 {
            return Err(failed(format!("no part was sent (HTTP {})", response.status())));
        }
        let bytes = self.body(response.body_mut(), len.saturating_add(1)).map_err(failed)?;
        if bytes.len() as u64 != len {
            return Err(failed(format!("{} bytes were sent, not {len}", bytes.len())));
        }
        Ok(bytes)
    }
}

/// In-memory transport for tests: serves exactly the URLs it was given.
#[derive(Debug, Default, Clone)]
pub struct MemoryTransport {
    responses: HashMap<String, Vec<u8>>,
}

impl MemoryTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, url: impl Into<String>, body: impl Into<Vec<u8>>) -> Self {
        self.responses.insert(url.into(), body.into());
        self
    }
}

impl Transport for MemoryTransport {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let body = self.responses.get(url).ok_or_else(|| Error::Http {
            url: url.to_owned(),
            message: "no such URL in MemoryTransport".to_owned(),
        })?;
        if body.len() as u64 > limit {
            return Err(Error::Http {
                url: url.to_owned(),
                message: format!("body exceeds the {limit} byte limit"),
            });
        }
        Ok(body.clone())
    }

    fn get_range(&self, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        let end = range_end(url, offset, len)?;
        slice(url, &self.get(url, u64::MAX)?, offset, end)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn pages_are_followed_only_within_the_publisher() {
        use super::{keeps_cookies, resolve};
        assert!(keeps_cookies("https://us.shop.battle.net/en-us/sale"));
        assert!(keeps_cookies("https://battle.net/"));
        assert!(!keeps_cookies("http://us.shop.battle.net/"));
        assert!(!keeps_cookies("https://battle.net.example.com/"));
        assert!(!keeps_cookies("https://notbattle.net/"));
        let page = "https://us.shop.battle.net/en-us/sale/x?y=1";
        assert_eq!(resolve(page, "/api/auth/login?r=%2F"), "https://us.shop.battle.net/api/auth/login?r=%2F");
        assert_eq!(resolve(page, "https://account.battle.net/a"), "https://account.battle.net/a");
        assert_eq!(resolve(page, "z"), "https://us.shop.battle.net/en-us/sale/z");
    }

    use super::*;

    #[test]
    fn a_range_is_a_part_of_the_body() {
        let transport = Arc::new(MemoryTransport::new().with("http://a", "0123456789"));
        assert_eq!(transport.get_range("http://a", 2, 3).unwrap(), b"234");
        for (offset, len) in [(8, 3), (0, 0), (u64::MAX, 2)] {
            assert!(transport.get_range("http://a", offset, len).is_err());
        }
    }

    /// Answers one request and returns its range.
    fn ask(answer: &'static str) -> (Result<Vec<u8>>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let head: Vec<String> =
                lines.map(|line| line.unwrap()).take_while(|line| !line.is_empty()).collect();
            stream.write_all(answer.as_bytes()).unwrap();
            let range = |line: &&String| line.to_ascii_lowercase().starts_with("range:");
            head.iter().find(range).cloned().unwrap_or_default().to_ascii_lowercase()
        });
        let result = HttpTransport::new().get_range(&url, 2, 3);
        (result, served.join().unwrap())
    }

    /// Wants no more after so many bytes.
    #[derive(Default)]
    struct Enough(std::sync::Mutex<(usize, Vec<&'static str>)>);

    impl Pace for Enough {
        fn begin(&self) {
            self.0.lock().unwrap().1.push("begin");
        }

        fn end(&self) {
            self.0.lock().unwrap().1.push("end");
        }

        fn take(&self, bytes: usize) -> bool {
            let mut state = self.0.lock().unwrap();
            state.0 += bytes;
            state.0 < 5
        }
    }

    #[test]
    fn a_pace_sees_every_byte_and_may_stop() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let _ = lines.map(|line| line.unwrap()).take_while(|line| !line.is_empty()).count();
                let answer = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n012";
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        let pace = Arc::new(Enough::default());
        let transport = HttpTransport::new().paced(pace.clone());
        assert_eq!(transport.get(&url, 3).unwrap(), b"012");
        assert!(transport.get(&url, 2).is_err(), "too long");
        assert!(transport.get(&url, 3).is_err(), "stopped");
        let state = pace.0.lock().unwrap();
        assert!(state.0 >= 5);
        assert_eq!(state.1, ["begin", "end"].repeat(3));
    }

    #[test]
    fn a_server_has_to_send_exactly_the_range() {
        let (part, range) = ask("HTTP/1.1 206 P\r\nContent-Length: 3\r\n\r\n234");
        assert_eq!((part.unwrap().as_slice(), range.as_str()), (&b"234"[..], "range: bytes=2-4"));
        assert!(ask("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n012").0.is_err());
        assert!(ask("HTTP/1.1 206 P\r\nContent-Length: 2\r\n\r\n23").0.is_err());
    }
}
