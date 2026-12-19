// SPDX-License-Identifier: GPL-3.0-or-later
//! A menu attached to a control, drawn above everything else. iced's own
//! pick list cannot show separators, headings or a highlighted entry, so
//! openbnet builds its menus from ordinary widgets and lets this place them.
//!
//! Whether a menu is open is the application's state: the widget only asks
//! for it to be closed, on Escape or a click elsewhere.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Overlay, Shell, Widget, layout, mouse, overlay, renderer};
use iced::keyboard::{self, key};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector, touch, window};

use crate::fit::Lacking;

/// Space between the control and its menu, and between the menu and the
/// window's edge.
const GAP: f32 = 4.0;
/// Between an entry and its menu, which overlaps the menu it is in a little.
const SUBMENU_GAP: f32 = 4.0;
/// How much higher than its entry a menu of an entry begins: by the padding
/// of the menu.
const SUBMENU_LIFT: f32 = 5.0;

/// How wide the menu is and which edge it shares with the control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Width {
    /// As wide as the control, and above it if there is room: what is below
    /// such a control stays in view.
    Anchor,
    /// This wide, ending where the control ends.
    EndAligned(f32),
    /// This wide, beginning where the control begins.
    StartAligned(f32),
    /// This wide, left of the control and level with its top, as the card
    /// about a friend.
    Beside(f32),
    /// This wide, where the control was right-clicked: a context menu.
    AtPointer(f32),
    /// This wide, right of the control and level with its top, or left of
    /// it where there is no room: the menu of an entry of a menu.
    Right(f32),
}

pub struct Popup<'a, Message> {
    anchor: Element<'a, Message>,
    /// An empty element while closed.
    menu: Element<'a, Message>,
    open: bool,
    width: Width,
    on_close: Message,
    /// For a context menu: what a right click on the control asks.
    on_right: Option<Message>,
}

/// Where in the control it was right-clicked, from its top left corner.
#[derive(Debug, Clone, Copy, Default)]
struct Clicked(Option<Vector>);

/// `anchor`, with `menu` attached while there is one.
pub fn popup<'a, Message: Clone + 'a>(
    anchor: impl Into<Element<'a, Message>>,
    menu: Option<Element<'a, Message>>,
    width: Width,
    on_close: Message,
) -> Element<'a, Message> {
    Element::new(Popup {
        anchor: anchor.into(),
        open: menu.is_some(),
        menu: menu.unwrap_or_else(|| iced::widget::space().into()),
        width,
        on_close,
        on_right: None,
    })
}

/// `anchor`, which opens a menu `width` wide where it is right-clicked by
/// asking `on_open`; the menu shows while there is one.
pub fn context_menu<'a, Message: Clone + 'a>(
    anchor: impl Into<Element<'a, Message>>,
    menu: Option<Element<'a, Message>>,
    width: f32,
    on_open: Message,
    on_close: Message,
) -> Element<'a, Message> {
    Element::new(Popup {
        anchor: anchor.into(),
        open: menu.is_some(),
        menu: menu.unwrap_or_else(|| iced::widget::space().into()),
        width: Width::AtPointer(width),
        on_close,
        on_right: Some(on_open),
    })
}

/// Where the menu goes: on the side it prefers if it fits there, otherwise
/// on the one with more room. `height` is at most [`room`].
fn place(anchor: Rectangle, size: Size, window: Size, width: Width) -> Point {
    let lowest = (window.height - GAP - size.height).max(0.0);
    if let Width::Beside(_) = width {
        let x = anchor.x - GAP - size.width;
        return Point::new(x.max(0.0), anchor.y.min(lowest).max(0.0));
    }
    if let Width::Right(_) = width {
        // Its first entry level with the one it is of.
        let mut x = anchor.x + anchor.width + SUBMENU_GAP;
        if x + size.width > window.width - GAP {
            x = anchor.x - SUBMENU_GAP - size.width;
        }
        let y = anchor.y - SUBMENU_LIFT;
        return Point::new(x.max(0.0), y.min(lowest).max(0.0));
    }
    let below = window.height - anchor.y - anchor.height - 2.0 * GAP;
    let above = anchor.y - 2.0 * GAP;
    let under = match width {
        Width::Anchor if size.height <= above => false,
        Width::EndAligned(_) | Width::StartAligned(_) | Width::AtPointer(_)
            if size.height <= below =>
        {
            true
        }
        _ => below >= above,
    };
    let y = if under {
        anchor.y + anchor.height + GAP
    } else {
        anchor.y - GAP - size.height
    };
    let x = match width {
        Width::Anchor
        | Width::StartAligned(_)
        | Width::Beside(_)
        | Width::AtPointer(_)
        | Width::Right(_) => anchor.x,
        Width::EndAligned(_) => anchor.x + anchor.width - size.width,
    };
    let furthest = (window.width - GAP - size.width).max(0.0);
    Point::new(x.min(furthest).max(0.0), y.max(0.0))
}

