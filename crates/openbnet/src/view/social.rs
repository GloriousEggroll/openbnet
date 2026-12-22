// SPDX-License-Identifier: GPL-3.0-or-later
//! The friends panel at the right of the client window, as in the official
//! client: the account with its status and menu, the friend filter, the lists
//! of friends with a card about each, and at the bottom chats and the button
//! that folds the panel away.

use iced::border::Radius;
use iced::widget::{
    Space, button, center, column, container, image, mouse_area, row, scrollable, space, stack,
    svg, text, text_input, tooltip,
};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink};
use openbnet_content::Target;

use super::icons::{Icon, chat_no_portrait, icon};
use super::{battle_tag, bold, semibold, tip, top};
use crate::app::{AccountPage, App, FriendDialog, FriendDo, FriendSub, Menu, Message};
use crate::friends::{self, Friend, Group, Presence, Status};
use crate::model;
use crate::popup::{Width, popup};
use crate::look::{self, Shade};
use crate::theme;

pub const WIDTH: f32 = 218.0;
/// While folded away: room for the account's picture.
pub const FOLDED_WIDTH: f32 = 48.0;
const MENU_WIDTH: f32 = 232.0;
const CARD_WIDTH: f32 = 252.0;

/// Where the official client's entry leads; it opens in the browser.
const ACCOUNT_SETTINGS: &str = "https://account.blizzard.com/overview";
/// The shop's page, where the official client sends this; the account site
/// names it as its own link to buy a change.
const CHANGE_BATTLE_TAG: &str = "https://shop.battle.net/product/battle-tag-name-change";
/// The shop's wish list of the owner of `battle_tag`: the page the official
/// client opens for "Wish List", "My Wishlist" and View › Wish List. It is
/// named by the BattleTag, with `-` for `#`.
pub fn wish_list(battle_tag: &str) -> String {
    let name: String = battle_tag
        .replacen('#', "-", 1)
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("https://shop.battle.net/wishlist/{name}?autoRegion=true")
}

/// The shop's own, for an account whose BattleTag is not known yet.
const WISH_LIST: &str = "https://shop.battle.net/wishlist?autoRegion=true";

/// The badge on a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Badge {
    Online,
    Away,
    Busy,
    Offline,
    /// Not connected, though the user wants to be.
    Cut,
    /// No badge: the picture alone.
    None,
}

impl Badge {
    pub(super) fn of_status(status: &Status) -> Badge {
        match status {
            Status::Online => Badge::Online,
            Status::Away(_) => Badge::Away,
            Status::Busy => Badge::Busy,
            Status::Offline(_) => Badge::Offline,
        }
    }

    fn of_presence(presence: Presence) -> Badge {
        match presence {
            Presence::Online => Badge::Online,
            Presence::Away => Badge::Away,
            Presence::Busy => Badge::Busy,
            Presence::AppearOffline => Badge::Offline,
        }
    }

    /// On a 16 by 16 grid, in its own colours.
    fn drawing(self) -> String {
        let hex = |color: Color| {
            let [r, g, b, _] = color.into_rgba8();
            format!("#{r:02x}{g:02x}{b:02x}")
        };
        let shape = match self {
            Badge::Online => format!(r#"<circle cx="8" cy="8" r="7" fill="{}"/>"#, hex(theme::ONLINE.get())),
            Badge::Away => format!(
                concat!(
                    r#"<circle cx="8" cy="8" r="7" fill="{}"/>"#,
                    r#"<path d="M8 4v4.3l2.6 1.6" fill="none" stroke="{}" stroke-width="1.8" "#,
                    r#"stroke-linecap="round"/>"#,
                ),
                hex(theme::AWAY.get()),
                hex(theme::PAGE.get()),
            ),
            Badge::Cut => format!(
                concat!(
                    r#"<path d="M8 2 15 14.2H1z" fill="{0}" stroke="{0}" stroke-width="1.6" "#,
                    r#"stroke-linejoin="round"/>"#,
                    r#"<path d="M8 6v4M8 12.2v.1" stroke="{1}" stroke-width="1.8" stroke-linecap="round"/>"#,
                ),
                hex(theme::WARNING.get()),
                hex(theme::PAGE.get()),
            ),
            Badge::Busy => format!(
                concat!(
                    r#"<circle cx="8" cy="8" r="7" fill="{}"/>"#,
                    r#"<path d="M4.5 8h7" stroke="{}" stroke-width="2" stroke-linecap="round"/>"#,
                ),
                hex(theme::BUSY.get()),
                hex(theme::PAGE.get()),
            ),
            Badge::Offline => format!(
                r#"<circle cx="8" cy="8" r="5.6" fill="none" stroke="{}" stroke-width="2.4"/>"#,
                hex(theme::OFFLINE.get()),
            ),
            Badge::None => String::new(),
        };
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">{shape}</svg>"#)
    }
}

fn badge<'a>(kind: Badge, size: f32) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(kind.drawing().into_bytes()))
        .width(size)
        .height(size)
        .into()
}

/// A picture with the badge at its lower right: openbnet's figure for
/// someone without an avatar.
pub(super) fn portrait<'a>(size: f32, kind: Badge) -> Element<'a, Message> {
    framed(None, size, kind, None)
}

/// The avatar of `account`, round, with the badge as [`portrait`] has it.
/// Without one, openbnet's figure. In chat, `on` is the colour the picture
/// lies on: the figure is blue there, as the official client has it, and
/// the ring around the badge is of that colour.
pub(super) fn avatar_picture<'a>(
    app: &App,
    account: u64,
    size: f32,
    badge: Badge,
    on: Option<Color>,
) -> Element<'a, Message> {
    framed(app.avatars.picture(account).cloned(), size, badge, on)
}

/// The avatar of `account`, faint and without a badge: someone who cannot
/// be chosen.
pub(super) fn faded_picture<'a>(app: &App, account: u64, size: f32) -> Element<'a, Message> {
    match app.avatars.picture(account) {
        Some(handle) => image(handle.clone()).width(size).height(size).opacity(0.48_f32).into(),
        None => container(center(icon(Icon::NoPortrait, size as u32, theme::TEXT_MUTED.get())))
            .width(size)
            .height(size)
            .style(move |theme| {
                let mut style = theme::avatar(theme);
                style.border = style.border.rounded(size / 2.0);
                style
            })
            .into(),
    }
}

/// The account's own avatar.
pub(super) fn own_picture<'a>(app: &App, size: f32, badge: Badge) -> Element<'a, Message> {
    let own = app.account.as_ref().and_then(|account| account.profile.account_id);
    match own {
        Some(own) => avatar_picture(app, own, size, badge, None),
        None => portrait(size, badge),
    }
}

/// A friend's avatar.
pub(super) fn friend_picture<'a>(app: &App, friend: &Friend, size: f32) -> Element<'a, Message> {
    let badge = Badge::of_status(&friend.status);
    match friend.id.parse() {
        Ok(account) => avatar_picture(app, account, size, badge, None),
        Err(_) => portrait(size, badge),
    }
}

