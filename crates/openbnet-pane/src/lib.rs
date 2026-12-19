// SPDX-License-Identifier: GPL-3.0-or-later
//! Web pages inside the launcher's own window.
//!
//! A [`Pane`] is one page, rendered off screen by the `openbnet-webpane`
//! helper program. This crate starts the helper, hands out its frames as
//! plain pixels and takes the input meant for the page. It knows nothing
//! about GUI toolkits and does not link the web engine: without the helper
//! installed, [`Pane::open`] says [`Error::NotInstalled`] and the rest of
//! the launcher goes on working. `examples/pane.rs` holds an iced widget.
//!
//! # Use
//!
//! ```no_run
//! use openbnet_pane::{Event, Options, Pane};
//!
//! let (pane, events) = Pane::open(Options::new("https://shop.battle.net/", (1280, 800)))?;
//! for event in events {
//!     match event {
//!         Event::Frame => {
//!             if let Some(frame) = pane.frame() {
//!                 let (_size, _pixels) = (frame.size(), frame.rgba());
//!             }
//!         }
//!         Event::External(_url) => { /* open the user's browser */ }
//!         Event::Closed => break,
//!         _ => {}
//!     }
//! }
//! # Ok::<(), openbnet_pane::Error>(())
//! ```
//!
//! No method waits for the helper, so all of them are fine to call from a
//! window's event loop. Positions are in logical pixels from the pane's top
//! left corner; frames are in physical ones, `scale` times as many.
//!
//! # What the pane lets a page do
//!
//! Only pages on `battle.net`, `blizzard.com` and their sub-domains fill
//! the pane, and only over HTTPS. Links and popups that lead elsewhere
//! arrive as [`Event::External`] instead. Frames within a page may come
//! from any HTTPS host, as payment and captcha providers need. Permission
//! requests, downloads, file choosers and the inspector are off, and there
//! is no way to run a script from here. Cookies and everything else a page
//! stores live in the helper's memory and are gone when the pane closes.

mod helper;
mod key;
#[doc(hidden)]
pub mod policy;
#[doc(hidden)]
pub mod shm;
#[doc(hidden)]
pub mod wire;

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use serde::{Deserialize, Serialize};

pub use helper::{WEBPANE_PROGRAM, WEBPANE_VARIABLE};
pub use key::{Key, keysym_for_char};
pub use shm::{Frame, Frames};

use wire::{Command, Message};

/// A cookie to give the page. Only those of `battle.net`, `blizzard.com`
/// and their sub-domains are accepted.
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
}

/// Cookie values are credentials, so they never appear in debug output.
impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookie")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .field("domain", &self.domain)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// How to open a [`Pane`].
#[derive(Clone)]
pub struct Options {
    /// The first page. It has to be one the pane may show.
    pub url: String,
    /// In logical pixels.
    pub size: (u32, u32),
    /// Physical pixels per logical one.
    pub scale: f32,
    /// How large the page is drawn; 1 is its normal size. `None` is the
    /// size it has in the official client.
    pub zoom: Option<f64>,
    /// Set before the first page loads.
    pub cookies: Vec<Cookie>,
    /// The helper to use instead of searching for it.
    pub program: Option<PathBuf>,
    /// Passes the helper's standard error on to this process's.
    pub verbose: bool,
    /// Lets plain HTTP to this machine in, for tests.
    #[doc(hidden)]
    pub allow_loopback: bool,
}

impl Options {
    pub fn new(url: impl Into<String>, size: (u32, u32)) -> Options {
        Options {
            url: url.into(),
            size,
            scale: 1.0,
            zoom: None,
            cookies: Vec::new(),
            program: None,
            verbose: false,
            allow_loopback: false,
        }
    }
}

