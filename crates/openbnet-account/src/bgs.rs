// SPDX-License-Identifier: GPL-3.0-or-later
//! The login server games and the official client connect to. Once signed in
//! there as the client, it hands out a token for each game, so that the user
//! signs in once only.
//!
//! The messages are protocol buffers inside a web socket. Only the few that
//! are needed exist here, and openbnet says in them that it is openbnet.

use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::game_token::GameToken;
use crate::{Error, client};

const PORT: u16 = 1119;
const TIMEOUT: Duration = Duration::from_secs(15);
/// How long one read of the socket waits, so that a reader waiting for the
/// server can stop and send something in between.
const POLL: Duration = Duration::from_millis(200);
/// Far more than any answer used here.
const MAX_MESSAGE: usize = 1 << 20;
/// How long the connection may say nothing before it tells the server it is
/// still there: as long as the official client waits.
pub(crate) const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(21);

// Services, by the hash of their names, and their methods.
const CONNECTION: u32 = 0x6544_6991;
const CONNECT: u32 = 1;
/// The server asks whether the client is still there, after half a minute
/// of silence, and expects an answer. Not for clients to ask: the server
/// disconnects those that do.
const ECHO: u32 = 3;
const FORCE_DISCONNECT: u32 = 4;
/// Tells the server the client is still there; it answers nothing.
const KEEP_ALIVE: u32 = 5;
const AUTHENTICATION: u32 = 0x0DEC_FC01;
const LOGON: u32 = 1;
const VERIFY_WEB_CREDENTIALS: u32 = 7;
const GENERATE_WEB_CREDENTIALS: u32 = 8;
/// `bnet.protocol.authentication.v2.client.AuthenticationService`, which newer
/// games are signed in by.
const AUTHENTICATION_2: u32 = 0xC02F_8216;
const GENERATE_AUTH_TOKEN: u32 = 3;
const AUTHENTICATION_LISTENER: u32 = 0x7124_0E35;
const ON_LOGON_COMPLETE: u32 = 5;
const CHALLENGE_LISTENER: u32 = 0xBBDA_171F;
const ON_EXTERNAL_CHALLENGE: u32 = 3;
/// `ERROR_TOKEN_NOT_FOUND` on `OnLogonComplete`: the server no longer accepts the token.
const TOKEN_NOT_FOUND: u64 = 49;
const LOGON_COMPLETE: Incoming =
    Incoming::Call { service: AUTHENTICATION_LISTENER, method: ON_LOGON_COMPLETE };
const CHALLENGE: Incoming =
    Incoming::Call { service: CHALLENGE_LISTENER, method: ON_EXTERNAL_CHALLENGE };
/// The service id of answers.
const RESPONSE: u64 = 0xFE;

/// A value of a protocol buffer field. Not `Debug`: some are secrets.
#[derive(Clone, Copy, PartialEq)]
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn number(out: &mut Vec<u8>, field: u32, value: u64) {
    varint(out, u64::from(field) << 3);
    varint(out, value);
}

fn fixed32(out: &mut Vec<u8>, field: u32, value: u32) {
    varint(out, u64::from(field) << 3 | 5);
    out.extend(value.to_le_bytes());
}

fn bytes(out: &mut Vec<u8>, field: u32, value: &[u8]) {
    varint(out, u64::from(field) << 3 | 2);
    varint(out, value.len() as u64);
    out.extend(value);
}

fn take_varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = *data.split_off_first()?;
        value |= u64::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

fn fields(mut data: &[u8]) -> Option<Vec<(u64, Value<'_>)>> {
    let mut found = Vec::new();
    while !data.is_empty() {
        let tag = take_varint(&mut data)?;
        let value = match tag & 7 {
            0 => Value::Number(take_varint(&mut data)?),
            1 => Value::Number(u64::from_le_bytes(data.split_off(..8)?.try_into().ok()?)),
            2 => {
                let length = usize::try_from(take_varint(&mut data)?).ok()?;
                Value::Bytes(data.split_off(..length)?)
            }
            5 => {
                let raw: [u8; 4] = data.split_off(..4)?.try_into().ok()?;
                Value::Number(u32::from_le_bytes(raw).into())
            }
            _ => return None,
        };
        found.push((tag >> 3, value));
    }
    Some(found)
}

