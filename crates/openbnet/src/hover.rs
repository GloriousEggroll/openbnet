// SPDX-License-Identifier: GPL-3.0-or-later
//! A card that opens under a control while the pointer is on it. Unlike a
//! tooltip it stays while the pointer is on the card, which may hold a
//! button. Whether it is open is the widget's own state.

use std::time::{Duration, Instant};

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Overlay, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, window};

/// How long the pointer rests on the control before its card opens, so that
/// crossing a row of them does not flicker.
const DELAY: Duration = Duration::from_millis(150);
/// Between the control and the card; the arrow is in it.
const GAP: f32 = 8.0;
/// Between the card and the edge of the window.
const MARGIN: f32 = 8.0;
pub const ARROW: Size = Size::new(16.0, 8.0);

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Idle,
    /// The pointer came at this moment.
    Waiting(Instant),
    Open,
}

/// Where a card opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Under its control, with an arrow that points at it.
    Below,
    /// Right of it, without one: for a list at the window's left.
    Right,
}

struct Hover<'a, Message> {
    control: Element<'a, Message>,
    card: Element<'a, Message>,
    /// Points from the card to the control. [`ARROW`] in size.
    arrow: Element<'a, Message>,
    side: Side,
    enabled: bool,
}

/// `control`, with `card` opening beside it. Not `enabled` while something
/// else is open.
pub fn hover<'a, Message: 'a>(
    control: impl Into<Element<'a, Message>>,
    card: impl Into<Element<'a, Message>>,
    arrow: impl Into<Element<'a, Message>>,
    side: Side,
    enabled: bool,
) -> Element<'a, Message> {
    Element::new(Hover {
        control: control.into(),
        card: card.into(),
        arrow: arrow.into(),
        side,
        enabled,
    })
}

/// Where a card goes: centred under the control or right of it, inside the
/// window.
fn place(control: Rectangle, card: Size, window: Size, side: Side) -> Point {
    if side == Side::Right {
        let lowest = (window.height - MARGIN - card.height).max(MARGIN);
        return Point::new(
            control.x + control.width + GAP,
            (control.center_y() - card.height / 2.0).clamp(MARGIN, lowest),
        );
    }
    let furthest = (window.width - MARGIN - card.width).max(MARGIN);
    Point::new(
        (control.center_x() - card.width / 2.0).clamp(MARGIN, furthest),
        control.y + control.height + GAP,
    )
}