/// The address may carry a token, so it is cut short here too.
impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("url", &policy::redact(&self.url))
            .field("size", &self.size)
            .field("scale", &self.scale)
            .field("zoom", &self.zoom)
            .field("cookies", &self.cookies)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the web pane (the openbnet-webpane program) is not installed")]
    NotInstalled,

    #[error("cannot start {}: {source}", program.display())]
    Launch { program: PathBuf, source: io::Error },

    #[error("{0} is not a page openbnet shows itself")]
    Url(String),

    #[error("cannot share memory with the web pane: {0}")]
    Memory(#[from] io::Error),
}

/// A rectangle; what it is measured in depends on where it is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Which part of a frame differs from an earlier one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Damage {
    None,
    /// In physical pixels, inside the frame; they may overlap.
    Rects(Vec<Rect>),
    Full,
}

/// Something the pane reports.
#[derive(Clone, PartialEq)]
pub enum Event {
    /// There is a newer frame than the last one [`Pane::frame`] gave. Not
    /// repeated until that one is looked at.
    Frame,
    Title(String),
    /// The page's address. May hold tokens; do not log it.
    Url(String),
    Loading(bool),
    Cursor(Cursor),
    /// Whether there is a page to go back or forward to.
    History { back: bool, forward: bool },
    /// A page for the user's browser: always an `https` address.
    External(String),
    /// Something to do that the page leaves to the launcher.
    Wish(Wish),
    /// A page could not be loaded, or the web engine stopped; the text says
    /// why. The pane still works, and [`Pane::reload`] tries again, unless
    /// [`Event::Closed`] follows.
    Failed(String),
    /// Text for the desktop's clipboard, after the user copied it.
    Copied(String),
    /// Whether the page wants text, and if so where its caret is (in
    /// logical pixels), for the input method's window.
    TextInput(Option<Rect>),
    /// The page opened a drop-down list, which is the launcher's to draw.
    /// Answer with [`Pane::choose`].
    Menu(Menu),
    /// The page closed that list itself.
    MenuClosed,
    /// The helper is gone, and this is the last event.
    Closed,
}

/// What the publisher's home page leaves to the client it is made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wish {
    /// Show a game: its ID in the publisher's catalog, and a number where one
    /// game has several versions.
    Game { code: String, edition: Option<u64> },
    Library,
    /// The user said to be old enough for mature content.
    OfAge,
    /// Show a web page: always an `https` address.
    Open(String),
    /// Open a page of the publisher's in the browser, signed in: a link the
    /// shop marks as leading out of the client.
    OpenSignedIn(String),
}

/// Addresses and copied text can be private, so debug output leaves them
/// out.
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Frame => f.write_str("Frame"),
            Event::Title(title) => f.debug_tuple("Title").field(title).finish(),
            Event::Url(url) => f.debug_tuple("Url").field(&policy::redact(url)).finish(),
            Event::Loading(on) => f.debug_tuple("Loading").field(on).finish(),
            Event::Cursor(cursor) => f.debug_tuple("Cursor").field(cursor).finish(),
            Event::History { back, forward } => f
                .debug_struct("History")
                .field("back", back)
                .field("forward", forward)
                .finish(),
            Event::External(url) => {
                f.debug_tuple("External").field(&policy::redact(url)).finish()
            }
            Event::Wish(_) => f.write_str("Wish"),
            Event::Failed(text) => f.debug_tuple("Failed").field(text).finish(),
            Event::Copied(_) => f.write_str("Copied(<redacted>)"),
            Event::TextInput(area) => f.debug_tuple("TextInput").field(area).finish(),
            Event::Menu(menu) => f.debug_tuple("Menu").field(menu).finish(),
            Event::MenuClosed => f.write_str("MenuClosed"),
            Event::Closed => f.write_str("Closed"),
        }
    }
}

/// A drop-down list (`<select>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    /// The field it belongs to, in logical pixels.
    pub area: Rect,
    pub items: Vec<MenuItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
    /// A heading over the items that follow, not a choice.
    pub heading: bool,
}

