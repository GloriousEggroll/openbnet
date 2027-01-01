// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings, in a dialog over the client window: its pages down the
//! left side, as in the official client, and "Done" and "Reset to Defaults"
//! along the bottom.

use super::icons::{self, Icon, icon};
use super::{bold, caption, menu, semibold, top};
use crate::app::{
    App, ListDialog, ListKind, Menu, Message, SettingList, SettingsPage, SocialOption,
};
use crate::model::MenuEntry;
use crate::popup::{Width, popup};
use crate::settings::{missing_proton, proton_choices};
use crate::look::{self, Shade};
use crate::theme;

use iced::border::Radius;
use iced::widget::{
    Space, button, center, checkbox, column, container, mouse_area, opaque, row, scrollable,
    space, stack, text,
};
use iced::{Alignment, Color, Element, Fill, FillPortion, Padding, Shrink};

const WIDTH: f32 = 700.0;
const HEIGHT: f32 = 500.0;
/// The pages down the left side.
const SIDE: f32 = 170.0;
/// What an entry has around its name: padding, symbol and mark.
const BESIDE_NAMES: f32 = 48.0;
const LIST_SIZE: (f32, f32) = (300.0, 250.0);
const LIST_BACK: Shade = Shade::rgb(0x2b, 0x31, 0x40);
/// Official: a result notification, rgba(84, 168, 0, 12%) over the page,
/// with `--blz-green-500` writing.
const NOTICE_BACK: Shade = Shade::rgb(0x1d, 0x28, 0x1a);
const NOTICE_TEXT: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
/// Six choices and half of the next, as a sign that there are more.
const LIST_HEIGHT: f32 = 200.0;
const UNOFFICIAL: &str = mark!("Unofficial, not affiliated with Blizzard Entertainment.");
const NO_ASSETS: &str = mark!("OpenBattlenet does not include any Blizzard or Battle.net artwork, logos or \
                         other copyrighted assets.");
/// What the window shows, and where it comes from.
const SOURCES: [(&str, &str); 3] = [
    (mark!("Game artwork, logos and news"), mark!("Downloaded from Blizzard's servers while OpenBattlenet runs")),
    (mark!("Home, Shop, events and patch notes"), mark!("Blizzard's own web pages, shown inside OpenBattlenet")),
    (mark!("OpenBattlenet's logo and interface icons"), mark!("Drawn for OpenBattlenet")),
];
const OWNERS: &str = mark!("Battle.net and all game names, artwork and logos belong to Blizzard \
                      Entertainment and their other respective owners.");

/// The dialog, with the rest of the window dimmed behind it. The window's
/// buttons stay in reach.
pub fn dialog(app: &App) -> Element<'_, Message> {
    let scrim = container(space())
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(app.corner()), theme::scrim));
    let scrim = opaque(mouse_area(scrim).on_press(Message::CloseSettings));
    let card = container(if look::is_own() {
        column![heading(), tabs(app), line(), page_of(app)]
    } else {
        column![heading(), row![side(app), page_of(app)].height(Fill)]
    })
        .width(WIDTH)
        .height(HEIGHT)
        .style(theme::menu);
    let mut card = stack![card];
    if let Some(dialog) = &app.list_dialog {
        card = card.push(list_dialog(dialog));
    }
    if app.reset_asked {
        card = card.push(super::notify_settings::reset_dialog());
    }
    if let Some(state) = app.scan_dialog {
        card = card.push(super::download_settings::scan_dialog(app, state));
    }
    if app.services_asked {
        card = card.push(super::app_settings::services_dialog());
    }
    if let Some(question) = super::voice_chat::question(app, crate::app::calling::Place::Settings) {
        card = card.push(question);
    }
    if let Some(question) = super::voice_settings::question(app) {
        card = card.push(question);
    }
    let place = column![
        top::title_strip(app),
        center(opaque(card)).padding(Padding::new(30.0).top(0)),
    ];
    stack![scrim, place].into()
}