fn framed<'a>(
    avatar: Option<image::Handle>,
    size: f32,
    kind: Badge,
    on: Option<Color>,
) -> Element<'a, Message> {
    let chat = on.is_some();
    // Avatars come round already.
    let picture: Element<'a, Message> = match avatar {
        Some(handle) => image(handle).width(size).height(size).into(),
        None if chat => chat_no_portrait(size),
        None => container(center(icon(Icon::NoPortrait, size as u32, theme::TEXT.get())))
            .width(size)
            .height(size)
            .style(move |theme| {
                let mut style = theme::avatar(theme);
                style.border = style.border.rounded(size / 2.0);
                style
            })
            .into(),
    };
    if kind == Badge::None {
        return picture;
    }
    // A big picture, as on a profile, keeps a small badge on its edge.
    let mark = (size * 0.36).min(16.0).round();
    // A thin round ring of what lies behind, as in the official client.
    let behind = on.unwrap_or(theme::PAGE.get());
    let ring = container(badge(kind, mark))
        .padding(1.5)
        .style(move |_| container::Style {
            background: Some(behind.into()),
            border: iced::border::rounded(mark),
            ..container::Style::default()
        });
    let ring = container(ring)
        .width(Fill)
        .height(Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End);
    // A little beyond the picture, as in the official client; on a big one
    // where the edge of the circle is, well inside its corner.
    let room = mark * 0.25;
    let inset = (size * 0.15 - mark / 2.0 - room).max(0.0);
    let ring = container(ring).padding(Padding::ZERO.right(inset).bottom(inset));
    container(stack![container(picture).padding(Padding::ZERO.right(room).bottom(room)), ring])
        .width(size + room)
        .height(size + room)
        .into()
}

/// The account's status as its menu and picture show it.
pub(super) fn shown_status(app: &App) -> (Badge, &'static str) {
    let Some(account) = &app.account else {
        return (Badge::Offline, t!("Offline"));
    };
    if app.flow.signing_out() {
        (Badge::Offline, t!("Signing out…"))
    } else if account.needs_sign_in
        // Nobody sees it online: not connected to where friends are.
        || !app.settings.client.online_services
        || app.friends_need_sign_in
    {
        (Badge::Offline, t!("Offline"))
    } else if app.signed_in_elsewhere {
        (Badge::Cut, t!("Offline"))
    } else if app.connecting() {
        (Badge::Cut, t!("Connecting…"))
    } else {
        let presence = app.settings.presence;
        (Badge::of_presence(presence), presence.shown())
    }
}

/// The friends list's own window, once undocked.
pub const FRIENDS_WINDOW_SIZE: iced::Size = iced::Size::new(300.0, 700.0);

/// The friends list in a window of its own: the same as the panel, under
/// the window's buttons.
pub fn friends_window(app: &App) -> Element<'_, Message> {
    let which = crate::model::Window::Friends;
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(which)),
        top::window_button(Icon::Close, Message::CloseWindow(which)),
    ]
    .padding(4)
    .height(top::STRIP_HEIGHT);
    let bar = crate::frame::bar(bar, Message::DragWindow(which), None);
    let content = container(panel_content(app))
        .padding(Padding::ZERO.top(2).left(12).right(10).bottom(12));
    // Those asked for from a group's window show over that window.
    let here = !app.chats.person_dialogs;
    let dialog = app.friend_dialog.as_ref().filter(|_| here).map(|dialog| friend_dialog(app, dialog));
    let dialog = app.report.as_ref().filter(|_| here).map(|report| report_dialog(app, report)).or(dialog);
    let window = container(stack![column![bar, content], dialog])
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(theme::CORNER), theme::page));
    crate::frame::resizable(window, Message::ResizeFriends)
}

/// What the panel holds: the account, the tools, the lists and the way to
/// the chats.
fn panel_content(app: &App) -> Element<'_, Message> {
    if !app.settings.client.online_services {
        return column![header(app), services_off(), bottom(app)].spacing(12).height(Fill).into();
    }
    if app.signed_in_elsewhere {
        let online = button(center(text(t!("Go Online")).size(12).font(bold())))
            .width(Fill)
            .height(26)
            .padding(0)
            .style(theme::social_button)
            .on_press(Message::GoOnline);
        return column![header(app), online, space::vertical(), bottom(app)]
            .spacing(12)
            .height(Fill)
            .into();
    }
    column![
        header(app),
        tools(app),
        lists(app),
        bottom(app),
    ]
    .spacing(12)
    .height(Fill)
    .into()
}

/// What the publisher says about an account in use somewhere else.
const ELSEWHERE_HELP: &str = "https://us.battle.net/support/en/article/BLZBNTBGS0000003C";

/// The account signed in somewhere else: come back, which ends that one's
/// connection, or leave it. The official client asks the same.
pub(super) fn elsewhere_dialog(app: &App) -> Element<'_, Message> {
    let choice = |label: &'static str, style: fn(&iced::Theme, button::Status) -> button::Style, message| {
        button(text(label).size(13).font(bold())).padding([6, 16]).style(style).on_press(message)
    };
    let words = t!("Your Battle.net account was logged in somewhere else. If that was not you, change your \
                    password and check your security settings.");
    let help = row![
        text(t!("More help")).size(12).color(theme::ACCENT_HOVER),
        icon(Icon::External, 11, theme::ACCENT_HOVER),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    let help = button(help)
        .padding(0)
        .style(button::text)
        .on_press(Message::OpenSignedIn(ELSEWHERE_HELP));
    let line = container(Space::new().width(Fill).height(1)).style(theme::hairline);
    let content = column![
        text(words).size(13).color(theme::TEXT),
        row![
            choice(t!("Reconnect"), theme::primary, Message::GoOnline),
            choice(t!("Stay Offline"), theme::secondary, Message::StayOffline),
        ]
        .spacing(8),
        line,
        help,
    ]
    .spacing(14);
    let scrim = container(space())
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(app.corner()), theme::scrim));
    let card = iced::widget::opaque(container(content).width(340).padding(20).style(theme::menu));
    let place = column![top::title_strip(app), center(card).padding(Padding::new(30.0).top(0))];
    stack![iced::widget::opaque(scrim), place].into()
}

/// In place of the lists while Battle.net's services are off: there is
/// nobody to list, and where to switch them on.
fn services_off<'a>() -> Element<'a, Message> {
    let open = button(text(t!("Open Settings")).size(12).font(bold()))
        .padding([6, 16])
        .style(theme::secondary)
        .on_press(Message::OpenAppSettings);
    let words = column![
        text(t!("Friends and chat are off.")).size(13).font(semibold()).color(theme::TEXT),
        text(t!("Friends, chat, groups and notifications use Battle.net's social and login \
                 services, which are off. You can turn them on in the settings."))
            .size(12)
            .color(theme::TEXT_MUTED),
        open,
    ]
    .spacing(10);
    container(words).padding([6, 8]).height(Fill).into()
}

