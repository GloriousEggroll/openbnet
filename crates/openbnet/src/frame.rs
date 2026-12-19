// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window without system decorations has to do itself: be moved by
//! its top and resized by its edges. The desktop does the moving and
//! resizing; the widget here only says when it should begin.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::window::Direction;
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

/// How far from the edge of the window it can be resized, and how far from a
/// corner along an edge both sides move.
const EDGE: f32 = 5.0;
const CORNER: f32 = 16.0;
/// How far the pointer moves with its button down before the window follows.
/// Without this a double click would start moving the window.
const DRAG: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Edge {
    /// The edge at `point` of a window of this size.
    fn at(point: Point, window: Size) -> Option<Edge> {
        let (right, bottom) = (window.width - point.x, window.height - point.y);
        let inside = [point.x, point.y, right, bottom].iter().all(|gap| *gap >= 0.0);
        let on_edge = [point.x, point.y, right, bottom].iter().any(|gap| *gap < EDGE);
        if !inside || !on_edge {
            return None;
        }
        let near = |gap: f32| gap < CORNER;
        Some(match (near(point.x), near(right), near(point.y), near(bottom)) {
            (true, _, true, _) => Edge::TopLeft,
            (_, true, true, _) => Edge::TopRight,
            (true, _, _, true) => Edge::BottomLeft,
            (_, true, _, true) => Edge::BottomRight,
            (true, ..) => Edge::Left,
            (_, true, ..) => Edge::Right,
            (_, _, true, _) => Edge::Top,
            _ => Edge::Bottom,
        })
    }

    pub fn direction(self) -> Direction {
        match self {
            Edge::Top => Direction::North,
            Edge::Bottom => Direction::South,
            Edge::Left => Direction::West,
            Edge::Right => Direction::East,
            Edge::TopLeft => Direction::NorthWest,
            Edge::TopRight => Direction::NorthEast,
            Edge::BottomLeft => Direction::SouthWest,
            Edge::BottomRight => Direction::SouthEast,
        }
    }

    fn cursor(self) -> mouse::Interaction {
        match self {
            Edge::Top | Edge::Bottom => mouse::Interaction::ResizingVertically,
            Edge::Left | Edge::Right => mouse::Interaction::ResizingHorizontally,
            Edge::TopLeft | Edge::BottomRight => mouse::Interaction::ResizingDiagonallyDown,
            Edge::TopRight | Edge::BottomLeft => mouse::Interaction::ResizingDiagonallyUp,
        }
    }
}

enum Role<'a, Message> {
    /// The whole window.
    Window(Box<dyn Fn(Edge) -> Message + 'a>),
    /// The part it is moved by.
    Bar {
        drag: Message,
        double_click: Option<Message>,
    },
}

#[derive(Default)]
struct State {
    /// Where the button went down on the bar.
    pressed: Option<Point>,
    last_click: Option<mouse::Click>,
}

struct Frame<'a, Message> {
    content: Element<'a, Message>,
    role: Role<'a, Message>,
}

/// A whole window that can be resized by its edges.
pub fn resizable<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_resize: impl Fn(Edge) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(Frame {
        content: content.into(),
        role: Role::Window(Box::new(on_resize)),
    })
}

