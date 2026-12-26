// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Game Settings: a section for each installed game, as in the
//! official client, with openbnet's own choice of Proton in it.

use super::icons::{Icon, icon};
use super::settings::{explain, pick, proton};
use super::{bold, caption, title_icon};
use openbnet_core::classic;
use crate::app::{App, InstalledGame, Message, SettingList};
use crate::installer::locale_label;
use crate::model::{MenuEntry, settings_id};
use crate::settings::{missing_proton, override_choices, short_name};
use crate::theme;

use iced::widget::{button, checkbox, column, container, row, text, text_input};
use iced::{Alignment, Element, Fill, Padding};
use openbnet_core::install::Languages;
use openbnet_runner::options::{self, Options};

/// The bar of a game's section, and the room between two.
const BAR_HEIGHT: f32 = 34.0;
const BAR_GAP: f32 = 3.0;
/// Above the first section: the page's margin, the heading, and the room
/// below it.
const ABOVE_SECTIONS: f32 = 4.0 + 12.0 + 20.0 + 12.0;

/// How far down the page the section of the game at `index` in the list
/// starts, while those above it are closed.
pub fn section_offset(index: usize) -> f32 {
    ABOVE_SECTIONS + index as f32 * (BAR_HEIGHT + BAR_GAP)
}

const LANGUAGE_WIDTH: f32 = 150.0;
const WIDE: f32 = 308.0;
const FIELD_HEIGHT: f32 = 26.0;

pub(super) fn page(app: &App) -> Element<'_, Message> {
    let games = app.installed_games();
    let all_open = !games.is_empty() && games.iter().all(|game| app.games_open.contains(game.product));
    let fold = (!games.is_empty()).then(|| {
        button(text(if all_open { t!("Collapse All") } else { t!("Expand All") }).size(12).font(bold()))
            .padding(0)
            .style(theme::link)
            .on_press(Message::AllGameSettings(!all_open))
    });
    let heading = row![
        text(t!("Game Settings")).size(15).font(bold()).color(theme::TEXT).width(Fill),
        fold,
    ]
    .align_y(Alignment::Center);
    let none = games
        .is_empty()
        .then(|| text(t!("No games are installed.")).size(12).color(theme::TEXT_MUTED));
    let sections = column(games.into_iter().map(|game| section(app, game))).spacing(BAR_GAP);
    column![heading, none, sections, proton(app)]
        .spacing(12)
        .padding(Padding::new(0.0).top(12))
        .into()
}

fn section(app: &App, game: InstalledGame) -> Element<'_, Message> {
    let open = app.games_open.contains(game.product);
    let arrow = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    let bar = button(
        row![
            icon(arrow, 11, theme::TEXT),
            title_icon(app, game.title, 16.0),
            text(game.name.clone()).size(12).color(theme::TEXT),
        ]
        .spacing(8)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(BAR_HEIGHT)
    .padding([0, 12])
    .style(theme::section_bar)
    .on_press(Message::ToggleGameSettings(game.product));
    let body = open.then(|| {
        container(contents(app, &game)).width(Fill).padding([18, 28]).style(theme::section_body)
    });
    column![bar, body].into()
}

