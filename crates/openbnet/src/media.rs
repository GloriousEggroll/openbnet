// SPDX-License-Identifier: GPL-3.0-or-later
//! The publisher's pictures: decoding them off the UI thread, and which
//! ones to load and to keep in memory.

use std::collections::HashMap;
use std::io::Cursor;

use iced::widget::{image as iced_image, svg};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};
use openbnet_content::{Image, ImageRef};

use crate::notify;

/// What a picture is used for, which decides the size it is kept in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// On a game's tab.
    Icon,
    /// The game's logo on its page.
    Logo,
    /// The art behind the game page.
    Background,
    /// The part of the same art with the one it is about, for the band across
    /// the page in openbnet's own layout ([`cut_out`]).
    Band,
    Banner,
    BannerLogo,
    /// On a card below the banner.
    Card,
    /// The big banner of the home page.
    Hero,
    HeroLogo,
    /// On a smaller card of the home page.
    Tile,
    /// Upright, in the library.
    Cover,
    /// The symbol of an age rating.
    Rating,
    /// A logo in a line of words, of the words' colour: kept a drawing.
    Mark,
}

impl Slot {
    /// Size in pixels: that on screen, doubled for high-density displays.
    fn size(self) -> (u32, u32) {
        match self {
            Slot::Icon => (72, 72),
            Slot::Logo => (460, 320),
            Slot::Background => (1200, 1400),
            Slot::Band => (1000, 560),
            Slot::Banner => (1600, 560),
            Slot::BannerLogo => (400, 220),
            Slot::Card => (960, 540),
            Slot::Hero => (1920, 640),
            Slot::HeroLogo => (520, 260),
            Slot::Tile => (480, 270),
            Slot::Cover => (336, 448),
            Slot::Rating => (110, 164),
            Slot::Mark => (380, 64),
        }
    }

    /// Whether the picture covers its place, rather than fitting into it.
    fn covers(self) -> bool {
        matches!(
            self,
            Slot::Background
                | Slot::Banner
                | Slot::Card
                | Slot::Hero
                | Slot::Tile
                | Slot::Cover
        )
    }
}

/// Size to keep a picture of `width` by `height` in. Never larger than it
/// is.
fn scaled(width: u32, height: u32, slot: Slot) -> (u32, u32) {
    let (slot_width, slot_height) = slot.size();
    let across = f64::from(slot_width) / f64::from(width.max(1));
    let down = f64::from(slot_height) / f64::from(height.max(1));
    let factor = if slot.covers() {
        across.max(down)
    } else {
        across.min(down)
    };
    if factor >= 1.0 {
        return (width, height);
    }
    let scale = |length: u32| ((f64::from(length) * factor).round() as u32).max(1);
    (scale(width), scale(height))
}

/// Largest picture accepted, in pixels along one side.
const MAX_SIDE: u32 = 8192;
/// Most memory decoding one picture may take.
const MAX_ALLOCATION: u64 = 160 << 20;

/// A picture ready to draw.
#[derive(Debug, Clone)]
pub enum Picture {
    Raster {
        handle: iced_image::Handle,
        width: u32,
        height: u32,
    },
    Vector {
        handle: svg::Handle,
        bytes: usize,
    },
}

impl Picture {
    /// Memory it takes, about.
    fn bytes(&self) -> usize {
        match self {
            Picture::Raster { width, height, .. } => *width as usize * *height as usize * 4,
            Picture::Vector { bytes, .. } => *bytes,
        }
    }
}

/// Decodes a picture and scales it to its slot. Slow: not for the UI
/// thread.
pub fn decode(image: Image, slot: Slot) -> Result<Picture, String> {
    let bytes = match image {
        // Drawn in the colour of the words around it.
        Image::Svg(bytes) if slot == Slot::Mark => {
            let size = bytes.len();
            return Ok(Picture::Vector { bytes: size, handle: svg::Handle::from_memory(bytes) });
        }
        Image::Svg(bytes) => {
            return Ok(rendered(&bytes, slot).unwrap_or_else(|| Picture::Vector {
                bytes: bytes.len(),
                handle: svg::Handle::from_memory(bytes),
            }));
        }
        Image::Raster(bytes) => bytes,
    };
    let decoded = decode_raster(&bytes).map_err(|error| error.to_string())?;
    let decoded = if slot == Slot::Band { cut_out(decoded.into_rgba8()).into() } else { decoded };
    let (width, height) = scaled(decoded.width(), decoded.height(), slot);
    let pixels = if (width, height) == (decoded.width(), decoded.height()) {
        decoded.into_rgba8()
    } else {
        // Scaled as RGBA either way, so convert first.
        DynamicImage::from(decoded.into_rgba8())
            .resize_exact(width, height, FilterType::CatmullRom)
            .into_rgba8()
    };
    Ok(Picture::Raster {
        handle: iced_image::Handle::from_rgba(width, height, pixels.into_raw()),
        width,
        height,
    })
}

