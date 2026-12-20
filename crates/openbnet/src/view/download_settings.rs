// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Downloads, and "Scan for Games" over it.

use super::icons::{self, Icon, icon};
use super::settings::{explain, grey, radio_of, scroll, section};
use super::{bold, caption, title_icon};
use crate::app::downloading::{Change, Event, ScanDialog};
use crate::app::{App, InstalledGame, Message};
use crate::clock;
use crate::look::Shade;
use crate::settings::{AutoUpdates, OwnUpdates, RateLimit};
use crate::theme;

use iced::widget::{
    Space, button, center, checkbox, column, container, mouse_area, opaque, row, space, stack,
    text, text_input,
};
use iced::{Alignment, Border, Element, Fill, Padding, Shadow, Vector};

const FOLDER: f32 = 270.0;
const FIELD_HEIGHT: f32 = 26.0;
const NUMBER: f32 = 64.0;
const TIME: f32 = 84.0;
/// Under a heading, and under another choice.
const INDENT: f32 = 16.0;

fn check<'a>(
    label: &'a str,
    on: bool,
    change: impl Fn(bool) -> Change + 'a,
    enabled: bool,
) -> Element<'a, Message> {
    let mut box_ = checkbox(on).label(label).text_size(12).size(15).spacing(10);
    if enabled {
        box_ = box_.on_toggle(move |on| Message::Downloading(Event::Change(change(on))));
    }
    box_.into()
}

fn indent<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).padding(Padding::ZERO.left(INDENT)).into()
}

pub(super) fn page(app: &App) -> Element<'_, Message> {
    let settings = &app.settings.downloading;
    let folder = container(
        text(app.games_folder().display().to_string())
            .size(12)
            .color(theme::TEXT)
            .wrapping(text::Wrapping::None),
    )
    .width(FOLDER)
    .height(FIELD_HEIGHT)
    .padding([0, 8])
    .align_y(Alignment::Center)
    .clip(true)
    .style(theme::read_only);
    let change = button(text(t!("Change")).size(12).font(bold()))
        .padding([5, 14])
        .style(theme::secondary)
        .on_press_maybe((!app.locating).then_some(Message::Downloading(Event::ChooseFolder)));
    let installation = column![
        column![
            caption(t!("DEFAULT INSTALL DIRECTORY")).color(theme::TEXT),
            row![folder, change].spacing(8).align_y(Alignment::Center),
        ]
        .spacing(6),
        grey(t!("Scan for Games"), Message::Downloading(Event::Scan)),
        check(
            t!("Scan for Battle.net games in the background every time OpenBattlenet launches"),
            settings.scan,
            Change::Scan,
            true,
        ),
        check(
            t!("Automatically create a desktop icon for games during installation"),
            settings.icons,
            Change::Icons,
            true,
        ),
        // Official: "for all users on this machine", which only an
        // administrator can do here.
        indent(check(
            t!("Also add it to the application menu"),
            settings.menu_icons,
            Change::MenuIcons,
            settings.icons,
        )),
    ]
    .spacing(12);

    let choices = AutoUpdates::ALL.into_iter().map(|choice| {
        let message = Message::Downloading(Event::Change(Change::Updates(choice)));
        let radio = radio_of(choice.name(), settings.updates == choice, Some(message));
        match choice {
            AutoUpdates::Latest | AutoUpdates::Ahead => {
                explain(radio, t!("Games that you played in the last 30 days."))
            }
            AutoUpdates::PerGame => {
                explain(radio, t!("Each game has its own choice under Game Settings."))
            }
            AutoUpdates::Never => radio,
        }
    });
    let updates = column![
        explain(
            check(
                t!("Pause downloads and updates when I launch a game"),
                settings.pause_in_game,
                Change::PauseInGame,
                true,
            ),
            t!("All downloads wait until the game ends. You can resume one by hand while you play."),
        ),
        check(
            t!("Notify me when games automatically begin updating"),
            settings.notify,
            Change::Notify,
            true,
        ),
        column![caption(t!("AUTOMATIC UPDATES")).color(theme::TEXT), column(choices).spacing(2)]
            .spacing(6),
    ]
    .spacing(12);

    let labels = [t!("Latest Updates:"), t!("Pre-release Content:")];
    let wide = crate::fit::width(146.0, labels, 12.0, iced::Font::DEFAULT);
    // Beside the mark of a box.
    let wide = if wide > 146.0 { wide + 25.0 } else { wide };
    let hours = settings.hours;
    let length = hours.length() / 60;
    let period = row![
        time(hours.from, false, hours.on),
        text("–").size(12).color(theme::TEXT_SOFT),
        time(hours.to, true, hours.on),
        text(tn!(length, "(1 hour)", "({count} hours)"))
            .size(12)
            .color(if hours.on { theme::TEXT } else { theme::TEXT_MUTED }),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let limits = column![
        explain(
            limit(labels[0], wide, settings.limit, Change::Limit, Change::LimitRate),
            t!("The most that installing and updating games may use. 1000 KB/s are 8 Mbit/s."),
        ),
        explain(
            limit(labels[1], wide, settings.ahead_limit, Change::AheadLimit, Change::AheadRate),
            t!("The most that content may use which is downloaded ahead of its release."),
        ),
        explain(
            check(t!("Only auto-update games between these hours"), hours.on, Change::Hours, true),
            t!("An automatic update that is not done by then goes on the next day. Updates that you \
                start yourself are not affected."),
        ),
        indent(period),
    ]
    .spacing(10);

    let group = |name: &'static str, content: Element<'static, Message>| {
        column![section(name), indent(content)].spacing(12)
    };
    column![
        column![section(t!("Game Installation")), indent(installation)].spacing(12),
        column![section(t!("Game Updates")), indent(updates)].spacing(12),
        group(t!("Download Limits"), limits.into()),
    ]
    .spacing(24)
    .padding(Padding::new(0.0).top(12))
    .into()
}

