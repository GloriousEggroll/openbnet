// SPDX-License-Identifier: GPL-3.0-or-later
//! GIFs, as the official client has them: chosen from GIPHY with the GIF
//! button of the box to write in, or posted with `/giphy`, and shown in the
//! conversation.
//!
//! A GIF is sent as nothing but the address of its picture, as text. The
//! server looks the link up and attaches a preview to the message; the
//! official client shows a preview from GIPHY as the picture itself, under
//! the message, and nothing else of it. Openbnet does the same, so GIFs
//! sent by either client show in both.
//!
//! The official client asks GIPHY's own API for the pictures, with a key of
//! its own. Openbnet does not use that one: it uses the key the user gives
//! it, in [`KEY_VARIABLE`] or the settings file. Without one the GIF button
//! says why it does nothing; GIFs others send still show, as those need no
//! key.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Task;
use iced::widget::image::Handle;
use image::{AnimationDecoder, ImageDecoder, Limits, RgbaImage};
use openbnet_core::transport::Transport;
use openbnet_social::embed::Embed;
use serde_json::Value;

use crate::app::{App, Message};
use crate::backend;
use crate::chat::{self, Room};

/// The environment variable with the user's GIPHY API key. It goes before
/// the one in the settings file.
pub const KEY_VARIABLE: &str = "OPENBNET_GIPHY_KEY";
/// GIPHY's API for GIFs, as the official client calls it.
const API: &str = "https://api.giphy.com/v1/gifs";
/// The content rating the official client asks for.
const RATING: &str = "pg-13";
/// What the official client shows before anything is searched for: the
/// GIFs of Blizzard's channel on GIPHY, found by searching for it.
pub const CHANNEL: &str = "@blizzard";
/// How long after the last key the official client searches.
pub const TYPE_DELAY: Duration = Duration::from_millis(500);
/// The official client asks for more once more than this many show and the
/// last one comes into view.
const MORE_AFTER: usize = 24;
/// How long a transient error stays above the box to write in.
pub const ERROR_SHOWS: Duration = Duration::from_secs(5);

/// The official client draws its pages at five sixths of their size in
/// CSS pixels, which is the size openbnet's views are made in.
const fn zoomed(css: f32) -> f32 {
    css * 5.0 / 6.0
}
/// The largest a GIF in the conversation shows: 400 by 300 CSS pixels.
const MAX_WIDTH: f32 = 400.0;
const MAX_HEIGHT: f32 = 300.0;
/// The height of a GIF in the list to choose from: 200 CSS pixels.
pub const CARD_HEIGHT: f32 = zoomed(200.0);
/// The least width of one there: 100 CSS pixels.
pub const CARD_MIN_WIDTH: f32 = zoomed(100.0);
/// Between them: 8 CSS pixels.
pub const CARD_GAP: f32 = 7.0;
/// The list to choose from is at most 450 CSS pixels high.
pub const PICKER_HEIGHT: f32 = zoomed(450.0);
/// The official client's list for a single GIF.
pub const PICKER_HEIGHT_ONE: f32 = zoomed(330.0);

include!(concat!(env!("OUT_DIR"), "/giphy_key.rs"));

/// The GIPHY API key: the user's own, [`KEY_VARIABLE`] or else the settings
/// file's, and else the one built in. Never shown, logged or saved: only
/// the request to GIPHY carries it.
pub fn key(settings: &crate::settings::SocialSettings) -> Option<String> {
    let from_environment = std::env::var(KEY_VARIABLE).ok();
    from_environment
        .or_else(|| settings.giphy_key.clone())
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .or_else(built_in_key)
}

/// The key built in from `GIPHY.key` or the build's `OPENBNET_GIPHY_KEY`.
fn built_in_key() -> Option<String> {
    let (scrambled, mask) = BUILT_IN_KEY;
    let key: String = scrambled.iter().zip(mask).map(|(byte, m)| char::from(byte ^ m)).collect();
    (!key.is_empty()).then_some(key)
}

/// The language GIPHY is asked in, as the official client's: that of the
/// client, such as `en` for `enUS`.
pub fn language(locale: Option<&str>) -> String {
    let code: String = locale.unwrap_or("en").chars().take(2).collect();
    if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) {
        code.to_ascii_lowercase()
    } else {
        "en".to_owned()
    }
}

// ---------------------------------------------------------------------------
// GIFs in the conversation.

/// A GIF shown under a message.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Gif {
    /// The picture to show.
    pub picture: String,
    /// The link that was sent, which "Open original" opens.
    pub original: String,
    /// Its size on screen, in openbnet's pixels; 0 until it is known.
    pub width: u32,
    pub height: u32,
}

/// The size a GIF of `width` by `height` shows in: as the official
/// client's, at most 400 by 300 CSS pixels, half of that when not said.
pub fn shown_size(width: u32, height: u32) -> (u32, u32) {
    let (given_width, given_height) = (width as f32, height as f32);
    let mut shown_width = if width == 0 { MAX_WIDTH / 2.0 } else { given_width };
    let mut shown_height = if height == 0 { MAX_HEIGHT / 2.0 } else { given_height };
    let ratio = given_width / given_height;
    if ratio < MAX_WIDTH / MAX_HEIGHT {
        if shown_height > MAX_HEIGHT {
            shown_height = MAX_HEIGHT;
            shown_width = (MAX_HEIGHT / given_height * given_width).trunc();
        }
    } else if shown_width > MAX_WIDTH {
        shown_width = MAX_WIDTH;
        shown_height = (MAX_WIDTH / given_width * given_height).trunc();
    }
    let on_screen = |css: f32| zoomed(css).round().max(1.0) as u32;
    (on_screen(shown_width), on_screen(shown_height))
}

/// Whether `url` is the address of a GIF's picture on GIPHY, as the
/// official client tells them: its path ends in `.gif`, `.webp` or `.mp4`.
fn is_picture(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    path.ends_with(".gif") || path.ends_with(".webp") || path.ends_with(".mp4")
}

/// The GIFs among a message's previews, as the official client picks them:
/// those GIPHY provides, of a picture, with a thumbnail to show. Previews
/// the server could not make are left out.
pub fn from_embeds(embeds: &[Embed]) -> Vec<Gif> {
    embeds
        .iter()
        .filter(|embed| embed.kind != "error")
        .filter(|embed| embed.provider.to_lowercase() == "giphy")
        .filter(|embed| is_picture(&embed.original_url))
        .filter_map(|embed| {
            let thumbnail = embed.thumbnail.as_ref()?;
            if !thumbnail.url.starts_with("https://") {
                return None;
            }
            let (width, height) = shown_size(thumbnail.width, thumbnail.height);
            Some(Gif {
                picture: thumbnail.url.clone(),
                original: embed.original_url.clone(),
                width,
                height,
            })
        })
        .collect()
}