/// The panel, or its folded strip.
pub fn panel(app: &App) -> Element<'_, Message> {
    if app.settings.social_collapsed {
        return folded(app);
    }
    let content = panel_content(app);
    container(column![
        top::title_strip(app),
        container(content).padding(Padding::ZERO.top(2).left(12).right(10).bottom(12)),
    ])
    .width(WIDTH)
    .height(Fill)
    .style(theme::rounded(Radius::default().right(app.corner()), theme::page))
    .into()
}

/// Folded to the window's edge: the account's picture, and the way back.
fn folded(app: &App) -> Element<'_, Message> {
    let (kind, _) = shown_status(app);
    let expand = button(center(icon(Icon::Expand, 14, theme::TEXT_SOFT)))
        .width(30)
        .height(30)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ToggleSocial);
    let expand = tip(expand, Some(t!("Expand Social Panel").to_owned()), tooltip::Position::Left);
    let content = column![
        Space::new().height(top::STRIP_HEIGHT + 4.0),
        own_picture(app, 30.0, kind),
        space::vertical(),
        expand,
    ]
    .align_x(Alignment::Center)
    .padding(Padding::ZERO.bottom(12));
    container(content)
        .width(FOLDED_WIDTH)
        .height(Fill)
        .style(theme::rounded(Radius::default().right(app.corner()), theme::page))
        .into()
}

/// The account's picture and name, which opens its menu, and the button
/// that puts the friends in a window of their own.
fn header(app: &App) -> Element<'_, Message> {
    let Some(account) = &app.account else {
        return space().into();
    };
    let (kind, status) = shown_status(app);
    let name = model::display_name(&account.profile);
    let name = name.split_once('#').map_or(name, |(name, _)| name);
    let open = app.menu == Some(Menu::Account);
    let label = column![
        row![
            text(name)
                .size(14)
                .font(semibold())
                .color(theme::FRIEND_ONLINE)
                .wrapping(text::Wrapping::None),
            icon(Icon::ChevronDown, 11, theme::TEXT_SOFT),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        text(status).size(12).font(semibold()).color(theme::TEXT),
    ]
    .spacing(1);
    let control = button(label)
        .width(Fill)
        .padding([3, 6])
        .style(theme::social_item)
        .on_press(Message::ToggleMenu(Menu::Account));
    let menu = open.then(|| account_menu(app));
    let control = popup(control, menu, Width::EndAligned(MENU_WIDTH), Message::CloseMenu);
    let undocked = app.friends_window.is_some();
    let (symbol, words, message) = if undocked {
        (Icon::Dock, t!("Dock Friends List"), Message::DockFriends)
    } else {
        (Icon::Undock, t!("Undock Friends List"), Message::UndockFriends)
    };
    let undock = button(center(icon(symbol, 15, theme::TEXT_SOFT)))
        .width(26)
        .height(26)
        .padding(0)
        .style(theme::window_button)
        .on_press(message);
    let undock = tip(undock, Some(words.to_owned()), tooltip::Position::Bottom);
    // Pressed, it opens "Select an Avatar", as in the official client.
    let picture = button(own_picture(app, 36.0, kind))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press_maybe(app.may_change_avatar().then_some(Message::OpenAvatarPicker));
    let words = app.may_change_avatar().then(|| t!("Change Avatar").to_owned());
    let picture = tip(picture, words, tooltip::Position::Bottom);
    row![picture, control, undock]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
}

/// Under the account's name: who and where, the status, the account's pages
/// and logging out.
fn account_menu(app: &App) -> Element<'_, Message> {
    let line = || {
        container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
            .padding([6, 0])
    };
    let Some(account) = &app.account else {
        return space().into();
    };
    let copy = button(center(icon(Icon::Copy, 14, theme::TEXT_SOFT)))
        .width(26)
        .height(26)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CopyBattleTag);
    let copy = tip(copy, Some(t!("Copy BattleTag").to_owned()), tooltip::Position::Bottom);
    let region = t!("Connected to: {region}", region = crate::tr::or_as_is(app.settings.region.name().to_owned()));
    let who = row![
        column![
            battle_tag(&account.profile, 14, theme::FRIEND_ONLINE.get()),
            text(region).size(11).color(theme::TEXT_SOFT),
        ]
        .spacing(2)
        .width(Fill),
        copy,
    ]
    .align_y(Alignment::Center)
    .padding([4, 8]);

    let statuses = Presence::ALL.map(|presence| {
        let label = row![
            badge(Badge::of_presence(presence), 11.0),
            text(presence.choice()).size(13).font(semibold()),
        ]
        .spacing(10)
        .height(Fill)
        .align_y(Alignment::Center);
        button(label)
            .width(Fill)
            .height(27)
            .padding([0, 10])
            .style(theme::app_menu_item)
            .on_press(Message::SetPresence(presence))
            .into()
    });
    let follow = |url: &str| Some(Message::Follow(Target::Url(url.to_owned())));
    let own_wish_list = account.profile.battle_tag.as_deref().map_or(WISH_LIST.to_owned(), wish_list);
    let account_page = |url| Some(Message::OpenAccountPage(url));
    let sign_out = super::can_sign_out(app, account).then_some(Message::SignOut);
    container(column![
        who,
        line(),
        column(statuses),
        line(),
        top::entry(Icon::Person, t!("My Profile"), false, Some(Message::OpenProfile(None))),
        top::entry(Icon::Gear, t!("Account Settings"), true, Some(Message::OpenSignedIn(ACCOUNT_SETTINGS))),
        top::entry(Icon::Heart, t!("Wish List"), false, follow(&own_wish_list)),
        top::entry(Icon::Gift, t!("My Gifts"), false, account_page(AccountPage::Gifts)),
        top::entry(Icon::Barcode, t!("Redeem Code"), false, account_page(AccountPage::RedeemCode)),
        top::entry(Icon::Rename, t!("Change BattleTag"), false, follow(CHANGE_BATTLE_TAG)),
        line(),
        top::entry(Icon::LogOut, t!("Log Out"), false, sign_out),
    ])
    .width(Fill)
    .padding(7)
    .style(theme::menu)
    .into()
}

