// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › App, and the countdown before the client closes for a game.

use super::icons::{Icon, icon};
use super::settings::{explain, grey, pick, section};
use super::{bold, caption};
use crate::app::{App, ClientOption, Message, SettingList};
use crate::model::MenuEntry;
use crate::settings::{OnClose, OnLaunch, SIZES, StartPage};
use crate::look::{Layout, Shade};
use crate::theme;

use iced::widget::{
    Space, button, center, checkbox, column, container, mouse_area, opaque, row, space, stack, text,
};
use iced::{Alignment, Border, Element, Fill, Padding, Shadow, Vector};
use openbnet_core::locale;

const LIST_WIDTH: f32 = 290.0;

/// What "Connect to Battle.net's social and login services" switches on.
pub(super) const SERVICES: &str = mark!("Turns on friends, chat, groups, notifications, your status and automatic \
    sign-in to games. While this is off, OpenBattlenet never connects to Battle.net's login server, \
    and you sign in to games in-game.");
/// Below that: where it is explained.
const SEE_SAFETY: &str = mark!("See {safety} for details.");

/// "See Safety for details", with Safety a link to that page.
fn see_safety<'a>() -> Element<'a, Message> {
    let words = crate::tr::text(SEE_SAFETY);
    let (before, after) = words.split_once("{safety}").unwrap_or((words, ""));
    let to = Message::ShowSettingsPage(crate::app::SettingsPage::Safety);
    let span = iced::widget::span::<Message, iced::Font>;
    iced::widget::rich_text(vec![
        span(before),
        span(t!("Safety")).color(theme::ACCENT_HOVER).link(to),
        span(after),
    ])
    .size(12)
    .color(theme::TEXT_SOFT)
    .on_link_click(|message| message)
    .into()
}

/// And what that may cost.
pub(super) const SERVICES_RISK: &str = mark!("Blizzard's license agreement does not permit usage of these \
    features outside of the official client, and as such third-party programs are not officially \
    permitted. Turning this on could get your account suspended or banned. This generally applies \
    with any third-party software not officially approved by any vendor, and by enabling this you \
    understand the risk involved, and that OpenBattlenet will not be responsible for your choice.");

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
    let layouts = Layout::ALL
        .into_iter()
        .map(|one| entry(one.name(), one == client.layout, ClientOption::Layout(one)))
        .collect();
    let size = |percent: u16| t!("{percent}%", percent = percent);
    let sizes = SIZES
        .into_iter()
        .map(|one| entry(&size(one), one == client.size(), ClientOption::Size(one)))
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
        choose(app, t!("LAYOUT"), SettingList::Layout, client.layout.name(), layouts),
        choose(app, t!("INTERFACE SIZE"), SettingList::Size, &size(client.size()), sizes),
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

    // Not in the official client, which may use them. Under the box, as
    // wide as its words.
    let means = column![
        text(crate::tr::text(SERVICES)).size(12).color(theme::TEXT_SOFT),
        text(crate::tr::text(SERVICES_RISK)).size(12).color(theme::WARNING),
        see_safety(),
    ]
    .spacing(6);
    let services = column![
        section(t!("Battle.net Services")),
        check(
            t!("Connect to Battle.net's social and login services"),
            client.online_services,
            ClientOption::OnlineServices,
            true,
        ),
        container(means).padding(Padding::ZERO.left(25)),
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

    column![services, general, startup, advanced]
        .spacing(24)
        .padding(Padding::new(0.0).top(12))
        .into()
}

/// Asked before Battle.net's services are switched on: what they are, and
/// what Blizzard's license agreement says about using them.
pub(super) fn services_dialog<'a>() -> Element<'a, Message> {
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ConfirmServices(false));
    let title = text(t!("Connect to Battle.net's services?"))
        .size(15)
        .font(bold())
        .color(theme::TEXT)
        .width(Fill);
    let words = |words: &'static str, color| text(words).size(12).color(color);
    let on_label = t!("I Understand, Turn On");
    let on = button(center(text(on_label).size(12).font(bold())))
        .width(crate::fit::width(150.0, [on_label], 12.0, bold()))
        .height(28)
        .padding(0)
        .style(theme::primary)
        .on_press(Message::ConfirmServices(true));
    let cancel = button(center(text(t!("Cancel")).size(12).font(bold())))
        .width(crate::fit::width(80.0, [t!("Cancel")], 12.0, bold()))
        .height(28)
        .padding(0)
        .style(theme::secondary)
        .on_press(Message::ConfirmServices(false));
    let panel = column![
        row![title, close].align_y(Alignment::Start),
        words(
            t!("OpenBattlenet will connect to Battle.net's login server the way the official app \
                does. This turns on friends, chat, groups, notifications, your status and automatic \
                sign-in to games."),
            theme::TEXT_SOFT,
        ),
        words(
            crate::tr::text(SERVICES_RISK),
            theme::WARNING,
        ),
        words(
            t!("OpenBattlenet gives its own name when it connects, so Blizzard can tell that you use it."),
            theme::TEXT_SOFT,
        ),
        words(
            t!("You may be asked to sign in again. You can turn this off at any time."),
            theme::TEXT_SOFT,
        ),
        row![on, cancel, Space::new().width(Fill)].spacing(8).padding(Padding::ZERO.top(4)),
    ]
    .spacing(12);
    let panel = container(panel).width(430).padding(18).style(|_| container::Style {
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
    stack![
        opaque(mouse_area(scrim).on_press(Message::ConfirmServices(false))),
        center(opaque(panel)),
    ]
    .into()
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