/// Whether `host` is GIPHY's.
fn giphy_host(host: &str) -> bool {
    host == "giphy.com" || host.ends_with(".giphy.com")
}

/// A message that is nothing but the address of a GIF's picture on GIPHY,
/// as one sent from here is: shown as the GIF while the server's preview
/// has not come, and for servers that send none. Its size is not known
/// until the picture is.
pub fn from_text(text: &str) -> Option<Gif> {
    let url = text.trim();
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if url.contains(char::is_whitespace) || !giphy_host(host) || !is_picture(url) {
        return None;
    }
    // Moving pictures in a video file are not drawn here.
    let path = url.split(['?', '#']).next()?.to_ascii_lowercase();
    if path.ends_with(".mp4") {
        return None;
    }
    Some(Gif { picture: url.to_owned(), original: url.to_owned(), width: 0, height: 0 })
}

/// The GIFs to show under `line`.
pub fn of_line(line: &chat::Line) -> Vec<Gif> {
    if !line.gifs.is_empty() {
        return line.gifs.clone();
    }
    from_text(&line.text).into_iter().collect()
}

// ---------------------------------------------------------------------------
// GIPHY's API.

/// What to ask GIPHY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Blizzard's channel, from `offset` on.
    Channel { offset: usize },
    /// GIFs about `phrase`, from `offset` on.
    Search { phrase: String, offset: usize },
    /// One GIF by chance, about `tag` if there is one.
    Random { tag: Option<String> },
}

/// `text` as part of a query.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The address to ask, with the options the official client sends in its
/// order, and the key last.
pub fn url(query: &Query, key: &str, language: &str) -> String {
    let mut options: Vec<(&str, String)> = Vec::new();
    let endpoint = match query {
        Query::Channel { offset } => {
            options.push(("fmt", "json".to_owned()));
            options.push(("rating", RATING.to_owned()));
            options.push(("lang", language.to_owned()));
            options.push(("q", CHANNEL.to_owned()));
            if *offset > 0 {
                options.push(("offset", offset.to_string()));
            }
            "search"
        }
        Query::Search { phrase, offset } => {
            options.push(("rating", RATING.to_owned()));
            options.push(("fmt", "json".to_owned()));
            options.push(("tag", CHANNEL.to_owned()));
            options.push(("lang", language.to_owned()));
            options.push(("q", phrase.clone()));
            options.push(("offset", offset.to_string()));
            "search"
        }
        Query::Random { tag } => {
            options.push(("rating", RATING.to_owned()));
            options.push(("fmt", "json".to_owned()));
            if let Some(tag) = tag {
                options.push(("tag", tag.clone()));
            }
            options.push(("lang", language.to_owned()));
            "random"
        }
    };
    options.push(("api_key", key.to_owned()));
    let query: Vec<String> =
        options.iter().map(|(name, value)| format!("{name}={}", encoded(value))).collect();
    format!("{API}/{endpoint}?{}", query.join("&"))
}

/// One of a GIF's pictures.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rendition {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

/// A GIF GIPHY found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    pub id: String,
    pub title: String,
    pub rating: String,
    /// In the list to choose from: GIPHY's `fixed_height`.
    pub card: Rendition,
    /// In the box to write in once chosen: `fixed_height_small`, else the
    /// original.
    pub small: Rendition,
    /// What is sent: the original, as WebP if there is one.
    pub original: String,
}

/// A page of GIFs GIPHY found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub found: Vec<Found>,
    /// How many there are in all.
    pub total: u64,
}

/// A size GIPHY gives, as text or a number.
fn size(value: &Value) -> u32 {
    match value {
        Value::String(text) => text.parse().unwrap_or(0),
        Value::Number(number) => number.as_u64().map_or(0, |n| u32::try_from(n).unwrap_or(0)),
        _ => 0,
    }
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Only pictures on GIPHY's own servers are fetched from its answers.
fn usable(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .is_some_and(giphy_host)
}

/// A GIF of an answer, if it has the pictures needed.
fn found(gif: &Value) -> Option<Found> {
    let images = gif.get("images")?;
    let fixed = images.get("fixed_height")?;
    let small = images.get("fixed_height_small");
    let original = images.get("original")?;
    let non_empty = |value: Option<&Value>, field: &str| {
        value.and_then(|value| value.get(field)).map(string).filter(|text| !text.is_empty())
    };
    let card_url = non_empty(Some(fixed), "webp").or_else(|| non_empty(Some(fixed), "url"))?;
    // As the official client chooses: the small one where it has a WebP
    // and a size, else the original.
    let small_url =
        non_empty(small, "webp").or_else(|| non_empty(Some(original), "webp"))
            .or_else(|| non_empty(Some(original), "url"))?;
    let measure = |field: &str| {
        let shown = small.and_then(|small| small.get(field)).map_or(0, size);
        if shown != 0 { shown } else { original.get(field).map_or(0, size) }
    };
    let sent = non_empty(Some(original), "webp").or_else(|| non_empty(Some(original), "url"))?;
    if !usable(&card_url) || !usable(&small_url) || !usable(&sent) {
        return None;
    }
    Some(Found {
        id: gif.get("id").map(string).unwrap_or_default(),
        title: gif.get("title").map(string).unwrap_or_default(),
        rating: gif.get("rating").map(string).unwrap_or_default(),
        card: Rendition {
            url: card_url,
            width: fixed.get("width").map_or(0, size),
            height: fixed.get("height").map_or(0, size),
        },
        small: Rendition { url: small_url, width: measure("width"), height: measure("height") },
        original: sent,
    })
}

fn json(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|error| format!("GIPHY's answer is not as expected: {error}"))
}

/// An answer to a search.
pub fn parse_page(bytes: &[u8]) -> Result<Page, String> {
    let answer = json(bytes)?;
    let Some(data) = answer.get("data").and_then(Value::as_array) else {
        return Err("GIPHY's answer has no GIFs".to_owned());
    };
    let total = answer
        .get("pagination")
        .and_then(|pagination| pagination.get("total_count"))
        .and_then(Value::as_u64)
        .unwrap_or(data.len() as u64);
    Ok(Page { found: data.iter().filter_map(found).collect(), total })
}