/// The pointer's shape, after CSS's `cursor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cursor {
    Default,
    Hidden,
    Pointer,
    Text,
    VerticalText,
    Crosshair,
    Help,
    Progress,
    Wait,
    Move,
    Grab,
    Grabbing,
    NotAllowed,
    Copy,
    Alias,
    Cell,
    ZoomIn,
    ZoomOut,
    /// Both ways sideways.
    ResizeHorizontal,
    ResizeVertical,
    /// From the bottom left to the top right.
    ResizeRising,
    /// From the top left to the bottom right.
    ResizeFalling,
}

impl Cursor {
    fn from_css(name: &str) -> Cursor {
        match name {
            "none" => Cursor::Hidden,
            "pointer" => Cursor::Pointer,
            "text" => Cursor::Text,
            "vertical-text" => Cursor::VerticalText,
            "crosshair" => Cursor::Crosshair,
            "help" => Cursor::Help,
            "progress" => Cursor::Progress,
            "wait" => Cursor::Wait,
            "move" | "all-scroll" => Cursor::Move,
            "grab" => Cursor::Grab,
            "grabbing" => Cursor::Grabbing,
            "not-allowed" | "no-drop" => Cursor::NotAllowed,
            "copy" => Cursor::Copy,
            "alias" => Cursor::Alias,
            "cell" => Cursor::Cell,
            "zoom-in" => Cursor::ZoomIn,
            "zoom-out" => Cursor::ZoomOut,
            "e-resize" | "w-resize" | "ew-resize" | "col-resize" => Cursor::ResizeHorizontal,
            "n-resize" | "s-resize" | "ns-resize" | "row-resize" => Cursor::ResizeVertical,
            "ne-resize" | "sw-resize" | "nesw-resize" => Cursor::ResizeRising,
            "nw-resize" | "se-resize" | "nwse-resize" => Cursor::ResizeFalling,
            _ => Cursor::Default,
        }
    }
}

/// Modifier keys held during an input event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Modifiers {
    fn bits(self) -> u32 {
        [
            (self.control, wire::mods::CONTROL),
            (self.shift, wire::mods::SHIFT),
            (self.alt, wire::mods::ALT),
            (self.logo, wire::mods::SUPER),
        ]
        .iter()
        .fold(0, |bits, (held, bit)| if *held { bits | bit } else { bits })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// How far to scroll. Positive values reveal what is above or to the left,
/// as a wheel turned away from the user does (and as iced has it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    /// Notches of a wheel.
    Lines { x: f64, y: f64 },
    /// Pixels, from a touchpad.
    Pixels { x: f64, y: f64 },
    /// The fingers left the touchpad. Optional.
    End,
}

/// Whether the helper program is there, for deciding up front between the
/// pane and the user's browser. It may still fail to start, if the web
/// engine's library is missing: then [`Event::Failed`] and
/// [`Event::Closed`] are all that comes.
pub fn is_installed() -> bool {
    find_helper().is_ok()
}

fn find_helper() -> Result<PathBuf, Error> {
    helper::find(
        std::env::var_os(WEBPANE_VARIABLE).as_deref(),
        std::env::current_exe().ok().as_deref(),
        std::env::var_os("PATH").as_deref(),
    )
}

/// One web page off screen. Dropping it closes it.
pub struct Pane {
    frames: Frames,
    outbox: helper::Outbox,
    process: Option<helper::Process>,
    closing: Arc<AtomicBool>,
    loopback: bool,
}

impl fmt::Debug for Pane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pane").field("process", &self.process_id()).finish_non_exhaustive()
    }
}

