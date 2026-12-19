// SPDX-License-Identifier: GPL-3.0-or-later
//! The cards of the tour ([`crate::tour`]), with the official client's
//! measures: `.shepherd-content` for those of the steps, the
//! `NotificationCard` of `phx-dismissable-popover` for the last one.

use iced::font::Weight;
use iced::widget::{button, column, container, row, space, stack, text};
use iced::{Alignment, Element, Fill, Font, Padding};

use crate::app::Message;
use crate::theme;
use crate::tour::{self, Action, STEPS, Tour};

/// The headings' weight. `h3.shepherd-title` takes Bootstrap's 500.
fn medium() -> Font {
    Font { weight: Weight::Medium, ..Font::DEFAULT }
}

/// The card for where the tour is.
pub fn card<'a>(tour: Tour) -> Element<'a, Message> {
    match tour {
        Tour::Step(step) => step_card(step),
        Tour::Conclusion => conclusion(),
    }
}

fn step_card<'a>(index: usize) -> Element<'a, Message> {
    let step = &STEPS[index.min(STEPS.len() - 1)];
    // `.shepherd-title`: 16, 8 above the text; `.shepherd-text`: 14;
    // `.shepherd-footer`: 16 above, at the end; the second button 8 after
    // the first.
    let content = column![
        text(crate::tr::text(step.title)).size(16).font(medium()).color(theme::TOUR_TEXT),
        text(crate::tr::text(step.text)).size(14).line_height(1.5).color(theme::TOUR_TEXT),
        row![
            space::horizontal(),
            small_button(t!("Skip Tour"), theme::tour_secondary, Action::Skip),
            small_button(t!("Next"), theme::tour_primary, Action::Next),
        ]
        .spacing(8)
        .padding(Padding::ZERO.top(8))
        .align_y(Alignment::Center),
    ]
    .spacing(8);
    // `.tour-tooltip-progress{position:absolute;top:16px;right:24px;
    // font-size:12px}`: "1 of 3".
    let progress = text(t!("{step} of {total}", step = index + 1, total = STEPS.len()))
        .size(12)
        .color(theme::TOUR_PROGRESS);
    let progress = container(progress)
        .width(Fill)
        .align_x(Alignment::End)
        .padding(Padding::ZERO.top(16).right(24));
    // `.shepherd-content{padding:34px 24px 16px;width:400px}`.
    let card = container(stack![
        container(content).padding(Padding::new(24.0).top(34).bottom(16)),
        progress,
    ])
    .width(400)
    .style(theme::tour_card);
    card.into()
}

fn conclusion<'a>() -> Element<'a, Message> {
    // `.NotificationCard-content{padding:24px 24px 16px}`; the title 16
    // with 8 below it, the text 14 and at most 300 wide; the footer 16
    // below, at the end.
    let content = column![
        text(crate::tr::text(tour::CONCLUSION_TITLE)).size(16).font(medium()).line_height(1.0).color(theme::TOUR_TEXT),
        text(crate::tr::text(tour::CONCLUSION_TEXT)).size(14).line_height(1.5).color(theme::TOUR_TEXT).width(300),
        row![space::horizontal(), small_button(t!("Got it"), theme::tour_primary, Action::Dismiss)]
            .padding(Padding::ZERO.top(8)),
    ]
    .spacing(8)
    .width(300);
    container(content)
        .padding(Padding::new(24.0).bottom(16))
        .style(theme::tour_card)
        .into()
}

/// `.btn-sm`: 12 bold, 5 by 15 around a line of 14, an edge of 1.
fn small_button<'a>(
    label: &'a str,
    style: fn(&iced::Theme, button::Status) -> button::Style,
    action: Action,
) -> Element<'a, Message> {
    let label = text(label).size(12).line_height(iced::Pixels(14.0)).font(Font {
        weight: Weight::Bold,
        ..Font::DEFAULT
    });
    button(label)
        .padding([6, 16])
        .style(style)
        .on_press(Message::Tour(action))
        .into()
}