/// Adding friends, their settings and the filter.
fn tools(app: &App) -> Element<'_, Message> {
    let square = |symbol, name: &str, message: Option<Message>| {
        // White and as large as the official ones, even while they do nothing.
        let control = button(center(icon(symbol, 17, theme::TEXT)))
            .width(30)
            .height(28)
            .padding(0)
            .style(theme::social_button)
            .on_press_maybe(message);
        tip(control, Some(name.to_owned()), tooltip::Position::Bottom)
    };
    let filter = text_input("", &app.friend_filter)
        .on_input(Message::FriendFilter)
        .size(12)
        .padding([6, 8])
        .style(theme::friend_filter);
    let search = container(icon(Icon::Search, 13, theme::TEXT_SOFT))
        .height(Fill)
        .padding(Padding::ZERO.right(8))
        .align_y(Alignment::Center);
    let filter = stack![
        filter,
        container(search).width(Fill).height(28).align_x(Alignment::End),
    ];
    let filter = tip(filter, Some(t!("Friend Filter").to_owned()), tooltip::Position::Bottom);
    let add = square(Icon::AddFriend, t!("Add a Friend"), Some(Message::OpenAddFriend));
    let settings = square(
        Icon::FriendSettings,
        t!("Friend Settings"),
        Some(Message::ToggleMenu(Menu::FriendSettings)),
    );
    let menu = (app.menu == Some(Menu::FriendSettings)).then(|| friend_settings_menu(app));
    let settings = popup(settings, menu, Width::StartAligned(170.0), Message::CloseMenu);
    row![add, settings, filter]
        .spacing(6)
        .height(28)
        .align_y(Alignment::Center)
        .into()
}

/// Under "Friend Settings": the requests sent, the settings, the account's
/// privacy and connected accounts on its site, and undocking the list.
fn friend_settings_menu(app: &App) -> Element<'_, Message> {
    let out = |label, page: &'static str| {
        let content = row![
            text(label).size(12).wrapping(iced::widget::text::Wrapping::None).width(Fill),
            icon(Icon::External, 10, theme::TEXT_SOFT),
        ]
        .height(Fill)
        .align_y(Alignment::Center);
        button(content)
            .width(Fill)
            .height(25)
            .padding([0, 8])
            .style(theme::app_menu_item)
            .on_press(Message::OpenSignedIn(page))
            .into()
    };
    let undock = if app.friends_window.is_some() {
        menu_entry(t!("Dock Friends List"), false, Some(Message::DockFriends))
    } else {
        menu_entry(t!("Undock Friends List"), false, Some(Message::UndockFriends))
    };
    menu_panel(vec![
        menu_entry(t!("View Sent Friend Requests"), false, Some(Message::OpenSentRequests)),
        menu_entry(t!("Friend & Chat Settings"), false, Some(Message::OpenFriendSettings)),
        out(t!("Privacy Settings"), crate::app::PRIVACY_PAGE),
        out(t!("Connected Accounts"), crate::app::CONNECTIONS_PAGE),
        undock,
    ])
}

/// The favorites and the other friends, each a list that folds.
/// Drawn for openbnet: a magnifying glass over a smiling face, in a ring
/// of dots, for a friends list with no one on it.
const NO_FRIENDS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96">
<g fill="#5b6070">
<circle cx="48" cy="8" r="2.2"/><circle cx="68" cy="13.4" r="2.2"/>
<circle cx="82.6" cy="28" r="2.2"/><circle cx="88" cy="48" r="2.2"/>
<circle cx="82.6" cy="68" r="2.2"/><circle cx="28" cy="82.6" r="2.2"/>
<circle cx="13.4" cy="68" r="2.2"/><circle cx="8" cy="48" r="2.2"/>
<circle cx="13.4" cy="28" r="2.2"/><circle cx="28" cy="13.4" r="2.2"/>
<circle cx="48" cy="88" r="2.2"/>
</g>
<g fill="none" stroke="#e8ebf2" stroke-linecap="round">
<circle cx="44" cy="42" r="17" stroke-width="5" fill="#2a2e3a"/>
<path d="M57 55l16 16" stroke-width="8"/>
<circle cx="44" cy="42" r="10" stroke-width="2.4"/>
<path d="M39.5 44.5q4.5 4.5 9 0" stroke-width="2.2"/>
</g>
<g fill="#e8ebf2"><circle cx="40.5" cy="39" r="1.6"/><circle cx="47.5" cy="39" r="1.6"/></g>
</svg>"##;

/// A friends list with no one on it: an invitation to add someone.
fn no_friends<'a>() -> Element<'a, Message> {
    let picture = iced::widget::svg(iced::widget::svg::Handle::from_memory(look::drawing(NO_FRIENDS).into_bytes()))
        .width(96)
        .height(96);
    let add = button(text(t!("Add a Friend")).size(12).font(semibold()))
        .padding([2, 4])
        .style(theme::link)
        .on_press(Message::OpenAddFriend);
    center(
        column![
            picture,
            Space::new().height(14),
            text(t!("Find new friends and start an epic journey with them!"))
                .size(12)
                .color(theme::TEXT)
                .align_x(iced::alignment::Horizontal::Center),
            add,
        ]
        .spacing(6)
        .width(200)
        .align_x(Alignment::Center),
    )
    .into()
}

fn lists(app: &App) -> Element<'_, Message> {
    if app.friends.as_ref().is_some_and(|friends| friends.is_empty()) {
        return no_friends();
    }
    let now = crate::app::unix_now();
    let mut content = column![].spacing(2);
    for group in Group::ALL {
        let folded = app.settings.folded_groups.contains(&group);
        let (shown, count) = match &app.friends {
            Some(friends) => {
                let (shown, online, total) =
                    friends::members(friends, group, &app.friend_filter, |friend| {
                        app.game_of(friend).map(|title| title.name)
                    });
                (shown, Some((online, total)))
            }
            None => (Vec::new(), None),
        };
        content = content.push(heading(group, folded, count));
        if folded {
            continue;
        }
        for friend in shown.into_iter().filter(|friend| !hidden_offline(app, friend, now)) {
            content = content.push(friend_row(app, friend, now));
        }
        if app.friends.is_none() && group == Group::Friends {
            let words = if app.connecting() {
                t!("Loading friends…")
            } else if app.friends_need_sign_in {
                t!("Sign in again to connect friends and chat.")
            } else {
                t!("Friends are not connected.")
            };
            let words = text(words).size(12).color(theme::TEXT_MUTED);
            // The login that friends and chat need comes with a sign-in.
            let again = app.friends_need_sign_in.then(|| {
                let can = app.account.as_ref().is_some_and(|account| account.can_sign_in_again());
                button(text(t!("Sign in again")).size(12).font(bold()))
                    .padding([6, 16])
                    .style(theme::secondary)
                    .on_press_maybe(can.then_some(Message::SignInAgain))
            });
            content = content.push(container(column![words, again].spacing(8)).padding([6, 8]));
        }
    }
    scrollable(content)
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .height(Fill)
        .into()
}