/// An answer for a GIF by chance: none when GIPHY has none, which it says
/// with an empty list.
pub fn parse_random(bytes: &[u8]) -> Result<Option<Found>, String> {
    let answer = json(bytes)?;
    match answer.get("data") {
        Some(Value::Object(_)) => Ok(answer.get("data").and_then(found)),
        Some(Value::Array(_)) | None | Some(Value::Null) => Ok(None),
        Some(_) => Err("GIPHY's answer is not as expected".to_owned()),
    }
}

/// Why nothing was asked.
const NO_KEY: &str = "no GIPHY key";

/// What the GIF button's tip says without a key.
pub fn no_key_notice() -> String {
    t!("GIFs need a GIPHY API key: set {variable}", variable = KEY_VARIABLE)
}

/// Larger is no answer from GIPHY.
const ANSWER_LIMIT: u64 = 4 << 20;

fn ask(transport: &dyn Transport, url: &str) -> Result<Vec<u8>, String> {
    // The error would show the address, and with it the key.
    transport.get(url, ANSWER_LIMIT).map_err(|_| t!("GIPHY could not be reached").to_owned())
}

// ---------------------------------------------------------------------------
// The list to choose from.

/// What the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Showing {
    Channel,
    Search,
    Random,
}

/// The list of GIFs above the box to write in.
#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    pub room: Room,
    pub search: String,
    pub showing: Showing,
    /// The phrase of what shows, when it is a search.
    pub searched: String,
    pub found: Vec<Found>,
    pub total: u64,
    /// Nothing shows yet: what was asked has not come.
    pub loading: bool,
    /// More was asked for, at the end of the list.
    pub more: bool,
    /// Answers to older questions are dropped.
    pub question: u64,
    /// How far down the list is scrolled, and how high it shows.
    pub scrolled: f32,
    pub view_height: f32,
}

impl Picker {
    pub fn new(room: Room) -> Picker {
        Picker {
            room,
            search: String::new(),
            showing: Showing::Channel,
            searched: String::new(),
            found: Vec::new(),
            total: 0,
            loading: true,
            more: false,
            question: 0,
            scrolled: 0.0,
            view_height: PICKER_HEIGHT,
        }
    }

    /// The GIFs near what shows: those to load. The list is in rows of two
    /// or three, mostly, so rows are counted generously.
    pub fn near(&self) -> std::ops::Range<usize> {
        let row = CARD_HEIGHT + CARD_GAP;
        let first = ((self.scrolled / row).floor() as usize).saturating_sub(1);
        let last = ((self.scrolled + self.view_height) / row).ceil() as usize + 1;
        first.min(self.found.len())..(last * 3).min(self.found.len())
    }
}

/// A GIF chosen and not sent yet: shown in the box to write in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    pub small: Rendition,
    pub original: String,
}

impl Attached {
    /// Its size in the box: as GIPHY gives it, in CSS pixels.
    pub fn size(&self) -> (f32, f32) {
        let height = if self.small.height == 0 { 100.0 } else { self.small.height as f32 };
        let width = if self.small.width == 0 { height } else { self.small.width as f32 };
        (zoomed(width).round(), zoomed(height).round())
    }
}

/// The text to send of what was typed and the GIF chosen, as the official
/// client puts them together: the GIF's address on a line of its own.
pub fn compose(draft: &str, attached: Option<&Attached>, most: usize) -> Option<String> {
    let typed = draft.trim();
    let text = match attached {
        Some(gif) if typed.is_empty() => gif.original.clone(),
        Some(gif) => format!("{typed}\n{}", gif.original),
        None => typed.to_owned(),
    };
    chat::to_send(&text, most)
}

/// The official client's `/giphy`: the word after it, or `None` when the
/// text is no such command. An empty word is the command without one.
pub fn slash_command(text: &str) -> Option<String> {
    let rest = text.trim_start().strip_prefix("/giphy")?;
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    Some(rest.split_whitespace().next().unwrap_or_default().to_owned())
}

// ---------------------------------------------------------------------------
// Moving pictures.

/// One picture of a GIF, and how long it shows in milliseconds.
#[derive(Debug, Clone)]
pub struct Frame {
    pub handle: Handle,
    pub delay: u32,
}

/// A GIF ready to draw.
#[derive(Debug, Clone)]
pub struct Animation {
    pub frames: Vec<Frame>,
    pub width: u32,
    pub height: u32,
    /// All frames once, in milliseconds.
    pub length: u32,
}

impl Animation {
    /// Memory it takes, about.
    pub fn bytes(&self) -> usize {
        self.frames.len() * self.width as usize * self.height as usize * 4
    }

    /// The frame to show `clock` milliseconds into playing it.
    pub fn frame(&self, clock: u64) -> &Frame {
        let mut at = if self.length == 0 { 0 } else { (clock % u64::from(self.length)) as u32 };
        for frame in &self.frames {
            if at < frame.delay {
                return frame;
            }
            at -= frame.delay;
        }
        &self.frames[0]
    }
}

/// A made-up GIF of `width` by `height`: two frames, from `shade` to
/// white across, for looking at the views.
#[cfg(test)]
pub fn made_up(width: u32, height: u32, shade: [u8; 3]) -> Animation {
    let frame = |flip: bool| {
        let picture = RgbaImage::from_fn(width, height, |x, y| {
            let across = if flip { width - 1 - x } else { x } as f32 / width.max(1) as f32;
            let down = y as f32 / height.max(1) as f32 * 0.3;
            let mix = |c: u8| (f32::from(c) + (255.0 - f32::from(c)) * (across * 0.6 + down)) as u8;
            image::Rgba([mix(shade[0]), mix(shade[1]), mix(shade[2]), 255])
        });
        Frame { handle: Handle::from_rgba(width, height, picture.into_raw()), delay: 500 }
    };
    Animation { frames: vec![frame(false), frame(true)], width, height, length: 1000 }
}

/// Largest GIF accepted, in pixels along one side.
const MAX_SIDE: u32 = 4096;
/// Most memory decoding one may take.
const MAX_ALLOCATION: u64 = 256 << 20;
/// Most memory one GIF's frames may take: past it every other frame goes,
/// and the one before shows that much longer.
const FRAMES_BUDGET: usize = 8 << 20;
/// Larger is no GIF to show.
const PICTURE_LIMIT: u64 = 12 << 20;

/// How long a frame of `delay` milliseconds shows, as browsers have it:
/// those said to be very short show a tenth of a second.
fn frame_delay(delay: u32) -> u32 {
    if delay < 20 { 100 } else { delay }
}

