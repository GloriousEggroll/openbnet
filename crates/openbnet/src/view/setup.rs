// SPDX-License-Identifier: GPL-3.0-or-later
//! The window with the questions of the first start ([`crate::setup`]).

use std::sync::OnceLock;

use iced::border::Radius;
use iced::widget::{
    Space, button, center, checkbox, column, container, image, row, scrollable, space, text,
};
use iced::{Alignment, Border, Element, Fill, Padding, Size};
use openbnet_core::locale;

use super::icons::{self, Icon, icon};
use super::{app_settings, bold, semibold, top, voice_chat};
use crate::app::calling::Event as Call;
use crate::app::{App, ClientOption, Message, SettingList};
use crate::look::Layout;
use crate::model::{MenuEntry, Window};
use crate::setup::{Event, Setup, Step};
use crate::{frame, theme};

pub const SIZE: Size = Size::new(780.0, 756.0);
const LANGUAGE_WIDTH: f32 = 170.0;
const BUTTON: f32 = 110.0;

/// What has to be known before choosing.
const RISKS: [&str; 6] = [
    mark!("OpenBattlenet is a third-party app. It is not made, approved or supported by Blizzard Entertainment."),
    app_settings::SERVICES_RISK,
    mark!("OpenBattlenet gives its own name when it connects, so Blizzard can tell that you use it."),
    mark!("Leaving this off lowers the risk, but does not remove it. If you cannot afford to lose your \
           account, use the official Battle.net app."),
    mark!("Auto-login starts the game's own unmodified program and hands it a sign-in token. Nothing is \
           injected into the game, and its files are not changed."),
    mark!("You type your password on Blizzard's own sign-in page. OpenBattlenet does not read or keep it."),
];

/// Pictures of the two layouts, drawn by openbnet itself with scenery of its
/// own (`view::snapshot_tests::previews`): no art of the games is in them.
fn preview(layout: Layout) -> &'static image::Handle {
    static OWN: OnceLock<image::Handle> = OnceLock::new();
    static OFFICIAL: OnceLock<image::Handle> = OnceLock::new();
    let (kept, bytes): (_, &[u8]) = match layout {
        Layout::OpenBattlenet => (&OWN, include_bytes!("../../assets/layout-openbattlenet.webp")),
        Layout::Official => (&OFFICIAL, include_bytes!("../../assets/layout-official.webp")),
    };
    kept.get_or_init(|| {
        let picture = crate::media::decode_raster(bytes).expect("a picture of openbnet's own");
        let picture = picture.into_rgba8();
        image::Handle::from_rgba(picture.width(), picture.height(), picture.into_raw())
    })
}

pub fn window<'a>(app: &'a App, setup: &'a Setup) -> Element<'a, Message> {
    let page = match setup.step {
        Step::Services => services(setup),
        Step::Voice => voice(app, setup),
        Step::Layout => layouts(setup),
    };
    let number = Step::ALL.iter().position(|step| *step == setup.step).unwrap_or_default() + 1;
    let heading = row![
        icons::own(30),
        column![
            text(t!("Welcome to OpenBattlenet")).size(18).font(bold()).color(theme::TEXT),
            text(t!("Step {step} of {count}", step = number, count = Step::ALL.len()))
                .size(12)
                .color(theme::TEXT_MUTED),
        ]
        .spacing(1)
        .width(Fill),
        language(app),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .padding(Padding::new(24.0).top(8.0).bottom(14.0));

    let bar = row![
        space::horizontal(),
        top::window_button(Icon::Minimize, Message::Minimize(Window::Setup)),
        top::window_button(Icon::Close, Message::CloseWindow(Window::Setup)),
    ]
    .padding(5)
    .height(top::STRIP_HEIGHT);
    let bar = frame::bar(bar, Message::DragWindow(Window::Setup), None);

    let turn = |label: &'static str, primary: bool, press: Option<Event>| {
        button(center(text(label).size(13).font(bold())))
            .width(crate::fit::width(BUTTON, [label], 13.0, bold()))
            .height(32)
            .padding(0)
            .style(if primary { theme::primary } else { theme::secondary })
            .on_press_maybe(press.map(Message::Setup))
    };
    let last = setup.step == Step::Layout;
    let go = setup.is_answered(app.calling.offline).then_some(Event::Next);
    let buttons = row![
        (setup.step != Step::Services).then(|| turn(t!("Back"), false, Some(Event::Back))),
        space::horizontal(),
        turn(if last { t!("Finish") } else { t!("Next") }, true, go),
    ]
    .padding([14, 24]);
    let line = || container(Space::new().width(Fill).height(1)).style(theme::hairline);
    let page = scrollable(container(page).width(Fill).padding([18, 24]))
        .style(theme::scroll_bar)
        .width(Fill)
        .height(Fill);
    container(column![bar, heading, line(), page, line(), buttons])
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(theme::CORNER), theme::page))
        .into()
}

