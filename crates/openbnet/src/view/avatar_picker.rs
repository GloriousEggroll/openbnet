// SPDX-License-Identifier: GPL-3.0-or-later
//! "Select an Avatar", a small window of its own as in the official client:
//! a filter by game, and every avatar of Blizzard's public manifest, round,
//! five to a row. Pressing one makes it the account's, which friends see.

use iced::widget::{Space, button, column, container, image, row, scrollable, stack, text};
use iced::{Element, Fill, Padding, Size, border};

use super::icons::Icon;
use super::social::{self, Badge};
use super::{bold, notify_settings, tip, top};
use crate::app::{App, AvatarPicker, Message};
use crate::frame;
use crate::look::Shade;
use crate::model::Window;
use crate::theme;

pub const SIZE: Size = Size::new(330.0, 440.0);
/// Each avatar, in pixels along a side.
const TILE: f32 = 48.0;
/// Between avatars.
const GAP: f32 = 7.0;
const PER_ROW: usize = 5;
/// Official: the chosen avatar's ring, `--blz-blue-500`.
const CHOSEN: Shade = Shade::rgb(0x14, 0x8e, 0xff);

pub fn window<'a>(app: &'a App, picker: &'a AvatarPicker) -> Element<'a, Message> {
    let which = Window::AvatarPicker;
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(which)),
        top::window_button(Icon::Close, Message::CloseWindow(which)),
    ]
    .padding(4)
    .height(top::STRIP_HEIGHT);
    let bar = frame::bar(bar, Message::DragWindow(which), None);

    let heading = text(t!("Select an Avatar")).size(15).font(bold()).color(theme::TEXT);
    let chosen = picker.games.iter().find(|game| Some(&game.code) == picker.game.as_ref());
    let filter = notify_settings::combo(&picker.games, chosen.cloned(), |game| {
        Message::AvatarFilter(Some(game.code))
    })
    .placeholder(t!("Filter By"))
    .width(180);

    let content = column![heading, filter, grid(app)]
        .spacing(14)
        .height(Fill)
        .padding(Padding::new(16.0).top(30.0).bottom(8.0).right(6.0));
    container(stack![content, bar])
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(|_| container::Style {
            background: Some(theme::PAGE.into()),
            border: border::rounded(theme::CORNER),
            ..container::Style::default()
        })
        .into()
}

/// The avatars shown, five to a row; until the manifest is there, a word
/// that they are on their way.
fn grid(app: &App) -> Element<'_, Message> {
    let Some(manifest) = app.avatars.manifest() else {
        return container(text(t!("Loading…")).size(12).color(theme::TEXT_SOFT))
            .width(Fill)
            .padding([20, 0])
            .center_x(Fill)
            .into();
    };
    let own = app.own_account().and_then(|own| app.avatars.of(own));
    let avatars = app.avatars_to_choose();
    let mut rows = column![].spacing(GAP);
    for chunk in avatars.chunks(PER_ROW) {
        let mut line = row![].spacing(GAP);
        for &id in chunk {
            let current = own.unwrap_or(crate::avatars::DEFAULT) == id;
            let name = if id == crate::avatars::DEFAULT {
                Some(t!("Default Avatar").to_owned())
            } else {
                manifest.name(id).map(str::to_owned)
            };
            let position = iced::widget::tooltip::Position::Top;
            line = line.push(tip(tile(app, id, current), name, position));
        }
        rows = rows.push(line);
    }
    scrollable(container(rows).padding(Padding::ZERO.right(12).bottom(8)))
        .style(theme::scroll_bar)
        .height(Fill)
        .into()
}

/// One avatar to press: its picture, or the figure for none; the
/// account's own has a ring.
fn tile(app: &App, id: u32, current: bool) -> Element<'_, Message> {
    let picture: Element<'_, Message> = match app.avatars.picture_of(id) {
        Some(handle) => image(handle.clone()).width(TILE).height(TILE).into(),
        None if id == crate::avatars::DEFAULT => social::portrait(TILE, Badge::None),
        // Still loading.
        None => container(Space::new())
            .width(TILE)
            .height(TILE)
            .style(move |theme| {
                let mut style = theme::avatar(theme);
                style.border = style.border.rounded(TILE / 2.0);
                style
            })
            .into(),
    };
    button(picture)
        .padding(2)
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let color = if current {
                CHOSEN.get()
            } else if lit {
                theme::TEXT_SOFT.get()
            } else {
                iced::Color::TRANSPARENT
            };
            button::Style {
                background: None,
                border: border::rounded(TILE).color(color).width(2),
                ..button::Style::default()
            }
        })
        .on_press(Message::ChooseAvatar(id))
        .into()
}