fn symbol(page: SettingsPage) -> Icon {
    match page {
        SettingsPage::App => Icon::Gear,
        SettingsPage::Downloads => Icon::Download,
        SettingsPage::GameSettings => Icon::Games,
        SettingsPage::FriendsChat => Icon::People,
        SettingsPage::VoiceChat => Icon::Microphone,
        SettingsPage::Notifications => Icon::Bell,
        SettingsPage::Safety => Icon::Shield,
        SettingsPage::Privacy => Icon::Lock,
        SettingsPage::About => Icon::Info,
    }
}

/// openbnet's own layout: the pages beside each other over the one shown.
fn tabs(app: &App) -> Element<'_, Message> {
    let tab = |page: SettingsPage| {
        let chosen = app.settings_page == page;
        let color = if chosen { theme::ACCENT_HOVER } else { theme::TEXT_SOFT };
        let label = column![
            icon(symbol(page), 17, color),
            text(page.name()).size(11).font(semibold()).align_x(Alignment::Center),
        ]
        .spacing(6)
        .align_x(Alignment::Center);
        button(center(label))
            .width(FillPortion(crate::fit::share(page.name(), 11.0, semibold())))
            .height(58)
            .padding([0, 4])
            .style(theme::side_item(chosen))
            .on_press(Message::ShowSettingsPage(page))
            .into()
    };
    let tabs = row(SettingsPage::ALL.into_iter().map(tab)).spacing(4);
    container(tabs).padding(Padding::new(14.0).top(0)).into()
}

/// The pages, and openbnet's version under them.
fn side(app: &App) -> Element<'_, Message> {
    let entry = |page: SettingsPage| {
        let chosen = app.settings_page == page;
        let symbol = symbol(page);
        let mark = container(Space::new().width(2).height(Fill)).style(move |_| {
            container::Style {
                background: chosen.then(|| theme::ACCENT.into()),
                ..container::Style::default()
            }
        });
        let words = row![
            icon(symbol, 13, if chosen { theme::TEXT } else { theme::TEXT_SOFT }),
            text(page.name()).size(12).color(if chosen { theme::TEXT } else { theme::TEXT_SOFT }),
        ]
        .spacing(9)
        .padding([0, 10])
        .height(Fill)
        .align_y(Alignment::Center);
        button(row![mark, words])
            .width(Fill)
            .height(30)
            .padding(0)
            .style(theme::menu_item(chosen))
            .on_press(Message::ShowSettingsPage(page))
    };
    let pages = column(SettingsPage::ALL.into_iter().map(|page| entry(page).into())).spacing(2);
    let version = text(env!("CARGO_PKG_VERSION")).size(11).color(theme::TEXT_MUTED);
    let names = SettingsPage::ALL.into_iter().map(SettingsPage::name);
    column![pages, Space::new().height(Fill), version]
        .width(crate::fit::width(SIDE - BESIDE_NAMES, names, 12.0, iced::Font::DEFAULT) + BESIDE_NAMES)
        .padding(Padding::new(10.0).bottom(14.0).left(10.0))
        .into()
}

