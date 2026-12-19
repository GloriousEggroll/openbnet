// SPDX-License-Identifier: GPL-3.0-or-later
//! The tour of the client window, "Take Tour" in the menu under openbnet's
//! icon, as the official client has it: three steps, each of which dims the
//! page and leaves one part of the window lit, with a card about that part
//! beside it; then a card under the menu's icon that says where the tour can
//! be found again.
//!
//! The parts are found by the IDs of the containers around them, so that the
//! card follows them wherever the window's layout puts them.

use crate::look::{Shade, is_own};
use iced::advanced::widget::{Id, Operation, Tree};
use iced::advanced::{Clipboard, Layout, Overlay, Shell, Widget, layout, mouse, overlay, renderer};
use iced::advanced::svg::{self as svg_renderer, Svg};
use iced::widget::svg;
use iced::{
    Background, Border, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Theme,
    Vector,
};

/// The tabs of the pages: the official client's `#main-nav-container`.
pub const MAIN_NAV: &str = "tour-main-nav";
/// The favorites bar: `#favorites-bar`.
pub const FAVORITES: &str = "tour-favorites";
/// The friends panel: `#right-panel`.
pub const SOCIAL: &str = "tour-social";
/// Everything but the friends panel, which the official client draws apart
/// and so does not dim.
pub const MAIN: &str = "tour-main";
/// The icon with the menu, under which the last card shows.
pub const MENU: &str = "tour-menu";

/// Where the tour is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tour {
    /// The step of [`STEPS`] showing.
    Step(usize),
    /// After the steps, skipped or not: the card under the menu's icon.
    Conclusion,
}

/// What the menu and the cards ask of the tour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// "Take Tour".
    Start,
    /// "Next": the next step, or after the last one the conclusion.
    Next,
    /// "Skip Tour", or Escape during a step: straight to the conclusion, as
    /// the official client's tour ends either way.
    Skip,
    /// "Got it", or Escape on the last card.
    Dismiss,
}

impl Tour {
    /// Where `action` leads from here; `None` once it is over.
    pub fn after(this: Option<Tour>, action: Action) -> Option<Tour> {
        match (this, action) {
            (_, Action::Start) => Some(Tour::Step(0)),
            (Some(Tour::Step(step)), Action::Next) if step + 1 < STEPS.len() => {
                Some(Tour::Step(step + 1))
            }
            (Some(Tour::Step(_)), Action::Next | Action::Skip) => Some(Tour::Conclusion),
            (Some(Tour::Conclusion), Action::Next | Action::Skip) => Some(Tour::Conclusion),
            (_, Action::Dismiss) | (None, _) => None,
        }
    }

    /// Whether the page is dimmed and takes no input.
    pub fn dims(this: Option<Tour>) -> bool {
        matches!(this, Some(Tour::Step(_)))
    }
}

/// Which side of its part a card is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Below, beginning where the part begins: "bottom-start".
    Below,
    /// Right of it, level with its top: what openbnet's own layout has at
    /// the window's left.
    Right,
    /// Left of it, level with its top: "left-start".
    Left,
}

pub struct Step {
    pub target: &'static str,
    pub side: Side,
    pub title: &'static str,
    pub text: &'static str,
}

impl Step {
    /// The side in the layout that shows.
    fn side(&self) -> Side {
        match self.side {
            Side::Below if is_own() => Side::Right,
            side => side,
        }
    }
}

/// The official client's steps, with its words
/// (`firstTimeExperience.tour.steps`).
pub const STEPS: [Step; 3] = [
    Step {
        target: MAIN_NAV,
        side: Side::Below,
        title: mark!("Navigate the app"),
        text: mark!("Keep up-to-date with the latest news on the Home Page, explore our collection of \
               Games, or browse the latest deals in the Shop."),
    },
    Step {
        target: FAVORITES,
        side: Side::Below,
        title: mark!("Customize your favorites"),
        text: mark!("Add games to your favorites bar for easy access. You can also rearrange or remove \
               games to custom-tailor your favorites."),
    },
    Step {
        target: SOCIAL,
        side: Side::Left,
        title: mark!("Get social"),
        text: mark!("Add friends to keep in touch via text and voice chat. Set up groups to keep \
               everyone connected."),
    },
];

/// `firstTimeExperience.tour.conclusion`.
pub const CONCLUSION_TITLE: &str = mark!("Personalize your experience");
pub const CONCLUSION_TEXT: &str =
    mark!("Change your settings, see the latest OpenBattlenet app updates, send feedback, and more.");

