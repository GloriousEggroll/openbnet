// SPDX-License-Identifier: GPL-3.0-or-later
//! Something that moves over and over, seen through a window of fixed size:
//! the stripes of a bar without a percentage, and the arrow of a download.

use std::time::{Duration, Instant};

use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::{Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};

/// Slow enough to cost next to nothing.
const FRAME: Duration = Duration::from_millis(40);

pub struct Moving<'a, Message> {
    content: Element<'a, Message>,
    size: Size,
    from: Vector,
    to: Vector,
    time: Duration,
}

/// Moves `content` from one place to another in `time`, and starts anew.
pub fn moving<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    size: Size,
    (from, to): (Vector, Vector),
    time: Duration,
) -> Moving<'a, Message> {
    Moving { content: content.into(), size, from, to, time }
}

#[derive(Default)]
struct State {
    start: Option<Instant>,
    /// From 0 to 1.
    part: f32,
}

impl State {
    fn turn(&mut self, now: Instant, time: Duration) {
        let start = *self.start.get_or_insert(now);
        let passed = now.saturating_duration_since(start).as_secs_f32();
        self.part = (passed / time.as_secs_f32()).fract();
    }
}

impl<Message> Moving<'_, Message> {
    fn offset(&self, part: f32) -> Vector {
        let way = self.to - self.from;
        // Whole pixels would make it jump.
        self.from + Vector::new(way.x * part, way.y * part)
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Moving<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size.width), Length::Fixed(self.size.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        _: &layout::Limits,
    ) -> layout::Node {
        // The content may be larger than what shows of it.
        let limits = layout::Limits::new(Size::ZERO, Size::new(4000.0, 4000.0));
        let content = self.content.as_widget_mut();
        let content = content.layout(&mut tree.children[0], renderer, &limits);
        layout::Node::with_children(self.size, vec![content])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        tree.state.downcast_mut::<State>().turn(*now, self.time);
        if layout.bounds().intersects(viewport) {
            shell.request_redraw_at(*now + FRAME);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(visible) = layout.bounds().intersection(viewport) else {
            return;
        };
        let offset = self.offset(tree.state.downcast_ref::<State>().part);
        let Some(inner) = layout.children().next() else {
            return;
        };
        renderer.with_layer(visible, |renderer| {
            renderer.with_translation(offset, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    inner,
                    mouse::Cursor::Unavailable,
                    &(visible - offset),
                );
            });
        });
    }
}

impl<'a, Message: 'a> From<Moving<'a, Message>> for Element<'a, Message> {
    fn from(moving: Moving<'a, Message>) -> Self {
        Element::new(moving)
    }
}

/// A ring of dots that turns once a second.
pub struct Turning {
    size: f32,
    color: Color,
}

pub fn turning(size: f32, color: Color) -> Turning {
    Turning { size, color }
}

/// Dots around a circle, the first the brightest.
const DOTS: usize = 8;

impl<Message> Widget<Message, Theme, iced::Renderer> for Turning {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        _: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            state.turn(*now, Duration::from_secs(1));
            if layout.bounds().intersects(viewport) {
                shell.request_redraw_at(*now + FRAME);
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let part = tree.state.downcast_ref::<State>().part;
        let center = layout.bounds().center();
        let dot = self.size / 6.0;
        for index in 0..DOTS {
            let place = index as f32 / DOTS as f32;
            let angle = place * std::f32::consts::TAU;
            let radius = (self.size - dot) / 2.0;
            let brightness = 1.0 - (part - place).rem_euclid(1.0);
            let at = center + Vector::new(angle.sin() * radius, -angle.cos() * radius);
            let bounds = Rectangle {
                x: at.x - dot / 2.0,
                y: at.y - dot / 2.0,
                width: dot,
                height: dot,
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::border::rounded(dot / 2.0),
                    snap: false,
                    ..renderer::Quad::default()
                },
                Color { a: brightness * self.color.a, ..self.color },
            );
        }
    }
}

impl<'a, Message: 'a> From<Turning> for Element<'a, Message> {
    fn from(turning: Turning) -> Self {
        Element::new(turning)
    }
}

/// A drawing that plays once each time the pointer comes over it: `drawing`
/// gives the SVG for a moment from 0 to 1, or for rest with `None`.
pub struct Played {
    drawing: fn(Option<f32>) -> String,
    size: f32,
    color: Color,
    time: Duration,
}

pub fn played(drawing: fn(Option<f32>) -> String, size: f32, color: Color, time: Duration) -> Played {
    Played { drawing, size, color, time }
}

#[derive(Default)]
struct Play {
    over: bool,
    start: Option<Instant>,
    /// From 0 to 1 while it plays.
    part: Option<f32>,
}

/// Often enough to look smooth while it plays, which is briefly.
const PLAY_FRAME: Duration = Duration::from_millis(16);

impl<Message> Widget<Message, Theme, iced::Renderer> for Played {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Play>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Play::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size), Length::Fixed(self.size))
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        _: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<Play>();
        // The control around it is a little larger than the drawing.
        let over = cursor.is_over(layout.bounds().expand(6.0));
        if over && !state.over && state.start.is_none() {
            state.start = Some(Instant::now());
            state.part = Some(0.0);
            shell.request_redraw();
        }
        state.over = over;
        if let (Event::Window(window::Event::RedrawRequested(now)), Some(start)) =
            (event, state.start)
        {
            let part = now.saturating_duration_since(start).as_secs_f32() / self.time.as_secs_f32();
            if part >= 1.0 {
                state.start = None;
                state.part = None;
            } else {
                state.part = Some(part);
                shell.request_redraw_at(*now + PLAY_FRAME);
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::svg::{Handle, Renderer as _, Svg};
        let part = tree.state.downcast_ref::<Play>().part;
        let handle = Handle::from_memory((self.drawing)(part).into_bytes());
        let svg = Svg { color: Some(self.color), ..Svg::new(handle) };
        renderer.draw_svg(svg, layout.bounds(), *viewport);
    }
}

impl<'a, Message: 'a> From<Played> for Element<'a, Message> {
    fn from(played: Played) -> Self {
        Element::new(played)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_from_one_place_to_the_other() {
        let content = iced::widget::space();
        let way = (Vector::new(-12.0, 0.0), Vector::new(0.0, 6.0));
        let moving: Moving<'_, ()> = moving(content, Size::new(9.0, 9.0), way, FRAME);
        assert_eq!(moving.offset(0.0), way.0);
        assert_eq!(moving.offset(0.5), Vector::new(-6.0, 3.0));
        assert_eq!(moving.offset(1.0), way.1);
    }
}