/// The page shown, then "Done" and "Reset to Defaults".
fn page_of(app: &App) -> Element<'_, Message> {
    let page = match app.settings_page {
        SettingsPage::App => super::app_settings::page(app),
        SettingsPage::Downloads => super::download_settings::page(app),
        SettingsPage::GameSettings => super::game_settings::page(app),
        SettingsPage::FriendsChat => friends_chat(app),
        SettingsPage::VoiceChat => super::voice_settings::page(app),
        SettingsPage::Notifications => super::notify_settings::page(app),
        SettingsPage::Safety => super::safety::page(app),
        SettingsPage::Privacy => privacy(),
        SettingsPage::About => about(app),
    };
    let done = button(center(text(t!("Done")).size(12).font(bold())))
        .width(crate::fit::width(80.0, [t!("Done")], 12.0, bold()))
        .height(28)
        .padding(0)
        .style(theme::primary)
        .on_press(Message::CloseSettings);
    // Official: "Game Settings" has no such button.
    let reset = (app.settings_page != SettingsPage::GameSettings).then(|| {
        button(center(text(t!("Reset to Defaults")).size(12).font(bold())))
            .width(crate::fit::width(134.0, [t!("Reset to Defaults")], 12.0, bold()))
            .height(28)
            .padding(0)
            .style(theme::secondary)
            .on_press_maybe(
                (!matches!(
                    app.settings_page,
                    SettingsPage::Safety | SettingsPage::Privacy | SettingsPage::About
                ))
                    .then_some(Message::ResetSettings),
            )
    });
    let content = container(page).padding(Padding::new(20.0).top(4).right(24));
    // Official: `changesSavedIcon`, `check.svg`, and "Changes saved" at
    // the right of the buttons, for a while after a change.
    let saved = (app.saved_shown.is_some()
        && matches!(
            app.settings_page,
            SettingsPage::App | SettingsPage::Downloads | SettingsPage::Notifications | SettingsPage::VoiceChat
        ))
        .then(|| {
            row![icon(Icon::Check, 12, NOTICE_TEXT), text(t!("Changes saved")).size(12).color(NOTICE_TEXT)]
                .spacing(6)
                .align_y(Alignment::Center)
        });
    let buttons = row![done, reset, Space::new().width(Fill), saved]
        .spacing(8)
        .padding([12, 20])
        .align_y(Alignment::Center);
    let page = scrollable(content)
        .id(PAGE_SCROLL)
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(5).scroller_width(5),
        ))
        .height(Shrink)
        .width(Fill);
    column![
        container(page).height(Fill),
        line(),
        buttons,
    ]
    .width(Fill)
    .into()
}

/// What scrolls the page of the settings shown.
pub const PAGE_SCROLL: &str = "settings-page";

/// A heading of the settings, such as "Friends".
pub(super) fn section<'a>(name: &'a str) -> Element<'a, Message> {
    text(name).size(15).font(bold()).color(theme::TEXT).into()
}

/// A choice that is on or off, greyed when it does not apply.
fn check<'a>(
    label: &'a str,
    on: bool,
    option: SocialOption,
    enabled: bool,
) -> Element<'a, Message> {
    let mut box_ = checkbox(on).label(label).text_size(12).size(15).spacing(10);
    if enabled {
        box_ = box_.on_toggle(move |on| Message::SocialOption(option, on));
    }
    box_.into()
}

/// The (i) after a choice, with what it means.
pub(super) fn explain<'a>(content: impl Into<Element<'a, Message>>, words: &str) -> Element<'a, Message> {
    let mark = super::tip(
        container(icon(Icon::Info, 12, theme::TEXT_SOFT)).padding([0, 6]),
        Some(words.to_owned()),
        iced::widget::tooltip::Position::Bottom,
    );
    row![content.into(), mark].align_y(Alignment::Center).into()
}

/// One of two choices under another, as a round mark.
pub(super) fn radio_of<'a>(label: &'a str, chosen: bool, message: Option<Message>) -> Element<'a, Message> {
    let enabled = message.is_some();
    let color = if enabled { theme::TEXT } else { theme::TEXT_MUTED };
    let mark = if chosen {
        icon(Icon::Chosen, 14, if enabled { theme::MARKER } else { theme::TEXT_MUTED })
    } else {
        icon(Icon::NotChosen, 14, theme::TEXT_MUTED)
    };
    button(row![mark, text(label).size(12).color(color)].spacing(10).align_y(Alignment::Center))
        .padding([3, 0])
        .style(theme::bare)
        .on_press_maybe(message)
        .into()
}