/// A limit in KB/s, with a box to switch it on.
fn limit(
    label: &'static str,
    width: f32,
    limit: RateLimit,
    switch: fn(bool) -> Change,
    typed: fn(String) -> Change,
) -> Element<'static, Message> {
    let rate = limit.rate.map_or_else(String::new, |rate| rate.to_string());
    let mut field = text_input("", &rate)
        .size(12)
        .width(NUMBER)
        .padding([0, 8])
        .line_height(iced::Pixels(FIELD_HEIGHT - 2.0))
        .style(theme::field);
    if limit.on {
        field = field.on_input(move |text| Message::Downloading(Event::Change(typed(text))));
    }
    row![
        container(check(label, limit.on, switch, true)).width(width),
        field,
        text("KB/s").size(12).color(if limit.on { theme::TEXT } else { theme::TEXT_MUTED }),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// A time of day with an arrow up and one down.
fn time(minutes: u16, end: bool, enabled: bool) -> Element<'static, Message> {
    let arrow = |symbol, hours| {
        let color = if enabled { theme::TEXT } else { theme::TEXT_MUTED };
        let change = Message::Downloading(Event::Change(Change::Hour(end, hours)));
        button(center(icon(symbol, 8, color)))
            .width(16)
            .height(FIELD_HEIGHT / 2.0 - 1.0)
            .padding(0)
            .style(theme::panel_button)
            .on_press_maybe(enabled.then_some(change))
    };
    let color = if enabled { theme::TEXT } else { theme::TEXT_MUTED };
    let words = text(clock::name(minutes)).size(12).color(color).wrapping(text::Wrapping::None);
    container(
        row![
            container(words).width(Fill).padding(Padding::ZERO.left(8)).clip(true),
            column![arrow(Icon::ChevronUp, 1), arrow(Icon::ChevronDown, -1)],
        ]
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(TIME)
    .height(FIELD_HEIGHT)
    .padding(1)
    .style(theme::read_only)
    .into()
}

/// What one game does by itself, in its part of Settings › Game Settings.
pub(super) fn own<'a>(app: &App, product: &'static str) -> Option<Element<'a, Message>> {
    let settings = &app.settings.downloading;
    if settings.updates != AutoUpdates::PerGame || openbnet_core::classic::find(product).is_some() {
        return None;
    }
    let own = settings.own(product);
    Some(
        column![
            caption(t!("AUTOMATIC UPDATES")).color(theme::TEXT),
            check(
                t!("Enable auto-update"),
                own.update,
                move |update| Change::Own(product, OwnUpdates { update, ..own }),
                true,
            ),
            check(
                t!("Download pre-release content"),
                own.ahead,
                move |ahead| Change::Own(product, OwnUpdates { ahead, ..own }),
                true,
            ),
        ]
        .spacing(8)
        .into(),
    )
}