/// Between a part and its card: the steps' `offset: [0, 12]`.
const STEP_GAP: f32 = 12.0;
/// Between the menu's icon and the last card: the popover's `offset: [0, 10]`.
const CONCLUSION_GAP: f32 = 10.0;
/// How near the window's bottom a card comes: `preventOverflow` 24.
const EDGE: f32 = 24.0;
/// The lit part's corners: `modalOverlayOpeningRadius: 9`.
const OPENING_RADIUS: f32 = 9.0;
/// The arrow of the last card: a square of 14.14 turned by 45 degrees, half
/// of it showing.
const ARROW_WIDTH: f32 = 20.0;
const ARROW_HEIGHT: f32 = 10.0;

/// `.shepherd-modal-overlay-container.shepherd-modal-is-visible{opacity:.7}`
/// over the overlay's path, which is black.
const DIM: Shade = Shade::rgba(0, 0, 0, 0.7);
/// `.tour-highlight:after{box-shadow:inset 0 0 0 3px #0074e07a}`, radius 9.
const RING_OUTER: Shade = Shade::rgba(0x00, 0x74, 0xe0, 0x7a as f32 / 255.0);
/// `.tour-highlight:before{box-shadow:inset 0 0 0 2px #0074e0}`, 3 in, radius 5.
const RING_INNER: Shade = Shade::rgb(0x00, 0x74, 0xe0);
/// `.bnet-button .NotificationCard .popper__arrow:before{background-color:#ebecef}`.
const CARD: Shade = Shade::rgb(0xeb, 0xec, 0xef);

/// `content`, with the tour over it while there is a `card`: that of the
/// step `tour`, or the last one.
pub fn spotlight<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tour: Option<(Tour, Element<'a, Message>)>,
) -> Element<'a, Message> {
    let (tour, card) = match tour {
        Some((tour, card)) => (Some(tour), card),
        None => (None, iced::widget::space().into()),
    };
    Element::new(Spotlight { content: content.into(), card, tour })
}

struct Spotlight<'a, Message> {
    content: Element<'a, Message>,
    /// An empty element without a tour.
    card: Element<'a, Message>,
    tour: Option<Tour>,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Spotlight<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::new(&self.card)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content, &self.card]);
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
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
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
        let [content_tree, card_tree] = tree.children.as_mut_slice() else {
            return None;
        };
        let Some(tour) = self.tour else {
            return self.content.as_widget_mut().overlay(
                content_tree,
                layout,
                renderer,
                viewport,
                translation,
            );
        };
        let mut parts = Parts::default();
        self.content.as_widget_mut().operate(content_tree, layout, renderer, &mut parts);
        let at = |id: &str| parts.found.iter().find(|(found, _)| *found == id).map(|(_, b)| *b + translation);
        let (target, side, dims) = match tour {
            Tour::Step(step) => {
                let step = STEPS.get(step)?;
                (at(step.target), Some(step.side()), true)
            }
            Tour::Conclusion => (at(MENU), None, false),
        };
        let main = at(MAIN).unwrap_or(layout.bounds() + translation);
        let ours = overlay::Element::new(Box::new(Lit {
            card: &mut self.card,
            tree: card_tree,
            target,
            side,
            main: dims.then_some(main),
        }));
        let below =
            self.content.as_widget_mut().overlay(content_tree, layout, renderer, viewport, translation);
        Some(match below {
            Some(below) => overlay::Group::with_children(vec![below, ours]).overlay(),
            None => ours,
        })
    }
}

/// Finds the bounds of the parts of the tour.
#[derive(Default)]
struct Parts {
    found: Vec<(&'static str, Rectangle)>,
}

impl Operation for Parts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let Some(id) = id else { return };
        for part in [MAIN_NAV, FAVORITES, SOCIAL, MAIN, MENU] {
            if *id == Id::new(part) {
                self.found.push((part, bounds));
            }
        }
    }
}

struct Lit<'a, 'b, Message> {
    card: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    /// The part lit, if it is in the window.
    target: Option<Rectangle>,
    /// `None` for the last card, which is under the menu's icon.
    side: Option<Side>,
    /// What is dimmed, around the part: nothing for the last card.
    main: Option<Rectangle>,
}

impl<Message> Lit<'_, '_, Message> {
    /// The lit part, as far as it is in what is dimmed.
    fn opening(&self) -> Option<Rectangle> {
        let main = self.main?;
        self.target?.intersection(&main)
    }
}