fn number_in(message: &[u8], field: u64) -> Option<u64> {
    fields(message)?.into_iter().find_map(|(id, value)| match value {
        Value::Number(number) if id == field => Some(number),
        _ => None,
    })
}

fn bytes_in(message: &[u8], field: u64) -> Option<&[u8]> {
    fields(message)?.into_iter().find_map(|(id, value)| match value {
        Value::Bytes(bytes) if id == field => Some(bytes),
        _ => None,
    })
}

/// A program code such as `WoW` as a number.
fn fourcc(program: &str) -> u32 {
    program.bytes().fold(0, |code, byte| code << 8 | u32::from(byte))
}

/// One message as it travels: the length of the header, the header, the rest.
fn frame(service: u32, method: u32, token: u32, body: &[u8]) -> Vec<u8> {
    let mut header = Vec::new();
    number(&mut header, 1, 0);
    number(&mut header, 2, method.into());
    number(&mut header, 3, token.into());
    number(&mut header, 5, body.len() as u64);
    fixed32(&mut header, 11, service);
    let mut out = (header.len() as u16).to_be_bytes().to_vec();
    out.extend(header);
    out.extend(body);
    out
}

/// The answer to the request with `token`.
fn answer_frame(token: u32, body: &[u8]) -> Vec<u8> {
    let mut header = Vec::new();
    number(&mut header, 1, RESPONSE);
    number(&mut header, 3, token.into());
    number(&mut header, 5, body.len() as u64);
    let mut out = (header.len() as u16).to_be_bytes().to_vec();
    out.extend(header);
    out.extend(body);
    out
}

/// The answer to the server's echo: the time and the payload it sent, if
/// any, back.
fn echo_answer(request: &[u8]) -> Vec<u8> {
    let mut answer = Vec::new();
    for (field, value) in fields(request).unwrap_or_default() {
        match (field, value) {
            (1, Value::Number(time)) => {
                varint(&mut answer, 1 << 3 | 1);
                answer.extend(time.to_le_bytes());
            }
            (3, Value::Bytes(payload)) => bytes(&mut answer, 2, payload),
            _ => {}
        }
    }
    answer
}

/// What a received message is.
#[derive(Clone, Copy, PartialEq)]
enum Incoming {
    /// The answer to the request with this token, and its error code.
    Answer { token: u64, status: u64 },
    Call { service: u32, method: u32 },
}

/// What a message is, its token, and its body.
fn read_frame(data: &[u8]) -> Option<(Incoming, u32, &[u8])> {
    let (length, rest) = data.split_first_chunk::<2>()?;
    let (header, body) = rest.split_at_checked(u16::from_be_bytes(*length).into())?;
    let field = |id| number_in(header, id).unwrap_or(0);
    let incoming = if field(1) == RESPONSE {
        Incoming::Answer { token: field(3), status: field(6) }
    } else {
        Incoming::Call { service: field(11) as u32, method: field(2) as u32 }
    };
    Some((incoming, field(3) as u32, body))
}

/// What reading the socket once gave.
enum Read {
    Message(Incoming, Vec<u8>),
    /// Something the connection dealt with itself, or that is not a message.
    Nothing,
    /// Nothing within the socket's time limit.
    TimedOut,
}

/// A call the server made, such as a listener's: a friend came online.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerCall {
    /// The service's number: the FNV-1a hash of its full name.
    pub service: u32,
    pub method: u32,
    pub body: Vec<u8>,
}

