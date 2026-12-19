// SPDX-License-Identifier: GPL-3.0-or-later
//! What moves in the banner of the home page: one slide pushing out another,
//! and the line that shows how much of a slide's time is over.
//!
//! Both draw themselves anew for as long as they move. The application only
//! hears of them when they are done, so the page need not be built again for
//! every frame.

use std::time::{Duration, Instant};

use iced::advanced::image::{Allocation, Handle, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer,
};
use iced::{Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};

use crate::news::Turn;

/// How long one slide takes to push out another.
pub const SLIDING: Duration = Duration::from_millis(600);
/// Between the two.
const GAP: f32 = 8.0;
/// Between two pictures of the line. It is slow, so more would not show.
const FRAME: Duration = Duration::from_millis(16);

/// Time that passes, or stands still.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Clock {
    /// What had passed when it was last started or stopped.
    pub passed: Duration,
    pub since: Option<Instant>,
}

impl Clock {
    pub fn read(&self, now: Instant) -> Duration {
        let running = self.since.map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        self.passed + running
    }

    pub fn run(&mut self, running: bool, now: Instant) {
        if running != self.since.is_some() {
            self.passed = self.read(now);
            self.since = running.then_some(now);
        }
    }
}

/// A slide that is being pushed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaving {
    pub index: usize,
    pub since: Instant,
    /// To the left.
    pub forward: bool,
}

impl Leaving {
    /// Slide `index` makes room for slide `next`.
    pub fn new(index: usize, next: usize, turn: Turn, now: Instant) -> Leaving {
        Leaving {
            index,
            since: now,
            forward: match turn {
                // After the last comes the first, and not from behind.
                Turn::Next | Turn::Elapsed(_) => true,
                Turn::Previous => false,
                _ => next > index,
            },
        }
    }
}

fn part(passed: Duration, whole: Duration) -> f32 {
    (passed.as_secs_f32() / whole.as_secs_f32()).clamp(0.0, 1.0)
}

/// Slow at both ends.
fn eased(part: f32) -> f32 {
    part * part * (3.0 - 2.0 * part)
}

/// A line that grows to the full width in `whole`, then says `over`.
pub struct Line<Message> {
    pub clock: Clock,
    pub whole: Duration,
    pub color: Color,
    pub height: f32,
    pub over: Message,
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for Line<Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Instant>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(None::<Instant>)
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, self.height)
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
        *tree.state.downcast_mut() = Some(*now);
        if self.clock.since.is_none() {
            return;
        }
        let left = self.whole.saturating_sub(self.clock.read(*now));
        if left.is_zero() {
            shell.publish(self.over.clone());
        } else if layout.bounds().intersects(viewport) {
            shell.request_redraw_at(*now + FRAME.min(left));
        } else {
            // Out of sight only the end matters.
            shell.request_redraw_at(*now + left);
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
        let passed = match tree.state.downcast_ref::<Option<Instant>>() {
            Some(now) => self.clock.read(*now),
            None => self.clock.passed,
        };
        let bounds = layout.bounds();
        let width = bounds.width * part(passed, self.whole);
        if width > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle { width, ..bounds },
                    // Its end moves by less than a pixel at a time.
                    snap: false,
                    ..renderer::Quad::default()
                },
                self.color,
            );
        }
    }
}

impl<'a, Message: Clone + 'a> From<Line<Message>> for Element<'a, Message> {
    fn from(line: Line<Message>) -> Self {
        Element::new(line)
    }
}

/// A slide, and the one it pushes out.
pub struct Slides<'a, Message> {
    /// The slide, and then the one that leaves, if any.
    content: Vec<Element<'a, Message>>,
    sliding: Option<Sliding<Message>>,
    keep: Vec<Handle>,
}

struct Sliding<Message> {
    leaving: Leaving,
    over: Message,
}

/// `keep`: pictures of the other slides, which the renderer is to have at
/// hand. It would show a blank for the moment it takes to load one.
pub fn slides<'a, Message>(
    slide: Element<'a, Message>,
    keep: Vec<Handle>,
) -> Slides<'a, Message> {
    Slides {
        content: vec![slide],
        sliding: None,
        keep,
    }
}

impl<'a, Message> Slides<'a, Message> {
    /// Has `slide` pushed out, and says `over` when it is gone.
    pub fn pushing(
        mut self,
        slide: Element<'a, Message>,
        leaving: Leaving,
        over: Message,
    ) -> Self {
        self.content.push(slide);
        self.sliding = Some(Sliding { leaving, over });
        self
    }

    /// How far the slide and the leaving one are from their place.
    fn offsets(&self, now: Option<Instant>, width: f32) -> [f32; 2] {
        let Some(sliding) = &self.sliding else {
            return [0.0; 2];
        };
        let Leaving { since, forward, .. } = sliding.leaving;
        let passed = now.map_or(Duration::ZERO, |now| now.saturating_duration_since(since));
        let way = (width + GAP) * if forward { 1.0 } else { -1.0 };
        let left = way * (1.0 - eased(part(passed, SLIDING)));
        [left, left - way]
    }
}

