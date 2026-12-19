// SPDX-License-Identifier: GPL-3.0-or-later
//! Widths that are the official client's in English, and grow where another
//! language needs more room.

use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{Alignment, LineHeight, Paragraph as _, Shaping, Text, Wrapping};
use iced::advanced::widget::{Id, Operation};
use iced::font::Weight;
use iced::{Font, Pixels, Rectangle, Size, alignment};

/// Space beside a label on a button, on both sides together.
const BESIDE: f32 = 16.0;
/// A longer text in a menu is a paragraph, which wraps.
const LABEL: usize = 45;
/// How much wider than in English a menu may get.
const WIDER: f32 = 1.8;

/// The heaviest of the menus' entries.
const SEMIBOLD: Font = Font { weight: Weight::Semibold, ..Font::DEFAULT };

fn english() -> bool {
    openbnet_core::locale::current().code.starts_with("en")
}

fn measure(words: &str, size: f32, font: Font) -> f32 {
    let text = Text {
        content: words,
        bounds: Size::INFINITE,
        size: Pixels(size),
        line_height: LineHeight::default(),
        font,
        align_x: Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: Shaping::default(),
        wrapping: Wrapping::None,
    };
    Paragraph::with_text(text).min_bounds().width.ceil()
}

/// For a button or column that is `width` wide in English: that, or what the
/// longest of `labels` needs.
pub fn width<'a>(width: f32, labels: impl IntoIterator<Item = &'a str>, size: f32, font: Font) -> f32 {
    if english() {
        return width;
    }
    labels.into_iter().map(|words| measure(words, size, font) + BESIDE).fold(width, f32::max)
}

/// How much of a row of such entries one named `name` gets, which wraps at its
/// spaces: the same for all in English.
pub fn share(name: &str, size: f32, font: Font) -> u16 {
    if english() {
        return 1;
    }
    let longest = name.split(' ').map(|word| measure(word, size, font)).fold(24.0, f32::max);
    (longest + BESIDE) as u16
}

/// Looks through a menu that was laid out for how much wider its labels
/// would have it.
#[derive(Default)]
pub struct Lacking(f32);

impl Lacking {
    pub fn is_needed() -> bool {
        !english()
    }

    /// How wide a menu of `width` has to be.
    pub fn wider(&self, width: f32) -> f32 {
        (width + self.0).min(width * WIDER)
    }
}

impl Operation for Lacking {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, words: &str) {
        if words.chars().count() > LABEL {
            return;
        }
        // One line tells the size; what has wrapped is taken for the
        // menus' usual one.
        let size = bounds.height / 1.3;
        let size = if (9.0..18.0).contains(&size) { size } else { 13.0 };
        self.0 = self.0.max(measure(words, size, SEMIBOLD) + 2.0 - bounds.width);
    }
}