/// `▾ ★ Favorites - 0/0`: how many are online, of how many.
fn heading<'a>(group: Group, folded: bool, count: Option<(usize, usize)>) -> Element<'a, Message> {
    let arrow = if folded { Icon::Folded } else { Icon::Open };
    let symbol = match group {
        Group::Favorites => Icon::StarFull,
        Group::Friends => Icon::People,
    };
    let label = match count {
        Some((online, total)) => format!("{} - {online}/{total}", group.name()),
        None => group.name().to_owned(),
    };
    let content = row![
        icon(arrow, 10, theme::TEXT_SOFT),
        icon(symbol, 11, theme::TEXT_SOFT),
        text(label).size(12).font(semibold()).color(theme::TEXT_SOFT),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    button(content)
        .width(Fill)
        .padding([5, 6])
        .style(theme::social_item)
        .on_press(Message::FoldGroup(group))
        .into()
}

/// A friend, with the card about them while the pointer is over either.
/// The icon of the game a friend plays, at the end of their row.
const GAME_ICON: f32 = 24.0;
/// The line under a friend's name: how high it is, and about how wide one
/// of its letters is, for cutting what does not fit beside the icon.
const LINE_HEIGHT: f32 = 15.0;
const LETTER_WIDTH: f32 = 5.2;

/// What a friend does in a game, on one line: what does not fit ends in
/// "...", as in the official client.
fn doing_line<'a>(line: String) -> Element<'a, Message> {
    let fitted = iced::widget::responsive(move |size| {
        // The dots are narrow: about two letters.
        let fits = ((size.width / LETTER_WIDTH) as usize).saturating_sub(2).max(4);
        text(super::group_settings::ellipsized(&line, fits))
            .size(11)
            .color(theme::TEXT_SOFT)
            .wrapping(text::Wrapping::None)
            .into()
    });
    container(fitted).width(Fill).height(LINE_HEIGHT).clip(true).into()
}

fn friend_row<'a>(app: &'a App, friend: &'a Friend, now: u64) -> Element<'a, Message> {
    let online = friend.status.is_online();
    // Official: `.friend.offline .name`, `--blz-white-opacity-48`.
    let name_color = if online { theme::FRIEND_ONLINE } else { theme::TEXT_MUTED };
    // The game they play shows by its icon, at the end of the row, and what
    // they do in it under their name, as in the official client.
    let game = app.game_of(friend).filter(|_| online);
    let line = friend.line(now, app.doing(friend));
    let line: Element<'a, Message> = match game {
        Some(_) => doing_line(line),
        None => text(line).size(11).color(theme::TEXT_SOFT).into(),
    };
    let content = row![
        friend_picture(app, friend, 28.0),
        container(
            column![
                row![
                    text(shown_name(app, friend)).size(13).font(semibold()).color(name_color)
                        .wrapping(text::Wrapping::None),
                    // A friend with a note has its mark after the name.
                    has_note(friend).then(|| icon(Icon::Note, 11, theme::TEXT_SOFT)),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
                line,
            ]
            .spacing(1),
        )
        .width(Fill)
        .clip(true),
        game.map(|title| super::title_icon(app, title, GAME_ICON)),
    ]
    .spacing(9)
    .align_y(Alignment::Center);
    let hover = |over| Message::FriendHover { id: friend.id.clone(), row: true, over };
    // A click shows the card about them, a double click starts a chat, as
    // in the official client. Taken here, so the button only draws.
    let content = mouse_area(content)
        .on_press(hover(true))
        .on_double_click(Message::StartChat(friend.id.clone()));
    let control = button(content)
        .width(Fill)
        .padding([4, 6])
        .style(theme::social_item)
        .on_press(hover(true));
    let control = mouse_area(control).on_enter(hover(true)).on_exit(hover(false));
    let shows = app.friend_card.as_ref().is_some_and(|card| card.id == friend.id);
    let card = shows.then(|| friend_card(app, friend, now));
    let close = hover(false);
    let control = popup(control, card, Width::Beside(CARD_WIDTH), close);
    // A right click opens the menu about them where it was.
    let open = app.friend_menu.as_ref().filter(|menu| !menu.card && menu.id == friend.id);
    let menu = open.map(|menu| friend_menu(app, friend, menu.sub));
    let opens = Message::OpenFriendMenu { id: friend.id.clone(), card: false };
    crate::popup::context_menu(control, menu, FRIEND_MENU_WIDTH, opens, Message::CloseFriendMenu)
}

/// Behind the note on the card about a friend.
const NOTE_BACK: Shade = Shade::rgb(0x2c, 0x2f, 0x3a);

/// A Real ID friend's real name, unless Settings › Friends & Chat hides it.
pub(super) fn real_name<'a>(app: &App, friend: &'a Friend) -> Option<&'a str> {
    friend.full_name.as_deref().filter(|_| !app.settings.social.hide_real_id)
}

/// A friend's name in the list: with the real name after it, for a Real ID
/// friend, as in the official client.
pub(super) fn shown_name(app: &App, friend: &Friend) -> String {
    match real_name(app, friend) {
        Some(full) => format!("{} ({full})", friend.name()),
        None => friend.name().to_owned(),
    }
}

/// Whether Settings › Friends & Chat hides this friend from the list: those
/// offline, or offline for more than 30 days.
fn hidden_offline(app: &App, friend: &Friend, now: u64) -> bool {
    const MONTH: u64 = 30 * 86_400;
    let social = &app.settings.social;
    match friend.status {
        Status::Offline(_) if !social.hide_offline => false,
        Status::Offline(_) if social.hide_offline_all => true,
        Status::Offline(Some(seen)) => now.saturating_sub(seen) > MONTH,
        Status::Offline(None) => true,
        _ => false,
    }
}

fn has_note(friend: &Friend) -> bool {
    friend.note.as_deref().is_some_and(|note| !note.trim().is_empty())
}

/// How wide the menu about a friend is, and the menus of its entries.
const FRIEND_MENU_WIDTH: f32 = 132.0;
const SUBMENU_WIDTH: f32 = 178.0;

/// The menu about a friend, as the official client has it: from a right
/// click on them or from "…" on the card about them.
fn friend_menu<'a>(app: &App, friend: &Friend, sub: Option<FriendSub>) -> Element<'a, Message> {
    let id = &friend.id;
    let does = |act| Some(Message::FriendDo(id.clone(), act));
    // Over a plain entry, the menu of another closes.
    let plain = |label: &'static str, message: Option<Message>| -> Element<'a, Message> {
        let entry = menu_entry(label, false, message);
        mouse_area(entry).on_enter(Message::FriendSubmenu(None)).into()
    };
    let favorite = if friend.favorite {
        plain(t!("Remove from Favorites"), does(FriendDo::Favorite(false)))
    } else {
        plain(t!("Add to Favorites"), does(FriendDo::Favorite(true)))
    };
    let has_groups = app.chats.groups.iter().any(|group| !group.multichat);
    let with_menu = |label: &'static str, which: FriendSub, entries: Vec<Element<'a, Message>>| {
        let open = sub == Some(which);
        let entry = menu_entry(label, true, Some(Message::FriendSubmenu(Some(which))));
        let entry = mouse_area(entry).on_enter(Message::FriendSubmenu(Some(which)));
        let menu = open.then(|| menu_panel(entries));
        popup(entry, menu, Width::Right(SUBMENU_WIDTH), Message::FriendSubmenu(None))
    };
    let view = with_menu(t!("View"), FriendSub::View, vec![
        menu_entry(t!("Profile"), false, does(FriendDo::ViewProfile)),
        menu_entry(t!("Friends"), false, does(FriendDo::ViewFriends)),
        menu_entry(t!("Wish List"), false, does(FriendDo::WishList)),
    ]);
    let upgrade = (!friend.real_id)
        .then(|| menu_entry(t!("Upgrade to Real ID Friend"), false, does(FriendDo::UpgradeToRealId)));
    let mut manage: Vec<Element<'a, Message>> = upgrade.into_iter().collect();
    manage.extend([
        menu_entry(t!("Remove Friend"), false, does(FriendDo::Remove)),
        menu_entry(t!("Report..."), false, does(FriendDo::Report)),
        menu_entry(t!("Block..."), false, does(FriendDo::Block)),
    ]);
    let manage = with_menu(t!("Manage"), FriendSub::Manage, manage);
    menu_panel(vec![
        plain(t!("Start Chat"), does(FriendDo::StartChat)),
        // Not yet: voice comes later.
        plain(t!("Start Voice Chat"), None),
        plain(t!("Invite to Group..."), has_groups.then(|| does(FriendDo::InviteToGroup)).flatten()),
        plain(t!("Set Friend Note..."), does(FriendDo::SetNote)),
        favorite,
        container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
            .padding([5, 6])
            .into(),
        view,
        manage,
    ])
}