/// Size to keep a picture of `width` by `height` in to show it at most
/// `fit`: never larger than it is.
fn fitted(width: u32, height: u32, fit: (u32, u32)) -> (u32, u32) {
    let (fit_width, fit_height) = (fit.0.max(1), fit.1.max(1));
    let factor = (f64::from(fit_width) / f64::from(width.max(1)))
        .min(f64::from(fit_height) / f64::from(height.max(1)));
    if factor >= 1.0 {
        return (width.max(1), height.max(1));
    }
    let scale = |length: u32| ((f64::from(length) * factor).round() as u32).max(1);
    (scale(width), scale(height))
}

/// Frames as they are decoded, kept within [`FRAMES_BUDGET`].
struct Collected {
    frames: Vec<(Vec<u8>, u32)>,
    size: (u32, u32),
    /// Every how many-th frame is kept.
    step: usize,
    seen: usize,
}

impl Collected {
    fn push(&mut self, pixels: Vec<u8>, delay: u32) {
        let keep = self.seen % self.step == 0;
        self.seen += 1;
        if !keep {
            if let Some(last) = self.frames.last_mut() {
                last.1 += delay;
            }
            return;
        }
        self.frames.push((pixels, delay));
        let frame_bytes = self.size.0 as usize * self.size.1 as usize * 4;
        while self.frames.len() > 1 && self.frames.len() * frame_bytes > FRAMES_BUDGET {
            let mut halved = Vec::with_capacity(self.frames.len() / 2 + 1);
            for pair in std::mem::take(&mut self.frames).chunks_mut(2) {
                let delay = pair.iter().map(|(_, delay)| delay).sum();
                halved.push((std::mem::take(&mut pair[0].0), delay));
            }
            self.frames = halved;
            self.step *= 2;
        }
    }
}

/// Decodes a GIF, an animated WebP, or a still picture, each frame made to
/// fit `fit`. Slow: not for the UI thread.
pub fn decode(bytes: &[u8], fit: (u32, u32)) -> Result<Animation, String> {
    let message = |error: image::ImageError| error.to_string();
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOCATION);
    let webp = bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
    let frames = if bytes.starts_with(b"GIF8") {
        let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(message)?;
        decoder.set_limits(limits).map_err(message)?;
        Some(decoder.into_frames())
    } else if webp {
        let mut decoder =
            image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).map_err(message)?;
        decoder.set_limits(limits).map_err(message)?;
        decoder.has_animation().then(|| decoder.into_frames())
    } else {
        None
    };
    let Some(frames) = frames else {
        // A still picture: one frame.
        let still = crate::media::decode_raster(bytes).map_err(message)?.into_rgba8();
        let (width, height) = fitted(still.width(), still.height(), fit);
        let pixels = resized(still, width, height).into_raw();
        return Ok(Animation {
            frames: vec![Frame { handle: Handle::from_rgba(width, height, pixels), delay: 0 }],
            width,
            height,
            length: 0,
        });
    };
    let mut collected: Option<Collected> = None;
    for frame in frames {
        let frame = frame.map_err(message)?;
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let delay = frame_delay(numerator / denominator.max(1));
        let picture = frame.into_buffer();
        let wanted = fitted(picture.width(), picture.height(), fit);
        let kept = collected.get_or_insert_with(|| Collected {
            frames: Vec::new(),
            size: wanted,
            step: 1,
            seen: 0,
        });
        let pixels = resized(picture, kept.size.0, kept.size.1).into_raw();
        kept.push(pixels, delay);
    }
    let Some(collected) = collected.filter(|kept| !kept.frames.is_empty()) else {
        return Err("the GIF has no pictures".to_owned());
    };
    let (width, height) = collected.size;
    let frames: Vec<Frame> = collected
        .frames
        .into_iter()
        .map(|(pixels, delay)| Frame { handle: Handle::from_rgba(width, height, pixels), delay })
        .collect();
    let length = if frames.len() > 1 { frames.iter().map(|frame| frame.delay).sum() } else { 0 };
    Ok(Animation { frames, width, height, length })
}

fn resized(picture: RgbaImage, width: u32, height: u32) -> RgbaImage {
    if (picture.width(), picture.height()) == (width, height) {
        picture
    } else {
        image::imageops::resize(&picture, width, height, image::imageops::FilterType::Triangle)
    }
}

/// Fetches and decodes a GIF. Slow: not for the UI thread.
fn fetch(transport: &dyn Transport, key: &Key) -> Result<Arc<Animation>, String> {
    let bytes = transport
        .get(&key.url, PICTURE_LIMIT)
        .map_err(|error| format!("a GIF could not be fetched: {error}"))?;
    decode(&bytes, (key.width, key.height)).map(Arc::new)
}

// ---------------------------------------------------------------------------
// GIFs in memory.

/// A GIF in the size it is shown in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub url: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
enum State {
    Loading,
    Ready(Arc<Animation>),
    /// At this time, in seconds since the Unix epoch.
    Failed(u64),
}

#[derive(Debug, Clone)]
struct Entry {
    state: State,
    /// [`Store::round`] in which it was last wanted.
    wanted: u64,
}

/// How many GIFs load at the same time.
const PARALLEL: usize = 6;
/// Memory for GIFs that are not showing.
const KEEP_BYTES: usize = 48 << 20;
/// How long a GIF that failed is left alone, in seconds.
const PAUSE: u64 = 5 * 60;

/// The GIFs in memory, and the clock they move by.
#[derive(Debug)]
pub struct Store {
    entries: HashMap<Key, Entry>,
    round: u64,
    started: Instant,
    /// Milliseconds since openbnet started showing GIFs.
    pub clock: u64,
    /// Something shown moves: a GIF, or one that is still loading.
    pub moving: bool,
}

impl Default for Store {
    fn default() -> Store {
        Store {
            entries: HashMap::new(),
            round: 0,
            started: Instant::now(),
            clock: 0,
            moving: false,
        }
    }
}

/// What shows of a GIF.
pub enum Shown<'a> {
    Loading,
    Failed,
    Ready(&'a Animation, &'a Frame),
}