/// Where a card of `size` goes in a window of `window`.
fn place(target: Option<Rectangle>, side: Option<Side>, main: Option<Rectangle>, size: Size, window: Size) -> Point {
    let lowest = (window.height - EDGE - size.height).max(0.0);
    let furthest = (window.width - size.width).max(0.0);
    let point = match (target, side) {
        // In the middle of the page, as when the part is not there.
        (None, _) => {
            let area = main.unwrap_or(Rectangle::with_size(window));
            Point::new(
                area.x + (area.width - size.width) / 2.0,
                area.y + (area.height - size.height) / 2.0,
            )
        }
        (Some(target), Some(Side::Left)) => {
            Point::new(target.x - STEP_GAP - size.width, target.y)
        }
        (Some(target), Some(Side::Right)) => {
            Point::new(target.x + target.width + STEP_GAP, target.y)
        }
        (Some(target), Some(Side::Below)) => {
            Point::new(target.x, target.y + target.height + STEP_GAP)
        }
        (Some(target), None) => {
            Point::new(target.x, target.y + target.height + CONCLUSION_GAP)
        }
    };
    Point::new(point.x.min(furthest).max(0.0), point.y.min(lowest).max(0.0))
}

impl<Message> Overlay<Message, Theme, iced::Renderer> for Lit<'_, '_, Message> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let card = self.card.as_widget_mut().layout(self.tree, renderer, &limits);
        let position = place(self.target, self.side, self.main, card.size(), bounds);
        layout::Node::with_children(bounds, vec![card.move_to(position)])
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        use iced::advanced::Renderer as _;
        let Some(card_layout) = layout.children().next() else {
            return;
        };
        let card = card_layout.bounds();
        if let Some(main) = self.main {
            let fill = |renderer: &mut iced::Renderer, bounds: Rectangle| {
                if bounds.width > 0.0 && bounds.height > 0.0 {
                    renderer.fill_quad(
                        renderer::Quad { bounds, ..Default::default() },
                        Background::Color(DIM.get()),
                    );
                }
            };
            match self.opening() {
                None => fill(renderer, main),
                Some(hole) => {
                    // Around the opening, without overlaps: they would show
                    // darker.
                    let right = main.x + main.width;
                    let bottom = main.y + main.height;
                    let hole_right = hole.x + hole.width;
                    let hole_bottom = hole.y + hole.height;
                    fill(renderer, Rectangle::new(main.position(), Size::new(main.width, hole.y - main.y)));
                    fill(
                        renderer,
                        Rectangle::new(
                            Point::new(main.x, hole_bottom),
                            Size::new(main.width, bottom - hole_bottom),
                        ),
                    );
                    fill(
                        renderer,
                        Rectangle::new(Point::new(main.x, hole.y), Size::new(hole.x - main.x, hole.height)),
                    );
                    fill(
                        renderer,
                        Rectangle::new(
                            Point::new(hole_right, hole.y),
                            Size::new(right - hole_right, hole.height),
                        ),
                    );
                    // The round corners of the opening: a frame whose inner
                    // edge is the opening, kept to the opening's bounds.
                    let width = OPENING_RADIUS;
                    renderer.with_layer(hole, |renderer| {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: hole.expand(width),
                                border: Border {
                                    color: DIM.get(),
                                    width,
                                    radius: (OPENING_RADIUS + width).into(),
                                },
                                ..Default::default()
                            },
                            Background::Color(Color::TRANSPARENT),
                        );
                    });
                }
            }
            if let Some(target) = self.target {
                let ring = |renderer: &mut iced::Renderer, bounds: Rectangle, width: f32, radius: f32, color: Color| {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds,
                            border: Border { color, width, radius: radius.into() },
                            ..Default::default()
                        },
                        Background::Color(Color::TRANSPARENT),
                    );
                };
                ring(renderer, target, 3.0, OPENING_RADIUS, RING_OUTER.get());
                ring(renderer, target.shrink(3.0), 2.0, 5.0, RING_INNER.get());
            }
        }
        // `.shepherd-element{box-shadow:0 5px 10px 0 #0000007a}`, and the
        // same on the last card.
        renderer.with_layer(Rectangle::with_size(layout.bounds().size()), |renderer| {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: card,
                    border: Border { radius: 4.0.into(), ..Default::default() },
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0x7a as f32 / 255.0),
                        offset: Vector::new(0.0, 5.0),
                        blur_radius: 10.0,
                    },
                    ..Default::default()
                },
                Background::Color(Color::TRANSPARENT),
            );
            // The arrow of the last card, under the middle of the icon.
            if self.side.is_none()
                && let Some(target) = self.target
            {
                let middle = (target.x + target.width / 2.0)
                    .clamp(card.x + ARROW_WIDTH, card.x + card.width - ARROW_WIDTH);
                let bounds = Rectangle::new(
                    Point::new(middle - ARROW_WIDTH / 2.0, card.y - ARROW_HEIGHT + 0.5),
                    Size::new(ARROW_WIDTH, ARROW_HEIGHT),
                );
                let handle = svg::Handle::from_memory(ARROW);
                svg_renderer::Renderer::draw_svg(
                    renderer,
                    Svg::new(handle).color(CARD),
                    bounds,
                    bounds,
                );
            }
            self.card.as_widget().draw(self.tree, renderer, theme, style, card_layout, cursor, &card);
        });
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        if let Some(card) = layout.children().next() {
            self.card.as_widget_mut().operate(self.tree, card, renderer, operation);
        }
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
        let Some(card_layout) = layout.children().next() else {
            return;
        };
        let card = card_layout.bounds();
        self.card
            .as_widget_mut()
            .update(self.tree, event, card_layout, cursor, renderer, clipboard, shell, &card);
        if shell.is_event_captured() {
            return;
        }
        // While a step shows, nothing under the dim nor the lit part takes
        // a click: `canClickTarget: false`.
        let blocked = cursor.is_over(card)
            || self.main.is_some_and(|main| cursor.is_over(main))
            || self.main.is_some() && self.target.is_some_and(|target| cursor.is_over(target));
        let pointer = matches!(
            event,
            Event::Mouse(
                mouse::Event::ButtonPressed(_)
                    | mouse::Event::ButtonReleased(_)
                    | mouse::Event::WheelScrolled { .. }
            ) | Event::Touch(_)
        );
        if blocked && pointer {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let Some(card_layout) = layout.children().next() else {
            return mouse::Interaction::None;
        };
        let card = card_layout.bounds();
        if cursor.is_over(card) {
            let inside = self
                .card
                .as_widget()
                .mouse_interaction(self.tree, card_layout, cursor, &card, renderer);
            return inside.max(mouse::Interaction::Idle);
        }
        let covered = self.main.is_some_and(|main| cursor.is_over(main))
            || self.main.is_some() && self.target.is_some_and(|target| cursor.is_over(target));
        if covered { mouse::Interaction::Idle } else { mouse::Interaction::None }
    }
}