/// A list to choose from, `shown` while it is closed.
pub(super) fn pick<'a>(
    app: &App,
    list: SettingList,
    shown: String,
    entries: Vec<MenuEntry<Message>>,
    width: f32,
    enabled: bool,
) -> Element<'a, Message> {
    let open = enabled && app.menu == Some(Menu::Setting(list));
    let color = if enabled { theme::TEXT } else { theme::TEXT_MUTED };
    let control = button(
        row![
            container(text(shown).size(12).color(color).wrapping(text::Wrapping::None))
                .width(Fill)
                .clip(true),
            icon(Icon::ChevronDown, 12, theme::TEXT_SOFT),
        ]
        .spacing(6)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(width)
    .height(28)
    .padding([0, 10])
    .style(theme::control(open))
    .on_press_maybe(enabled.then_some(Message::ToggleMenu(Menu::Setting(list))));
    let menu = open.then(|| menu(entries));
    popup(control, menu, Width::StartAligned(width), Message::CloseMenu)
}

/// A grey button in the settings, such as "View Block List".
pub(super) fn grey<'a>(label: &'a str, message: Message) -> Element<'a, Message> {
    button(text(label).size(12).font(bold()))
        .padding([6, 16])
        .style(theme::secondary)
        .on_press(message)
        .into()
}

/// Settings › Friends & Chat.
fn friends_chat(app: &App) -> Element<'_, Message> {
    let social = &app.settings.social;
    let indent = |content: Element<'static, Message>| {
        container(content).padding(Padding::new(0.0).left(24.0))
    };
    let hide_offline = column![
        check(t!("Hide offline friends:"), social.hide_offline, SocialOption::HideOffline, true),
        indent(
            column![
                radio_of(
                    t!("More than 30 days"),
                    !social.hide_offline_all,
                    social
                        .hide_offline
                        .then_some(Message::SocialOption(SocialOption::HideOfflineAll, false)),
                ),
                radio_of(
                    t!("All"),
                    social.hide_offline_all,
                    social
                        .hide_offline
                        .then_some(Message::SocialOption(SocialOption::HideOfflineAll, true)),
                ),
            ]
            .spacing(2)
            .into(),
        ),
    ]
    .spacing(6);
    let friends = column![
        section(t!("Friends")),
        explain(
            check(t!("Hide friends' Real ID"), social.hide_real_id, SocialOption::HideRealId, true),
            t!("Shows Real ID friends by their BattleTags, without their real names."),
        ),
        hide_offline,
        grey(t!("View Sent Friend Requests"), Message::OpenSentRequests),
    ]
    .spacing(10);
    let chat = column![
        section(t!("Chat")),
        explain(
            check(
                t!("Alert me (by flashing) when I receive a chat message"),
                social.flash,
                SocialOption::Flash,
                true,
            ),
            t!("The window of the chat flashes on the taskbar while it is not in front."),
        ),
        check(
            t!("Filter mature language from chat"),
            social.filter_language,
            SocialOption::FilterLanguage,
            true,
        ),
        check(
            t!("Let others know when I am typing"),
            social.share_typing,
            SocialOption::ShareTyping,
            true,
        ),
        check(
            t!("Display images and videos when posted as links to chat"),
            social.show_media,
            SocialOption::ShowMedia,
            true,
        ),
        check(
            t!("Automatically create pop-out windows for new chats"),
            social.auto_popout,
            SocialOption::AutoPopout,
            true,
        ),
        indent(check(
            t!("Hide new chat windows when playing a Battle.net game"),
            social.hide_popouts_in_game,
            SocialOption::HidePopoutsInGame,
            social.auto_popout,
        )),
        explain(
            grey(t!("View Block List"), Message::OpenList(ListKind::Blocked)),
            t!("Blocked players cannot send you friend requests or chat messages."),
        ),
    ]
    .spacing(10);
    column![friends, chat].spacing(24).padding(Padding::new(0.0).top(12)).into()
}

