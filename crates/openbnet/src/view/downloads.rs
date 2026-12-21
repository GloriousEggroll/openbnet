// SPDX-License-Identifier: GPL-3.0-or-later
//! What shows how far an install or update is: in the download manager, and
//! under the big button of a game's page.

use std::time::Duration;

use iced::widget::{Space, button, center, column, container, row, stack, text, tooltip};
use iced::{Alignment, Color, Element, Fill, Size, Vector};
use openbnet_core::install::Readiness;

use super::icons::{self, Icon, icon};
use super::{bold, semibold, tip};
use crate::app::{App, Message};
use crate::downloads::{Entry, Kind, Stage, amount, size, speed, time_left};
use crate::moving::moving;
use crate::theme;

const DOWNLOAD: &str = mark!("Amount of data left to pull from the network and download speed");
const DISK: &str = mark!("Amount of data left to write to your hard drive and writing speed");
const PREPARING: &str = mark!("Initializing… please wait");
const BAR: f32 = 5.0;

/// The download icon, with its arrow falling while something is loading.
pub fn arrow<'a>(size: u32, is_loading: bool) -> Element<'a, Message> {
    if !is_loading {
        return icon(Icon::Download, size, theme::TEXT);
    }
    let length = size as f32;
    // Down to the line below it.
    let window = Size::new(length, length * 0.72);
    let way = (Vector::new(0.0, -length * 0.7), Vector::new(0.0, length * 0.7));
    let arrow = moving(
        icon(Icon::DownArrow, size, theme::TEXT),
        window,
        way,
        Duration::from_millis(1200),
    );
    stack![icon(Icon::Tray, size, theme::TEXT), arrow].into()
}

/// Like the official client: gray while paused, red until the game can be
/// started, yellow until it has what matters, then green.
fn color(app: &App, entry: &Entry) -> Color {
    match entry.stage() {
        Stage::Paused => theme::PAUSED.get(),
        _ => match app.readiness(entry) {
            Readiness::Setup => theme::NOT_PLAYABLE.get(),
            Readiness::Available => theme::AVAILABLE.get(),
            Readiness::Optimal => theme::GOOD.get(),
        },
    }
}

/// How much is done, or stripes while that is not known.
fn bar<'a>(entry: &Entry, width: f32, color: Color) -> Element<'a, Message> {
    if entry.stage() == Stage::Preparing {
        let way = (Vector::new(-icons::STRIPE, 0.0), Vector::ZERO);
        let stripes = icons::stripes(width + icons::STRIPE, BAR);
        return moving(stripes, Size::new(width, BAR), way, Duration::from_millis(900)).into();
    }
    let done = width * entry.progress.fraction();
    // So that there is something to see from the start.
    let done = (done > 0.0).then(|| {
        container(Space::new().width(done.max(BAR)).height(BAR)).style(theme::progress(color))
    });
    let track = container(Space::new().width(width).height(BAR)).style(theme::progress_track);
    stack![track, done].into()
}

/// Pause, or go on.
fn switch<'a>(entry: &Entry, product: &'static str, boxed: bool) -> Element<'a, Message> {
    let is_active = entry.stage().is_active();
    let (symbol, words, message) = match (is_active, boxed) {
        (true, _) => (Icon::Pause, t!("Pause Download"), Message::PauseDownload(product)),
        (false, true) => (Icon::Download, t!("Resume Download"), Message::ResumeDownload(product)),
        (false, false) => (Icon::Play, t!("Resume Download"), Message::ResumeDownload(product)),
    };
    let control = button(center(icon(symbol, if boxed { 10 } else { 12 }, theme::TEXT.get())))
        .width(18)
        .height(18)
        .padding(0)
        .on_press(message);
    let control = if boxed {
        control.style(theme::panel_button)
    } else {
        control.style(theme::window_button)
    };
    tip(control, Some(words.to_owned()), tooltip::Position::Bottom)
}

/// Takes it out of the queue; the running one only after a question.
fn remove<'a>(entry: &Entry, product: &'static str) -> Element<'a, Message> {
    let words = match entry.stage() {
        Stage::Preparing | Stage::Running => t!("Cancel and Remove"),
        _ => t!("Remove from Queue"),
    };
    let control = button(center(icon(Icon::Close, 9, theme::TEXT.get())))
        .width(18)
        .height(18)
        .padding(0)
        .style(theme::panel_button)
        .on_press(Message::RemoveDownload(product));
    tip(control, Some(words.to_owned()), tooltip::Position::Bottom)
}

fn line<'a>(symbol: Icon, words: String) -> Element<'a, Message> {
    row![
        icon(symbol, 11, theme::TEXT_SOFT),
        text(words).size(11).color(theme::TEXT_SOFT).wrapping(text::Wrapping::None),
    ]
    .spacing(5)
    .align_y(Alignment::Center)
    .into()
}

fn percent<'a>(entry: &Entry) -> Element<'a, Message> {
    text(format!("{}%", entry.percent())).size(11).wrapping(text::Wrapping::None).into()
}

