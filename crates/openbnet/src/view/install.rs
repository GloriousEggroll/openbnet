// SPDX-License-Identifier: GPL-3.0-or-later
//! The dialog that asks where to install a game.

use iced::border::Radius;
use iced::widget::{
    Column, button, center, checkbox, column, container, mouse_area, opaque, row, space, stack, text,
    text_input,
};
use iced::{Alignment, Element, Fill, Padding};

use super::downloads::space_text;
use super::game::{cd_key, dropdown};
use super::group::DIALOG_FIELD;
use super::icons::{Icon, icon};
use super::{bold, caption, title_icon, top};
use openbnet_core::classic;
use crate::app::{App, Menu, Message};
use crate::downloads::size;
use crate::installer::{Dialog, KeyDialog, ModifyDialog, Packs, RemoveDialog, locale_label, locale_name};
use crate::model::MenuEntry;
use crate::theme;

const WIDTH: f32 = 440.0;

pub fn dialog<'a>(app: &'a App, dialog: &'a Dialog) -> Element<'a, Message> {
    let name = install_name(app, dialog.product);
    let heading = heading(app, dialog.product, name, Message::CloseInstall);
    let content = column![heading, contents(app, dialog), buttons(dialog)];
    card(app, content, Message::CloseInstall)
}

/// Asks for the CD key of a downloaded game.
pub fn key_dialog<'a>(app: &'a App, dialog: &'a KeyDialog) -> Element<'a, Message> {
    let name = app.shelf.product_name(dialog.product);
    let words = t!("Enter the CD key of {name}. It is only written into the game's own files.", name = name);
    let field = text_input("", &dialog.typed)
        .id(DIALOG_FIELD)
        .size(14)
        .padding([8, 10])
        .style(theme::field)
        .on_input(Message::KeyTyped)
        .on_submit(Message::UseKey);
    let wrong = dialog.wrong.then(|| {
        let words = t!("A CD key has 26 letters and digits. Check what you typed.");
        text(words).size(12).color(theme::ERROR)
    });
    let cancel = button(text(t!("Cancel")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::secondary)
        .on_press(Message::CloseKey);
    let install = button(text(t!("Install")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::primary)
        .on_press_maybe((!dialog.typed.trim().is_empty()).then_some(Message::UseKey));
    let content = column![
        heading(app, dialog.product, install_name(app, dialog.product), Message::CloseKey),
        text(words).size(13),
        column![caption(t!("CD KEY")), field, wrong, cd_key(12)].spacing(8),
        row![space::horizontal(), cancel, install].spacing(10),
    ];
    card(app, content, Message::CloseKey)
}

/// Whether to cancel the download that is running and take it off the queue.
pub fn remove_download_dialog<'a>(app: &'a App, product: &'static str) -> Element<'a, Message> {
    let name = app.shelf.product_name(product);
    let words = t!("The download of {name} stops and is taken off the queue.", name = name);
    let close = Message::ConfirmRemoveDownload(false);
    let keep = button(text(t!("Keep Downloading")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::secondary)
        .on_press(close.clone());
    let remove = button(text(t!("Cancel and Remove")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::primary)
        .on_press(Message::ConfirmRemoveDownload(true));
    let content = column![
        heading(app, product, name.to_owned(), close.clone()),
        text(words).size(13),
        row![space::horizontal(), keep, remove].spacing(10),
    ];
    card(app, content, close)
}

/// With the rest of the window dimmed behind it.
fn card<'a>(app: &'a App, content: Column<'a, Message>, close: Message) -> Element<'a, Message> {
    let scrim = container(space())
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(app.corner()), theme::scrim));
    let scrim = opaque(mouse_area(scrim).on_press(close));
    let content = content.spacing(20).padding(24);
    let card = opaque(container(content).width(WIDTH).style(theme::menu));
    let place = column![
        top::title_strip(app),
        center(card).padding(Padding::new(30.0).top(0)),
    ];
    stack![scrim, place].into()
}

fn install_name(app: &App, product: &str) -> String {
    t!("Install {game}", game = app.shelf.product_name(product))
}

fn heading<'a>(app: &'a App, product: &str, name: String, leave: Message) -> Element<'a, Message> {
    let title = app.shelf.title_for_product(product).map(|(title, _)| title);
    let close = button(center(icon(Icon::Close, 14, theme::TEXT_SOFT)))
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::window_button)
        .on_press(leave);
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
    let is_classic = classic::find(dialog.product).is_some();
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
        spaces(dialog, dialog.required(), app.spins),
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
    let then = is_classic.then(|| {
        let words = t!("The CD key is taken from your Battle.net account.");
        text(words).size(12).color(theme::TEXT_SOFT)
    });
    let content = packs(&dialog.packs, false);
    column![location, language, content, then].spacing(20).into()
}

