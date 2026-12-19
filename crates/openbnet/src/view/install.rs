// SPDX-License-Identifier: GPL-3.0-or-later
//! The dialog that asks where to install a game.

use iced::border::Radius;
use iced::widget::{
    button, center, column, container, mouse_area, opaque, row, space, stack, text,
};
use iced::{Alignment, Element, Fill, Padding};

use super::downloads::space_text;
use super::game::dropdown;
use super::icons::{Icon, icon};
use super::{bold, caption, title_icon, top};
use crate::app::{App, Menu, Message};
use crate::installer::{Dialog, locale_name};
use crate::model::MenuEntry;
use crate::theme;

const WIDTH: f32 = 440.0;

/// With the rest of the window dimmed behind it.
pub fn dialog<'a>(app: &'a App, dialog: &'a Dialog) -> Element<'a, Message> {
    let scrim = container(space())
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(app.corner()), theme::scrim));
    let scrim = opaque(mouse_area(scrim).on_press(Message::CloseInstall));
    let content = column![heading(app, dialog), contents(app, dialog), buttons(dialog)]
        .spacing(20)
        .padding(24);
    let card = opaque(container(content).width(WIDTH).style(theme::menu));
    let place = column![
        top::title_strip(app),
        center(card).padding(Padding::new(30.0).top(0)),
    ];
    stack![scrim, place].into()
}

fn heading<'a>(app: &'a App, dialog: &Dialog) -> Element<'a, Message> {
    let title = app.shelf.title_for_product(dialog.product).map(|(title, _)| title);
    let close = button(center(icon(Icon::Close, 14, theme::TEXT_SOFT)))
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CloseInstall);
    let name = t!("Install {game}", game = app.shelf.product_name(dialog.product));
    row![
        title.map(|title| title_icon(app, title, 30.0)),
        text(name).size(18).font(bold()).width(Fill),
        close,
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

fn contents<'a>(app: &'a App, dialog: &'a Dialog) -> Element<'a, Message> {
    let facts = match &dialog.facts {
        None => return text(t!("Asking what the game needs…")).size(13).into(),
        Some(Err(error)) => {
            let words = t!("Could not find out what the game needs: {error}", error = error);
            return text(words).size(13).color(theme::ERROR).into();
        }
        Some(Ok(facts)) => facts,
    };
    let change = (!dialog.fixed).then(|| {
        button(text(t!("Change…")).size(12).font(bold()))
            .padding([7, 14])
            .style(theme::secondary)
            .on_press_maybe((!app.locating).then_some(Message::ChooseFolder))
    });
    let folder = container(text(dialog.folder.display().to_string()).size(12))
        .width(Fill)
        .padding([8, 10])
        .style(theme::search_box);
    let note = |words: &'a str| text(words).size(12).color(theme::TEXT_MUTED);
    let mut location = column![
        caption(t!("INSTALL LOCATION")),
        row![folder, change].spacing(8).align_y(Alignment::Center),
        spaces(dialog, facts.required),
    ]
    .spacing(8);
    if dialog.fixed {
        location = location.push(note(t!("All versions of this game share one folder.")));
    }
    if let Some(warning) = dialog.warning() {
        location = location.push(text(warning).size(12).color(theme::WARNING));
    }
    if dialog.is_tight() {
        let words = t!("This drive does not have the room that the publisher asks for.");
        location = location.push(text(words).size(12).color(theme::ERROR));
    }
    let language = (!facts.locales.is_empty()).then(|| {
        let entries = facts.locales.iter().map(|locale| MenuEntry::Item {
            label: locale_name(locale).to_owned(),
            selected: *locale == dialog.locale,
            value: Message::SelectLocale(locale.clone()),
        });
        let label = locale_name(&dialog.locale).to_owned();
        let choice = dropdown(app, Menu::Language, label, entries.collect());
        column![caption(t!("GAME LANGUAGE")), container(choice).width(200)].spacing(8)
    });
    column![location, language].spacing(20).into()
}

fn spaces<'a>(dialog: &Dialog, required: Option<u64>) -> Element<'a, Message> {
    let free = match &dialog.place {
        None => "…".to_owned(),
        Some(place) => space_text(place.free),
    };
    let item = |name: &'static str, value: String| {
        row![
            text(name).size(12).color(theme::TEXT_MUTED),
            text(value).size(12).color(theme::TEXT_SOFT),
        ]
        .spacing(5)
    };
    row![item(t!("Required:"), space_text(required)), item(t!("Free:"), free)].spacing(20).into()
}

fn buttons<'a>(dialog: &Dialog) -> Element<'a, Message> {
    let cancel = button(text(t!("Cancel")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::secondary)
        .on_press(Message::CloseInstall);
    let retry = matches!(dialog.facts, Some(Err(_)));
    let (label, message) = if retry {
        (t!("Try Again"), Some(Message::Install(dialog.product)))
    } else {
        (t!("Start Install"), dialog.can_start().then_some(Message::StartInstall))
    };
    let start = button(text(label).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::primary)
        .on_press_maybe(message);
    row![space::horizontal(), cancel, start].spacing(10).into()
}