/// "Scan for Games": first that it searches, then the games there are.
pub(super) fn scan_dialog(app: &App, state: ScanDialog) -> Element<'_, Message> {
    let close = || Message::Downloading(Event::CloseScan);
    let cross = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(close());
    let title = text(t!("Scan for Games")).size(15).font(bold()).color(theme::TEXT).width(Fill);
    let games = app.installed_games();
    let words = match state {
        ScanDialog::Searching => t!("Searching your computer for Battle.net games…"),
        ScanDialog::Done if games.is_empty() => t!("No games were found on your system."),
        ScanDialog::Done => t!("We found the following games on your system."),
    };
    let body: Element<'_, Message> = match state {
        ScanDialog::Searching => {
            container(center(icons::turning(18))).height(44).style(theme::section_body).into()
        }
        ScanDialog::Done => {
            let cards = games.into_iter().map(|game| card(app, game)).chain([missed(app)]);
            container(scroll(column(cards).spacing(6), 8.0)).max_height(270).into()
        }
    };
    let done = button(center(text(t!("Done")).size(12).font(bold())))
        .width(crate::fit::width(80.0, [t!("Done")], 12.0, bold()))
        .height(28)
        .padding(0)
        .style(theme::primary)
        .on_press(close());
    let panel = column![
        row![title, cross].align_y(Alignment::Start),
        text(words).size(12).color(theme::TEXT_SOFT),
        body,
        done,
    ]
    .spacing(12);
    let panel = container(panel).width(380).padding(18).style(|_| container::Style {
        background: Some(Shade::rgb(0x15, 0x17, 0x1e).into()),
        border: Border { color: theme::LINE.get(), width: 1.0, radius: 3.0.into() },
        shadow: Shadow {
            color: Shade::rgba(0, 0, 0, 0.5).get(),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..container::Style::default()
    });
    let scrim = container(space()).width(Fill).height(Fill).style(|_| container::Style {
        background: Some(Shade::rgba(0, 0, 0, 0.35).into()),
        border: iced::border::rounded(4),
        ..container::Style::default()
    });
    stack![opaque(mouse_area(scrim).on_press(close())), center(opaque(panel))].into()
}

fn link<'a>(label: &'a str, message: Option<Message>) -> Element<'a, Message> {
    button(text(label).size(12).font(bold()))
        .padding(0)
        .style(theme::link)
        .on_press_maybe(message)
        .into()
}

/// A game, where it is, and whether it updates by itself.
fn card<'a>(app: &'a App, game: InstalledGame) -> Element<'a, Message> {
    let product = game.product;
    let own = app.settings.downloading.own(product);
    let update = openbnet_core::classic::find(product).is_none().then(|| {
        check(
            t!("Enable auto-update"),
            own.update,
            move |update| Change::Own(product, OwnUpdates { update, ahead: own.ahead && update }),
            true,
        )
    });
    let busy = app.is_running(product) || app.downloads.get(product).is_some() || app.locating;
    let folder = text(short(&game.root.display().to_string(), 42))
        .size(11)
        .color(theme::TEXT_SOFT)
        .wrapping(text::Wrapping::None);
    let words = column![
        text(game.name).size(12).font(bold()).color(theme::TEXT),
        container(folder).clip(true),
        update,
    ]
    .spacing(4)
    .width(Fill);
    let change = link(t!("Change"), (!busy).then_some(Message::LocateProduct(product)));
    container(
        row![title_icon(app, game.title, 26.0), words, change]
            .spacing(12)
            .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding([10, 14])
    .style(theme::section_body)
    .into()
}

/// The begin and the end of a long path.
fn short(path: &str, most: usize) -> String {
    let letters: Vec<char> = path.chars().collect();
    if letters.len() <= most {
        return path.to_owned();
    }
    let (begin, end) = (most / 3, most - most / 3 - 1);
    let text = |letters: &[char]| letters.iter().collect::<String>();
    format!("{}…{}", text(&letters[..begin]), text(&letters[letters.len() - end..]))
}

fn missed<'a>(app: &App) -> Element<'a, Message> {
    let locate = (!app.locating).then_some(Message::Downloading(Event::Locate));
    let words = text(t!("Did we miss one?")).size(12).color(theme::TEXT).width(Fill);
    container(
        row![
            icon(Icon::Info, 20, theme::TEXT_MUTED),
            words,
            link(t!("Locate"), locate),
            Space::new().width(0),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding([10, 14])
    .style(theme::section_body)
    .into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_path_keeps_its_ends() {
        assert_eq!(super::short("/a/b", 10), "/a/b");
        assert_eq!(super::short("/games/Battle.net/Diablo IV", 13), "/gam…iablo IV");
    }
}