impl Pane {
    /// Starts the helper and has it load the page. Returns at once; what
    /// goes wrong later comes as an event.
    pub fn open(options: Options) -> Result<(Pane, Receiver<Event>), Error> {
        let loopback = options.allow_loopback;
        let url = page_address(&options.url, loopback)?;
        let program = match options.program {
            Some(program) => program,
            None => find_helper()?,
        };
        let memory = shm::create()?;
        let frames = Frames::new(&memory)?;
        let (process, pipes) = helper::Process::spawn(&program, &memory)?;

        let outbox = helper::Outbox::start(pipes.stdin);
        let mut cookies = options.cookies;
        cookies.retain(|cookie| policy::cookie(cookie, loopback));
        let (width, height, scale) = measures(options.size, options.scale);
        let zoom = options.zoom.filter(|zoom| zoom.is_finite());
        let zoom = zoom.map(|zoom| zoom.clamp(0.25, 4.0));
        outbox.push(Command::Open { url, width, height, scale, zoom, cookies, loopback });

        let closing = Arc::new(AtomicBool::new(false));
        let (sender, events) = mpsc::channel();
        let ours = closing.clone();
        let verbose = options.verbose;
        thread::spawn(move || {
            let words = thread::spawn(move || helper::last_words(pipes.stderr, verbose));
            let mut ready = false;
            helper::read_messages(pipes.stdout, |message| {
                ready |= matches!(message, Message::Ready { .. });
                if let Some(event) = event(message) {
                    // Nobody listening is fine; the pane may still be drawn.
                    let _ = sender.send(event);
                }
            });
            if !ours.load(Ordering::Relaxed) {
                let what = if ready { "stopped" } else { "could not start" };
                let words = words.join().unwrap_or_default();
                let text = match words.as_str() {
                    "" => format!("the web pane {what}"),
                    words => format!("the web pane {what}: {words}"),
                };
                let _ = sender.send(Event::Failed(text));
            }
            let _ = sender.send(Event::Closed);
        });
        Ok((Pane { frames, outbox, process: Some(process), closing, loopback }, events))
    }