/// The parts of a game. The base game is there only to be seen.
fn packs<'a>(packs: &'a Packs, is_installed: bool) -> Option<Element<'a, Message>> {
    if packs.choices.is_empty() {
        return None;
    }
    let locale = openbnet_core::locale::current().code;
    let base = checkbox(true).label(t!("Base Game (required)")).text_size(13).size(15).spacing(10);
    let mut list = column![caption(t!("GAME CONTENT")), base].spacing(10);
    for (index, choice) in packs.choices.iter().enumerate() {
        let box_ = checkbox(choice.wanted)
            .label(choice.pack.title(locale))
            .text_size(13)
            .size(15)
            .spacing(10)
            .on_toggle(move |wanted| Message::ChoosePack(index, wanted));
        let bytes = packs.sizes.as_ref().and_then(|sizes| sizes.get(index));
        let bytes = match bytes {
            Some(bytes) => size(*bytes),
            None if packs.sizes_failed => String::new(),
            None => "…".to_owned(),
        };
        let line = row![
            container(box_).width(Fill),
            text(bytes).size(12).color(theme::TEXT_SOFT).wrapping(text::Wrapping::None),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let about = choice.pack.about(locale).map(|about| {
            container(text(about).size(12).color(theme::TEXT_MUTED)).padding(Padding::ZERO.left(25))
        });
        list = list.push(column![line, about].spacing(4));
    }
    let note = is_installed.then(|| text(t!("What you do not tick is deleted from the disk."))
        .size(12)
        .color(theme::TEXT_MUTED));
    Some(list.push(note).into())
}