/// How much of upright art shows in the band, and where that begins. The
/// publisher's leaves room above the heads, which are a fifth down or lower,
/// and bodies end at two thirds.
const BAND_PART: f64 = 0.46;
const BAND_START: f64 = 0.17;

/// Art for the band: upright art cut to the part with the one it is about,
/// without the dark colour it fades into, which is that of the official
/// client's page, and brighter, as it is made to be behind other things.
fn cut_out(art: RgbaImage) -> RgbaImage {
    let (width, height) = art.dimensions();
    // What it fades into, in the corner that never shows anything.
    let page = art.get_pixel(width.saturating_sub(4).min(width - 1), height.saturating_sub(4).min(height - 1)).0;
    let away = |pixel: [u8; 4]| (0..3).map(|i| pixel[i].abs_diff(page[i])).max().unwrap_or(0);
    let mut art = if height > width {
        // Some art fills its picture up to the top.
        let seen = (0..width).filter(|x| away(art.get_pixel(*x, height / 50).0) > 24).count();
        let start = if seen * 4 > width as usize { 0.0 } else { BAND_START };
        let part = |share: f64| (f64::from(height) * share).round() as u32;
        image::imageops::crop_imm(&art, 0, part(start), width, part(BAND_PART).max(1)).to_image()
    } else {
        art
    };
    let smooth = |from: f32, to: f32, at: f32| {
        let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    for (x, _, pixel) in art.enumerate_pixels_mut() {
        let there = smooth(3.0, 26.0, f32::from(away(pixel.0)));
        // Not all of it ends by itself.
        let ends = 1.0 - smooth(0.7, 1.0, x as f32 / width as f32);
        for part in &mut pixel.0[..3] {
            *part = (f32::from(*part) * 1.45).min(255.0) as u8;
        }
        pixel.0[3] = (f32::from(pixel.0[3]) * there * ends) as u8;
    }
    art
}

/// An SVG drawn in the size of its slot, once and here: some take long, and
/// left to the renderer that would hold up the window. `None` for those with
/// parts that only the renderer can draw.
fn rendered(drawing: &[u8], slot: Slot) -> Option<Picture> {
    let has = |part: &[u8]| drawing.windows(part.len()).any(|bytes| bytes == part);
    if has(b"<text") || has(b"<image") {
        return None;
    }
    let (width, height) = slot.size();
    let (width, height, pixels) = notify::rasterize_in(drawing, width, height)?;
    Some(Picture::Raster {
        handle: iced_image::Handle::from_rgba(width, height, pixels),
        width,
        height,
    })
}

pub(crate) fn decode_raster(bytes: &[u8]) -> image::ImageResult<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        let hint = image::error::ImageFormatHint::Unknown;
        return Err(image::ImageError::Unsupported(hint.into()));
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOCATION);
    reader.limits(limits);
    reader.decode()
}

/// A picture in the size its use needs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub image: ImageRef,
    pub slot: Slot,
}

#[derive(Debug, Clone)]
enum State {
    Loading,
    Ready(Picture),
    /// Could not be loaded, at this time (seconds since the Unix epoch).
    Failed(u64),
}

#[derive(Debug, Clone)]
struct Entry {
    state: State,
    /// [`Gallery::round`] in which it was last wanted.
    wanted: u64,
}

/// How many pictures load at the same time.
const PARALLEL: usize = 6;
/// Memory for pictures that are not showing.
const KEEP_BYTES: usize = 96 << 20;
/// How long a picture that failed is left alone, in seconds.
const PAUSE: u64 = 5 * 60;