    /// The newest frame, or `None` before the first one. See
    /// [`Frames::latest`].
    pub fn frame(&self) -> Option<Frame<'_>> {
        self.frames.latest()
    }

    /// The frames on their own, for a widget that outlives a borrow.
    pub fn frames(&self) -> Frames {
        self.frames.clone()
    }

    /// The helper's process id, for diagnostics.
    pub fn process_id(&self) -> Option<u32> {
        self.process.as_ref().map(helper::Process::id)
    }

    /// `size` is in logical pixels.
    pub fn resize(&self, size: (u32, u32), scale: f32) {
        let (width, height, scale) = measures(size, scale);
        self.outbox.push(Command::Resize { width, height, scale });
    }

    pub fn pointer_moved(&self, x: f64, y: f64, modifiers: Modifiers) {
        self.outbox.push(Command::Move { x, y, mods: modifiers.bits() });
    }

    pub fn pointer_button(
        &self,
        button: Button,
        pressed: bool,
        (x, y): (f64, f64),
        modifiers: Modifiers,
    ) {
        let button = match button {
            Button::Left => 1,
            Button::Middle => 2,
            Button::Right => 3,
        };
        self.outbox.push(Command::Button { pressed, button, x, y, mods: modifiers.bits() });
    }

    pub fn pointer_left(&self) {
        self.outbox.push(Command::Leave);
    }

    pub fn scroll(&self, scroll: Scroll, (x, y): (f64, f64), modifiers: Modifiers) {
        let (dx, dy, precise, stop) = match scroll {
            Scroll::Lines { x, y } => (x, y, false, false),
            Scroll::Pixels { x, y } => (x, y, true, false),
            Scroll::End => (0.0, 0.0, true, true),
        };
        let mods = modifiers.bits();
        self.outbox.push(Command::Scroll { x, y, dx, dy, precise, stop, mods });
    }

    /// Keep the paste shortcut for yourself and call [`Pane::paste`]: the
    /// page cannot see the desktop's clipboard. Copying and cutting with
    /// the usual shortcuts work, and come back as [`Event::Copied`].
    pub fn key(&self, key: Key) {
        let Key { pressed, keysym, code, modifiers } = key;
        self.outbox.push(Command::Key { pressed, keysym, code, mods: modifiers.bits() });
    }

    /// Types `text`, which an input method (or a dead key) came up with.
    pub fn commit_text(&self, text: &str) {
        self.outbox.push(Command::Commit { text: text.to_owned() });
    }

    /// Shows text an input method is still composing, with the caret at the
    /// byte offset `cursor`. Empty text ends it.
    pub fn preedit(&self, text: &str, cursor: usize) {
        let mut cursor = cursor.min(text.len());
        while !text.is_char_boundary(cursor) {
            cursor -= 1;
        }
        self.outbox.push(Command::Preedit { text: text.to_owned(), cursor: cursor as u32 });
    }

    /// Whether key presses go to the page. Starts out false.
    pub fn focus(&self, on: bool) {
        self.outbox.push(Command::Focus { on });
    }

    /// Loads another page, under the same rule as the first one.
    pub fn navigate(&self, url: &str) -> Result<(), Error> {
        let url = page_address(url, self.loopback)?;
        self.outbox.push(Command::Navigate { url });
        Ok(())
    }

    pub fn back(&self) {
        self.outbox.push(Command::Back);
    }

    pub fn forward(&self) {
        self.outbox.push(Command::Forward);
    }

    pub fn reload(&self) {
        self.outbox.push(Command::Reload);
    }

    pub fn stop(&self) {
        self.outbox.push(Command::Stop);
    }

    /// Copies the selection; it comes back as [`Event::Copied`].
    pub fn copy(&self) {
        self.outbox.push(Command::Copy);
    }

    pub fn cut(&self) {
        self.outbox.push(Command::Cut);
    }

    pub fn select_all(&self) {
        self.outbox.push(Command::SelectAll);
    }

    /// Pastes `text`, taken from the desktop's clipboard.
    pub fn paste(&self, text: &str) {
        self.outbox.push(Command::Paste { text: text.to_owned() });
    }

    /// Answers [`Event::Menu`]: the index of the chosen item, or `None` to
    /// close the list without a change.
    pub fn choose(&self, index: Option<usize>) {
        let index = index.and_then(|index| u32::try_from(index).ok());
        self.outbox.push(Command::Choose { index });
    }

    /// A hidden pane neither paints nor runs animations. Starts out true.
    pub fn set_visible(&self, on: bool) {
        self.outbox.push(Command::Visible { on });
    }

    /// The same as dropping it.
    pub fn close(self) {}
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        self.outbox.push(Command::Close);
        if let Some(process) = self.process.take() {
            // Off this thread, which is likely the one that draws. Should
            // the launcher exit first, the helper sees its input end.
            thread::spawn(move || process.finish());
        }
    }
}

fn page_address(url: &str, loopback: bool) -> Result<String, Error> {
    match policy::top_level(url, loopback) {
        policy::TopLevel::Stay => Ok(url.to_owned()),
        policy::TopLevel::Upgrade(url) => Ok(url),
        _ => Err(Error::Url(policy::redact(url))),
    }
}

/// `size` and `scale` within what the shared memory can hold.
fn measures((width, height): (u32, u32), scale: f32) -> (u32, u32, f64) {
    let scale = if scale.is_finite() { f64::from(scale).clamp(0.5, 4.0) } else { 1.0 };
    let fit = |length: u32, limit: u32| length.clamp(1, (f64::from(limit) / scale) as u32);
    (fit(width, shm::MAX_WIDTH), fit(height, shm::MAX_HEIGHT), scale)
}