fn contents<'a>(app: &'a App, game: &InstalledGame) -> Element<'a, Message> {
    let known = app.languages_of(game.product);
    let offered = app
        .game_languages
        .get(game.product)
        .map(|languages| languages.offered.clone())
        .unwrap_or_default();
    let changeable = app.may_change_languages(game.product);
    let product = game.product;
    let list = |name: &'static str, which: SettingList, spoken: bool| {
        let current = known.clone().unwrap_or_else(|| Languages::both("enUS"));
        let mine = |languages: &Languages| {
            if spoken { languages.speech.clone() } else { languages.text.clone() }
        };
        let shown = known.as_ref().map_or_else(String::new, |it| locale_label(&mine(it), &offered));
        let entries = offered
            .iter()
            .map(|locale| {
                let mut wanted = current.clone();
                if spoken {
                    wanted.speech = locale.clone();
                } else {
                    wanted.text = locale.clone();
                }
                MenuEntry::Item {
                    label: locale_label(locale, &offered),
                    selected: known.as_ref().is_some_and(|known| mine(known) == *locale),
                    value: Message::SetLanguages(product, wanted),
                }
            })
            .collect();
        column![
            caption(name).color(theme::TEXT),
            pick(app, which, shown, entries, LANGUAGE_WIDTH, changeable),
        ]
        .spacing(6)
    };
    // The classic games have the language of their installer.
    let languages = classic::find(product).is_none().then(|| row![
        list(t!("TEXT LANGUAGE"), SettingList::Text(product), false),
        list(t!("SPOKEN LANGUAGE"), SettingList::Speech(product), true),
    ]
    .spacing(8));
    let changing = app
        .downloads
        .get(product)
        .is_some_and(|entry| entry.languages().is_some())
        .then(|| text(t!("The language is being changed. See Downloads.")).size(12).color(theme::TEXT_SOFT));

    let folder = container(
        text(game.root.display().to_string())
            .size(12)
            .color(theme::TEXT)
            .wrapping(text::Wrapping::None),
    )
    .width(240)
    .height(FIELD_HEIGHT)
    .padding([0, 8])
    .align_y(Alignment::Center)
    .clip(true)
    .style(theme::read_only);
    let busy = app.is_running(product) || app.downloads.get(product).is_some() || app.locating;
    let place = column![
        caption(t!("INSTALL LOCATION")).color(theme::TEXT),
        explain(
            row![
                folder,
                button(text(t!("Use a Different Folder")).size(12).font(bold()))
                    .padding([5, 14])
                    .style(theme::secondary)
                    .on_press_maybe((!busy).then_some(Message::LocateProduct(product))),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            t!("Choose another folder that already has this game. Nothing is moved or deleted."),
        ),
    ]
    .spacing(6);

    let action = |label: &'static str, message: Message, enabled: bool| {
        button(text(label).size(12).font(bold()))
            .padding([8, 14])
            .style(theme::secondary)
            .on_press_maybe(enabled.then_some(message))
    };
    let modify = app
        .is_modifiable(product)
        .then(|| action(t!("Modify Install"), Message::Modify(product), app.may_modify(product)));
    let remove = action(t!("Remove Game…"), Message::AskRemove(product), app.may_remove(product));
    let actions = row![modify, remove].spacing(8);

    let updates = super::download_settings::own(app, product);
    column![languages, changing, place, updates, proton_of(app, game), arguments(app, game), actions]
        .spacing(18)
        .into()
}

/// The game's own Proton.
fn proton_of<'a>(app: &'a App, game: &InstalledGame) -> Element<'a, Message> {
    let title = settings_id(game.title, game.product);
    let global = app.settings.proton.as_deref();
    let own = app.settings.proton_overrides.get(title).map(String::as_str);
    let installed = app.protons.as_deref();
    let latest = app.settings.latest_proton.as_deref();
    let choices = override_choices(installed.unwrap_or_default(), global, own, latest);
    let label = match (installed, own) {
        // Still looking: nothing can be said about what is installed.
        (None, Some(own)) => short_name(own).to_owned(),
        (None, None) => t!("Global").to_owned(),
        _ => choices
            .iter()
            .find(|entry| entry.selected)
            .map_or(String::new(), |entry| entry.label.clone()),
    };
    let entries = choices
        .into_iter()
        .map(|entry| MenuEntry::Item {
            label: entry.label,
            selected: entry.selected,
            value: Message::OverrideProton(title, entry.value),
        })
        .collect();
    let gone = installed
        .and_then(|installed| missing_proton(installed, own))
        .map(|gone| warning(t!("{name} is no longer installed", name = short_name(gone))));
    column![
        caption(t!("PROTON OVERRIDE")).color(theme::TEXT),
        pick(app, SettingList::Proton(title), label, entries, WIDE, true),
        gone,
    ]
    .spacing(6)
    .into()
}

/// "Additional command line arguments": openbnet's launch options, with
/// variables and programs around the game as in Steam.
fn arguments<'a>(app: &'a App, game: &InstalledGame) -> Element<'a, Message> {
    let title = settings_id(game.title, game.product);
    let line = app.launch_options(title);
    let on = !line.is_empty() || app.options_on.contains(title);
    let box_ = checkbox(on)
        .label(t!("Additional command line arguments"))
        .text_size(12)
        .size(15)
        .spacing(10)
        .on_toggle(move |on| Message::UseLaunchOptions(title, on));
    let field = on.then(|| {
        text_input("PROTON_LOG=1 mangohud %command% -option", line)
            .size(12)
            .width(WIDE)
            .padding([0, 8])
            .line_height(iced::Pixels(FIELD_HEIGHT - 2.0))
            .style(theme::field)
            .on_input(move |line| Message::LaunchOptions(title, line))
    });
    let wrong = if let Err(error) = Options::parse(line) {
        Some(error.to_string())
    } else if options::lacks_command(line) {
        Some(t!("Add %command% after the variables").to_owned())
    } else {
        None
    };
    column![box_, field, wrong.map(warning)].spacing(8).into()
}

fn warning<'a>(words: String) -> Element<'a, Message> {
    text(words).size(12).color(theme::WARNING).into()
}