impl Store {
    pub fn shown(&self, key: &Key) -> Shown<'_> {
        match self.entries.get(key).map(|entry| &entry.state) {
            Some(State::Ready(animation)) => Shown::Ready(animation, animation.frame(self.clock)),
            Some(State::Failed(_)) => Shown::Failed,
            Some(State::Loading) | None => Shown::Loading,
        }
    }

    /// Puts a GIF in memory as if it had loaded.
    #[cfg(test)]
    pub fn put(&mut self, key: Key, animation: Animation) {
        let entry = Entry { state: State::Ready(Arc::new(animation)), wanted: self.round };
        self.entries.insert(key, entry);
    }

    pub fn tick(&mut self) {
        self.clock = self.started.elapsed().as_millis() as u64;
    }

    /// Says which GIFs are showing and returns those to load now.
    pub fn request(&mut self, wanted: &[Key], now: u64) -> Vec<Key> {
        self.round += 1;
        let loading = self.entries.values().filter(|e| matches!(e.state, State::Loading)).count();
        let mut free = PARALLEL.saturating_sub(loading);
        let mut start = Vec::new();
        for key in wanted {
            let due = match self.entries.get_mut(key) {
                None => true,
                Some(entry) => {
                    entry.wanted = self.round;
                    matches!(entry.state, State::Failed(at) if now < at || now - at >= PAUSE)
                }
            };
            if due && free > 0 {
                free -= 1;
                start.push(key.clone());
                let entry = Entry { state: State::Loading, wanted: self.round };
                self.entries.insert(key.clone(), entry);
            }
        }
        self.moving = wanted.iter().any(|key| match self.entries.get(key).map(|e| &e.state) {
            Some(State::Ready(animation)) => animation.frames.len() > 1,
            Some(State::Loading) | None => true,
            Some(State::Failed(_)) => false,
        });
        self.evict();
        start
    }

    pub fn finish(&mut self, key: &Key, result: Result<Arc<Animation>, String>, now: u64) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.state = match result {
                Ok(animation) => State::Ready(animation),
                Err(error) => {
                    eprintln!("openbnet: {error}");
                    State::Failed(now)
                }
            };
        }
    }

    /// Drops the GIFs not showing that have been out of use longest, until
    /// the others fit.
    fn evict(&mut self) {
        let mut idle: Vec<(u64, usize, Key)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.wanted != self.round)
            .filter_map(|(key, entry)| match &entry.state {
                State::Ready(animation) => Some((entry.wanted, animation.bytes(), key.clone())),
                State::Loading | State::Failed(_) => None,
            })
            .collect();
        idle.sort_by_key(|(wanted, _, _)| std::cmp::Reverse(*wanted));
        let mut total = 0;
        for (_, bytes, key) in idle {
            total += bytes;
            if total > KEEP_BYTES {
                self.entries.remove(&key);
            }
        }
    }
}

/// The key a GIF under a message is kept by. One whose size is not known
/// is kept in the largest it may show in.
pub fn line_key(gif: &Gif) -> Key {
    let (width, height) = if gif.width == 0 || gif.height == 0 {
        (zoomed(MAX_WIDTH) as u32, zoomed(MAX_HEIGHT) as u32)
    } else {
        (gif.width, gif.height)
    };
    Key { url: gif.picture.clone(), width, height }
}

/// The key a GIF of the list is kept by.
pub fn card_key(found: &Found) -> Key {
    let height = CARD_HEIGHT.round() as u32;
    let width = if found.card.height == 0 {
        height * 2
    } else {
        (found.card.width as f32 * CARD_HEIGHT / found.card.height as f32).round() as u32
    };
    Key { url: found.card.url.clone(), width: width.max(1), height }
}

/// The key a chosen GIF is kept by, in the box to write in.
pub fn attached_key(attached: &Attached) -> Key {
    let (width, height) = attached.size();
    Key { url: attached.small.url.clone(), width: width as u32, height: height as u32 }
}

// ---------------------------------------------------------------------------
// What happens.

/// Something the user did, or something that came.
#[derive(Debug, Clone)]
pub enum Event {
    /// The GIF button of `room`'s box to write in.
    Toggle(Room),
    Close,
    Search(String),
    /// The pause after typing is over: search, if nothing was typed since.
    SearchDue(u64),
    /// Enter in the search box.
    Submit,
    /// The dice: a GIF by chance.
    Random,
    Page { question: u64, more: bool, result: Result<Page, String> },
    RandomFound { question: u64, result: Result<Option<Found>, String> },
    Scrolled { offset: f32, height: f32, left: f32 },
    /// A GIF of the list, by its place in it.
    Pick(usize),
    /// Takes the chosen GIF out of `room`'s box.
    Detach(Room),
    Loaded { key: Key, result: Result<Arc<Animation>, String> },
    /// Time for the next frames.
    Frame,
    /// What `/giphy` found, to send to `room`.
    Command { room: Room, word: String, result: Result<Option<Found>, String> },
    /// The error above `room`'s box goes, if it is still this one.
    ClearError(Room, String),
    /// Hides or shows a GIF under a message.
    TogglePreview(Preview),
    /// Shows a GIF large, or stops.
    Lightbox(Option<Gif>),
    OpenOriginal(String),
}

/// Which GIF under which message: the room, the writer, the time and its
/// place among the message's GIFs.
pub type Preview = (Room, u64, u64, usize);

impl App {
    /// The user's GIPHY key, if there is one.
    pub fn giphy_key(&self) -> Option<String> {
        key(&self.settings.social)
    }

    fn giphy_language(&self) -> String {
        language(Some(self.settings.client.language()))
    }