/// The block list, or the friend requests sent, over the settings.
fn list_dialog(dialog: &ListDialog) -> Element<'_, Message> {
    let (title, act, empty) = match dialog.kind {
        ListKind::Blocked => (t!("Block List"), t!("Unblock"), t!("No one is blocked.")),
    };
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CloseList);
    let heading = row![text(title).size(16).font(bold()).color(theme::TEXT).width(Fill), close]
        .align_y(Alignment::Center)
        .padding(Padding::new(14.0).bottom(10.0).top(10.0));
    let note = |words: &'static str| -> Element<'_, Message> {
        text(words).size(12).color(theme::TEXT_MUTED).into()
    };
    let items: Element<'_, Message> = match &dialog.items {
        None => note(t!("Loading...")),
        Some(None) => note(t!("This list could not be loaded.")),
        Some(Some(items)) if items.is_empty() => note(empty),
        Some(Some(items)) => column(items.iter().map(|(id, name)| {
            let chosen = dialog.selected == Some(*id);
            button(text(name.as_str()).size(12).color(theme::TEXT))
                .width(Fill)
                .padding([4, 6])
                .style(move |_, status| {
                    let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: (chosen || over)
                            .then(|| Shade::rgba(255, 255, 255, 0.06).into()),
                        text_color: theme::TEXT.get(),
                        border: iced::Border {
                            color: if chosen { theme::ACCENT.get() } else { Color::TRANSPARENT },
                            width: 1.0,
                            radius: 2.0.into(),
                        },
                        ..button::Style::default()
                    }
                })
                .on_press(Message::ListSelect(*id))
                .into()
        }))
        .spacing(2)
        .into(),
    };
    let items = container(scroll(items, 4.0))
        .width(Fill)
        .height(LIST_SIZE.1 - 120.0)
        .padding([10, 14]);
    let act = button(center(text(act).size(12).font(bold())))
        .padding([0, 14])
        .height(26)
        .style(theme::secondary)
        .on_press_maybe(dialog.selected.map(|_| Message::ListAct));
    let done = button(center(text(t!("Done")).size(12).font(bold())))
        .width(76)
        .height(26)
        .padding(0)
        .style(theme::primary)
        .on_press(Message::CloseList);
    let buttons = row![act, Space::new().width(Fill), done].padding([10, 14]);
    let notice = dialog.notice.as_deref().map(|words| {
        container(
            row![icon(Icon::Check, 11, NOTICE_TEXT), text(words).size(11).color(NOTICE_TEXT)]
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .width(Fill)
        .padding([6, 14])
        .style(|_| container::Style {
            background: Some(NOTICE_BACK.into()),
            ..container::Style::default()
        })
    });
    let panel = column![heading, line(), items, line(), buttons, notice];
    let panel = container(panel)
        .width(LIST_SIZE.0)
        .height(Shrink)
        .max_height(LIST_SIZE.1 + 40.0)
        .style(|_| container::Style {
            background: Some(LIST_BACK.into()),
            border: iced::Border { color: theme::LINE.get(), width: 1.0, radius: 3.0.into() },
            shadow: iced::Shadow {
                color: Shade::rgba(0, 0, 0, 0.5).get(),
                offset: iced::Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            ..container::Style::default()
        });
    let scrim = container(space()).width(Fill).height(Fill).style(|_| container::Style {
        background: Some(Shade::rgba(0, 0, 0, 0.35).into()),
        border: iced::border::rounded(4),
        ..container::Style::default()
    });
    stack![opaque(mouse_area(scrim).on_press(Message::CloseList)), center(opaque(panel))].into()
}

/// The same in the login window, instead of what it shows.
pub fn page(app: &App) -> Element<'_, Message> {
    let heading = text(t!("Settings")).size(20).font(bold());
    column![container(heading).padding(Padding::new(12.0).left(24).top(0)), contents(app)].into()
}

fn heading<'a>() -> Element<'a, Message> {
    let close = button(center(icon(Icon::Close, 14, theme::TEXT_SOFT)))
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CloseSettings);
    row![text(t!("Settings")).size(20).font(bold()).width(Fill), close]
        .padding(Padding::new(16.0).left(24).bottom(12))
        .align_y(Alignment::Center)
        .into()
}

fn contents(app: &App) -> Element<'_, Message> {
    let sections = column![
        proton(app),
        line(),
        about(app),
    ]
    .spacing(18);
    scroll(container(sections).padding(Padding::new(24.0).top(6)), 0.0)
}