/// What is under the name of a game in the download manager. `width` is all
/// there is.
pub fn details<'a>(
    app: &App,
    entry: &'a Entry,
    product: &'static str,
    width: f32,
) -> Element<'a, Message> {
    let stage = entry.stage();
    let words = match &stage {
        Stage::Preparing => crate::tr::text(PREPARING).to_owned(),
        Stage::Running => entry.doing().to_owned(),
        Stage::Queued if let Some(time) = app.waits_for_hours(entry) => until(&time),
        Stage::Queued if app.waits_for_game(entry) => t!("Waits for the game to end").to_owned(),
        Stage::Queued => t!("Queued – {percent}%", percent = entry.percent()),
        Stage::Paused => t!("Paused – {percent}%", percent = entry.percent()),
        Stage::Failed(_) => match entry.kind() {
            _ if entry.is_ahead() => t!("The download stopped").to_owned(),
            Kind::Install => t!("The installation stopped").to_owned(),
            Kind::Update => t!("The update stopped").to_owned(),
        },
    };
    let words = text(words).size(12).font(semibold());
    if !matches!(stage, Stage::Preparing | Stage::Running) {
        let reason = match &stage {
            Stage::Failed(error) => Some(text(error.clone()).size(11).color(theme::ERROR)),
            _ => None,
        };
        let up = app.downloads.can_move_up(product).then(|| {
            let control = button(center(icon(Icon::ChevronUp, 10, theme::TEXT)))
                .width(18)
                .height(18)
                .padding(0)
                .style(theme::panel_button)
                .on_press(Message::MoveDownloadUp(product));
            tip(control, Some(t!("Move Up").to_owned()), tooltip::Position::Bottom)
        });
        let buttons = row![up, switch(entry, product, true), remove(entry, product)].spacing(8);
        let state = row![words.width(Fill), buttons]
            .spacing(8)
            .align_y(Alignment::Center);
        return column![state, reason].spacing(6).width(width).into();
    }
    let is_known = stage == Stage::Running;
    let percent = is_known.then(|| percent(entry));
    // Room for the percentage, and for the buttons.
    let length = width - 62.0 - if is_known { 34.0 } else { 0.0 };
    let progress = row![
        row![bar(entry, length, color(app, entry)), percent]
            .spacing(7)
            .align_y(Alignment::Center)
            .width(Fill),
        switch(entry, product, true),
        remove(entry, product),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let now = &entry.progress;
    let left = match now.seconds_left {
        Some(seconds) if is_known => time_left(seconds),
        _ => t!("Calculating").to_owned(),
    };
    let numbers = |done, total, rate| match is_known && total > 0 {
        true => (amount(done, total), speed(rate)),
        false => ("-".to_owned(), "-".to_owned()),
    };
    let boxes = row![
        numbers_box(
            t!("Download"),
            crate::tr::text(DOWNLOAD),
            Icon::Download,
            numbers(now.downloaded, now.download_total, now.download_rate),
        ),
        numbers_box(
            t!("Disk Usage"),
            crate::tr::text(DISK),
            Icon::Disk,
            numbers(now.written, now.write_total, now.write_rate),
        ),
    ]
    .spacing(6);
    column![
        column![words, progress, line(Icon::Clock, left)].spacing(3),
        boxes,
    ]
    .spacing(9)
    .width(width)
    .into()
}

fn numbers_box<'a>(
    name: &'static str,
    explanation: &'static str,
    symbol: Icon,
    (amount, speed): (String, String),
) -> Element<'a, Message> {
    let info = icon(Icon::Info, 11, theme::TEXT_SOFT);
    let info = tip(info, Some(explanation.to_owned()), tooltip::Position::Top);
    let heading = row![text(name).size(11).font(bold()).width(Fill), info]
        .align_y(Alignment::Center);
    // Smaller than other lines: "243.17 MB / 147.23 GB" has to fit.
    let line = |symbol, words: String| {
        row![
            icon(symbol, 10, theme::TEXT_SOFT),
            text(words).size(10).color(theme::TEXT_SOFT).wrapping(text::Wrapping::None),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
    };
    container(column![heading, line(symbol, amount), line(Icon::Speed, speed)].spacing(5))
        .width(Fill)
        .padding([8, 6])
        .clip(true)
        .style(theme::numbers_box)
        .into()
}

fn until(time: &str) -> String {
    t!("Waits until {time}", time = time)
}

/// What is under the big button of a game's page.
pub fn below_button<'a>(
    app: &App,
    entry: &'a Entry,
    product: &'static str,
    width: f32,
) -> Element<'a, Message> {
    let stage = entry.stage();
    let now = &entry.progress;
    let soft = |words: String| text(words).size(11).color(theme::TEXT_SOFT);
    let state: Element<'_, Message> = match &stage {
        Stage::Preparing => row![icons::turning(12), soft(crate::tr::text(PREPARING).to_owned())]
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
        Stage::Running => {
            let loaded = amount(now.downloaded, now.download_total);
            let amounts = format!("{loaded} @ {}", speed(now.download_rate));
            row![arrow(11, true), soft(amounts).wrapping(text::Wrapping::None)]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
        }
        Stage::Queued if let Some(time) = app.waits_for_hours(entry) => soft(until(&time)).into(),
        Stage::Queued if app.waits_for_game(entry) => {
            soft(t!("Waits for the game to end").to_owned()).into()
        }
        Stage::Queued => soft(t!("Queued").to_owned()).into(),
        Stage::Paused => soft(t!("Paused").to_owned()).into(),
        Stage::Failed(error) => {
            text(error.clone()).size(11).color(theme::ERROR).width(width).into()
        }
    };
    let progress = row![
        row![bar(entry, width - 54.0, color(app, entry)), percent(entry)]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(Fill),
        switch(entry, product, false),
    ]
    .width(width)
    .align_y(Alignment::Center);
    column![progress, state].spacing(3).into()
}

/// `30.00 GB`, or that it is not known.
pub fn space_text(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "unknown".to_owned(), size)
}