pub(super) fn menu_panel<'a>(entries: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    container(column(entries)).width(Fill).padding(5).style(theme::menu).into()
}

/// An entry of the menu about a friend; with `more`, it has a menu of its
/// own, which a chevron at its end shows.
pub(super) fn menu_entry<'a>(label: &'static str, more: bool, message: Option<Message>) -> Element<'a, Message> {
    let chevron = more.then(|| icon(Icon::ChevronRight, 9, theme::TEXT_SOFT));
    let content = row![
        text(label).size(12).wrapping(iced::widget::text::Wrapping::None).width(Fill),
        chevron,
    ]
    .height(Fill)
    .align_y(Alignment::Center);
    button(content)
        .width(Fill)
        .height(25)
        .padding([0, 8])
        .style(theme::app_menu_item)
        .on_press_maybe(message)
        .into()
}

/// Who a friend is, how long they have been friends, and what can be done
/// with them.
fn friend_card<'a>(app: &App, friend: &'a Friend, now: u64) -> Element<'a, Message> {
    let name = row![
        text(friend.name()).size(14).font(bold()),
        friend.number().map(|number| text(format!("#{number}")).size(11).color(theme::TEXT_MUTED)),
    ]
    .spacing(2)
    .align_y(Alignment::End);
    let since = friend.since.map(|since| {
        text(t!("Friends since {date}", date = friends::date(since))).size(11).color(theme::TEXT_SOFT)
    });
    // A Real ID friend's real name, unless the settings hide it.
    let real = real_name(app, friend).map(|full| text(full).size(12).color(theme::TEXT));
    let who = row![
        friend_picture(app, friend, 40.0),
        column![
            name,
            real,
            text(friend.card_line(now, app.doing(friend))).size(11).color(theme::TEXT_SOFT),
            since
        ]
        .spacing(2),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    // Not yet: chat, voice and groups need the services behind them.
    let square = |symbol| {
        button(center(icon(symbol, 14, theme::TEXT_MUTED)))
            .width(30)
            .height(28)
            .padding(0)
            .style(theme::social_button)
    };
    let chat = button(center(text(t!("Start Chat")).size(12).font(bold())))
        .width(Fill)
        .height(28)
        .padding(0)
        .style(theme::primary)
        .on_press(Message::StartChat(friend.id.clone()));
    // "…" opens the same menu as a right click on the friend, below it.
    let open = app.friend_menu.as_ref().filter(|menu| menu.card && menu.id == friend.id);
    let more = square(Icon::Dots).on_press(match open {
        Some(_) => Message::CloseFriendMenu,
        None => Message::OpenFriendMenu { id: friend.id.clone(), card: true },
    });
    let menu = open.map(|menu| friend_menu(app, friend, menu.sub));
    let more = popup(more, menu, Width::StartAligned(FRIEND_MENU_WIDTH), Message::CloseFriendMenu);
    let actions = row![chat, square(Icon::Headset), square(Icon::Party), more].spacing(6);
    let profile = button(text(t!("View Profile")).size(12).font(semibold()))
        .padding(0)
        .style(theme::link)
        .on_press(Message::FriendDo(friend.id.clone(), FriendDo::ViewProfile));
    let profile = container(profile).width(Fill).align_x(Alignment::Center);
    let note = friend.note.as_deref().filter(|_| has_note(friend)).map(|note| {
        container(
            row![
                icon(Icon::Note, 13, theme::TEXT_SOFT),
                text(note).size(12).color(theme::TEXT),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Fill)
        .padding([7, 10])
        .style(|_| container::Style {
            background: Some(NOTE_BACK.into()),
            border: iced::border::rounded(3),
            ..container::Style::default()
        })
    });
    let card = container(column![who, actions, note, profile].spacing(12))
        .width(Fill)
        .padding(12)
        .style(theme::menu);
    let id = &friend.id;
    mouse_area(card)
        .on_enter(Message::FriendHover { id: id.clone(), row: false, over: true })
        .on_exit(Message::FriendHover { id: id.clone(), row: false, over: false })
        .into()
}

/// Chats and groups, and the button that folds the panel away.
fn bottom(app: &App) -> Element<'_, Message> {
    // No mark for what is unread: the official client leaves that to the
    // bell and to the window itself.
    let label = text(t!("Chats and Groups")).size(13).font(bold());
    let chats = button(center(label))
        .width(Fill)
        .height(32)
        .padding(0)
        .style(theme::social_button)
        // Nothing to open without them.
        .on_press_maybe(app.settings.client.online_services.then_some(Message::OpenChats));
    let collapse = button(center(icon(Icon::Collapse, 14, theme::TEXT_SOFT)))
        .width(28)
        .height(32)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ToggleSocial);
    let collapse = tip(collapse, Some(t!("Collapse Social Panel").to_owned()), tooltip::Position::Top);
    // A window of its own has nothing to fold into.
    let collapse = app.friends_window.is_none().then_some(collapse);
    row![chats, collapse].spacing(6).align_y(Alignment::Center).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_draw() {
        for kind in [Badge::Online, Badge::Away, Badge::Busy, Badge::Offline, Badge::None] {
            let drawing = kind.drawing();
            let tree = resvg::usvg::Tree::from_data(drawing.as_bytes(), &Default::default());
            assert!(tree.is_ok(), "{kind:?}: {drawing}");
        }
    }
}

/// The note field of "Set Friend Note...".
pub const NOTE_FIELD: &str = "friend-note";
/// The most a friend note holds.
const NOTE_LENGTH: usize = 128;
/// The colour of a friend's name in a dialog about them. Official:
/// `.BlockFriendModal .playerName`, `--blz-blue-200`.
pub(super) const DIALOG_NAME: Color = Color::from_rgb8(0xad, 0xd8, 0xff);