/// Scrolls what does not fit, with the bar in a margin of its own if given.
pub(super) fn scroll<'a>(content: impl Into<Element<'a, Message>>, margin: f32) -> Element<'a, Message> {
    let mut bar = scrollable::Scrollbar::new().width(5).scroller_width(5);
    if margin > 0.0 {
        bar = bar.spacing(margin);
    }
    scrollable(content)
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(bar))
        .height(Shrink)
        .width(Fill)
        .into()
}

pub(super) fn line<'a>() -> Element<'a, Message> {
    container(Space::new().width(Fill).height(1)).style(theme::hairline).into()
}

fn note<'a>(content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content).size(12).color(theme::TEXT_MUTED).into()
}

pub(super) fn proton(app: &App) -> Element<'_, Message> {
    let mut section = column![caption(t!("PROTON VERSION (GLOBAL)"))].spacing(8).padding(Padding::new(0.0).top(12));
    let choice = app.settings.proton.as_deref();
    match &app.protons {
        None => section = section.push(note(t!("Looking for installed versions…"))),
        Some(installed) => {
            let latest = app.settings.latest_proton.as_deref();
            let choices = proton_choices(installed, choice, latest).into_iter().map(|entry| {
                option(entry.label, entry.selected, Message::SelectProton(entry.value))
            });
            let list = column(choices).spacing(2);
            section = section.push(container(scroll(list, 10.0)).max_height(LIST_HEIGHT));
            if let Some(gone) = missing_proton(installed, choice) {
                section = section.push(
                    text(t!("{name} is no longer installed; the default is used instead.", name = gone))
                        .size(12)
                        .color(theme::WARNING),
                );
            }
        }
    }
    section.push(note(t!("Applies from the next time a game is started."))).into()
}

fn about(app: &App) -> Element<'_, Message> {
    let umu = match &app.umu {
        None => t!("umu: looking for umu-run…").to_owned(),
        Some(Ok(description)) => t!("umu: {description}", description = description),
        Some(Err(error)) => t!("umu: not available ({error})", error = error),
    };
    let words = column![
        text(concat!("OpenBattlenet ", env!("CARGO_PKG_VERSION"))).size(14).font(semibold()),
        text(crate::tr::text(UNOFFICIAL)).size(12).color(theme::TEXT_SOFT),
        note(t!("Free software under the GNU General Public License, version 3 or later.")),
        note(umu),
    ]
    .spacing(4);
    column![
        caption(t!("ABOUT")),
        row![icons::own(44), words].spacing(14).align_y(Alignment::Center),
        system(app),
        sources(),
    ]
    .spacing(14)
    .into()
}

/// What the window draws on, for reporting a rendering problem: the
/// session, the renderer iced uses, and the GPU and its outputs. HDR and
/// VRR state are not reported by the compositor, so they are left out.
fn system(app: &App) -> Element<'_, Message> {
    let mut lines: Vec<String> = Vec::new();
    match &app.display {
        None => lines.push(t!("Display: probing…").to_owned()),
        Some(display) => {
            let session = match &display.desktop {
                Some(desktop) => t!("Session: {session} ({desktop})", session = display.session, desktop = desktop),
                None => t!("Session: {session}", session = display.session),
            };
            lines.push(session);
            lines.push(match &app.renderer {
                Some((backend, adapter)) => {
                    t!("Renderer: {backend} ({adapter})", backend = backend, adapter = adapter)
                }
                None => t!("Renderer: probing…").to_owned(),
            });
            lines.push(match &display.gpu {
                Some(gpu) => t!("GPU: {gpu}", gpu = gpu),
                None => t!("GPU: not reported").to_owned(),
            });
            if display.outputs.is_empty() {
                lines.push(t!("Output: not reported").to_owned());
            }
            for output in &display.outputs {
                lines.push(match &output.mode {
                    Some(mode) => t!("Output: {name}, {mode}", name = output.name, mode = mode),
                    None => t!("Output: {name}", name = output.name),
                });
            }
        }
    }
    lines.push(t!("Scale: {percent}%", percent = app.settings.client.size()));
    column![caption(t!("SYSTEM")), column(lines.into_iter().map(|line| note(line))).spacing(4)]
        .spacing(8)
        .into()
}

