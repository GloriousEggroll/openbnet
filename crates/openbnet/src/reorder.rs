// SPDX-License-Identifier: GPL-3.0-or-later
//! Cells of one size, in rows, whose order the user changes by dragging one.
//! The order is the application's state: the widget only says which cell was
//! dropped where.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget};
use iced::advanced::{layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

use crate::theme;

/// How far the pointer moves before a click has become a drag.
const THRESHOLD: f32 = 6.0;

/// How the cells lie.
#[derive(Debug, Clone, Copy)]
pub struct Cells {
    pub size: Size,
    pub columns: usize,
    pub count: usize,
}

impl Cells {
    /// The cell at a place relative to the first one.
    fn at(&self, point: Point) -> Option<usize> {
        if point.x < 0.0 || point.y < 0.0 {
            return None;
        }
        let column = (point.x / self.size.width) as usize;
        let index = (point.y / self.size.height) as usize * self.columns + column;
        (column < self.columns && index < self.count).then_some(index)
    }

    /// Before which cell one dropped at `point` goes; `count` for the end.
    fn gap(&self, point: Point) -> usize {
        if self.columns == 1 {
            return ((point.y / self.size.height).round().max(0.0) as usize).min(self.count);
        }
        let rows = self.count.div_ceil(self.columns.max(1)).max(1);
        let row = ((point.y / self.size.height).max(0.0) as usize).min(rows - 1);
        let column = ((point.x / self.size.width).round().max(0.0) as usize).min(self.columns);
        (row * self.columns + column).min(self.count)
    }

    /// The line where a cell goes in, relative to the first one.
    fn line(&self, gap: usize) -> Rectangle {
        // Between the rows of a list rather than beside its one column.
        if self.columns == 1 {
            return Rectangle {
                x: 6.0,
                y: (gap as f32 * self.size.height - 1.0).max(0.0),
                width: self.size.width - 12.0,
                height: 2.0,
            };
        }
        let columns = self.columns.max(1);
        // The end of a row rather than the start of one not there.
        let (row, column) = if gap == self.count && gap > 0 && gap.is_multiple_of(columns) {
            (gap / columns - 1, columns)
        } else {
            (gap / columns, gap % columns)
        };
        Rectangle {
            x: (column as f32 * self.size.width - 1.0).max(0.0),
            y: row as f32 * self.size.height + 6.0,
            width: 2.0,
            height: self.size.height - 12.0,
        }
    }
}

struct Reorder<'a, Message> {
    content: Element<'a, Message>,
    cells: Cells,
    on_drop: Box<dyn Fn(usize, usize) -> Message + 'a>,
}

/// `content` shows the cells as `cells` says. `on_drop` gets the cell that
/// was dragged and the one it goes before.
pub fn reorder<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    cells: Cells,
    on_drop: impl Fn(usize, usize) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(Reorder {
        content: content.into(),
        cells,
        on_drop: Box::new(on_drop),
    })
}