/// Behind the reasons and what is written, in the report dialog.
const REPORT_FIELD: Color = Color::from_rgb8(0x15, 0x17, 0x20);

/// "Report …": a reason from a list, what happened, and whether to block
/// them too.
pub fn report_dialog<'a>(app: &'a App, report: &'a crate::app::ReportDialog) -> Element<'a, Message> {
    use openbnet_social::report::Reason;
    let rule = || container(Space::new().width(Fill).height(1)).style(theme::hairline);
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CloseReport);
    let (before, after) = crate::tr::around(t!("Report {name}"), "name");
    let heading = row![
        text(before).size(17).font(bold()).color(theme::TEXT),
        text(report.name.as_str()).size(17).font(bold()).color(DIALOG_NAME),
        text(after).size(17).font(bold()).color(theme::TEXT),
    ];
    let field = |status_over: bool| container::Style {
        background: Some(REPORT_FIELD.into()),
        border: iced::Border {
            color: if status_over { theme::FIELD_LINE_HOVER.get() } else { theme::FIELD_LINE.get() },
            width: 1.0,
            radius: 2.0.into(),
        },
        ..container::Style::default()
    };
    let chosen = report.reason.map_or(t!("Select a Reason"), |reason| crate::tr::text(reason.name()));
    let pick = button(
        row![
            text(chosen).size(12).color(theme::TEXT).width(Fill),
            icon(Icon::ChevronDown, 12, theme::TEXT_SOFT),
        ]
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(30)
    .padding([0, 10])
    .style(theme::social_button)
    .on_press(Message::ReportPicking(!report.picking));
    let reasons = report.picking.then(|| {
        let entry = |label: &'static str, message: Option<Message>, selected: bool| {
            let mark = container(Space::new().width(2).height(18)).style(move |_| {
                container::Style {
                    background: selected.then(|| theme::ACCENT.into()),
                    ..container::Style::default()
                }
            });
            let color = if message.is_some() { theme::TEXT } else { theme::TEXT_MUTED };
            button(row![mark, text(label).size(12).color(color)].spacing(8).align_y(Alignment::Center))
                .width(Fill)
                .height(28)
                .padding([0, 6])
                .style(theme::app_menu_item)
                .on_press_maybe(message)
                .into()
        };
        let mut entries: Vec<Element<'a, Message>> =
            vec![entry(t!("Select a Reason"), None, report.reason.is_none())];
        for reason in Reason::ALL {
            let selected = report.reason == Some(reason);
            entries.push(entry(crate::tr::text(reason.name()), Some(Message::ReportReason(reason)), selected));
        }
        container(column(entries).spacing(2))
            .width(Fill)
            .padding(4)
            .style(move |_| field(false))
            .into()
    });
    // Below the box, over what is written, as wide as the box.
    let pick = popup(pick, reasons, Width::StartAligned(360.0), Message::ReportPicking(false));
    let written = iced::widget::text_editor(&app.report_text)
        .height(100)
        .size(12)
        .padding(8)
        // A word too long for a line breaks where the box ends.
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_action(Message::ReportEdit)
        .style(|_, status| iced::widget::text_editor::Style {
            background: REPORT_FIELD.into(),
            border: iced::Border {
                color: match status {
                    iced::widget::text_editor::Status::Focused { .. } => theme::ACCENT.get(),
                    iced::widget::text_editor::Status::Hovered => theme::FIELD_LINE_HOVER.get(),
                    _ => theme::FIELD_LINE.get(),
                },
                width: 1.0,
                radius: 2.0.into(),
            },
            placeholder: theme::TEXT_MUTED.get(),
            value: theme::TEXT.get(),
            selection: theme::ACCENT.get(),
        });
    let block = iced::widget::checkbox(report.block)
        .label(t!("Block and Remove from friends list"))
        .text_size(12)
        .size(16)
        .spacing(10)
        .on_toggle(Message::ReportBlock);
    let ready = report.reason.is_some() && !report.sending;
    let send = button(center(text(t!("Send Report")).size(12).font(bold())))
        .width(Fill)
        .height(30)
        .padding(0)
        .style(theme::primary)
        .on_press_maybe(ready.then_some(Message::SendReport));
    let cancel = button(center(text(t!("Cancel")).size(12).font(bold())))
        .width(Fill)
        .height(30)
        .padding(0)
        .style(theme::social_button)
        .on_press(Message::CloseReport);
    let panel = column![
        row![heading, Space::new().width(Fill), close].align_y(Alignment::Start),
        rule(),
        text(t!("REASON:")).size(11).font(bold()).color(theme::TEXT),
        pick,
        written,
        block,
        rule(),
        row![send, cancel].spacing(8),
    ]
    .spacing(10);
    let panel = container(panel).width(400).padding([16, 20]).style(|_| container::Style {
        background: Some(theme::PANEL.into()),
        border: iced::Border { color: theme::LINE.get(), width: 1.0, radius: 4.0.into() },
        shadow: iced::Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.5),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        ..container::Style::default()
    });
    let scrim = container(space()).width(Fill).height(Fill).style(theme::scrim);
    let scrim = iced::widget::opaque(mouse_area(scrim).on_press(Message::CloseReport));
    stack![scrim, center(iced::widget::opaque(panel))].into()
}