/// The most height a menu can have next to `anchor`.
fn room(anchor: Rectangle, window: Size) -> f32 {
    let below = window.height - anchor.y - anchor.height - 2.0 * GAP;
    let above = anchor.y - 2.0 * GAP;
    below.max(above).max(0.0)
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for Popup<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Clicked>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Clicked::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.anchor), Tree::new(&self.menu)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.anchor, &self.menu]);
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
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
        self.anchor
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
        if let Some(open) = &self.on_right
            && let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(at) = cursor.position_over(layout.bounds())
        {
            tree.state.downcast_mut::<Clicked>().0 = Some(at - layout.position());
            shell.publish(open.clone());
            shell.capture_event();
            return;
        }
        self.anchor.as_widget_mut().update(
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
        self.anchor.as_widget().mouse_interaction(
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
        self.anchor.as_widget().draw(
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
        let clicked = tree.state.downcast_ref::<Clicked>().0;
        let [anchor_tree, menu_tree] = tree.children.as_mut_slice() else {
            return None;
        };
        if self.open {
            let anchor = match (self.width, clicked) {
                (Width::AtPointer(_), Some(at)) => {
                    let point = layout.position() + at + translation;
                    Rectangle::new(point, Size::ZERO)
                }
                _ => layout.bounds() + translation,
            };
            return Some(overlay::Element::new(Box::new(Menu {
                anchor,
                menu: &mut self.menu,
                tree: menu_tree,
                width: self.width,
                on_close: &self.on_close,
            })));
        }
        self.anchor
            .as_widget_mut()
            .overlay(anchor_tree, layout, renderer, viewport, translation)
    }
}

struct Menu<'a, 'b, Message> {
    /// Bounds of the control, in the window.
    anchor: Rectangle,
    menu: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    width: Width,
    on_close: &'b Message,
}

impl<Message: Clone> Overlay<Message, Theme, iced::Renderer> for Menu<'_, '_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let width = match self.width {
            Width::Anchor => self.anchor.width,
            Width::EndAligned(width)
            | Width::StartAligned(width)
            | Width::Beside(width)
            | Width::AtPointer(width)
            | Width::Right(width) => width.min(bounds.width - 2.0 * GAP),
        };
        let height = match self.width {
            Width::Right(_) | Width::Beside(_) => bounds.height - 2.0 * GAP,
            _ => room(self.anchor, bounds),
        };
        let limits = layout::Limits::new(Size::new(width, 0.0), Size::new(width, height));
        let mut node = self.menu.as_widget_mut().layout(self.tree, renderer, &limits);
        if !matches!(self.width, Width::Anchor | Width::Beside(_)) && Lacking::is_needed() {
            let mut lacking = Lacking::default();
            let menu = self.menu.as_widget_mut();
            menu.operate(self.tree, Layout::new(&node), renderer, &mut lacking);
            let wider = lacking.wider(width).min(bounds.width - 2.0 * GAP);
            if wider > width {
                let limits = layout::Limits::new(Size::new(wider, 0.0), Size::new(wider, height));
                node = menu.layout(self.tree, renderer, &limits);
            }
        }
        let position = place(self.anchor, node.size(), bounds, self.width);
        node.move_to(position)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        self.menu
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.menu
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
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
        let bounds = layout.bounds();
        let closes = match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Escape),
                ..
            }) => true,
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. }) => !cursor.is_over(bounds),
            // The menu would otherwise stay over a window left behind.
            Event::Window(window::Event::Unfocused) => true,
            _ => false,
        };
        if closes {
            // Captured, so the click only closes the menu: the control it
            // belongs to would open it again.
            shell.publish(self.on_close.clone());
            shell.capture_event();
            return;
        }
        self.menu.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        // A click on the menu stays there, even where nothing takes it: a
        // menu that opened from this one must not take it for a click
        // elsewhere.
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && cursor.is_over(bounds)
        {
            shell.capture_event();
        }
    }

    /// A menu of something in this one, such as "…" on a notification.
    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<overlay::Element<'c, Message, Theme, iced::Renderer>> {
        let bounds = layout.bounds();
        self.menu
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &bounds, Vector::ZERO)
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        self.menu
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Size = Size::new(1000.0, 600.0);

    fn anchor(x: f32, y: f32) -> Rectangle {
        Rectangle::new(Point::new(x, y), Size::new(200.0, 30.0))
    }

    #[test]
    fn opens_below_when_it_fits_and_above_near_the_bottom() {
        let size = Size::new(200.0, 300.0);
        let top = place(anchor(20.0, 50.0), size, WINDOW, Width::Anchor);
        assert_eq!(top, Point::new(20.0, 84.0));
        let low = place(anchor(20.0, 450.0), size, WINDOW, Width::Anchor);
        assert_eq!(low, Point::new(20.0, 146.0));
        // With room on both sides, it depends on the kind.
        let short = Size::new(200.0, 60.0);
        let low = |width| place(anchor(20.0, 450.0), short, WINDOW, width).y;
        assert_eq!(low(Width::StartAligned(200.0)), 484.0);
        assert_eq!(low(Width::Anchor), 386.0);
    }

    #[test]
    fn stays_inside_the_window() {
        assert_eq!(room(anchor(0.0, 50.0), WINDOW), 512.0);
        assert_eq!(room(anchor(0.0, 450.0), WINDOW), 442.0);
        let size = Size::new(200.0, room(anchor(0.0, 450.0), WINDOW));
        let tall = place(anchor(0.0, 450.0), size, WINDOW, Width::Anchor);
        assert_eq!(tall.y, GAP);

        // Ends with its control.
        let wide = Size::new(260.0, 100.0);
        let end = place(anchor(700.0, 50.0), wide, WINDOW, Width::EndAligned(260.0));
        assert_eq!(end.x, 640.0);
        let start = place(anchor(10.0, 50.0), wide, WINDOW, Width::EndAligned(260.0));
        assert_eq!(start.x, 0.0);
        let start = place(anchor(20.0, 50.0), wide, WINDOW, Width::StartAligned(260.0));
        assert_eq!(start.x, 20.0);

        // Beside: left of it, level with it, and pushed up near the bottom.
        let card = place(anchor(700.0, 50.0), wide, WINDOW, Width::Beside(260.0));
        assert_eq!(card, Point::new(436.0, 50.0));
        let low = place(anchor(700.0, 560.0), wide, WINDOW, Width::Beside(260.0));
        assert_eq!(low.y, 496.0);
    }
}
