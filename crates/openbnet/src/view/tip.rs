// SPDX-License-Identifier: GPL-3.0-or-later
//! A tooltip that behaves as the official client's: it shows once the
//! pointer rests on something, stays where it showed, and goes away as soon
//! as the pointer moves. It shows again only after the pointer has left and
//! come back.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

use crate::app::Message;

/// How long the pointer rests before the tooltip shows.
const REST: Duration = Duration::from_millis(500);
/// Where the tooltip shows, from the pointer: below and to the right of it.
const OFFSET: Vector = Vector::new(12.0, 16.0);

pub struct Tip<'a> {
    content: Element<'a, Message>,
    tip: Element<'a, Message>,
}

/// `content` with `tip` shown when the pointer rests on it.
pub fn tip<'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl Into<Element<'a, Message>>,
) -> Tip<'a> {
    Tip { content: content.into(), tip: tip.into() }
}

#[derive(Debug, Clone, Copy, Default)]
enum State {
    /// The pointer is elsewhere.
    #[default]
    Away,
    /// The pointer is on it, still since `since`.
    Resting { since: Instant, at: Point },
    Shown { at: Point },
    /// It showed and the pointer moved: no more until the pointer leaves.
    Done,
}

impl Widget<Message, Theme, Renderer> for Tip<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::new(&self.tip)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget(), self.tip.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let over = cursor.position_over(layout.bounds());
        let moved = matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }));
        let redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        let now = Instant::now();
        match (*state, over) {
            (State::Away, None) | (State::Done, Some(_)) => {}
            (_, None) => {
                let was_shown = matches!(*state, State::Shown { .. });
                *state = State::Away;
                if was_shown {
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
            }
            (State::Away, Some(at)) => {
                *state = State::Resting { since: now, at };
                shell.request_redraw_at(now + REST);
            }
            (State::Resting { at: was, .. }, Some(at)) if moved && was != at => {
                *state = State::Resting { since: now, at };
                shell.request_redraw_at(now + REST);
            }
            (State::Resting { since, at }, Some(_)) if redraw || moved => {
                if since.elapsed() >= REST {
                    *state = State::Shown { at };
                    shell.invalidate_layout();
                    shell.request_redraw();
                } else {
                    shell.request_redraw_at(since + REST);
                }
            }
            (State::Shown { at: was }, Some(at)) if moved && was != at => {
                *state = State::Done;
                shell.invalidate_layout();
                shell.request_redraw();
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let state = *tree.state.downcast_ref::<State>();
        let mut children = tree.children.iter_mut();
        let content = self.content.as_widget_mut().overlay(
            children.next()?,
            layout,
            renderer,
            viewport,
            translation,
        );
        let shown = match state {
            State::Shown { at } => Some(overlay::Element::new(Box::new(Shown {
                tip: &mut self.tip,
                tree: children.next()?,
                at: at + translation + OFFSET,
            }))),
            _ => None,
        };
        match (content, shown) {
            (None, None) => None,
            (Some(one), None) | (None, Some(one)) => Some(one),
            (Some(content), Some(shown)) => {
                Some(overlay::Group::with_children(vec![content, shown]).overlay())
            }
        }
    }
}

struct Shown<'a, 'b> {
    tip: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    at: Point,
}

impl overlay::Overlay<Message, Theme, Renderer> for Shown<'_, '_> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let node = self.tip.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        // Kept inside the window.
        let size = node.size();
        let x = self.at.x.min(bounds.width - size.width).max(0.0);
        let y = self.at.y.min(bounds.height - size.height).max(0.0);
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.tip.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &Rectangle::with_size(Size::INFINITE),
        );
    }
}

impl<'a> From<Tip<'a>> for Element<'a, Message> {
    fn from(tip: Tip<'a>) -> Self {
        Element::new(tip)
    }
}