/// A dialog about a friend, over the window, as the official client's
/// "Remove Friend".
pub fn friend_dialog<'a>(app: &'a App, dialog: &'a FriendDialog) -> Element<'a, Message> {
    let heading = |words| text(words).size(15).font(bold()).color(theme::TEXT);
    let button_of = |label, style: fn(&iced::Theme, button::Status) -> button::Style, message| {
        button(center(text(label).size(12).font(bold())))
            .width(crate::fit::width(78.0, [label], 12.0, bold()))
            .height(26)
            .padding(0)
            .style(style)
            .on_press_maybe(message)
    };
    let cancel = || button_of(t!("Cancel"), theme::primary, Some(Message::CloseFriendDialog));
    let content: Element<'a, Message> = match dialog {
        FriendDialog::Remove { name, .. } => {
            let (before, after) = crate::tr::around(t!("Are you sure you want to remove {name} from your friends list?"), "name");
            let question: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
                iced::widget::span(before),
                iced::widget::span(name.as_str()).color(DIALOG_NAME),
                iced::widget::span(after),
            ]
            .size(12)
            .color(theme::TEXT_SOFT);
            let remove = button_of(t!("Remove"), theme::secondary, Some(Message::ConfirmFriendDialog));
            column![heading(t!("Remove Friend")), question, row![remove, cancel()].spacing(8)]
                .spacing(10)
                .into()
        }
        FriendDialog::Block { name, .. } => {
            let (before, after) = crate::tr::around(t!("Are you sure you want to block {name}? This will also remove them from your friends list."), "name");
            let question: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
                iced::widget::span(before),
                iced::widget::span(name.as_str()).color(DIALOG_NAME),
                iced::widget::span(after),
            ]
            .size(12)
            .color(theme::TEXT_SOFT);
            let block = button_of(t!("Block"), theme::secondary, Some(Message::ConfirmFriendDialog));
            column![heading(t!("Block Player")), question, row![block, cancel()].spacing(8)]
                .spacing(10)
                .into()
        }
        // Official: `BlockPlayerModal`, from the menu on someone in a
        // group: the same question, then "Player successfully blocked."
        // under a green check, with only the close button.
        FriendDialog::BlockMember { done: true, .. } => {
            let close = button(center(icon(Icon::Close, 9, theme::TEXT_SOFT)))
                .width(18)
                .height(18)
                .padding(0)
                .style(theme::window_button)
                .on_press(Message::CloseFriendDialog);
            // Official: `.BlockPlayerModal .success-icon`, 40px; the
            // check is cut out of a disc of `--battle-net-color-alert-green-500`.
            let check = container(center(icon(Icon::Check, 22, theme::PAGE)))
                .width(40)
                .height(40)
                .style(|_| container::Style {
                    background: Some(theme::ONLINE.into()),
                    border: iced::border::rounded(20),
                    ..container::Style::default()
                });
            let said = text(t!("Player successfully blocked.")).size(12).color(theme::TEXT);
            column![
                container(close).align_right(Fill),
                center(column![check, said].spacing(8).align_x(Alignment::Center)).height(Shrink),
                Space::new().height(14),
            ]
            .into()
        }
        FriendDialog::BlockMember { name, busy, error, .. } => {
            let (before, after) = crate::tr::around(t!("Are you sure you want to block {name}? This will also remove them from your friends list."), "name");
            let question: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
                iced::widget::span(before),
                iced::widget::span(name.as_str()).color(DIALOG_NAME),
                iced::widget::span(after),
            ]
            .size(12)
            .color(theme::TEXT_SOFT);
            // Both stay, greyed, while the server is asked.
            let block = button_of(t!("Block"), theme::secondary, (!*busy).then_some(Message::ConfirmFriendDialog));
            let cancel = button_of(t!("Cancel"), theme::primary, (!*busy).then_some(Message::CloseFriendDialog));
            column![
                heading(t!("Block Player")),
                question,
                error.as_deref().map(super::group::refusal),
                row![block, cancel].spacing(8)
            ]
            .spacing(10)
            .into()
        }
        FriendDialog::Note { name, note, .. } => {
            let field = text_input(t!("Add a note"), note)
                .id(NOTE_FIELD)
                .size(12)
                .padding([6, 8])
                .style(theme::field)
                .on_input(|written| {
                    Message::FriendNoteEdited(written.chars().take(NOTE_LENGTH).collect())
                })
                .on_submit(Message::ConfirmFriendDialog);
            let (before, after) = crate::tr::around(t!("A note about {name} that only you can see."), "name");
            let about: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
                iced::widget::span(before),
                iced::widget::span(name.as_str()).color(DIALOG_NAME),
                iced::widget::span(after),
            ]
            .size(12)
            .color(theme::TEXT_SOFT);
            let save = button_of(t!("Save"), theme::primary, Some(Message::ConfirmFriendDialog));
            let cancel = button_of(t!("Cancel"), theme::secondary, Some(Message::CloseFriendDialog));
            column![heading(t!("Set Friend Note")), about, field, row![save, cancel].spacing(8)]
                .spacing(10)
                .into()
        }
        FriendDialog::SuggestNote { name, note, busy, error, .. } => {
            let field = text_input(t!("Type a message…"), note)
                .id(NOTE_FIELD)
                .size(12)
                .padding([6, 8])
                .style(theme::field)
                .on_input(Message::FriendNoteEdited)
                .on_submit_maybe((!*busy).then_some(Message::ConfirmFriendDialog));
            let count = text(format!("{} / {}", note.chars().count(), crate::chat::NOTE_LIMIT))
                .size(11)
                .color(theme::TEXT_SOFT);
            let (before, after) = crate::tr::around(t!("Anything the group leader should know about {name}?"), "name");
            let about: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
                iced::widget::span(before),
                iced::widget::span(name.as_str()).color(DIALOG_NAME),
                iced::widget::span(after),
            ]
            .size(12)
            .color(theme::TEXT_SOFT);
            let refused = error.as_deref().map(|why| text(why).size(12).color(theme::ERROR));
            let suggest =
                button_of(t!("Suggest"), theme::primary, (!*busy).then_some(Message::ConfirmFriendDialog));
            let cancel = button_of(t!("Cancel"), theme::secondary, Some(Message::CloseFriendDialog));
            column![
                heading(t!("Add a Note")),
                about,
                refused,
                field,
                container(count).align_right(Fill),
                row![suggest, cancel].spacing(8)
            ]
            .spacing(10)
            .into()
        }
        FriendDialog::Invite { name, .. } => {
            let groups = app.chats.groups.iter().filter(|group| !group.multichat).map(|group| {
                // Official: a group the account may only suggest to says
                // so, and "Add a Note" follows.
                let (label, press) = if group.suggests() {
                    (t!("{name} (Requires approval)", name = group.name), Message::SuggestFriendTo(group.id))
                } else {
                    (group.name.clone(), Message::InviteFriendTo(group.id))
                };
                button(text(label).size(12))
                    .width(Fill)
                    .height(27)
                    .padding([5, 8])
                    .style(theme::app_menu_item)
                    .on_press(press)
                    .into()
            });
            let (before, after) = crate::tr::around(t!("Choose a group to invite {name} to."), "name");
            let about: iced::widget::text::Rich<'_, (), Message> = iced::widget::rich_text![
                iced::widget::span(before),
                iced::widget::span(name.as_str()).color(DIALOG_NAME),
                iced::widget::span(after),
            ]
            .size(12)
            .color(theme::TEXT_SOFT);
            let list = scrollable(column(groups)).style(theme::scroll_bar).height(iced::Shrink);
            let list = container(list).max_height(220);
            let close = button_of(t!("Cancel"), theme::secondary, Some(Message::CloseFriendDialog));
            column![heading(t!("Invite to Group")), about, list, close].spacing(10).into()
        }
    };
    let scrim = container(space())
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(app.corner()), theme::scrim));
    let scrim = iced::widget::opaque(mouse_area(scrim).on_press(Message::CloseFriendDialog));
    let card = container(content).width(340).padding([14, 16]).style(theme::menu);
    stack![scrim, center(iced::widget::opaque(card))].into()
}

#[cfg(test)]
mod wish_list_tests {
    #[test]
    fn a_wish_list_is_named_by_the_battle_tag() {
        assert_eq!(
            super::wish_list("Someone#1234"),
            "https://shop.battle.net/wishlist/Someone-1234?autoRegion=true"
        );
        assert_eq!(
            super::wish_list("Дом#5"),
            "https://shop.battle.net/wishlist/%D0%94%D0%BE%D0%BC-5?autoRegion=true"
        );
    }
}