#[derive(Default)]
struct State {
    now: Option<Instant>,
    kept: Vec<(Handle, Option<Allocation>)>,
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for Slides<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.content.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.content);
    }

    fn size(&self) -> Size<Length> {
        self.content[0].as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let nodes: Vec<_> = self
            .content
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(slide, tree)| slide.as_widget_mut().layout(tree, renderer, limits))
            .collect();
        layout::Node::with_children(nodes[0].size(), nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(layout) = layout.children().next() {
            let slide = self.content[0].as_widget_mut();
            slide.operate(&mut tree.children[0], layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            state.now = Some(*now);
            state.kept.retain(|(handle, _)| self.keep.contains(handle));
            let is_kept = |handle: &&Handle| state.kept.iter().any(|(kept, _)| kept == *handle);
            let missing = self.keep.iter().find(|handle| !is_kept(handle)).cloned();
            if let Some(sliding) = &self.sliding {
                if now.saturating_duration_since(sliding.leaving.since) >= SLIDING {
                    shell.publish(sliding.over.clone());
                } else {
                    shell.request_redraw();
                }
            } else if let Some(handle) = missing {
                // One at a time, as this holds up the window.
                let allocation = renderer.load_image(&handle).ok();
                state.kept.push((handle, allocation));
                shell.request_redraw();
            }
        }
        // A slide is not to be clicked while it moves.
        let cursor = match self.sliding {
            Some(_) => mouse::Cursor::Unavailable,
            None => cursor,
        };
        for ((slide, tree), layout) in
            self.content.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            slide
                .as_widget_mut()
                .update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        match layout.children().next() {
            Some(layout) if self.sliding.is_none() => self.content[0]
                .as_widget()
                .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer),
            _ => mouse::Interaction::None,
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(visible) = bounds.intersection(viewport) else {
            return;
        };
        let slides = self.content.iter().zip(&tree.children).zip(layout.children());
        if self.sliding.is_none() {
            for ((slide, tree), layout) in slides {
                slide.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
            return;
        }
        let now = tree.state.downcast_ref::<State>().now;
        let offsets = self.offsets(now, bounds.width);
        for (((slide, tree), layout), offset) in slides.zip(offsets) {
            // Where the visible part is for something that is moved.
            let viewport = visible + Vector::new(-offset, 0.0);
            renderer.with_layer(visible, |renderer| {
                renderer.with_translation(Vector::new(offset, 0.0), |renderer| {
                    slide.as_widget().draw(
                        tree,
                        renderer,
                        theme,
                        style,
                        layout,
                        mouse::Cursor::Unavailable,
                        &viewport,
                    );
                });
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content[0].as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<Slides<'a, Message>> for Element<'a, Message> {
    fn from(slides: Slides<'a, Message>) -> Self {
        Element::new(slides)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_stands_still_while_stopped() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut clock = Clock::default();
        assert_eq!(clock.read(at(5)), Duration::ZERO);
        clock.run(true, at(5));
        clock.run(true, at(6));
        assert_eq!(clock.read(at(8)), Duration::from_secs(3));
        clock.run(false, at(8));
        assert_eq!(clock.read(at(20)), Duration::from_secs(3));
        clock.run(true, at(20));
        assert_eq!(clock.read(at(21)), Duration::from_secs(4));
        assert_eq!(clock.read(at(1)), Duration::from_secs(3), "time does not go back");
    }

    #[test]
    fn slides_go_the_way_one_turns() {
        let forward = |index, next, turn| Leaving::new(index, next, turn, Instant::now()).forward;
        assert!(forward(2, 0, Turn::Next) && forward(2, 0, Turn::Elapsed(2)));
        assert!(!forward(0, 2, Turn::Previous));
        assert!(forward(0, 2, Turn::To(2)) && !forward(2, 0, Turn::To(0)));
    }

    #[test]
    fn one_slide_pushes_out_the_other() {
        let start = Instant::now();
        let slide = || -> Element<'static, ()> { iced::widget::space().into() };
        let moving = |forward| {
            let leaving = Leaving {
                index: 0,
                since: start,
                forward,
            };
            slides(slide(), Vec::new()).pushing(slide(), leaving, ())
        };
        let at = |forward, part: f32| {
            moving(forward).offsets(Some(start + SLIDING.mul_f32(part)), 92.0)
        };
        assert_eq!(at(true, 0.0), [100.0, 0.0]);
        assert_eq!(at(true, 2.0), [0.0, -100.0]);
        assert_eq!(at(false, 0.0), [-100.0, 0.0]);
        assert_eq!(at(false, 2.0), [0.0, 100.0]);
        let [enters, leaves] = at(true, 0.5);
        assert!((enters - 50.0).abs() < 0.1 && (leaves + 50.0).abs() < 0.1);
        assert!(at(true, 0.1)[0] > 95.0, "it starts slowly");
        assert_eq!(slides(slide(), Vec::new()).offsets(Some(start), 92.0), [0.0; 2]);
    }
}