#[derive(Debug, Default, Clone, Copy)]
enum State {
    #[default]
    Idle,
    Pressed { cell: usize, at: Point },
    Dragging { cell: usize, gap: usize },
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Reorder<'_, Message> {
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
        tree.diff_children(&[&self.content]);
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
        let state = tree.state.downcast_mut::<State>();
        let origin = layout.position() - Point::ORIGIN;
        let released = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        );
        let dragging = matches!(state, State::Dragging { .. });
        // Where the pointer is among the cells. Not the position the event
        // gives: in a list that has been scrolled, only the cursor that the
        // list hands down has the scroll taken off. Past the list's edge it
        // floats, and still says where.
        let pointer = cursor.land().position();
        match (event, *state) {
            (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), _) => {
                *state = cursor
                    .position_over(layout.bounds())
                    .and_then(|at| Some((self.cells.at(at - origin)?, at)))
                    .map_or(State::Idle, |(cell, at)| State::Pressed { cell, at });
            }
            (Event::Mouse(mouse::Event::CursorMoved { .. }), State::Pressed { cell, at }) => {
                let moved = pointer.filter(|position| position.distance(at) >= THRESHOLD);
                if let Some(position) = moved {
                    let gap = self.cells.gap(position - origin);
                    *state = State::Dragging { cell, gap };
                    shell.request_redraw();
                }
            }
            (
                Event::Mouse(mouse::Event::CursorMoved { .. }),
                State::Dragging { cell, gap: before },
            ) => {
                let gap = pointer.map_or(before, |position| self.cells.gap(position - origin));
                if gap != before {
                    *state = State::Dragging { cell, gap };
                    shell.request_redraw();
                }
            }
            _ if released => {
                if let State::Dragging { cell, gap } = *state
                    && cell < self.cells.count
                {
                    // Beside itself is where it is.
                    if gap != cell && gap != cell + 1 {
                        shell.publish((self.on_drop)(cell, gap));
                    }
                    shell.request_redraw();
                }
                *state = State::Idle;
            }
            _ => {}
        }
        // The end of a drag is no click, which a cell takes a release that
        // is not over it for.
        let cursor = if dragging { mouse::Cursor::Unavailable } else { cursor };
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
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if let State::Dragging { .. } = tree.state.downcast_ref() {
            return mouse::Interaction::Grabbing;
        }
        self.content
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.content
            .as_widget()
            .draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        if let State::Dragging { gap, .. } = *tree.state.downcast_ref() {
            let line = self.cells.line(gap) + (layout.position() - Point::ORIGIN);
            // On top of the pictures, which are drawn after plain areas.
            renderer.with_layer(*viewport, |renderer| {
                let quad = renderer::Quad {
                    bounds: line,
                    ..renderer::Quad::default()
                };
                renderer.fill_quad(quad, theme::MARKER);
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

    const CELLS: Cells = Cells {
        size: Size::new(50.0, 40.0),
        columns: 4,
        count: 6,
    };

    #[test]
    fn cells_are_found_by_place() {
        assert_eq!(CELLS.at(Point::new(10.0, 10.0)), Some(0));
        assert_eq!(CELLS.at(Point::new(199.0, 39.0)), Some(3));
        assert_eq!(CELLS.at(Point::new(60.0, 50.0)), Some(5));
        assert_eq!(CELLS.at(Point::new(110.0, 50.0)), None);
        assert_eq!(CELLS.at(Point::new(201.0, 10.0)), None);
        assert_eq!(CELLS.at(Point::new(-1.0, 10.0)), None);
    }

    #[test]
    fn a_drop_goes_to_the_nearest_gap() {
        assert_eq!(CELLS.gap(Point::new(20.0, 10.0)), 0);
        assert_eq!(CELLS.gap(Point::new(30.0, 10.0)), 1);
        assert_eq!(CELLS.gap(Point::new(900.0, 10.0)), 4);
        assert_eq!(CELLS.gap(Point::new(900.0, 300.0)), 6);
        assert_eq!(CELLS.gap(Point::new(-90.0, -5.0)), 0);
        assert_eq!(CELLS.line(5).position(), Point::new(49.0, 46.0));
        let full = Cells { count: 4, ..CELLS };
        assert_eq!(full.line(4).position(), Point::new(199.0, 6.0));
    }

    #[test]
    fn in_a_list_a_drop_goes_between_rows() {
        let list = Cells { size: Size::new(180.0, 40.0), columns: 1, count: 3 };
        assert_eq!(list.at(Point::new(90.0, 45.0)), Some(1));
        assert_eq!(list.gap(Point::new(170.0, 5.0)), 0);
        assert_eq!(list.gap(Point::new(5.0, 65.0)), 2);
        assert_eq!(list.gap(Point::new(5.0, 900.0)), 3);
        let line = list.line(2);
        assert_eq!((line.y, line.height), (79.0, 2.0));
        assert!(line.width > 100.0);
    }
}