/// The risks are to be read, so in the reader's own language.
fn language(app: &App) -> Element<'_, Message> {
    let language = locale::find(app.settings.client.language());
    let entries = locale::ALL.iter().map(|one| MenuEntry::Item {
        label: one.name.to_owned(),
        selected: one.code == language.code,
        value: Message::ClientOption(ClientOption::Language(one.code)),
    });
    let shown = language.name.to_owned();
    super::settings::pick(app, SettingList::Language, shown, entries.collect(), LANGUAGE_WIDTH, true)
}

fn question(words: &str) -> iced::widget::Text<'_> {
    text(words).size(16).font(bold()).color(theme::TEXT)
}

fn about(words: &str) -> iced::widget::Text<'_> {
    text(words).size(13).color(theme::TEXT_SOFT)
}

/// One of the answers, all of which can be clicked.
fn answer<'a>(
    label: &'a str,
    note: Option<&'a str>,
    chosen: bool,
    press: Option<Event>,
) -> Element<'a, Message> {
    let mark = container(center(chosen.then(|| {
        container(Space::new().width(8).height(8)).style(|_| container::Style {
            background: Some(theme::ACCENT.into()),
            border: iced::border::rounded(4),
            ..container::Style::default()
        })
    })))
    .width(16)
    .height(16)
    .style(move |_| container::Style {
        border: Border {
            color: if chosen { theme::ACCENT.get() } else { theme::TEXT_MUTED.get() },
            width: 1.5,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    });
    let color = if press.is_some() { theme::TEXT } else { theme::TEXT_MUTED };
    let words = column![
        text(label).size(14).font(semibold()).color(color),
        note.map(|note| text(note).size(12).color(theme::TEXT_MUTED)),
    ]
    .spacing(2);
    button(row![mark, words].spacing(12).align_y(Alignment::Center))
        .width(Fill)
        .padding([10, 14])
        .style(theme::answer(chosen))
        .on_press_maybe(press.map(Message::Setup))
        .into()
}

fn understood<'a>(
    label: &'a str,
    on: bool,
    change: impl Fn(bool) -> Event + 'a,
) -> Element<'a, Message> {
    checkbox(on)
        .label(label)
        .text_size(14)
        .size(18)
        .spacing(10)
        .on_toggle(move |on| Message::Setup(change(on)))
        .into()
}

fn link<'a>(label: &'a str, press: Message) -> Element<'a, Message> {
    let label = row![text(label).size(13).font(bold()), icon(Icon::External, 11, theme::TEXT_SOFT)];
    button(label.spacing(6).align_y(Alignment::Center))
        .padding(0)
        .style(theme::link)
        .on_press(press)
        .into()
}

/// What is to be read before the box under it is ticked.
fn warning<'a>(points: impl Iterator<Item = &'static str>) -> Element<'a, Message> {
    let points = points.map(|words| {
        row![
            text("•").size(13).color(theme::WARNING),
            text(crate::tr::text(words)).size(13).color(theme::TEXT_SOFT).width(Fill),
        ]
        .spacing(8)
        .into()
    });
    let heading = text(t!("Please read this first")).size(13).font(bold()).color(theme::WARNING);
    container(column![heading, column(points).spacing(6)].spacing(8))
        .width(Fill)
        .padding([12, 14])
        .style(theme::toast(theme::WARNING.get()))
        .into()
}