/// The pictures in memory.
#[derive(Debug, Default)]
pub struct Gallery {
    entries: HashMap<Key, Entry>,
    round: u64,
}

impl Gallery {
    pub fn get(&self, key: &Key) -> Option<&Picture> {
        match &self.entries.get(key)?.state {
            State::Ready(picture) => Some(picture),
            State::Loading | State::Failed(_) => None,
        }
    }

    /// Says which pictures are showing, most important first, and returns
    /// those to load now. Call it again whenever one has finished.
    pub fn request(&mut self, wanted: &[Key], now: u64) -> Vec<Key> {
        self.round += 1;
        let mut free = PARALLEL.saturating_sub(self.loading());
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
                let entry = Entry {
                    state: State::Loading,
                    wanted: self.round,
                };
                self.entries.insert(key.clone(), entry);
            }
        }
        self.evict();
        start
    }

    pub fn finish(&mut self, key: &Key, picture: Option<Picture>, now: u64) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.state = picture.map_or(State::Failed(now), State::Ready);
        }
    }

    /// Tries pictures that failed again the next time they are wanted.
    pub fn forget_failures(&mut self) {
        self.entries
            .retain(|_, entry| !matches!(entry.state, State::Failed(_)));
    }

    fn loading(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| matches!(entry.state, State::Loading))
            .count()
    }

    /// Drops the pictures not showing that have been out of use longest,
    /// until the others fit.
    fn evict(&mut self) {
        let mut idle: Vec<(u64, usize, Key)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.wanted != self.round)
            .filter_map(|(key, entry)| match &entry.state {
                State::Ready(picture) => Some((entry.wanted, picture.bytes(), key.clone())),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key {
        Key {
            image: ImageRef::Web {
                url: format!("https://example.com/{name}"),
            },
            slot: Slot::Card,
        }
    }

    fn keys(names: std::ops::Range<usize>) -> Vec<Key> {
        names.map(|name| key(&name.to_string())).collect()
    }

    /// A picture that claims `bytes` of memory.
    fn heavy(bytes: usize) -> Picture {
        Picture::Vector {
            handle: svg::Handle::from_memory(&b"<svg/>"[..]),
            bytes,
        }
    }

    fn encoded(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(width, height)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn pictures_are_scaled_to_their_slot_but_never_up() {
        assert_eq!(scaled(1920, 1080, Slot::Card), (960, 540));
        // Covering: the tighter side decides.
        assert_eq!(scaled(1440, 1440, Slot::Card), (960, 960));
        // Fitting: the wider one does.
        assert_eq!(scaled(144, 288, Slot::Icon), (36, 72));
        assert_eq!(scaled(30, 20, Slot::Card), (30, 20));
        assert_eq!(scaled(100_000, 1, Slot::Icon), (72, 1));
    }

    #[test]
    fn the_band_shows_the_heads_and_not_the_page_they_fade_into() {
        let page = image::Rgba([22, 24, 31, 255]);
        let figure = image::Rgba([120, 60, 40, 255]);
        let mut art = RgbaImage::from_pixel(300, 400, page);
        // From a fifth down to 60 %.
        for (x, y) in (90..230).flat_map(|y| (20..150).map(move |x| (x, y))) {
            art.put_pixel(x, y, figure);
        }
        let cut = cut_out(art.clone());
        assert_eq!(cut.dimensions(), (300, 184));
        // All of it is there, brighter, with nothing around it.
        assert_eq!(cut.get_pixel(60, 90 - 68).0, [174, 87, 58, 255]);
        assert_eq!(cut.get_pixel(60, 10).0[3], 0);
        assert_eq!(cut.get_pixel(60, 229 - 68).0[3], 255);
        assert_eq!(cut.get_pixel(280, 100).0[3], 0);
        // Art up to the top is shown from there, and wide art whole.
        for (x, y) in (0..90).flat_map(|y| (0..300).map(move |x| (x, y))) {
            art.put_pixel(x, y, figure);
        }
        assert_eq!(cut_out(art).get_pixel(60, 0).0[3], 255);
        assert_eq!(cut_out(RgbaImage::from_pixel(40, 20, page)).dimensions(), (40, 20));
        cut_out(RgbaImage::from_pixel(1, 1, page));
    }

    #[test]
    fn decodes_the_formats_in_use() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let image = Image::Raster(encoded(1440, 810, format));
            let Picture::Raster { width, height, .. } = decode(image, Slot::Card).unwrap() else {
                panic!("{format:?}");
            };
            assert_eq!((width, height), (960, 540));
        }
    }

    #[test]
    fn drawings_are_drawn_once_unless_they_hold_text_or_pictures() {
        let with = |part: &str| {
            let drawing = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20">{part}</svg>"#
            );
            decode(Image::Svg(drawing.into_bytes()), Slot::HeroLogo).unwrap()
        };
        let drawn = with(r#"<path d="M0 0h40v20H0z"/>"#);
        assert!(matches!(drawn, Picture::Raster { width: 520, height: 260, .. }));
        assert!(matches!(with("<text>A</text>"), Picture::Vector { .. }));
        // Left to the renderer, which shows nothing for it.
        let broken = decode(Image::Svg(b"no drawing".to_vec()), Slot::Icon);
        assert!(matches!(broken, Ok(Picture::Vector { .. })));
    }

    #[test]
    fn refuses_what_is_no_picture_or_too_large() {
        for bytes in [&b""[..], b"GIF89a\x01\x00\x01\x00", b"<html>"] {
            assert!(decode(Image::Raster(bytes.to_vec()), Slot::Card).is_err());
        }
        let wide = encoded(MAX_SIDE + 1, 1, ImageFormat::Png);
        assert!(decode(Image::Raster(wide), Slot::Card).is_err());
        let mut cut = encoded(64, 64, ImageFormat::Png);
        cut.truncate(60);
        assert!(decode(Image::Raster(cut), Slot::Card).is_err());
    }

    #[test]
    fn loads_a_few_at_a_time_in_order() {
        let mut gallery = Gallery::default();
        let wanted = keys(0..10);
        assert_eq!(gallery.request(&wanted, 0), keys(0..PARALLEL));
        assert!(gallery.request(&wanted, 0).is_empty());
        gallery.finish(&key("0"), Some(heavy(1)), 0);
        gallery.finish(&key("1"), None, 0);
        assert!(gallery.get(&key("0")).is_some());
        assert!(gallery.get(&key("1")).is_none());
        assert_eq!(gallery.request(&wanted, 0), keys(6..8));
        // Another page: what still loads counts, what waited is forgotten.
        gallery.finish(&key("2"), Some(heavy(1)), 0);
        assert_eq!(gallery.request(&keys(20..30), 0), keys(20..21));
    }

    #[test]
    fn failures_wait_unless_forgotten() {
        let mut gallery = Gallery::default();
        let wanted = keys(0..1);
        gallery.request(&wanted, 100);
        gallery.finish(&wanted[0], None, 100);
        assert!(gallery.request(&wanted, 100 + PAUSE - 1).is_empty());
        assert_eq!(gallery.request(&wanted, 100 + PAUSE), wanted);
        gallery.finish(&wanted[0], None, 500);
        gallery.forget_failures();
        assert_eq!(gallery.request(&wanted, 501), wanted);
    }

    #[test]
    fn memory_is_bounded_but_never_at_the_cost_of_what_shows() {
        let mut gallery = Gallery::default();
        let third = KEEP_BYTES / 3 + 1;
        for name in 0..4 {
            let wanted = keys(name..name + 1);
            gallery.request(&wanted, 0);
            gallery.finish(&wanted[0], Some(heavy(third)), 0);
        }
        gallery.request(&keys(9..10), 0);
        let kept: Vec<bool> = (0..4)
            .map(|name| gallery.get(&key(&name.to_string())).is_some())
            .collect();
        assert_eq!(kept, [false, false, true, true]);

        // Showing: kept whatever the size.
        let mut gallery = Gallery::default();
        let wanted = keys(0..4);
        gallery.request(&wanted, 0);
        for key in &wanted {
            gallery.finish(key, Some(heavy(KEEP_BYTES)), 0);
        }
        gallery.request(&wanted, 0);
        assert!(wanted.iter().all(|key| gallery.get(key).is_some()));
    }
}
