// SPDX-License-Identifier: GPL-3.0-or-later
//! The two looks of the client: openbnet's own, and one after the official
//! client. They differ in their colours, in the shapes of what can be
//! clicked, and in where things are; the friends list is in the same place in
//! both.
//!
//! Which one shows is asked while the widgets are built and drawn, deep in
//! style functions that get nothing from the application, so it is kept
//! here for the whole program.

use iced::{Background, Color};
use serde::{Deserialize, Serialize};

/// "LAYOUT" under Settings › App.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    OpenBattlenet,
    Official,
}

impl Layout {
    pub const ALL: [Layout; 2] = [Layout::OpenBattlenet, Layout::Official];

    pub fn name(self) -> &'static str {
        match self {
            Layout::OpenBattlenet => t!("Use OpenBattlenet layout"),
            Layout::Official => t!("Use official layout"),
        }
    }
}

#[cfg(not(test))]
mod shown {
    use super::Layout;
    use std::sync::atomic::{AtomicBool, Ordering};

    static OFFICIAL: AtomicBool = AtomicBool::new(false);

    pub fn set(layout: Layout) {
        OFFICIAL.store(layout == Layout::Official, Ordering::Relaxed);
    }

    pub fn is_own() -> bool {
        !OFFICIAL.load(Ordering::Relaxed)
    }
}

/// Tests run beside each other, each in a thread of its own.
#[cfg(test)]
mod shown {
    use super::Layout;
    use std::cell::Cell;

    thread_local! {
        static SHOWN: Cell<Layout> = const { Cell::new(Layout::OpenBattlenet) };
    }

    pub fn set(layout: Layout) {
        SHOWN.set(layout);
    }

    pub fn is_own() -> bool {
        SHOWN.get() == Layout::OpenBattlenet
    }
}

pub use shown::{is_own, set};

/// One of two values: for the own layout, and for the official one.
pub fn pick<T>(own: T, official: T) -> T {
    if is_own() { own } else { official }
}

/// A colour with a value for each look. The official client's is written
/// down; openbnet's is made from it unless it has one of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shade {
    official: Color,
    own: Option<Color>,
}

impl Shade {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Shade {
        Shade { official: Color::from_rgb8(r, g, b), own: None }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Shade {
        Shade { official: Color::from_rgba8(r, g, b, a), own: None }
    }

    /// This one in openbnet's own look.
    pub const fn own(self, r: u8, g: u8, b: u8) -> Shade {
        Shade { own: Some(Color::from_rgb8(r, g, b)), ..self }
    }

    /// The colour in the look that shows.
    pub fn get(self) -> Color {
        if !is_own() {
            return self.official;
        }
        self.own.unwrap_or_else(|| warm(self.official))
    }
}

impl From<Shade> for Color {
    fn from(shade: Shade) -> Color {
        shade.get()
    }
}

impl From<Shade> for Background {
    fn from(shade: Shade) -> Background {
        shade.get().into()
    }
}

/// openbnet's icon, and the colour of the three pieces of it that light up
/// in turn while it is busy. In the look after the official client it is
/// the one openbnet had before it got a look of its own.
pub fn icon() -> &'static [u8] {
    pick(
        include_bytes!("../assets/openbattlenet.svg").as_slice(),
        include_bytes!("../assets/openbattlenet-blades.svg").as_slice(),
    )
}

pub fn icon_color() -> &'static str {
    pick("#e2692b", "#148eff")
}

/// What is made once for each look.
pub struct Each<T>([std::sync::OnceLock<T>; 2]);

impl<T> Each<T> {
    pub const fn new() -> Each<T> {
        Each([const { std::sync::OnceLock::new() }; 2])
    }

    /// That of the look that shows, made by `make` the first time.
    pub fn get(&self, make: impl FnOnce() -> T) -> &T {
        self.0[pick(0, 1)].get_or_init(make)
    }
}

/// The hue of openbnet's accent, copper, and of its greys, in degrees.
const COPPER: f32 = 20.0;
const STONE: f32 = 28.0;