fn services(setup: &Setup) -> Element<'_, Message> {
    let chosen = setup.services();
    let yes = answer(
        t!("Yes, turn them on"),
        None,
        chosen == Some(true),
        Some(Event::Services(true)),
    );
    let no = answer(
        t!("No, keep them off"),
        Some(t!("You can still install, update and play your games.")),
        chosen == Some(false),
        Some(Event::Services(false)),
    );
    column![
        question(t!("Do you want to enable Friends, Chat, Groups and auto-login services?")),
        about(crate::tr::text(app_settings::SERVICES)),
        warning(RISKS.into_iter()),
        link(t!("Read the account safety guide"), Message::Setup(Event::Safety)),
        column![yes, no].spacing(8),
        understood(
            t!("I understand the risks to my account"),
            setup.services_understood,
            Event::ServicesUnderstood,
        ),
        about(t!("You can change this at any time in the settings.")).size(12),
    ]
    .spacing(14)
    .into()
}

fn voice<'a>(app: &'a App, setup: &'a Setup) -> Element<'a, Message> {
    let possible = setup.services() == Some(true);
    let chosen = setup.voice();
    let press = |on| possible.then_some(Event::Voice(on));
    let yes = answer(t!("Yes, turn on voice chat"), None, chosen == Some(true), press(true));
    let no = answer(t!("No, keep voice chat off"), None, chosen == Some(false), press(false));
    let mut page = column![
        question(t!("Do you want to enable voice chat?")),
        about(t!("This is for voice chat in OpenBattlenet only. It does not affect voice chat in your games.")),
    ]
    .spacing(14);
    if possible {
        page = page
            .push(warning([voice_chat::MEANS, voice_chat::RISK].into_iter()))
            .push(
                row![
                    link(t!("Read the account safety guide"), Message::Setup(Event::Safety)),
                    link(t!("Read Unity's terms"), Message::Call(Call::Terms)),
                ]
                .spacing(24),
            );
    } else {
        let words = t!("Voice chat needs the services from the first step, which you chose to keep off.");
        page = page.push(text(words).size(13).color(theme::WARNING));
    }
    page = page.push(column![yes, no].spacing(8));
    if chosen == Some(true) {
        page = page.push(understood(
            t!("I understand the risks and agree to Unity's terms"),
            setup.voice_understood,
            Event::VoiceUnderstood,
        ));
        if app.calling.offline {
            let words = crate::tr::text(voice_chat::NEEDS_NETWORK);
            page = page.push(text(words).size(13).color(theme::WARNING));
        }
    }
    page.push(about(t!("You can change this at any time in the settings.")).size(12)).into()
}

fn layouts(setup: &Setup) -> Element<'_, Message> {
    let card = |layout: Layout| {
        let chosen = setup.layout == layout;
        let picture = image(preview(layout).clone()).width(Fill).border_radius(4);
        let about = match layout {
            Layout::OpenBattlenet => t!("Pages and favorites down the left side, and a game's art across its page."),
            Layout::Official => t!("Arranged like the official app, with tabs and favorites across the top."),
        };
        let name = match layout {
            Layout::OpenBattlenet => t!("OpenBattlenet layout"),
            Layout::Official => t!("Official layout"),
        };
        button(
            column![
                picture,
                row![
                    text(name).size(14).font(bold()).color(theme::TEXT).width(Fill),
                    chosen.then(|| icon(Icon::Check, 14, theme::ACCENT_HOVER)),
                ]
                .align_y(Alignment::Center),
                about_small(about),
            ]
            .spacing(8),
        )
        .width(Fill)
        .padding(10)
        .style(theme::answer(chosen))
        .on_press(Message::Setup(Event::Layout(layout)))
    };
    column![
        question(t!("Which layout do you want to use?")),
        about(t!("This window changes with your choice, so you can see its colors.")),
        row(Layout::ALL.into_iter().map(|layout| card(layout).into())).spacing(14),
        about_small(t!("You can change this at any time in the settings.")),
    ]
    .spacing(14)
    .into()
}

fn about_small(words: &str) -> Element<'_, Message> {
    about(words).size(12).into()
}