    /// Asks GIPHY `query`, off the UI thread.
    fn ask_giphy<T: Send + 'static>(
        &self,
        query: Query,
        read: fn(&[u8]) -> Result<T, String>,
        done: impl Fn(Result<T, String>) -> Message + Send + 'static,
    ) -> Task<Message> {
        let Some(key) = self.giphy_key() else {
            return Task::done(done(Err(NO_KEY.to_owned())));
        };
        let url = url(&query, &key, &self.giphy_language());
        let transport = self.transport.clone();
        Task::perform(backend::detached(move || read(&ask(&transport, &url)?)), done)
    }

    /// Asks for what the list shows: the channel, or a search, from the end
    /// of what it has when `more`.
    fn ask_picker(&mut self, more: bool) -> Task<Message> {
        let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
        let offset = if more { picker.found.len() } else { 0 };
        if !more {
            picker.question += 1;
        }
        picker.more = more;
        let question = picker.question;
        let query = if picker.search.is_empty() {
            Query::Channel { offset }
        } else {
            Query::Search { phrase: picker.search.clone(), offset }
        };
        self.ask_giphy(query, parse_page, move |result| {
            Message::Gif(Event::Page { question, more, result })
        })
    }

    /// The GIFs to show now, for [`App::load_gifs`].
    fn wanted_gifs(&self) -> Vec<Key> {
        let mut wanted = Vec::new();
        let chats = &self.chats;
        if let Some(picker) = &chats.gif {
            wanted.extend(picker.found[picker.near()].iter().map(card_key));
        }
        let mut rooms: Vec<Room> = Vec::new();
        if chats.window.is_some() {
            rooms.extend(chats.open);
        }
        rooms.extend(chats.popouts.iter().map(|popout| Room::Whisper(popout.peer)));
        for room in rooms {
            if let Some(attached) = chats.gif_drafts.get(&room) {
                wanted.push(attached_key(attached));
            }
            if !self.settings.social.show_media {
                continue;
            }
            // The latest ones: those that show, or soon do.
            let lines = chats.lines(room);
            for line in lines.iter().rev().take(60) {
                for (index, gif) in of_line(line).iter().enumerate() {
                    if !chats.hidden_previews.contains(&(room, line.author, line.time, index)) {
                        wanted.push(line_key(gif));
                    }
                }
            }
        }
        if let Some(gif) = &chats.lightbox {
            wanted.push(line_key(gif));
        }
        wanted
    }

    /// Starts loading the GIFs that show and are not loaded yet.
    pub fn load_gifs(&mut self) -> Task<Message> {
        let wanted = self.wanted_gifs();
        if wanted.is_empty() && !self.gifs.moving {
            return Task::none();
        }
        let start = self.gifs.request(&wanted, crate::app::unix_now());
        Task::batch(start.into_iter().map(|key| {
            let (transport, lookup) = (self.transport.clone(), key.clone());
            Task::perform(backend::detached(move || fetch(&transport, &lookup)), move |result| {
                Message::Gif(Event::Loaded { key: key.clone(), result })
            })
        }))
    }

    /// Sends what `room`'s box holds: its text and its GIF. `/giphy` asks
    /// GIPHY for a GIF and sends that instead.
    pub fn send_chat(&mut self, room: Room) -> Task<Message> {
        let draft = self.chats.draft(room).to_owned();
        if let Some(word) = slash_command(&draft) {
            if word.is_empty() {
                let error = t!("You need to provide a search term to use this command");
                return self.chat_error(room, error.to_owned());
            }
            let tag = word.clone();
            let ask = Query::Random { tag: Some(tag) };
            return self.ask_giphy(ask, parse_random, move |result| {
                Message::Gif(Event::Command { room, word: word.clone(), result })
            });
        }
        let attached = self.chats.gif_drafts.get(&room);
        let Some(text) = compose(&draft, attached, self.chats.longest(room)) else { return Task::none() };
        if !self.send_line(room, text) {
            return Task::none();
        }
        self.chats.drafts.remove(&room);
        self.chats.gif_drafts.remove(&room);
        Task::none()
    }

    /// Shows `error` above `room`'s box for a while.
    fn chat_error(&mut self, room: Room, error: String) -> Task<Message> {
        self.chats.chat_error = Some((room, error.clone()));
        Task::perform(tokio::time::sleep(ERROR_SHOWS), move |()| {
            Message::Gif(Event::ClearError(room, error.clone()))
        })
    }

    pub fn gif_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Toggle(room) => {
                if self.chats.gif.take().is_some_and(|open| open.room == room) {
                    return iced::widget::operation::focus(crate::view::CHAT_FIELD);
                }
                if self.giphy_key().is_none() {
                    return Task::none();
                }
                self.chats.emoji = None;
                self.chats.gif = Some(Picker::new(room));
                Task::batch([
                    self.ask_picker(false),
                    iced::widget::operation::focus(crate::view::GIF_SEARCH),
                ])
            }
            Event::Close => {
                self.chats.gif = None;
                iced::widget::operation::focus(crate::view::CHAT_FIELD)
            }
            Event::Search(search) => {
                let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
                picker.search = search;
                // What was asked before is no longer wanted.
                picker.question += 1;
                picker.more = false;
                let question = picker.question;
                Task::perform(tokio::time::sleep(TYPE_DELAY), move |()| {
                    Message::Gif(Event::SearchDue(question))
                })
            }
            Event::SearchDue(question) => {
                if self.chats.gif.as_ref().is_some_and(|picker| picker.question == question) {
                    self.start_search()
                } else {
                    Task::none()
                }
            }
            Event::Submit => self.start_search(),
            Event::Random => {
                let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
                picker.question += 1;
                picker.showing = Showing::Random;
                picker.searched = picker.search.clone();
                picker.found.clear();
                picker.loading = true;
                picker.scrolled = 0.0;
                let question = picker.question;
                let tag = Some(picker.search.clone()).filter(|tag| !tag.is_empty());
                self.ask_giphy(Query::Random { tag }, parse_random, move |result| {
                    Message::Gif(Event::RandomFound { question, result })
                })
            }
            Event::Page { question, more, result } => {
                let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
                if picker.question != question {
                    return Task::none();
                }
                picker.loading = false;
                picker.more = false;
                match result {
                    Ok(page) => {
                        picker.total = page.total;
                        if more {
                            picker.found.extend(page.found);
                        } else {
                            picker.found = page.found;
                        }
                    }
                    Err(error) => {
                        eprintln!("openbnet: {error}");
                        if !more {
                            picker.found.clear();
                            picker.total = 0;
                        }
                    }
                }
                Task::none()
            }
            Event::RandomFound { question, result } => {
                let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
                if picker.question != question {
                    return Task::none();
                }
                picker.loading = false;
                picker.found = match result {
                    Ok(found) => found.into_iter().collect(),
                    Err(error) => {
                        eprintln!("openbnet: {error}");
                        Vec::new()
                    }
                };
                picker.total = picker.found.len() as u64;
                Task::none()
            }
            Event::Scrolled { offset, height, left } => {
                let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
                picker.scrolled = offset;
                picker.view_height = height;
                // More once the end is in view, as the official client asks.
                let wants_more = left < CARD_HEIGHT
                    && picker.showing != Showing::Random
                    && picker.found.len() > MORE_AFTER
                    && (picker.found.len() as u64) < picker.total
                    && !picker.more
                    && !picker.loading;
                if wants_more { self.ask_picker(true) } else { Task::none() }
            }
            Event::Pick(index) => {
                let Some(picker) = self.chats.gif.take() else { return Task::none() };
                let Some(found) = picker.found.get(index) else { return Task::none() };
                let attached = Attached { small: found.small.clone(), original: found.original.clone() };
                self.chats.gif_drafts.insert(picker.room, attached);
                iced::widget::operation::focus(crate::view::CHAT_FIELD)
            }
            Event::Detach(room) => {
                self.chats.gif_drafts.remove(&room);
                iced::widget::operation::focus(crate::view::CHAT_FIELD)
            }
            Event::Loaded { key, result } => {
                self.gifs.finish(&key, result, crate::app::unix_now());
                Task::none()
            }
            Event::Frame => {
                self.gifs.tick();
                Task::none()
            }
            Event::Command { room, word, result } => match result {
                Ok(Some(found)) => {
                    if self.send_line(room, found.original) {
                        self.chats.drafts.remove(&room);
                    }
                    Task::none()
                }
                Err(error) if error == NO_KEY => self.chat_error(room, no_key_notice()),
                Ok(None) | Err(_) => {
                    let error = t!("We were unable to find a gif for “{word}”", word = word);
                    self.chat_error(room, error)
                }
            },
            Event::ClearError(room, error) => {
                if self.chats.chat_error.as_ref() == Some(&(room, error)) {
                    self.chats.chat_error = None;
                }
                Task::none()
            }
            Event::TogglePreview(preview) => {
                if !self.chats.hidden_previews.remove(&preview) {
                    self.chats.hidden_previews.insert(preview);
                }
                Task::none()
            }
            Event::Lightbox(gif) => {
                self.chats.lightbox = gif;
                Task::none()
            }
            Event::OpenOriginal(url) => {
                self.chats.lightbox = None;
                crate::app::open_in_browser(url)
            }
        }
    }

    /// Shows what was typed in the list's search box, or the channel when
    /// nothing was.
    fn start_search(&mut self) -> Task<Message> {
        let Some(picker) = self.chats.gif.as_mut() else { return Task::none() };
        let showing = if picker.search.is_empty() { Showing::Channel } else { Showing::Search };
        let again = picker.showing == showing && picker.searched == picker.search;
        if again && !picker.found.is_empty() {
            return Task::none();
        }
        picker.showing = showing;
        picker.searched = picker.search.clone();
        picker.found.clear();
        picker.loading = true;
        picker.scrolled = 0.0;
        Task::batch([self.ask_picker(false), crate::view::gif_scroll_to(0.0)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openbnet_social::embed::Picture;
    use openbnet_core::transport::MemoryTransport;

    fn embed(provider: &str, url: &str, width: u32, height: u32) -> Embed {
        Embed {
            title: "A made-up GIF".into(),
            kind: "link".into(),
            original_url: url.into(),
            thumbnail: Some(Picture {
                url: "https://media.giphy.com/media/abc/200.gif".into(),
                width,
                height,
            }),
            provider: provider.into(),
            description: String::new(),
        }
    }

    #[test]
    fn gifs_under_messages_are_the_previews_giphy_provides() {
        let webp = "https://media1.giphy.com/media/abc/giphy.webp?cid=x";
        let gifs = from_embeds(&[
            embed("GIPHY", webp, 480, 270),
            embed("YouTube", "https://example.org/video.webp", 480, 270),
            embed("giphy", "https://giphy.com/gifs/a-page", 480, 270),
            Embed { kind: "error".into(), ..embed("GIPHY", webp, 480, 270) },
            Embed { thumbnail: None, ..embed("GIPHY", webp, 480, 270) },
        ]);
        assert_eq!(gifs.len(), 1);
        assert_eq!(gifs[0].original, webp);
        assert_eq!(gifs[0].picture, "https://media.giphy.com/media/abc/200.gif");
        // 400 by 225 CSS pixels, as in the official client.
        assert_eq!((gifs[0].width, gifs[0].height), (333, 188));
    }

    #[test]
    fn gifs_show_at_most_400_by_300() {
        assert_eq!(shown_size(200, 100), (167, 83));
        assert_eq!(shown_size(300, 600), (125, 250));
        assert_eq!(shown_size(800, 400), (333, 167));
        // Not said: half the largest.
        assert_eq!(shown_size(0, 0), (167, 125));
    }

    #[test]
    fn a_message_of_only_a_giphy_picture_is_a_gif() {
        let url = "https://media2.giphy.com/media/abc/giphy.webp";
        assert_eq!(from_text(&format!(" {url} ")).map(|gif| gif.original), Some(url.to_owned()));
        assert!(from_text(&format!("look {url}")).is_none());
        assert!(from_text("https://example.org/picture.gif").is_none());
        assert!(from_text("https://media.giphy.com/media/abc/giphy.mp4").is_none());
        assert!(from_text("http://media.giphy.com/media/abc/giphy.gif").is_none());
        assert!(from_text("https://notgiphy.com/a.gif").is_none());
    }

    #[test]
    fn questions_are_asked_as_the_official_client_asks_them() {
        assert_eq!(
            url(&Query::Channel { offset: 0 }, "KEY", "en"),
            "https://api.giphy.com/v1/gifs/search?fmt=json&rating=pg-13&lang=en&q=%40blizzard&api_key=KEY"
        );
        assert_eq!(
            url(&Query::Search { phrase: "happy cat".into(), offset: 25 }, "KEY", "de"),
            "https://api.giphy.com/v1/gifs/search?rating=pg-13&fmt=json&tag=%40blizzard&lang=de\
             &q=happy%20cat&offset=25&api_key=KEY"
        );
        assert_eq!(
            url(&Query::Random { tag: None }, "KEY", "en"),
            "https://api.giphy.com/v1/gifs/random?rating=pg-13&fmt=json&lang=en&api_key=KEY"
        );
        assert_eq!(language(Some("frFR")), "fr");
        assert_eq!(language(None), "en");
    }

    const PAGE: &str = r#"{
        "data": [
            {"id": "a1", "title": "Made up one", "rating": "g", "images": {
                "fixed_height": {"url": "https://media0.giphy.com/media/a1/200.gif",
                    "webp": "https://media0.giphy.com/media/a1/200.webp", "width": "356", "height": "200"},
                "fixed_height_small": {"url": "https://media0.giphy.com/media/a1/100.gif",
                    "webp": "https://media0.giphy.com/media/a1/100.webp", "width": "178", "height": "100"},
                "original": {"url": "https://media0.giphy.com/media/a1/giphy.gif",
                    "webp": "https://media0.giphy.com/media/a1/giphy.webp", "width": "480", "height": "270"}
            }},
            {"id": "a2", "title": "No small WebP", "rating": "pg", "images": {
                "fixed_height": {"url": "https://media0.giphy.com/media/a2/200.gif", "width": "200", "height": "200"},
                "fixed_height_small": {"url": "https://media0.giphy.com/media/a2/100.gif", "webp": "",
                    "width": "0", "height": "0"},
                "original": {"url": "https://media0.giphy.com/media/a2/giphy.gif", "width": "300", "height": "300"}
            }},
            {"id": "a3", "title": "Elsewhere", "images": {
                "fixed_height": {"url": "https://example.org/200.gif", "width": "200", "height": "200"},
                "original": {"url": "https://example.org/giphy.gif"}
            }},
            {"id": "a4", "title": "Without pictures"}
        ],
        "pagination": {"total_count": 154, "count": 4, "offset": 0},
        "meta": {"status": 200}
    }"#;

    #[test]
    fn giphy_answers_read_as_found_gifs() {
        let page = parse_page(PAGE.as_bytes()).unwrap();
        assert_eq!(page.total, 154);
        assert_eq!(page.found.len(), 2);
        let first = &page.found[0];
        assert_eq!(first.card.url, "https://media0.giphy.com/media/a1/200.webp");
        assert_eq!((first.card.width, first.card.height), (356, 200));
        assert_eq!(first.small.url, "https://media0.giphy.com/media/a1/100.webp");
        assert_eq!((first.small.width, first.small.height), (178, 100));
        assert_eq!(first.original, "https://media0.giphy.com/media/a1/giphy.webp");
        let second = &page.found[1];
        assert_eq!(second.card.url, "https://media0.giphy.com/media/a2/200.gif");
        // No small WebP: the original, in its size.
        assert_eq!(second.small.url, "https://media0.giphy.com/media/a2/giphy.gif");
        assert_eq!((second.small.width, second.small.height), (300, 300));
        assert_eq!(second.original, "https://media0.giphy.com/media/a2/giphy.gif");

        let random = format!(r#"{{"data": {}}}"#, &PAGE[PAGE.find("{\"id\": \"a1\"").unwrap()..PAGE.find(",\n            {\"id\": \"a2\"").unwrap()]);
        assert_eq!(parse_random(random.as_bytes()).unwrap().unwrap().id, "a1");
        assert_eq!(parse_random(br#"{"data": [], "meta": {}}"#).unwrap(), None);
        assert!(parse_page(b"<html>").is_err());
        assert!(parse_page(br#"{"meta": {"status": 403}}"#).is_err());
    }

    #[test]
    fn sent_text_puts_the_gif_on_a_line_of_its_own() {
        let gif = Attached {
            small: Rendition { url: "https://media.giphy.com/s.webp".into(), width: 178, height: 100 },
            original: "https://media.giphy.com/o.webp".into(),
        };
        assert_eq!(compose("  ", Some(&gif), 2000).as_deref(), Some("https://media.giphy.com/o.webp"));
        assert_eq!(
            compose("look ", Some(&gif), 2000).as_deref(),
            Some("look\nhttps://media.giphy.com/o.webp")
        );
        assert_eq!(compose("hi", None, 2000).as_deref(), Some("hi"));
        assert_eq!(compose(" ", None, 2000), None);
        assert_eq!(gif.size(), (148.0, 83.0));
    }

    #[test]
    fn the_giphy_command_takes_one_word() {
        assert_eq!(slash_command("/giphy cats").as_deref(), Some("cats"));
        assert_eq!(slash_command("/giphy  happy cats").as_deref(), Some("happy"));
        assert_eq!(slash_command("/giphy").as_deref(), Some(""));
        assert_eq!(slash_command("/giphyx"), None);
        assert_eq!(slash_command("say /giphy cats"), None);
    }

    /// A made-up GIF: `frames` frames of 40 by 20, each `delay`
    /// milliseconds.
    fn made_up_gif(frames: usize, delay: u32) -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        use image::{Delay, Rgba};
        let mut bytes = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut bytes);
            encoder.set_repeat(Repeat::Infinite).unwrap();
            let all = (0..frames).map(|index| {
                let shade = if index % 2 == 0 { 0 } else { 255 };
                let picture = RgbaImage::from_pixel(40, 20, Rgba([shade, 0, 0, 255]));
                image::Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(delay, 1))
            });
            encoder.encode_frames(all).unwrap();
        }
        bytes
    }

    #[test]
    fn gifs_decode_into_frames_that_take_turns() {
        let animation = decode(&made_up_gif(3, 100), (20, 20)).unwrap();
        assert_eq!((animation.width, animation.height), (20, 10));
        assert_eq!(animation.frames.len(), 3);
        assert_eq!(animation.length, 300);
        assert!(std::ptr::eq(animation.frame(0), &animation.frames[0]));
        assert!(std::ptr::eq(animation.frame(150), &animation.frames[1]));
        assert!(std::ptr::eq(animation.frame(350), &animation.frames[0]));
        // Very short delays show a tenth of a second, as in browsers.
        assert_eq!(decode(&made_up_gif(2, 0), (40, 20)).unwrap().length, 200);
        assert!(decode(b"GIF89a", (10, 10)).is_err());
        assert!(decode(b"nothing", (10, 10)).is_err());
    }

    #[test]
    fn long_gifs_keep_every_other_frame_within_the_budget() {
        let mut kept = Collected { frames: Vec::new(), size: (1024, 1024), step: 1, seen: 0 };
        // 4 MiB a frame: two fit.
        for _ in 0..8 {
            kept.push(vec![0; 4], 50);
        }
        assert!(kept.frames.len() <= 2);
        let shown: u32 = kept.frames.iter().map(|(_, delay)| delay).sum();
        assert_eq!(shown, 400, "all of the time still shows");
    }

    #[test]
    fn gifs_load_a_few_at_a_time_and_the_unused_go() {
        let transport = MemoryTransport::new().with("https://media.giphy.com/a.gif", made_up_gif(2, 100));
        let key = Key { url: "https://media.giphy.com/a.gif".into(), width: 40, height: 20 };
        let mut store = Store::default();
        assert_eq!(store.request(std::slice::from_ref(&key), 0), vec![key.clone()]);
        assert!(store.moving, "loading shows a spinner");
        assert!(store.request(std::slice::from_ref(&key), 0).is_empty());
        store.finish(&key, fetch(&transport, &key), 0);
        assert!(matches!(store.shown(&key), Shown::Ready(..)));
        let gone = Key { url: "https://media.giphy.com/b.gif".into(), ..key.clone() };
        store.request(std::slice::from_ref(&gone), 0);
        store.finish(&gone, fetch(&transport, &gone), 0);
        assert!(matches!(store.shown(&gone), Shown::Failed));
        // Tried again after a while.
        assert_eq!(store.request(std::slice::from_ref(&gone), PAUSE), vec![gone]);
    }
}