/// What openbnet's look makes of a colour of the official client: its blues
/// become copper and its bluish greys those of warm stone, as light as
/// before. Everything else, such as the green of who is online, means the
/// same in both.
fn warm(color: Color) -> Color {
    let (hue, saturation, lightness) = hsl(color);
    if !(185.0..=275.0).contains(&hue) || saturation < 0.01 {
        return color;
    }
    // The greys of the official client have up to this much blue in them,
    // and dark ones more than light ones.
    let is_grey = saturation < 0.34 || (lightness > 0.8 && saturation < 0.45);
    let (hue, saturation) = if is_grey {
        (STONE, saturation * 0.55)
    } else {
        (COPPER, (saturation * 0.82).min(0.82))
    };
    Color { a: color.a, ..from_hsl(hue, saturation, lightness) }
}

fn hsl(Color { r, g, b, .. }: Color) -> (f32, f32, f32) {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (lightness, range) = ((most + least) / 2.0, most - least);
    if range < f32::EPSILON {
        return (0.0, 0.0, lightness);
    }
    let saturation = range / (1.0 - (2.0 * lightness - 1.0).abs());
    let sixth = if most == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if most == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    (sixth * 60.0, saturation, lightness)
}

fn from_hsl(hue: f32, saturation: f32, lightness: f32) -> Color {
    let part = |n: f32| {
        let k = (n + hue / 30.0) % 12.0;
        let strength = saturation * lightness.min(1.0 - lightness);
        lightness - strength * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Color::from_rgb(part(0.0), part(8.0), part(4.0))
}

/// A drawing with the colours of the look that shows: every `#rrggbb` in
/// it as [`Shade`] has it.
pub fn drawing(svg: &str) -> String {
    let mut shown = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(at) = rest.find('#') {
        let (before, from) = rest.split_at(at);
        shown.push_str(before);
        let digits = from.get(1..7).filter(|digits| digits.bytes().all(|c| c.is_ascii_hexdigit()));
        let Some(value) = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok()) else {
            shown.push('#');
            rest = &from[1..];
            continue;
        };
        let [_, r, g, b] = value.to_be_bytes();
        let [r, g, b, _] = Shade::rgb(r, g, b).get().into_rgba8();
        shown.push_str(&format!("#{r:02x}{g:02x}{b:02x}"));
        rest = &from[7..];
    }
    shown.push_str(rest);
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(shade: Shade) -> [u8; 3] {
        let [r, g, b, _] = shade.get().into_rgba8();
        [r, g, b]
    }

    /// Relative luminance, and the contrast of two colours, as WCAG has them.
    fn contrast(a: Color, b: Color) -> f32 {
        let light = |color: Color| {
            let [r, g, b, _] = color.into_linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn official_colours_are_as_written_and_own_ones_are_not_blue() {
        let blue = Shade::rgb(0x14, 0x8e, 0xff);
        set(Layout::Official);
        assert_eq!(rgb(blue), [0x14, 0x8e, 0xff]);
        assert_eq!(drawing("<a b=\"#148eff\" c=\"url(#g)\"/>"), "<a b=\"#148eff\" c=\"url(#g)\"/>");
        set(Layout::OpenBattlenet);
        for (r, g, b) in [(0x14, 0x8e, 0xff), (0x15, 0x17, 0x1e), (0xad, 0xd8, 0xff), (0x35, 0x44, 0x5e)] {
            let [r, _, b] = rgb(Shade::rgb(r, g, b));
            assert!(r > b, "still blue");
        }
        // What means something keeps its colour.
        assert_eq!(rgb(Shade::rgb(0x6c, 0xdb, 0x00)), [0x6c, 0xdb, 0x00]);
        assert_eq!(rgb(Shade::rgb(0xff, 0xff, 0xff)), [0xff; 3]);
        assert_eq!(rgb(blue.own(1, 2, 3)), [1, 2, 3]);
        assert!(drawing("#148eff #g").ends_with(" #g"));
    }

    #[test]
    fn writing_can_be_read_in_the_own_look() {
        use crate::theme;
        set(Layout::OpenBattlenet);
        let on = |text: Shade, back: Shade| contrast(text.get(), back.get());
        assert!(on(theme::TEXT, theme::PAGE) > 12.0);
        assert!(on(theme::TEXT_SOFT, theme::PAGE) > 7.0);
        assert!(on(theme::TEXT_MUTED, theme::PAGE) > 4.5);
        assert!(on(theme::TEXT, theme::ACCENT) > 4.5);
        assert!(on(theme::ACCENT_HOVER, theme::PAGE) > 4.5);
    }
}