/// Whether the card stays open with the pointer here: on the control, on the
/// card, or on the way from one to the other.
fn holds(control: Rectangle, card: Rectangle, pointer: Point, side: Side) -> bool {
    let way = match side {
        Side::Below => Rectangle { height: (card.y - control.y).max(control.height), ..control },
        Side::Right => Rectangle { width: (card.x - control.x).max(control.width), ..control },
    };
    way.contains(pointer) || card.contains(pointer)
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Hover<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::Idle)
    }

    fn children(&self) -> Vec<Tree> {
        vec![
            Tree::new(&self.control),
            Tree::new(&self.card),
            Tree::new(&self.arrow),
        ]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.control, &self.card, &self.arrow]);
    }

    fn size(&self) -> Size<Length> {
        self.control.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.control.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.control
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.control
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        if let Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_)) = event {
            let state = tree.state.downcast_mut::<State>();
            let over = self.enabled && cursor.is_over(layout.bounds());
            let now = match event {
                Event::Window(window::Event::RedrawRequested(now)) => *now,
                _ => Instant::now(),
            };
            match *state {
                State::Idle if over => {
                    *state = State::Waiting(now);
                    shell.request_redraw_at(now + DELAY);
                }
                State::Waiting(_) if !over => *state = State::Idle,
                State::Waiting(since) if now >= since + DELAY => {
                    *state = State::Open;
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
                State::Waiting(since) => shell.request_redraw_at(since + DELAY),
                State::Open if !self.enabled => {
                    *state = State::Idle;
                    shell.invalidate_layout();
                }
                // The card decides when it closes: the pointer may be on it.
                State::Open | State::Idle => {}
            }
        }

        self.control.as_widget_mut().update(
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
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.control.as_widget().mouse_interaction(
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
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.control.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        let [_, card_tree, arrow_tree] = tree.children.as_mut_slice() else {
            return None;
        };
        (self.enabled && *state == State::Open).then(|| {
            overlay::Element::new(Box::new(Card {
                control: layout.bounds() + translation,
                card: &mut self.card,
                card_tree,
                arrow: &mut self.arrow,
                arrow_tree,
                side: self.side,
                state,
            }))
        })
    }
}

struct Card<'a, 'b, Message> {
    /// Bounds of the control, in the window.
    control: Rectangle,
    card: &'b mut Element<'a, Message>,
    card_tree: &'b mut Tree,
    arrow: &'b mut Element<'a, Message>,
    arrow_tree: &'b mut Tree,
    side: Side,
    state: &'b mut State,
}

/// The layouts of the card and the arrow.
fn parts(layout: Layout<'_>) -> (Layout<'_>, Layout<'_>) {
    let mut children = layout.children();
    (
        children.next().expect("the card"),
        children.next().expect("the arrow"),
    )
}

impl<Message> Overlay<Message, Theme, iced::Renderer> for Card<'_, '_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, window: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, window);
        let card = self.card.as_widget_mut().layout(self.card_tree, renderer, &limits);
        let at = place(self.control, card.size(), window, self.side);
        let limits = layout::Limits::new(Size::ZERO, ARROW);
        let arrow = self.arrow.as_widget_mut().layout(self.arrow_tree, renderer, &limits);
        // Over the card's border by a pixel, so the two are one shape.
        let tip = Point::new(
            self.control.center_x() - ARROW.width / 2.0,
            at.y - ARROW.height + 1.0,
        );
        layout::Node::with_children(window, vec![card.move_to(at), arrow.move_to(tip)])
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let (card, arrow) = parts(layout);
        let window = layout.bounds();
        self.card
            .as_widget()
            .draw(self.card_tree, renderer, theme, style, card, cursor, &window);
        if self.side == Side::Below {
            self.arrow
                .as_widget()
                .draw(self.arrow_tree, renderer, theme, style, arrow, cursor, &window);
        }
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.card
            .as_widget_mut()
            .operate(self.card_tree, parts(layout).0, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let (card, _) = parts(layout);
        let left = match event {
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(window::Event::Unfocused) => {
                true
            }
            Event::Mouse(_) => cursor
                .position()
                .is_none_or(|pointer| !holds(self.control, card.bounds(), pointer, self.side)),
            _ => false,
        };
        if left {
            *self.state = State::Idle;
            shell.invalidate_layout();
            shell.request_redraw();
            return;
        }
        let window = layout.bounds();
        self.card.as_widget_mut().update(
            self.card_tree,
            event,
            card,
            cursor,
            renderer,
            clipboard,
            shell,
            &window,
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let (card, _) = parts(layout);
        if !cursor.is_over(card.bounds()) {
            return mouse::Interaction::None;
        }
        let window = layout.bounds();
        let inside = self
            .card
            .as_widget()
            .mouse_interaction(self.card_tree, card, cursor, &window, renderer);
        // Never none, or what is below the card would see the pointer too.
        inside.max(mouse::Interaction::Idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROL: Rectangle = Rectangle {
        x: 100.0,
        y: 70.0,
        width: 50.0,
        height: 40.0,
    };

    #[test]
    fn cards_stay_inside_the_window() {
        let (card, window) = (Size::new(160.0, 90.0), Size::new(600.0, 400.0));
        assert_eq!(place(CONTROL, card, window, Side::Below), Point::new(45.0, 118.0));
        let left = Rectangle { x: 10.0, ..CONTROL };
        assert_eq!(place(left, card, window, Side::Below).x, MARGIN);
        let right = Rectangle { x: 560.0, ..CONTROL };
        assert_eq!(place(right, card, window, Side::Below).x, 432.0);
    }

    #[test]
    fn the_pointer_can_go_from_the_control_to_the_card() {
        let card = Rectangle::new(Point::new(45.0, 118.0), Size::new(160.0, 90.0));
        let holds = |x, y| holds(CONTROL, card, Point::new(x, y), Side::Below);
        assert!(holds(120.0, 80.0));
        assert!(holds(120.0, 114.0));
        assert!(holds(50.0, 200.0));
        // The next control, beside the gap, and below the card.
        assert!(!holds(160.0, 80.0));
        assert!(!holds(60.0, 114.0));
        assert!(!holds(120.0, 209.0));
    }

    #[test]
    fn a_card_beside_a_list_is_level_with_its_entry() {
        let window = Size::new(1000.0, 600.0);
        let card = Size::new(200.0, 120.0);
        let entry = Rectangle::new(Point::new(10.0, 300.0), Size::new(180.0, 40.0));
        let at = place(entry, card, window, Side::Right);
        assert_eq!(at, Point::new(190.0 + GAP, 260.0));
        let card = Rectangle::new(at, card);
        // The way from the one to the other keeps it open.
        assert!(holds(entry, card, Point::new(193.0, 310.0), Side::Right));
        assert!(!holds(entry, card, Point::new(193.0, 345.0), Side::Right));
        // It stays in the window beside the first and the last entry.
        let first = Rectangle { y: 10.0, ..entry };
        assert_eq!(place(first, card.size(), window, Side::Right).y, MARGIN);
        let last = Rectangle { y: 560.0, ..entry };
        assert_eq!(place(last, card.size(), window, Side::Right).y, 600.0 - MARGIN - 120.0);
    }
}
