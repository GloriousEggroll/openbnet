//! Empty room that gives way: as tall as asked when there is room, less
//! when the window is too short, so what comes after it stays in sight.
//!
//! A column asks its children how they would like to size (`size_hint`)
//! when it decides its own size, and how they size (`size`) when it lays
//! them out. This one answers "shrink" to the first, so the column around
//! it does not grow to fill the window, and "fill" to the second, so it is
//! laid out last, in what room the rest left.

use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Widget, layout, mouse, renderer};
use iced::{Element, Length, Rectangle, Size, Theme};

pub struct Elastic {
    height: f32,
}

/// Up to `height` of empty room, less if the window lacks it. A dialog's
/// foot (its line and buttons) follows it, and keeps its room.
pub fn elastic(height: f32) -> Elastic {
    Elastic { height }
}

/// What a dialog's foot takes: its line, the space under it and the
/// buttons. A column too short for everything is laid out top to bottom,
/// so the room has to be left for what comes after.
const FOOT: f32 = 49.0;

impl<Message> Widget<Message, Theme, iced::Renderer> for Elastic {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Fill)
    }

    fn size_hint(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(0.0, self.height.min(limits.max().height - FOOT).max(0.0)))
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
    }
}

impl<'a, Message: 'a> From<Elastic> for Element<'a, Message> {
    fn from(elastic: Elastic) -> Self {
        Element::new(elastic)
    }
}