/// The privacy policy, the same text as in `docs`.
const PRIVACY: &str = include_str!("../../../../docs/PRIVACY.md");

/// A part of the privacy policy.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    Heading(String),
    Item(String),
    Paragraph(String),
}

/// Reads the little Markdown the policy is written in: headings, lists and
/// paragraphs, whose lines are joined. Its title is left out.
fn parts(policy: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut open = false;
    for line in policy.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix("## ") {
            parts.push(Part::Heading(heading.to_uppercase()));
            open = false;
        } else if line.is_empty() || line.starts_with("# ") {
            open = false;
        } else if let Some(item) = line.strip_prefix("- ") {
            parts.push(Part::Item(item.to_owned()));
            open = true;
        } else if let (true, Some(Part::Item(text) | Part::Paragraph(text))) =
            (open, parts.last_mut())
        {
            text.push(' ');
            text.push_str(line);
        } else {
            parts.push(Part::Paragraph(line.to_owned()));
            open = true;
        }
    }
    parts
}

fn privacy<'a>() -> Element<'a, Message> {
    let words = |words: String| text(words).size(12).color(theme::TEXT_SOFT).width(Fill);
    let mut page = column![caption(t!("PRIVACY POLICY"))].spacing(8).padding(Padding::new(0.0).top(12));
    for part in parts(PRIVACY) {
        page = page.push(match part {
            Part::Heading(heading) => {
                Element::from(container(
                    text(heading).size(11).font(semibold()).color(theme::TEXT_MUTED),
                )
                .padding(Padding::ZERO.top(8)))
            }
            Part::Item(item) => {
                row![text("•").size(12).color(theme::TEXT_SOFT), words(item)].spacing(8).into()
            }
            Part::Paragraph(paragraph) => words(paragraph).into(),
        });
    }
    page.into()
}

/// Says that none of what belongs to others comes with openbnet.
fn sources<'a>() -> Element<'a, Message> {
    let mut table = column![].spacing(8);
    for (what, origin) in SOURCES.map(|(what, origin)| (crate::tr::text(what), crate::tr::text(origin))) {
        let what = text(what).size(12).color(theme::TEXT_SOFT).width(FillPortion(4));
        let origin = text(origin).size(12).color(theme::TEXT_MUTED).width(FillPortion(5));
        table = table.push(line()).push(row![what, origin].spacing(16));
    }
    column![
        caption(t!("ARTWORK AND TRADEMARKS")),
        text(crate::tr::text(NO_ASSETS)).size(13),
        table.push(line()),
        note(crate::tr::text(OWNERS)),
    ]
    .spacing(10)
    .into()
}

/// One of several choices.
fn option<'a>(label: String, selected: bool, message: Message) -> Element<'a, Message> {
    let mark = if selected {
        icon(Icon::Chosen, 14, theme::MARKER)
    } else {
        icon(Icon::NotChosen, 14, theme::TEXT_MUTED)
    };
    button(row![mark, text(label).size(13)].spacing(10).align_y(Alignment::Center))
        .width(Fill)
        .padding([6, 8])
        .style(theme::menu_item(selected))
        .on_press(message)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_privacy_policy_is_read_into_parts() {
        let read = parts("# Title\n\nOne\ntwo.\n\n## Kept here\n\n- A\n  b\n- C\n\nLast");
        assert_eq!(
            read,
            [
                Part::Paragraph("One two.".into()),
                Part::Heading("KEPT HERE".into()),
                Part::Item("A b".into()),
                Part::Item("C".into()),
                Part::Paragraph("Last".into()),
            ]
        );
        let shown = format!("{:?}", parts(PRIVACY));
        assert!(shown.contains("GIPHY") && !shown.contains("##"));
    }
}