fn event(message: Message) -> Option<Event> {
    Some(match message {
        Message::Frame => Event::Frame,
        Message::Title { title } => Event::Title(title),
        Message::Url { url } => Event::Url(url),
        Message::Loading { on } => Event::Loading(on),
        Message::Cursor { name } => Event::Cursor(Cursor::from_css(&name)),
        Message::History { back, forward } => Event::History { back, forward },
        // Whoever opens this will trust it, so it is checked on this side,
        // where no web content runs.
        Message::External { url } => match policy::top_level(&url, false) {
            policy::TopLevel::External(url) => Event::External(url),
            _ => return None,
        },
        Message::Wish { wish: Wish::Open(url) } => match policy::top_level(&url, false) {
            policy::TopLevel::Stay if url != "about:blank" => Event::Wish(Wish::Open(url)),
            policy::TopLevel::Upgrade(url) | policy::TopLevel::External(url) => {
                Event::Wish(Wish::Open(url))
            }
            _ => return None,
        },
        Message::Wish { wish: Wish::OpenSignedIn(url) } => match policy::top_level(&url, false) {
            policy::TopLevel::Stay
            | policy::TopLevel::Upgrade(_)
            | policy::TopLevel::External(_)
                if url.starts_with("https://") =>
            {
                Event::Wish(Wish::OpenSignedIn(url))
            }
            _ => return None,
        },
        Message::Wish { wish } => Event::Wish(wish),
        Message::Failed { text } => Event::Failed(text),
        Message::Copied { text } => Event::Copied(text),
        Message::TextInput { area } => Event::TextInput(area),
        Message::Menu { menu } => Event::Menu(menu),
        Message::MenuClosed => Event::MenuClosed,
        Message::Ready { .. } | Message::Other => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_keeps_secrets() {
        let mut options = Options::new("https://shop.battle.net/a?ticket=SECRET", (1, 1));
        options.cookies.push(Cookie {
            name: "BA-tassadar".into(),
            value: "SECRET".into(),
            domain: ".battle.net".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            expires: None,
        });
        let events = [
            Event::Url("https://a.example/?SECRET".into()),
            Event::External("https://a.example/?SECRET".into()),
            Event::Copied("SECRET".into()),
        ];
        let text = format!("{options:?} {events:?}");
        assert!(text.contains("BA-tassadar") && !text.contains("SECRET"), "{text}");
    }

    #[test]
    fn foreign_pages_are_not_opened() {
        for url in ["https://example.com/?SECRET", "javascript:SECRET", "http://127.0.0.1/"] {
            let error = Pane::open(Options::new(url, (100, 100))).unwrap_err();
            assert!(matches!(error, Error::Url(_)), "{url}");
            assert!(!error.to_string().contains("SECRET"), "{error}");
        }
    }

    #[test]
    fn external_addresses_are_checked_again() {
        let external = |url: &str| event(Message::External { url: url.into() });
        let good = "https://example.com/a?b";
        assert_eq!(external(good), Some(Event::External(good.into())));
        assert_eq!(external("file:///etc/hostname"), None);
        assert_eq!(external("https://shop.battle.net/"), None);
    }

    #[test]
    fn sizes_fit_the_shared_memory() {
        assert_eq!(measures((1280, 800), 1.5), (1280, 800, 1.5));
        assert_eq!(measures((0, 0), f32::NAN), (1, 1, 1.0));
        for scale in [0.5, 1.0, 1.25, 1.7, 2.0, 4.0, 99.0] {
            let (width, height, scale) = measures((u32::MAX, u32::MAX), scale);
            assert!((f64::from(width) * scale).ceil() <= f64::from(shm::MAX_WIDTH));
            assert!((f64::from(height) * scale).ceil() <= f64::from(shm::MAX_HEIGHT));
        }
    }

    #[test]
    fn a_helper_that_fails_says_why() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("broken");
        std::fs::write(&program, "#!/bin/sh\necho 'no libWPEWebKit' >&2\nexit 127\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut options = Options::new("https://shop.battle.net/", (10, 10));
        options.program = Some(program);
        let (pane, events) = Pane::open(options).unwrap();
        let events: Vec<Event> = events.iter().collect();
        let text = "the web pane could not start: no libWPEWebKit".to_owned();
        assert_eq!(events, [Event::Failed(text), Event::Closed]);
        assert!(pane.frame().is_none());
    }
}