/// A part of a window to move it by, where nothing in it takes the click.
pub fn bar<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    drag: Message,
    double_click: Option<Message>,
) -> Element<'a, Message> {
    Element::new(Frame {
        content: content.into(),
        role: Role::Bar { drag, double_click },
    })
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for Frame<'_, Message> {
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
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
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
        self.content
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
        let press = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        );
        // The edges come before what is in the window.
        if let Role::Window(on_resize) = &self.role
            && press
            && let Some(point) = cursor.position_in(layout.bounds())
            && let Some(edge) = Edge::at(point, layout.bounds().size())
        {
            shell.publish(on_resize(edge));
            shell.capture_event();
            return;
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

        let Role::Bar { drag, double_click } = &self.role else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.pressed = None;
                // What is in the bar comes before moving the window.
                let Some(point) = cursor.position_over(layout.bounds()) else {
                    return;
                };
                if shell.is_event_captured() {
                    return;
                }
                let click = mouse::Click::new(point, mouse::Button::Left, state.last_click);
                state.last_click = Some(click);
                match double_click {
                    Some(message) if click.kind() == mouse::click::Kind::Double => {
                        shell.publish(message.clone());
                    }
                    _ => state.pressed = Some(point),
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(from), Some(to)) = (state.pressed, cursor.position())
                    && from.distance(to) >= DRAG
                {
                    // The desktop has the pointer from here on.
                    state.pressed = None;
                    shell.publish(drag.clone());
                }
            }
            Event::Mouse(
                mouse::Event::ButtonReleased(mouse::Button::Left) | mouse::Event::CursorLeft,
            ) => state.pressed = None,
            _ => {}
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
        if let Role::Window(_) = self.role
            && let Some(point) = cursor.position_in(layout.bounds())
            && let Some(edge) = Edge::at(point, layout.bounds().size())
        {
            return edge.cursor();
        }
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
        renderer: &mut iced::Renderer,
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

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{button, column, space, text};
    use iced_test::simulator::{Simulator, click};

    const WINDOW: Size = Size::new(400.0, 300.0);

    #[test]
    fn edges_and_corners() {
        let at = |x, y| Edge::at(Point::new(x, y), WINDOW);
        assert_eq!(at(0.0, 0.0), Some(Edge::TopLeft));
        assert_eq!(at(12.0, 2.0), Some(Edge::TopLeft));
        assert_eq!(at(2.0, 12.0), Some(Edge::TopLeft));
        assert_eq!(at(399.0, 1.0), Some(Edge::TopRight));
        assert_eq!(at(1.0, 290.0), Some(Edge::BottomLeft));
        assert_eq!(at(390.0, 299.0), Some(Edge::BottomRight));
        assert_eq!(at(200.0, 2.0), Some(Edge::Top));
        assert_eq!(at(200.0, 298.0), Some(Edge::Bottom));
        assert_eq!(at(2.0, 150.0), Some(Edge::Left));
        assert_eq!(at(398.0, 150.0), Some(Edge::Right));
        // Near a corner but on no edge, inside, and outside.
        assert_eq!(at(10.0, 10.0), None);
        assert_eq!(at(200.0, 150.0), None);
        assert_eq!(at(200.0, -1.0), None);
        assert_eq!(at(401.0, 150.0), None);
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Did {
        Resize(Edge),
        Drag,
        Toggle,
        Press,
    }

    fn window() -> Element<'static, Did> {
        let top = iced::widget::row![
            button(text("Inside")).on_press(Did::Press),
            space().width(iced::Fill).height(40),
        ];
        resizable(
            column![bar(top, Did::Drag, Some(Did::Toggle)), space().height(iced::Fill)],
            Did::Resize,
        )
    }

    fn messages(act: impl Fn(&mut Simulator<'_, Did>)) -> Vec<Did> {
        let mut ui = Simulator::with_size(iced::Settings::default(), WINDOW, window());
        act(&mut ui);
        ui.into_messages().collect()
    }

    fn move_to(ui: &mut Simulator<'_, Did>, x: f32, y: f32) {
        let position = Point::new(x, y);
        ui.point_at(position);
        ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
    }

    fn press(ui: &mut Simulator<'_, Did>) {
        ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
    }

    #[test]
    fn the_bar_moves_the_window_once_the_pointer_does() {
        let did = messages(|ui| {
            move_to(ui, 200.0, 20.0);
            press(ui);
            move_to(ui, 202.0, 20.0);
        });
        assert_eq!(did, []);
        let did = messages(|ui| {
            move_to(ui, 200.0, 20.0);
            press(ui);
            move_to(ui, 210.0, 20.0);
            move_to(ui, 220.0, 20.0);
        });
        assert_eq!(did, [Did::Drag]);
        // Not from below the bar.
        let did = messages(|ui| {
            move_to(ui, 200.0, 150.0);
            press(ui);
            move_to(ui, 250.0, 150.0);
        });
        assert_eq!(did, []);
    }

    #[test]
    fn a_double_click_toggles_and_buttons_keep_their_clicks() {
        let did = messages(|ui| {
            move_to(ui, 200.0, 20.0);
            ui.simulate(click());
            ui.simulate(click());
        });
        assert_eq!(did, [Did::Toggle]);
        let did = messages(|ui| {
            ui.click("Inside").unwrap();
            ui.click("Inside").unwrap();
        });
        assert_eq!(did, [Did::Press, Did::Press]);
    }

    #[test]
    fn the_edges_resize_before_anything_else() {
        let did = messages(|ui| {
            move_to(ui, 200.0, 1.0);
            press(ui);
            move_to(ui, 200.0, 30.0);
        });
        assert_eq!(did, [Did::Resize(Edge::Top)]);
    }
}
