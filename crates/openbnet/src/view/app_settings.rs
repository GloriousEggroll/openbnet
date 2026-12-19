// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › App, and the countdown before the client closes for a game.

use super::icons::{Icon, icon};
use super::settings::{explain, grey, pick, section};
use super::{bold, caption};
use crate::app::{App, ClientOption, Message, SettingList};
use crate::model::MenuEntry;
use crate::settings::{OnClose, OnLaunch, StartPage};
use crate::theme;

use iced::widget::{button, center, checkbox, column, container, opaque, row, space, stack, text};
use iced::{Alignment, Element, Fill, Padding};
use openbnet_core::locale;

const LIST_WIDTH: f32 = 290.0;

fn check<'a>(
    label: &'a str,
    on: bool,
    change: impl Fn(bool) -> ClientOption + 'a,
    enabled: bool,
) -> Element<'a, Message> {
    let mut box_ = checkbox(on).label(label).text_size(12).size(15).spacing(10);
    if enabled {
        box_ = box_.on_toggle(move |on| Message::ClientOption(change(on)));
    }
    box_.into()
}

/// One of the lists, under its name.
fn choose<'a>(
    app: &App,
    name: &'a str,
    list: SettingList,
    shown: &str,
    entries: Vec<MenuEntry<Message>>,
) -> Element<'a, Message> {
    column![
        caption(name).color(theme::TEXT),
        pick(app, list, shown.to_owned(), entries, LIST_WIDTH, true),
    ]
    .spacing(6)
    .into()
}

fn entry(label: &str, selected: bool, option: ClientOption) -> MenuEntry<Message> {
    MenuEntry::Item { label: label.to_owned(), selected, value: Message::ClientOption(option) }
}

pub(super) fn page(app: &App) -> Element<'_, Message> {
    let client = &app.settings.client;
    let language = locale::find(client.language());
    let languages = locale::ALL
        .iter()
        .map(|one| entry(one.name, one.code == language.code, ClientOption::Language(one.code)))
        .collect();
    let launch = OnLaunch::ALL
        .into_iter()
        .map(|one| entry(one.name(), one == client.on_launch, ClientOption::OnLaunch(one)))
        .collect();
    let close = OnClose::ALL
        .into_iter()
        .map(|one| entry(one.name(), one == client.on_close, ClientOption::OnClose(one)))
        .collect();
    let start = StartPage::ALL
        .into_iter()
        .map(|one| entry(one.name(), one == client.start_page, ClientOption::StartPage(one)))
        .collect();

    let wants_tray = client.on_launch == OnLaunch::Tray
        || client.on_close == OnClose::Tray
        || (client.autostart && client.autostart_hidden);
    let no_tray = (wants_tray && !app.has_tray).then(|| {
        text(t!("This desktop does not show a system tray. The window is minimized instead."))
            .size(12)
            .color(theme::WARNING)
    });
    let general = column![
        section(t!("General")),
        choose(app, t!("APP LANGUAGE"), SettingList::Language, language.name, languages),
        choose(
            app,
            t!("ON GAME LAUNCH"),
            SettingList::OnLaunch,
            client.on_launch.name(),
            launch,
        ),
        (client.on_launch == OnLaunch::Exit).then(|| {
            check(
                t!("Show a brief countdown instead of closing immediately"),
                client.countdown,
                ClientOption::Countdown,
                true,
            )
        }),
        choose(
            app,
            t!("WHEN CLICKING X (CLOSE WINDOW)"),
            SettingList::OnClose,
            client.on_close.name(),
            close,
        ),
        no_tray,
        explain(
            grey(t!("Reset Dismissed Dialogs"), Message::ClientOption(ClientOption::ResetDismissed)),
            t!("This will reset all dialogs that you have answered for good, so that they will be \
             seen again."),
        ),
    ]
    .spacing(12);

    let hidden = check(
        t!("Launch OpenBattlenet minimized to the system tray"),
        client.autostart_hidden,
        ClientOption::AutostartHidden,
        client.autostart,
    );
    let can_clear = app.account.as_ref().is_some_and(|account| super::can_sign_out(app, account));
    let startup = column![
        section(t!("Startup")),
        check(
            t!("Launch OpenBattlenet when I start my computer"),
            client.autostart,
            ClientOption::Autostart,
            true,
        ),
        container(hidden).padding(Padding::ZERO.left(18)),
        explain(
            button(text(t!("Clear Saved Login Info")).size(12).font(bold()))
                .padding([6, 16])
                .style(theme::secondary)
                .on_press_maybe(can_clear.then_some(Message::SignOut)),
            t!("Deletes the login saved on this computer and signs you out. You will need to sign in \
             again."),
        ),
        choose(
            app,
            t!("ON STARTUP, VIEW"),
            SettingList::StartPage,
            client.start_page.name(),
            start,
        ),
    ]
    .spacing(12);

    let advanced = column![
        section(t!("Advanced Features")),
        explain(
            check(
                t!("Allow multiple instances of OpenBattlenet"),
                client.several_instances,
                ClientOption::SeveralInstances,
                true,
            ),
            t!("Lets you run several copies at once. The same account signed in twice interrupts \
             the other copy's friends and chat."),
        ),
    ]
    .spacing(12);

    column![general, startup, advanced].spacing(24).padding(Padding::new(0.0).top(12)).into()
}

/// "Show a brief countdown instead of closing immediately".
pub(super) fn closing<'a>(seconds: u8) -> Element<'a, Message> {
    let scrim = container(space()).width(Fill).height(Fill).style(theme::scrim);
    let stay = button(center(text(t!("Keep Open")).size(12).font(bold())))
        .width(crate::fit::width(110.0, [t!("Keep Open")], 12.0, bold()))
        .height(28)
        .padding(0)
        .style(theme::secondary)
        .on_press(Message::StayOpen);
    let card = column![
        row![
            icon(Icon::Play, 14, theme::GOOD),
            text(t!("Your game is starting")).size(15).font(bold()).color(theme::TEXT),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(tn!(
            seconds,
            "OpenBattlenet closes in 1 second.",
            "OpenBattlenet closes in {count} seconds."
        ))
            .size(13)
            .color(theme::TEXT_SOFT),
        stay,
    ]
    .spacing(14);
    let card = container(card).padding(20).width(300).style(theme::menu);
    stack![opaque(scrim), center(opaque(card))].into()
}