/// A connection that is signed in as the client.
pub(crate) struct Connection {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    next: u32,
    /// Calls from the server that came while an answer was awaited.
    pending: std::collections::VecDeque<ServerCall>,
    /// When the client last sent the server something.
    last_sent: Instant,
    /// Until the server closes the connection, disconnects the client or
    /// stops answering, or the socket fails.
    open: bool,
    /// The game accounts the sign-in named, each a pair of numbers: the
    /// client's own among them.
    pub game_accounts: Vec<(u64, u64)>,
    /// The code the server disconnected the client with, if it did.
    pub goodbye: Option<u64>,
}

fn trouble(message: impl Into<String>) -> Error {
    Error::LoginServer(message.into())
}

/// Connects to the first address that answers, IPv4 first, within `timeout` overall.
///
/// A resolver can answer with a synthesized NAT64 address this network cannot
/// route to ahead of the native one, so stopping at the first address makes
/// sign-in hang until the timeout on such a network.
fn dial(addresses: &[SocketAddr], timeout: Duration) -> std::io::Result<TcpStream> {
    let deadline = Instant::now() + timeout;
    let ordered = addresses
        .iter()
        .filter(|address| address.is_ipv4())
        .chain(addresses.iter().filter(|address| !address.is_ipv4()));
    let mut last = None;
    for address in ordered {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else { break };
        if left.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(address, left) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no address")))
}

/// The token in an answer. The error says no more than its form.
fn token_in(answer: &[u8], program: &str) -> Result<GameToken, Error> {
    let token = bytes_in(answer, 1).unwrap_or_default();
    str::from_utf8(token).ok().and_then(GameToken::parse).ok_or_else(|| {
        let is_text = token.iter().all(u8::is_ascii_graphic);
        let form = if is_text { "characters" } else { "bytes that are not text" };
        trouble(format!("no login for {program} in the answer: {} {form}", token.len()))
    })
}

/// Whether the server of `region` can be reached and talks to openbnet.
pub(crate) fn reach(region: &str) -> Result<(), Error> {
    Connection::open(region).map(|_| ())
}

/// What the server says to a token.
pub(crate) enum Verdict {
    /// Signed in, to the account with this number.
    SignedIn(Option<u64>),
    /// It wants a new token from the sign-in page.
    Refused,
    /// It wants the user to see this page of the sign-in site first.
    Checkpoint(String),
}

impl Connection {
    /// Connects to the server of `region`, such as `us`, as the client.
    pub fn open(region: &str) -> Result<Connection, Error> {
        let host = format!("{region}.actual.battle.net");
        let mut connection = Connection::connect(&host)?;
        let mut connect = Vec::new();
        number(&mut connect, 3, 1);
        connection.call(CONNECTION, CONNECT, &connect)?;

        let version = concat!("openbattlenet ", env!("CARGO_PKG_VERSION"));
        let mut logon = Vec::new();
        bytes(&mut logon, 1, client::PROGRAM.as_bytes());
        bytes(&mut logon, 2, b"Wn64");
        bytes(&mut logon, 3, openbnet_core::locale::current().code.as_bytes());
        bytes(&mut logon, 5, version.as_bytes());
        number(&mut logon, 6, 1);
        number(&mut logon, 7, 0);
        number(&mut logon, 10, 1);
        bytes(&mut logon, 14, version.as_bytes());
        connection.call(AUTHENTICATION, LOGON, &logon)?;
        connection.wait_for(&[CHALLENGE])?;
        Ok(connection)
    }

    /// Signs in with a renewed checkpoint token, reopening the connection once
    /// if the previous socket closed while the user completed the checkpoint.
    pub(crate) fn sign_in_after_checkpoint(
        &mut self,
        region: &str,
        token: &GameToken,
    ) -> Result<Verdict, Error> {
        match self.sign_in(token) {
            Err(_) if !self.is_open() => {
                *self = Connection::open(region)?;
                self.sign_in(token)
            }
            other => other,
        }
    }

    /// Signs in with a token from the sign-in page of the client.
    pub fn sign_in(&mut self, token: &GameToken) -> Result<Verdict, Error> {
        let mut verify = Vec::new();
        bytes(&mut verify, 1, token.secret().as_bytes());
        self.call(AUTHENTICATION, VERIFY_WEB_CREDENTIALS, &verify)?;
        let (call, body) = self.wait_for(&[LOGON_COMPLETE, CHALLENGE])?;
        if call == CHALLENGE {
            let page = bytes_in(&body, 3).and_then(|url| str::from_utf8(url).ok());
            return Ok(match page {
                Some(url) if url.contains("/login/challenge/") => {
                    Verdict::Checkpoint(url.to_owned())
                }
                _ => Verdict::Refused,
            });
        }
        match number_in(&body, 1) {
            None | Some(0) => {}
            Some(TOKEN_NOT_FOUND) => return Ok(Verdict::Refused),
            Some(code) => return Err(trouble(format!("sign-in refused with code {code}"))),
        }
        // An account is a pair of numbers, the second of which is its own.
        let account = bytes_in(&body, 2).and_then(|entity| number_in(entity, 2));
        self.game_accounts = fields(&body)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(field, value)| match value {
                Value::Bytes(entity) if field == 3 => {
                    Some((number_in(entity, 1)?, number_in(entity, 2)?))
                }
                _ => None,
            })
            .collect();
        Ok(Verdict::SignedIn(account))
    }

    fn connect(host: &str) -> Result<Connection, Error> {
        let failed = |error: tungstenite::Error| trouble(error.to_string());
        let mut request = format!("wss://{host}:{PORT}/").into_client_request().map_err(failed)?;
        request
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", HeaderValue::from_static("v1.rpc.battle.net"));
        let addresses: Vec<SocketAddr> = std::net::ToSocketAddrs::to_socket_addrs(&(host, PORT))
            .map_err(|error| trouble(error.to_string()))?
            .collect();
        if addresses.is_empty() {
            return Err(trouble("no address"));
        }
        let stream = dial(&addresses, TIMEOUT)
            .and_then(|stream| {
                // All of a greeting may take this long: one cut short cannot
                // be taken up again.
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                Ok((stream.try_clone()?, stream))
            })
            .map_err(|error| trouble(error.to_string()))?;
        let (same, stream) = stream;
        let (socket, _) = tungstenite::client_tls(request, stream)
            .map_err(|error| trouble(error.to_string()))?;
        same.set_read_timeout(Some(POLL)).map_err(|error| trouble(error.to_string()))?;
        let pending = Default::default();
        let game_accounts = Vec::new();
        Ok(Connection { socket, next: 0, pending, last_sent: Instant::now(), open: true, game_accounts, goodbye: None })
    }

    /// A token that signs the game `program` in. Newer games, such as
    /// Warcraft II: Remastered, are refused one by the first service and
    /// have to be asked for at the second.
    pub fn game_token(&mut self, program: &str) -> Result<GameToken, Error> {
        let mut request = Vec::new();
        fixed32(&mut request, 1, fourcc(program));
        match self.call(AUTHENTICATION, GENERATE_WEB_CREDENTIALS, &request) {
            Ok(answer) => return token_in(&answer, program),
            Err(error) if !error.is_refusal() || !self.open => return Err(error),
            Err(_) => {}
        }
        let mut request = Vec::new();
        number(&mut request, 1, fourcc(program).into());
        let answer = self.call(AUTHENTICATION_2, GENERATE_AUTH_TOKEN, &request);
        let answer = answer.map_err(|error| match error {
            Error::LoginServer(message) => trouble(format!("{message}, by the newer service too")),
            error => error,
        })?;
        token_in(&answer, program)
    }

    /// The next call from the server: one kept from earlier, or one that
    /// comes within the socket's time limit. `None` if none came.
    /// Tells the server the client is still there, when it has said nothing
    /// for a while.
    pub fn next_call(&mut self) -> Result<Option<ServerCall>, Error> {
        self.next_call_within(TIMEOUT)
    }

    /// [`Connection::next_call`], waiting no longer than `wait`, give or take
    /// [`POLL`]: so that whoever reads also gets to send soon.
    pub fn next_call_within(&mut self, wait: Duration) -> Result<Option<ServerCall>, Error> {
        if let Some(call) = self.pending.pop_front() {
            return Ok(Some(call));
        }
        self.check_open()?;
        let start = Instant::now();
        loop {
            if self.last_sent.elapsed() >= KEEP_ALIVE_EVERY {
                self.send(CONNECTION, KEEP_ALIVE, &[])?;
            }
            match self.read()? {
                Read::Message(Incoming::Call { service, method }, body) => {
                    return Ok(Some(ServerCall { service, method, body }));
                }
                // An answer nobody waits for any more, or the echo answered.
                Read::Message(Incoming::Answer { .. }, _) | Read::Nothing => {}
                Read::TimedOut => {}
            }
            if start.elapsed() >= wait {
                return Ok(None);
            }
        }
    }

    /// Reads one message, and deals with those the connection deals with
    /// itself: answers the server's echo, and ends at its goodbye.
    fn read(&mut self) -> Result<Read, Error> {
        let data = match self.socket.read() {
            Ok(Message::Binary(data)) if data.len() <= MAX_MESSAGE => data,
            Ok(Message::Close(_)) => {
                return Err(self.drop_with("the server closed the connection"));
            }
            Ok(_) => return Ok(Read::Nothing),
            // A signal interrupts a read with a timeout instead of letting
            // it go on.
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(Read::TimedOut);
            }
            Err(error) => return Err(self.drop_with(error.to_string())),
        };
        let Some((incoming, token, body)) = read_frame(&data) else {
            return Err(self.drop_with("unreadable message"));
        };
        match incoming {
            Incoming::Call { service: CONNECTION, method: FORCE_DISCONNECT } => {
                let code = number_in(body, 1).unwrap_or(0);
                self.goodbye = Some(code);
                Err(self.drop_with(format!("disconnected with code {code}")))
            }
            Incoming::Call { service: CONNECTION, method: ECHO } => {
                self.write(answer_frame(token, &echo_answer(body)))?;
                Ok(Read::Nothing)
            }
            incoming => Ok(Read::Message(incoming, body.to_vec())),
        }
    }

    /// Whether the connection still works: false once the server closed it,
    /// disconnected the client or stopped answering, or the socket failed.
    /// A closed connection stays closed; open a new one.
    pub fn is_open(&self) -> bool {
        self.open
    }

    fn check_open(&self) -> Result<(), Error> {
        match self.open {
            true => Ok(()),
            false => Err(trouble("the connection is closed")),
        }
    }

    /// Marks the connection closed, with what closed it.
    fn drop_with(&mut self, message: impl Into<String>) -> Error {
        self.open = false;
        trouble(message)
    }

    /// Sends a request that is not answered, and returns its token.
    pub fn send(&mut self, service: u32, method: u32, body: &[u8]) -> Result<u32, Error> {
        self.check_open()?;
        let token = self.next;
        self.next = self.next.wrapping_add(1);
        self.write(frame(service, method, token, body))?;
        Ok(token)
    }

    fn write(&mut self, data: Vec<u8>) -> Result<(), Error> {
        if let Err(error) = self.socket.send(Message::binary(data)) {
            return Err(self.drop_with(error.to_string()));
        }
        self.last_sent = Instant::now();
        Ok(())
    }

    /// Sends a request and waits for its answer.
    pub fn call(&mut self, service: u32, method: u32, body: &[u8]) -> Result<Vec<u8>, Error> {
        let token = self.send(service, method, body)?;
        self.receive(|incoming| match incoming {
            Incoming::Answer { token: of, status } if *of == u64::from(token) => Some(*status),
            _ => None,
        })
        .map(|(_, body)| body)
    }

    /// Waits for one of the `wanted` calls.
    fn wait_for(&mut self, wanted: &[Incoming]) -> Result<(Incoming, Vec<u8>), Error> {
        self.receive(|incoming| wanted.contains(incoming).then_some(0))
    }

    /// The first message `wanted` gives an error code of, if
    /// that is zero. Skips the others.
    fn receive(
        &mut self,
        wanted: impl Fn(&Incoming) -> Option<u64>,
    ) -> Result<(Incoming, Vec<u8>), Error> {
        let start = Instant::now();
        while start.elapsed() < TIMEOUT {
            let (incoming, body) = match self.read()? {
                Read::Message(incoming, body) => (incoming, body),
                Read::Nothing | Read::TimedOut => continue,
            };
            match wanted(&incoming) {
                Some(0) => return Ok((incoming, body)),
                Some(code) => return Err(trouble(format!("refused with code {code}"))),
                None => {}
            }
            // Kept for whoever reads the server's calls.
            if let Incoming::Call { service, method } = incoming {
                self.pending.push_back(ServerCall { service, method, body });
            }
        }
        Err(self.drop_with("no answer"))
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_codes() {
        // As in the title ids of the account site.
        assert_eq!(fourcc("WoW"), 5_730_135);
    }

    #[test]
    fn fields_survive_the_way() {
        let mut message = Vec::new();
        number(&mut message, 1, 300);
        bytes(&mut message, 2, b"text");
        fixed32(&mut message, 3, 0xBBDA_171F);
        assert_eq!(number_in(&message, 1), Some(300));
        assert_eq!(bytes_in(&message, 2), Some(b"text".as_slice()));
        assert_eq!(number_in(&message, 3), Some(0xBBDA_171F));
        assert_eq!(number_in(&message, 4), None);
        for end in 1..message.len() {
            // Must not panic, whatever it says.
            let _ = fields(&message[..end]);
        }
    }

    #[test]
    fn frames_tell_answers_from_calls() {
        let data = frame(CHALLENGE_LISTENER, ON_EXTERNAL_CHALLENGE, 3, b"body");
        let (incoming, token, body) = read_frame(&data).unwrap();
        assert_eq!(token, 3);
        let expected =
            Incoming::Call { service: CHALLENGE_LISTENER, method: ON_EXTERNAL_CHALLENGE };
        assert!(incoming == expected && body == b"body");

        let mut header = Vec::new();
        number(&mut header, 1, RESPONSE);
        number(&mut header, 3, 7);
        number(&mut header, 6, 28);
        let mut data = (header.len() as u16).to_be_bytes().to_vec();
        data.extend(header);
        let (incoming, _, body) = read_frame(&data).unwrap();
        assert!(incoming == Incoming::Answer { token: 7, status: 28 } && body.is_empty());
        assert!(read_frame(&[0]).is_none() && read_frame(&[0, 9, 1]).is_none());
    }

    #[test]
    fn echoes_are_answered_with_what_they_carried() {
        let mut request = Vec::new();
        varint(&mut request, 1 << 3 | 1);
        request.extend(42u64.to_le_bytes());
        bytes(&mut request, 3, b"payload");
        let answer = echo_answer(&request);
        assert_eq!(number_in(&answer, 1), Some(42));
        assert_eq!(bytes_in(&answer, 2), Some(b"payload".as_slice()));
        assert!(echo_answer(&[]).is_empty());

        let data = answer_frame(9, &answer);
        let (incoming, token, body) = read_frame(&data).unwrap();
        assert!(incoming == Incoming::Answer { token: 9, status: 0 });
        assert!(token == 9 && body == answer);
    }

    /// A connection to a made-up server on this computer, and the server's
    /// end of it. The connection waits for messages for `patience`.
    fn on_this_computer(patience: Duration) -> (Connection, WebSocket<TcpStream>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            tungstenite::accept(listener.accept().unwrap().0).unwrap()
        });
        let stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(patience)).unwrap();
        let url = format!("ws://{address}/");
        let (socket, _) = tungstenite::client(url, MaybeTlsStream::Plain(stream)).unwrap();
        let pending = Default::default();
        let connection =
            Connection {
                socket,
                next: 0,
                pending,
                last_sent: Instant::now(),
                open: true,
                game_accounts: Vec::new(),
                goodbye: None,
            };
        (connection, server.join().unwrap())
    }

    /// The next message the server's end reads: what it is, and its token.
    fn read_by_server(server: &mut WebSocket<TcpStream>) -> (Incoming, u32) {
        let data = server.read().unwrap().into_data();
        let (incoming, token, _) = read_frame(&data).unwrap();
        (incoming, token)
    }

    #[test]
    fn the_servers_echo_is_answered_while_waiting_for_calls() {
        let (mut connection, mut server) = on_this_computer(Duration::from_secs(5));
        server.send(Message::binary(frame(CONNECTION, ECHO, 41, &[]))).unwrap();
        server.send(Message::binary(frame(CHALLENGE_LISTENER, 9, 42, b"x"))).unwrap();
        // The echo is answered and not handed on; the call after it is.
        let call = connection.next_call().unwrap().unwrap();
        assert!(call.service == CHALLENGE_LISTENER && call.method == 9);
        let answer = read_by_server(&mut server);
        assert!(answer == (Incoming::Answer { token: 41, status: 0 }, 41));
        assert!(connection.is_open());
    }

    #[test]
    fn the_servers_echo_is_answered_while_waiting_for_an_answer() {
        let (mut connection, mut server) = on_this_computer(Duration::from_secs(5));
        let asker = std::thread::spawn(move || {
            let answer = connection.call(CONNECTION, CONNECT, &[]);
            (answer, connection)
        });
        let (request, token) = read_by_server(&mut server);
        assert!(request == Incoming::Call { service: CONNECTION, method: CONNECT });
        server.send(Message::binary(frame(CONNECTION, ECHO, 77, &[]))).unwrap();
        let echo = read_by_server(&mut server);
        assert!(echo == (Incoming::Answer { token: 77, status: 0 }, 77));
        server.send(Message::binary(answer_frame(token, b"done"))).unwrap();
        let (answer, connection) = asker.join().unwrap();
        assert_eq!(answer.unwrap(), b"done");
        assert!(connection.pending.is_empty(), "the echo is not kept for others");
    }

    #[test]
    fn a_quiet_connection_says_it_is_still_there() {
        let (mut connection, mut server) = on_this_computer(Duration::from_millis(50));
        connection.last_sent = Instant::now() - KEEP_ALIVE_EVERY;
        server.get_mut().set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert!(connection.next_call().unwrap().is_none());
        let keep_alive = read_by_server(&mut server).0;
        assert!(keep_alive == Incoming::Call { service: CONNECTION, method: KEEP_ALIVE });
        assert!(connection.last_sent.elapsed() < KEEP_ALIVE_EVERY);
    }

    #[test]
    fn newer_games_are_asked_for_at_the_newer_service() {
        let (mut connection, mut server) = on_this_computer(Duration::from_secs(5));
        let asker = std::thread::spawn(move || {
            [connection.game_token("W2R"), connection.game_token("W1R")]
        });
        let refuse = |token: u32| {
            let mut header = Vec::new();
            number(&mut header, 1, RESPONSE);
            number(&mut header, 3, token.into());
            number(&mut header, 6, 3);
            let mut data = (header.len() as u16).to_be_bytes().to_vec();
            data.extend(header);
            Message::binary(data)
        };
        let older = Incoming::Call { service: AUTHENTICATION, method: GENERATE_WEB_CREDENTIALS };
        let newer = Incoming::Call { service: AUTHENTICATION_2, method: GENERATE_AUTH_TOKEN };

        let (asked, token) = read_by_server(&mut server);
        assert!(asked == older);
        server.send(refuse(token)).unwrap();
        let data = server.read().unwrap().into_data();
        let (asked, token, body) = read_frame(&data).unwrap();
        assert!(asked == newer && number_in(body, 1) == Some(5_714_514));
        let mut answer = Vec::new();
        bytes(&mut answer, 1, b"US-0123456789abcdef");
        server.send(Message::binary(answer_frame(token, &answer))).unwrap();

        for wanted in [older, newer] {
            let (asked, token) = read_by_server(&mut server);
            assert!(asked == wanted);
            server.send(refuse(token)).unwrap();
        }
        let [first, second] = asker.join().unwrap();
        assert_eq!(first.unwrap().secret(), "US-0123456789abcdef");
        assert!(second.unwrap_err().is_refusal(), "the game is started without a login");
    }

    #[test]
    fn an_answer_without_a_usable_login_is_not_shown() {
        let mut answer = Vec::new();
        bytes(&mut answer, 1, b"secret!");
        let error = token_in(&answer, "W2R").unwrap_err().to_string();
        assert!(error.contains("7 characters") && !error.contains("secret"));
    }

    #[test]
    fn a_goodbye_closes_the_connection_for_good() {
        let (mut connection, mut server) = on_this_computer(Duration::from_secs(5));
        let mut goodbye = Vec::new();
        number(&mut goodbye, 1, 3020);
        server.send(Message::binary(frame(CONNECTION, FORCE_DISCONNECT, 1, &goodbye))).unwrap();
        assert!(connection.next_call().is_err());
        assert!(!connection.is_open());
        assert_eq!(connection.goodbye, Some(3020));
        assert!(connection.call(CONNECTION, CONNECT, &[]).is_err(), "stays closed");
    }

    #[test]
    fn token_not_found_is_refused() {
        let (mut connection, mut server) = on_this_computer(Duration::from_secs(5));
        let token = GameToken::new("US-0123456789abcdef0123456789abcdef-1".to_owned());
        let client = std::thread::spawn(move || connection.sign_in(&token));
        let (asked, rpc_token) = read_by_server(&mut server);
        let verify = Incoming::Call { service: AUTHENTICATION, method: VERIFY_WEB_CREDENTIALS };
        assert!(asked == verify);
        server.send(Message::binary(answer_frame(rpc_token, &[]))).unwrap();
        let mut body = Vec::new();
        number(&mut body, 1, TOKEN_NOT_FOUND);
        let complete = frame(AUTHENTICATION_LISTENER, ON_LOGON_COMPLETE, 1, &body);
        server.send(Message::binary(complete)).unwrap();
        assert!(matches!(client.join().unwrap().unwrap(), Verdict::Refused));
    }

    #[test]
    fn dial_reaches_past_a_dead_first_address() {
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let live = listener.local_addr().unwrap();
        let dead = {
            let taken = TcpListener::bind("127.0.0.1:0").unwrap();
            taken.local_addr().unwrap()
        };
        let stream = dial(&[dead, live], Duration::from_secs(5)).unwrap();
        assert_eq!(stream.peer_addr().unwrap(), live);
    }

    #[test]
    fn dial_reports_the_last_address_when_none_answer() {
        use std::net::TcpListener;

        let dead = {
            let taken = TcpListener::bind("127.0.0.1:0").unwrap();
            taken.local_addr().unwrap()
        };
        assert!(dial(&[dead], Duration::from_millis(200)).is_err());
        assert!(dial(&[], Duration::from_millis(200)).is_err());
    }

    #[test]
    #[ignore = "uses the network, without an account"]
    fn the_server_can_be_reached() {
        for _ in 0..3 {
            reach("us").unwrap();
        }
    }

    #[test]
    #[ignore = "uses the network, without an account"]
    fn the_server_refuses_a_made_up_token() {
        let token = GameToken::new("US-00000000000000000000000000000000-1".to_owned());
        let mut connection = Connection::open("us").unwrap();
        assert!(matches!(connection.sign_in(&token).unwrap(), Verdict::Refused));
    }
}