/// "Modify Install" of an installed game.
pub fn modify_dialog<'a>(app: &'a App, dialog: &'a ModifyDialog) -> Element<'a, Message> {
    let name = t!("Modify {game}", game = app.shelf.product_name(dialog.product));
    let languages = dialog.languages.as_ref().filter(|_| dialog.offered.len() > 1).map(|current| {
        let list = |name: &'static str, which: Menu, spoken: bool| {
            let mine = if spoken { &current.speech } else { &current.text };
            let entries = dialog.offered.iter().map(|locale| {
                let mut wanted = current.clone();
                *(if spoken { &mut wanted.speech } else { &mut wanted.text }) = locale.clone();
                MenuEntry::Item {
                    label: locale_label(locale, &dialog.offered),
                    selected: locale == mine,
                    value: Message::ModifyLanguages(wanted),
                }
            });
            let label = locale_label(mine, &dialog.offered);
            column![caption(name), dropdown(app, which, label, entries.collect())]
                .spacing(8)
                .width(Fill)
        };
        row![
            list(t!("TEXT LANGUAGE"), Menu::ModifyText, false),
            list(t!("SPOKEN LANGUAGE"), Menu::ModifySpeech, true),
        ]
        .spacing(12)
    });
    let (added, freed) = dialog.packs.change();
    let line = |words: String, color| text(words).size(12).color(color);
    let added = (added > 0)
        .then(|| line(t!("{size} will be added.", size = size(added)), theme::TEXT_SOFT));
    let freed = (freed > 0).then(|| {
        if dialog.shared {
            let words = t!("Other versions of the game share this folder, so the space is not freed.");
            line(words.to_owned(), theme::WARNING)
        } else {
            line(t!("{size} will be freed.", size = size(freed)), theme::TEXT_SOFT)
        }
    });
    let cancel = button(text(t!("Cancel")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::secondary)
        .on_press(Message::CloseModify);
    let start = button(text(t!("Apply Changes")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::primary)
        .on_press_maybe(dialog.is_changed().then_some(Message::StartModify));
    let content = column![
        heading(app, dialog.product, name, Message::CloseModify),
        languages,
        // Adding an expansion deletes nothing.
        packs(&dialog.packs, classic::find(dialog.product).is_none()),
        added,
        freed,
        row![space::horizontal(), cancel, start].spacing(10),
    ];
    card(app, content, Message::CloseModify)
}

pub fn remove_dialog<'a>(app: &'a App, dialog: &'a RemoveDialog) -> Element<'a, Message> {
    let name = t!("Remove {game}", game = app.shelf.product_name(dialog.product));
    let words = if dialog.is_there {
        t!("The game leaves the list of installed games. Its files stay, and you can add it again with “{locate}”.", locate = t!("Locate the game…"))
    } else {
        t!("The game was not found in this folder. It leaves the list of installed games.").to_owned()
    };
    let folder = container(text(dialog.root.display().to_string()).size(12))
        .width(Fill)
        .padding([8, 10])
        .style(theme::search_box);
    let delete = dialog.is_there.then(|| {
        checkbox(dialog.delete)
            .label(t!("Also delete the game's files"))
            .text_size(13)
            .size(15)
            .spacing(10)
            .on_toggle(Message::DeleteFiles)
    });
    let note = |words: &'static str| text(words).size(12).color(theme::WARNING);
    let warning = dialog.delete.then(|| {
        column![
            note(t!("This cannot be undone. Settings that the game keeps in this folder can be lost too. To play again, you have to download the game again.")),
            note(t!("Its Wine prefix is deleted as well, with the settings and saves that the game keeps there.")),
        ]
        .spacing(6)
    });
    let both = (dialog.delete && classic::find(dialog.product).is_some())
        .then(|| note(t!("Diablo II and its expansion are one installation: both are deleted.")));
    let cancel = button(text(t!("Cancel")).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::secondary)
        .on_press(Message::CloseRemove);
    let label = if dialog.delete { t!("Delete Game") } else { t!("Remove") };
    let remove = button(text(label).size(13).font(bold()))
        .padding([8, 20])
        .style(theme::primary)
        .on_press(Message::Remove);
    let content = column![
        heading(app, dialog.product, name, Message::CloseRemove),
        (!dialog.delete).then(|| text(words).size(13)),
        column![caption(t!("INSTALL LOCATION")), folder].spacing(8),
        delete,
        warning,
        both,
        row![space::horizontal(), cancel, remove].spacing(10),
    ];
    card(app, content, Message::CloseRemove)
}

/// `spins`: frames of 16 ms, which turn the circle while the game's files
/// are being counted.
fn spaces<'a>(dialog: &Dialog, required: Option<u64>, spins: u32) -> Element<'a, Message> {
    let free = match &dialog.place {
        None => "…".to_owned(),
        Some(place) => space_text(place.free),
    };
    let value = |value: String| -> Element<'a, Message> {
        text(value).size(12).color(theme::TEXT_SOFT).into()
    };
    let item = |name: &'static str, value: Element<'a, Message>| {
        row![text(name).size(12).color(theme::TEXT_MUTED), value]
            .spacing(5)
            .align_y(Alignment::Center)
    };
    let required = if dialog.counting {
        super::gif::spinner(u64::from(spins) * 16, 12.0)
    } else {
        value(space_text(required))
    };
    row![item(t!("Required:"), required), item(t!("Free:"), value(free))].spacing(20).into()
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
