// SPDX-License-Identifier: GPL-3.0-or-later
//! The JSON lines between the launcher and the helper.
//!
//! The helper is started as `openbnet-webpane --frames FD`, where `FD` is
//! the inherited shared memory of [`crate::shm`], and talks over standard
//! input and output. Every message is one JSON object on one line:
//! [`Command`]s go in, [`Message`]s come out, and diagnostics go to standard
//! error without cookie values or query strings.
//!
//! The first command is `open`. It carries the address and the cookies, so
//! that neither is ever on a command line or in the environment. The helper
//! answers `ready`, then reports what happens until it gets `close` or its
//! input ends, which is also how it notices that the launcher is gone.
//!
//! `frame` only says that there is something new in the shared memory. It
//! is sent once until the launcher has looked, so a slow launcher has at
//! most one waiting.

use serde::{Deserialize, Serialize};

use crate::{Cookie, Menu, Rect, Wish};

/// Bits of `mods` in input commands.
pub mod mods {
    pub const CONTROL: u32 = 1;
    pub const SHIFT: u32 = 2;
    pub const ALT: u32 = 4;
    pub const SUPER: u32 = 8;
    pub const CAPS_LOCK: u32 = 16;
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Open {
        url: String,
        width: u32,
        height: u32,
        scale: f64,
        /// How large the page is in its view; 1 is the normal size, and
        /// `None` leaves it to [`crate::policy::zoom`].
        zoom: Option<f64>,
        cookies: Vec<Cookie>,
        /// Lets plain HTTP to this machine in, for tests.
        #[serde(default)]
        loopback: bool,
    },
    Resize { width: u32, height: u32, scale: f64 },
    /// The pointer, in the page's logical pixels.
    Move { x: f64, y: f64, mods: u32 },
    /// `button` is 1 for the left, 2 for the middle, 3 for the right one.
    Button { pressed: bool, button: u32, x: f64, y: f64, mods: u32 },
    Leave,
    /// Wheel notches, or pixels if `precise`. Positive moves the content
    /// down and to the right, as a wheel turned away from the user does.
    Scroll { x: f64, y: f64, dx: f64, dy: f64, precise: bool, stop: bool, mods: u32 },
    /// An X keysym, and the XKB key code (the kernel's plus 8) or 0.
    Key { pressed: bool, keysym: u32, code: u32, mods: u32 },
    Commit { text: String },
    /// Text still being composed; `cursor` is a byte offset into it.
    Preedit { text: String, cursor: u32 },
    Focus { on: bool },
    Navigate { url: String },
    Back,
    Forward,
    Reload,
    Stop,
    Copy,
    Cut,
    SelectAll,
    Paste { text: String },
    Choose { index: Option<u32> },
    Visible { on: bool },
    Close,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Message {
    Ready { engine: String },
    Frame,
    Title { title: String },
    Url { url: String },
    Loading { on: bool },
    Cursor { name: String },
    History { back: bool, forward: bool },
    External { url: String },
    /// What the publisher's home page asks of the client around it.
    Wish { wish: Wish },
    Failed { text: String },
    /// The page (or a `copy` or `cut`) put text on the clipboard.
    Copied { text: String },
    /// A text field has the focus (`area` is its caret), or none has.
    TextInput { area: Option<Rect> },
    Menu { menu: Menu },
    MenuClosed,
    /// From a newer helper; skipped.
    #[serde(other)]
    Other,
}

/// One line, with its line break.
pub fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    // These types hold nothing JSON cannot express.
    let mut line = serde_json::to_vec(message).expect("messages are plain data");
    line.push(b'\n');
    line
}

/// `None` for anything that is not a message. The reason is dropped on
/// purpose: it may quote the line, which may hold a cookie.
pub fn decode<'a, T: Deserialize<'a>>(line: &'a [u8]) -> Option<T> {
    serde_json::from_slice(line).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_single_lines() {
        let command = Command::Paste { text: "a\nb\u{2028}\"c".into() };
        let line = encode(&command);
        assert_eq!(line.iter().filter(|&&byte| byte == b'\n').count(), 1);
        assert!(decode::<Command>(&line) == Some(command));
        assert!(decode::<Command>(b"{\"cmd\":\"leave\"}") == Some(Command::Leave));
        assert!(decode::<Command>(b"{\"cmd\":\"run_script\"}").is_none());
        assert!(decode::<Command>(b"nonsense").is_none());
    }

    #[test]
    fn unknown_messages_are_skipped() {
        assert_eq!(decode::<Message>(b"{\"event\":\"frame\"}"), Some(Message::Frame));
        assert_eq!(decode::<Message>(b"{\"event\":\"new\",\"x\":1}"), Some(Message::Other));
        assert_eq!(decode::<Message>(b"[]"), None);
    }
}