/// A triangle pointing up.
const ARROW: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><path d="M0 10L10 0l10 10z"/></svg>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tour_goes_through_its_steps_to_the_conclusion() {
        let mut tour = Tour::after(None, Action::Start);
        let mut seen = vec![tour];
        while tour != Some(Tour::Conclusion) {
            tour = Tour::after(tour, Action::Next);
            seen.push(tour);
        }
        assert_eq!(seen.len(), STEPS.len() + 1);
        assert_eq!(Tour::after(Some(Tour::Step(0)), Action::Skip), Some(Tour::Conclusion));
        assert_eq!(Tour::after(Some(Tour::Conclusion), Action::Dismiss), None);
        assert!(Tour::dims(Some(Tour::Step(2))) && !Tour::dims(Some(Tour::Conclusion)));
    }

    #[test]
    fn cards_go_beside_their_parts_and_stay_in_the_window() {
        let window = Size::new(1000.0, 700.0);
        let card = Size::new(400.0, 150.0);
        let tabs = Rectangle::new(Point::new(120.0, 13.0), Size::new(300.0, 55.0));
        assert_eq!(place(Some(tabs), Some(Side::Below), None, card, window), Point::new(120.0, 80.0));
        let panel = Rectangle::new(Point::new(700.0, 0.0), Size::new(300.0, 700.0));
        assert_eq!(place(Some(panel), Some(Side::Left), None, card, window), Point::new(288.0, 0.0));
        // Pushed back into the window.
        let low = Rectangle::new(Point::new(900.0, 650.0), Size::new(50.0, 20.0));
        assert_eq!(
            place(Some(low), Some(Side::Below), None, card, window),
            Point::new(600.0, 700.0 - EDGE - 150.0)
        );
        // Without its part, in the middle of what is dimmed.
        let main = Rectangle::new(Point::ORIGIN, Size::new(700.0, 700.0));
        assert_eq!(place(None, Some(Side::Left), Some(main), card, window), Point::new(150.0, 275.0));
    }
}
