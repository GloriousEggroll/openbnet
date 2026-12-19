// SPDX-License-Identifier: GPL-3.0-or-later
//! The "Chats and Groups" window, as in the official client: at the left the
//! groups and conversations, folded to pictures or open with names; then a
//! group's channels; then the messages of what is open, with the box to
//! write in at the bottom; and a group's members at the right.

use crate::look::{self, Shade};
use iced::widget::{
    Space, button, center, column, container, row, scrollable, stack, text,
    text_input,
};
use iced::{Alignment, Color, Element, Fill, Padding, border};

use super::icons::{Icon, icon};
use super::social::Badge;
use super::{bold, semibold, top};
use crate::app::{App, Message};
use crate::chat::{Group, Line, Room};
use crate::friends::Status;
use crate::model::Window;
use crate::{frame, theme};

/// Colours of the official window. Those marked "official" are the values
/// in the official client's own style sheets (`--blz-grey-700` and so on);
/// the rest were measured from screenshots, which a desktop that adjusts
/// colours can shift.
/// Official: `.group-list-pane`, `.group-info-pane` and `.chat`.
pub(super) const RAIL: Shade = Shade::rgb(0x11, 0x12, 0x18);
const CHANNELS: Shade = Shade::rgb(0x15, 0x17, 0x1e);
pub(super) const BODY: Shade = Shade::rgb(0x1a, 0x1c, 0x23);
pub(super) const SELECTED: Shade = Shade::rgb(0x27, 0x28, 0x31);
const SELECTED_MARK: Shade = Shade::rgb(0x87, 0xab, 0xed);
/// Under the header.
pub(super) const RULE: Shade = Shade::rgb(0x47, 0x49, 0x53);
/// Beside the date.
pub(super) const DAY_RULE: Shade = Shade::rgb(0x33, 0x36, 0x40);
/// Above the box to write in.
const FOOT_RULE: Shade = Shade::rgb(0x3e, 0x41, 0x4a);
/// Official: others' messages are light grey, one's own light blue
/// (`.self-message`), both with dark writing.
const BUBBLE: Shade = Shade::rgb(0xeb, 0xec, 0xef);
const BUBBLE_TEXT: Shade = Shade::rgb(0x1a, 0x1c, 0x23);
const OWN_BUBBLE: Shade = Shade::rgb(0x7a, 0xbf, 0xff);
const OWN_BUBBLE_TEXT: Shade = Shade::rgb(0x1a, 0x1c, 0x23);
const SENDING: Shade = Shade::rgb(0x8e, 0x91, 0x9a);
pub(super) const NAME: Shade = Shade::rgb(0xe9, 0xe9, 0xe9);
pub(super) const TIME: Shade = Shade::rgb(0xb3, 0xb3, 0xb9);
const FIELD: Shade = Shade::rgb(0x33, 0x36, 0x41);
const FIELD_HOVER: Shade = Shade::rgb(0x4a, 0x4c, 0x55);
/// Around the box once it is clicked into.
const FIELD_EDGE: Shade = Shade::rgb(0xe6, 0xe7, 0xef);
const PLACEHOLDER: Shade = Shade::rgb(0xd9, 0xda, 0xdc);
pub(super) const HEADING: Shade = Shade::rgb(0xfa, 0xfa, 0xfa);

/// Colours of a conversation in a window of its own.
mod popout {
    use crate::look::Shade;
    pub const HEADER: Shade = Shade::rgb(0x35, 0x44, 0x5e);
    pub const BODY: Shade = Shade::rgb(0x23, 0x2b, 0x3b);
    pub const RULE: Shade = Shade::rgb(0x46, 0x54, 0x6e);
    pub const FIELD: Shade = Shade::rgb(0x15, 0x1f, 0x2d);
    pub const FIELD_HOVER: Shade = Shade::rgb(0x1d, 0x28, 0x38);
    pub const FIELD_EDGE: Shade = Shade::rgb(0xd0, 0xd4, 0xdc);
    pub const NAME: Shade = Shade::rgb(0xbd, 0xd3, 0xed);
    pub const STATUS: Shade = Shade::rgb(0xaf, 0xb8, 0xc6);
    pub const TIME: Shade = Shade::rgb(0x8a, 0x91, 0x9d);
    pub const TEXT: Shade = Shade::rgb(0xf3, 0xf3, 0xf3);
}

pub const SIZE: iced::Size = iced::Size::new(760.0, 480.0);
pub const POPOUT_SIZE: iced::Size = iced::Size::new(320.0, 440.0);
const RAIL_FOLDED: f32 = 64.0;
const RAIL_OPEN: f32 = 180.0;
/// The width kept at the right of a chat in the list for its cross.
pub(super) const CLOSE_ROOM: f32 = 16.0;
const CHANNELS_WIDTH: f32 = 170.0;
const MEMBERS_WIDTH: f32 = 46.0;
/// With names.
const MEMBERS_OPEN: f32 = 200.0;
/// How much of a member's name fits in the open column.
const MEMBER_NAME_CHARS: usize = 17;
/// The crown of the owner and the leaders, drawn here: a gold band with
/// three points.
const CROWN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M1 3l2.6 2.4L6 1.5l2.4 3.9L11 3l-1 6.5H2z" fill="#f2b632"/></svg>"##;
/// The moderators' crown: the same, outlined in white.
const CROWN_OUTLINED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="M1.6 3.9l2.1 1.9L6 2.4l2.3 3.4 2.1-1.9-.9 5.3H2.5z" fill="none" stroke="#ffffff" stroke-width="1" stroke-linejoin="round"/></svg>"##;

/// The crown after a member's name: gold for the owner and leaders,
/// outlined for moderators, none for members.
pub(super) fn crown<'a>(role: u32, size: f32) -> Option<Element<'a, Message>> {
    let drawing = match role {
        1 | 2 => CROWN,
        3 => CROWN_OUTLINED,
        _ => return None,
    };
    let handle = iced::widget::svg::Handle::from_memory(drawing.as_bytes());
    Some(iced::widget::svg(handle).width(size).height(size).into())
}

pub fn window(app: &App) -> Element<'_, Message> {
    let chats = &app.chats;
    let body: Element<'_, Message> = match chats.open {
        Some(Room::Whisper(peer)) => conversation(app, peer),
        Some(Room::Channel { group, channel }) => match chats.group(group) {
            Some(found) if found.multichat => super::multichat::view(app, found, channel),
            Some(found) => group_view(app, found, channel),
            // A group left or removed since: the welcome page, as when
            // nothing is chosen.
            None => super::group::empty_page(),
        },
        None => super::group::empty_page(),
    };
    // openbnet's own layout has the lists at the right, as the friends are.
    let content = if look::is_own() { row![body, rail(app)] } else { row![rail(app), body] };
    let dialog = chats.dialog.as_ref().map(|open| super::group::dialog(app, open));
    let size = if chats.maximized { Icon::Restore } else { Icon::Maximize };
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(Window::Chats)),
        top::window_button(size, Message::ToggleMaximize(Window::Chats)),
        top::window_button(Icon::Close, Message::CloseWindow(Window::Chats)),
    ]
    .padding(5)
    .height(top::STRIP_HEIGHT);
    let toggle = Message::ToggleMaximize(Window::Chats);
    let bar = frame::bar(bar, Message::DragWindow(Window::Chats), Some(toggle));
    let corner = if chats.maximized { 0.0 } else { theme::CORNER };
    let mut layers = stack![content, bar];
    if let Some(dialog) = dialog {
        layers = layers.push(dialog);
    }
    // What the menu on a person in a group asked for: a report, blocking
    // them, inviting them to a group.
    if chats.person_dialogs {
        let person = app.report.as_ref().map(|report| super::social::report_dialog(app, report));
        let person = person.or_else(|| Some(super::social::friend_dialog(app, app.friend_dialog.as_ref()?)));
        if let Some(person) = person {
            layers = layers.push(person);
        }
    }
    if let Some(question) = super::voice_chat::question(app, crate::app::calling::Place::Chats) {
        layers = layers.push(question);
    }
    if let Some(found) = &chats.lightbox {
        layers = layers.push(super::gif::lightbox(app, found));
    }
    let window = container(layers)
        .width(Fill)
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(BODY.into()),
            border: border::rounded(corner),
            ..container::Style::default()
        });
    if chats.maximized { window.into() } else { frame::resizable(window, Message::ResizeChats) }
}

pub(super) fn fill(color: impl Into<Color>) -> impl Fn(&iced::Theme) -> container::Style {
    let color = color.into();
    move |_| container::Style { background: Some(color.into()), ..container::Style::default() }
}

pub(super) fn rule<'a>() -> Element<'a, Message> {
    line(RULE.get())
}

fn line<'a>(color: Color) -> Element<'a, Message> {
    container(Space::new().width(Fill).height(1)).style(fill(color)).into()
}

/// The unread dot of the official `dot-orange.svg`.
const UNREAD_DOT: Shade = Shade::rgb(0xff, 0xb4, 0x40);

/// A row of the rail, highlighted when it is open.
pub(super) fn entry<'a>(
    picture: Element<'a, Message>,
    name: Option<(String, Option<String>)>,
    unread: bool,
    selected: bool,
    open: Message,
) -> Element<'a, Message> {
    // Unread: the name white and bold (`.entity-list a.unread-message
    // .chat-item-name`), and a small orange dot at the left, beside the
    // picture (`.gicon-presence.unread`, 4 by 4, `dot-orange.svg` #FFB440).
    let name_color = if unread { Color::WHITE } else { NAME.get() };
    // Cut off rather than wrapped, as in the official client.
    let line = |words: String, size: f32, font: iced::Font| {
        text(words)
            .size(size)
            .font(font)
            .color(name_color)
            .wrapping(iced::widget::text::Wrapping::None)
            .width(Fill)
    };
    let reserve = name.is_some();
    let words = name.map(|(name, status)| {
        let mut words = column![line(name, 12.0, if unread { bold() } else { semibold() })];
        if let Some(status) = status {
            words = words.push(line(status, 10.5, iced::Font::DEFAULT));
        }
        container(words.width(Fill)).width(Fill).clip(true)
    });
    // Room at the right for the cross that shows under the pointer, so that
    // it never covers the name.
    let room = reserve.then(|| Space::new().width(CLOSE_ROOM));
    let content = row![picture, words, room].spacing(9).align_y(Alignment::Center);
    let item = button(content)
        .width(Fill)
        .height(Fill)
        .padding([4, 8])
        .style(move |theme, status| {
            let mut style = theme::social_item(theme, status);
            if selected {
                style.background = Some(SELECTED.into());
            }
            style.border = style.border.rounded(4);
            style
        })
        .on_press(open);
    // The chosen one: a bar down its left edge, in its rounded corners.
    let marker = container(Space::new().width(3).height(Fill)).style(move |_| {
        container::Style {
            background: selected.then(|| SELECTED_MARK.into()),
            border: border::rounded(border::left(4)),
            ..container::Style::default()
        }
    });
    let dot = unread.then(|| {
        let orange = container(Space::new().width(4).height(4)).style(|_| container::Style {
            background: Some(UNREAD_DOT.into()),
            border: border::rounded(2),
            ..container::Style::default()
        });
        container(orange).padding(Padding::new(0.0).left(2.0)).height(Fill).align_y(Alignment::Center)
    });
    let inside = container(stack![item, marker, dot]).height(44).clip(true).style(|_| {
        container::Style { border: border::rounded(4), ..container::Style::default() }
    });
    container(inside).padding(Padding::new(1.0).left(5.0).right(6.0)).into()
}

pub(super) fn group_picture<'a>(size: f32) -> Element<'a, Message> {
    iced::widget::svg(iced::widget::svg::Handle::from_memory(look::drawing(GROUP_PICTURE).into_bytes()))
        .width(size)
        .height(size)
        .into()
}

/// A group's picture: three people, the middle one in front, light blue
/// on a dark blue square. Drawn for openbnet.
const GROUP_PICTURE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#a6d3ee"/><stop offset="1" stop-color="#6a9fe9"/></linearGradient></defs>
<rect width="32" height="32" rx="4" fill="#0255a9"/>
<g fill="url(#g)" stroke="#0255a9" stroke-width="1" transform="translate(16 17.5) scale(1.18) translate(-16 -16.5)">
<circle cx="9" cy="12" r="2.6"/><circle cx="23" cy="12" r="2.6"/>
<path d="M4.5 20.5c0-2.6 2-4.2 4.5-4.2s4.5 1.6 4.5 4.2v1.5h-9z"/>
<path d="M18.5 20.5c0-2.6 2-4.2 4.5-4.2s4.5 1.6 4.5 4.2v1.5h-9z"/>
<circle cx="16" cy="11.4" r="3.2"/>
<path d="M9.8 21.2c0-3.3 2.7-5.4 6.2-5.4s6.2 2.1 6.2 5.4v1.8H9.8z"/>
</g></svg>"##;

pub(super) fn friend(app: &App, peer: u64) -> Option<&crate::friends::Friend> {
    let id = peer.to_string();
    app.friends.iter().flatten().find(|friend| friend.id == id)
}

pub(super) fn friend_status(app: &App, peer: u64) -> Status {
    friend(app, peer).map_or(Status::Offline(None), |friend| friend.status.clone())
}

/// An account's picture, large and faint, behind a header.
fn faint_picture<'a>(app: &'a App, account: u64, size: f32) -> Element<'a, Message> {
    match app.avatars.picture(account) {
        Some(handle) => iced::widget::image(handle.clone())
            .width(size)
            .height(size)
            .opacity(0.12_f32)
            .into(),
        None => super::icons::faint_chat_no_portrait(size, 0.12),
    }
}

/// What the friend is doing, as under their name in the friends list.
fn friend_line(app: &App, peer: u64) -> Option<String> {
    friend(app, peer).map(|friend| friend.line(crate::app::unix_now(), app.doing(friend)))
}

/// The picture of an account, with its status when given, lying on `on`:
/// the thin ring around the status is of that colour.
pub(super) fn picture<'a>(
    app: &'a App,
    account: u64,
    size: f32,
    badge: Option<Badge>,
    on: Color,
) -> Element<'a, Message> {
    let badge = badge.unwrap_or(Badge::None);
    super::social::avatar_picture(app, account, size, badge, Some(on))
}

/// The groups and conversations.
fn rail(app: &App) -> Element<'_, Message> {
    let chats = &app.chats;
    let open = chats.expanded;
    let heading = |words: &'static str, add: Icon, press: Message| -> Element<'_, Message> {
        let plus = |content: Element<'static, Message>| {
            button(content).padding(2).style(theme::window_button).on_press(press.clone())
        };
        if open {
            row![
                text(words).size(11).font(bold()).color(HEADING).width(Fill),
                plus(icon(Icon::Plus, 12, HEADING)),
            ]
            .align_y(Alignment::Center)
            .padding([12, 12])
            .into()
        } else {
            let both = row![icon(add, 15, theme::TEXT), icon(Icon::Plus, 9, theme::TEXT)].spacing(3);
            container(plus(both.into())).center_x(Fill).padding([10, 0]).into()
        }
    };
    let mut list = column![heading(t!("GROUPS"), Icon::Party, Message::NewGroup)];
    // As in the official client: invitations first, above the groups.
    for invite in &chats.invitations {
        list = list.push(container(super::group_invite::rail_entry(invite, open)).height(46));
    }
    for group in chats.groups.iter().filter(|group| !group.multichat) {
        let first = group.channels.first().map_or(0, |channel| channel.id);
        let selected = matches!(chats.open, Some(Room::Channel { group: id, .. }) if id == group.id);
        let room = Room::Channel { group: group.id, channel: first };
        let name = open.then(|| (group.name.clone(), None));
        // No dot and no bold name for a group: seen in the official client,
        // whose rail item has them only when the native side says
        // `has_unread_message`, which it does not for a channel's message.
        // Its channels show it instead, and the bell.
        let spoken = app.calling.current.is_some_and(
            |now| matches!(now.room, Room::Channel { group: id, .. } if id == group.id),
        );
        let picture =
            if spoken { super::voice_chat::rail_picture(32.0, false) } else { group_picture(32.0) };
        list = list.push(entry(picture, name, false, selected, Message::OpenRoom(room)));
    }
    list = list.push(heading(t!("CHATS"), Icon::Chat, Message::NewChat));
    // Chats of several friends, then conversations with one. Official:
    // one list by the latest message; openbnet keeps the two apart.
    for group in chats.groups.iter().filter(|group| group.multichat) {
        list = list.push(container(super::multichat::rail_entry(app, group, open)).height(46));
    }
    // Official: `whisper-list` leaves out chats with someone blocked.
    for conversation in chats.conversations.iter().filter(|c| !is_blocked(app, c.peer)) {
        let room = Room::Whisper(conversation.peer);
        let status = friend_status(app, conversation.peer);
        let name = conversation.battle_tag.split('#').next().unwrap_or_default().to_owned();
        let selected = chats.open == Some(room);
        let behind = if selected { SELECTED } else { RAIL };
        let badge = Some(Badge::of_status(&status));
        let picture = if app.calling.is_in(room) {
            super::voice_chat::rail_picture(30.0, true)
        } else {
            picture(app, conversation.peer, 30.0, badge, behind.get())
        };
        let name = open.then(|| (name, friend_line(app, conversation.peer)));
        let shown_name = conversation.battle_tag.split('#').next().unwrap_or_default();
        let item = entry(picture, name, conversation.unread, selected, Message::OpenRoom(room));
        // Its name under the pointer, and a cross to close it, as in the
        // official client.
        let item = super::tip::tip(
            item,
            container(text(shown_name.to_owned()).size(12)).padding([3, 6]).style(theme::menu),
        );
        // Only the cross brightens under the pointer, with nothing around it.
        let cross = super::icons::lit_icon(Icon::Close, 10, theme::TEXT_MUTED, theme::TEXT);
        let close = button(center(cross))
            .width(CLOSE_ROOM)
            .height(22)
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(Message::CloseChat(conversation.peer));
        let close = container(close)
            .height(Fill)
            .align_right(Fill)
            .align_y(Alignment::Center)
            .padding(Padding::ZERO.right(14.0));
        let item: Element<'_, Message> =
            if open { iced::widget::hover(item, close) } else { item.into() };
        list = list.push(container(item).height(46));
    }
    // As in the official client: an arrow out of the edge opens the list.
    let fold = if open != look::is_own() { Icon::Expand } else { Icon::Collapse };
    let fold = button(center(icon(fold, 14, theme::TEXT_SOFT)))
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ToggleChatRail);
    let explanation = if open { t!("Collapse Chats and Groups") } else { t!("Expand Chats and Groups") };
    let fold = iced::widget::tooltip(
        fold,
        container(text(explanation).size(12)).padding([6, 10]).style(theme::menu),
        look::pick(iced::widget::tooltip::Position::Left, iced::widget::tooltip::Position::Right),
    )
    .gap(4);
    let list = scrollable(list).style(theme::scroll_bar).height(Fill);
    let column = column![list, container(fold).padding(12)]
        .padding(Padding::ZERO.top(look::pick(top::STRIP_HEIGHT, top::STRIP_HEIGHT / 2.0)));
    container(column)
        .width(if open { RAIL_OPEN } else { RAIL_FOLDED })
        .height(Fill)
        .style(fill(RAIL))
        .into()
}

/// A conversation with a friend.
fn conversation(app: &App, peer: u64) -> Element<'_, Message> {
    let chats = &app.chats;
    let Some(found) = chats.conversation(peer) else { return super::group::empty_page() };
    let status = friend_status(app, peer);
    let name = found.battle_tag.split('#').next().unwrap_or_default().to_owned();
    let mut words = column![
        row![text(name).size(15).font(semibold()), icon(Icon::ChevronDown, 10, theme::TEXT)]
            .spacing(6)
            .align_y(Alignment::Center)
    ];
    if let Some(line) = friend_line(app, peer) {
        words = words.push(text(line).size(11).color(TIME));
    }
    let tool = |symbol: Icon, tip: &'static str, press: Option<Message>| -> Element<'_, Message> {
        let control = button(center(icon(symbol, 17, theme::TEXT)))
            .width(28)
            .height(30)
            .padding(0)
            .style(theme::window_button)
            .on_press_maybe(press);
        iced::widget::tooltip(
            control,
            container(text(tip).size(11)).padding([3, 6]).style(theme::menu),
            iced::widget::tooltip::Position::Bottom,
        )
        .into()
    };
    let header = row![
        picture(app, peer, 40.0, Some(Badge::of_status(&status)), BODY.get()),
        words.width(Fill),
        // Close together, as in the official client.
        row![
            // Official: `inviteToMultichat`, for a friend only
            // (`multichatUpgradeEnabled`).
            tool(
                Icon::AddPeople,
                t!("Add People"),
                friend(app, peer).is_some().then_some(Message::AddPeopleWith(peer)),
            ),
            tool(Icon::PopOut, t!("Open chat in a new window"), Some(Message::PopOutChat(peer))),
            // With a friend only.
            super::voice_chat::headset(app, Room::Whisper(peer), 28.0, friend(app, peer).is_some()),
        ],
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let header = container(header).padding(Padding::new(16.0).top(26.0).bottom(10.0));
    let room = Room::Whisper(peer);
    let look = Look::Window;
    let said = column![messages(app, room, look), composer(app, room, look)].width(Fill);
    let beside = super::voice_chat::beside(app, peer, MEMBERS_OPEN);
    let edge = beside
        .is_some()
        .then(|| container(Space::new().width(1).height(Fill)).style(fill(DAY_RULE)));
    column![header, rule(), with_members(said.into(), edge, beside)].width(Fill).into()
}

/// A group: its channels, the open channel, and its members.
const CHANNEL_MENU_WIDTH: f32 = 190.0;

/// What a right click on a channel offers; leaders may also change or
/// delete it.
fn channel_menu<'a>(group: &Group, (club, channel): (u64, u64)) -> Element<'a, Message> {
    use super::social::{menu_entry, menu_panel};
    let line = || -> Element<'a, Message> {
        container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
            .padding([5, 6])
            .into()
    };
    let mut entries = vec![
        // Not yet: voice comes later.
        menu_entry(t!("Join Voice Chat"), false, None),
        line(),
        menu_entry(t!("Clear All Notifications"), false, Some(Message::ClearChannel(club, channel))),
        menu_entry(t!("Hide Members in Voice Chat"), false, None),
    ];
    if group.leads() {
        entries.push(menu_entry(
            t!("Edit Channel Settings"),
            false,
            Some(Message::EditChannel(club, channel)),
        ));
        entries.push(line());
        entries.push(menu_entry(t!("Delete Channel"), false, Some(Message::AskDeleteChannel(club, channel))));
    }
    menu_panel(entries)
}

/// Official: `.suggested-members-banner-wrapper`, `#148eff1f` edged in
/// `#148eff3d`; under the pointer `#148eff3d` edged in `--blz-blue-500`.
const BANNER: Shade = Shade::rgba(0x14, 0x8e, 0xff, 0x1f as f32 / 255.0);
const BANNER_EDGE: Shade = Shade::rgba(0x14, 0x8e, 0xff, 0x3d as f32 / 255.0);
const BANNER_HOVER_EDGE: Shade = Shade::rgb(0x14, 0x8e, 0xff);
/// Official: `.suggested-members-link`, `--blz-white-opacity-72`.
const BANNER_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);

/// "<member> has recommended a group invite for your review": opens
/// Group Settings › Members › Suggested.
fn suggestions_banner<'a>(words: String, group: u64) -> Element<'a, Message> {
    button(text(words).size(12).line_height(iced::Pixels(16.0)).color(BANNER_TEXT))
        .width(Fill)
        .padding([8, 16])
        .style(|_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if hovered { BANNER_EDGE } else { BANNER }.into()),
                border: iced::Border {
                    color: if hovered { BANNER_HOVER_EDGE.get() } else { BANNER_EDGE.get() },
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..button::Style::default()
            }
        })
        .on_press(Message::ReviewSuggestions(group))
        .into()
}

/// How much of a channel's description its header shows, before "...".
const DESCRIPTION_CHARS: usize = 60;

fn group_view<'a>(app: &'a App, group: &'a Group, open: u64) -> Element<'a, Message> {
    let chats = &app.chats;
    let plus = |press: Option<Message>| {
        press.map(|press| {
            button(icon(Icon::Plus, 11, HEADING))
                .padding(2)
                .style(theme::window_button)
                .on_press(press)
        })
    };
    let name = row![
        text(&group.name).size(15).font(bold()),
        icon(Icon::ChevronDown, 10, theme::TEXT),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    // The name and its arrow open the group's menu below them.
    let open_menu = chats.group_menu == Some(group.id);
    let name = button(name)
        .padding(0)
        .style(theme::bare)
        .on_press(Message::GroupMenu((!open_menu).then_some(group.id)));
    let menu = open_menu.then(|| super::group_menu::menu(group));
    let name = crate::popup::popup(
        name,
        menu,
        crate::popup::Width::StartAligned(super::group_menu::MENU_WIDTH),
        Message::GroupMenu(None),
    );
    let mut channels = column![
        name,
        text(t!("{online} of {total} online", online = online(app, group), total = group.members.len()))
            .size(11)
            .color(theme::TEXT_SOFT),
    ]
    .spacing(2);
    let words = match &group.message {
        Some(message) => Some(message.as_str()),
        // Only those who may set one are asked to.
        None if group.moderates() => Some(t!("Click to add a Message of the Day")),
        None => None,
    };
    if let Some(words) = words {
        let words = text(words).size(11).color(theme::TEXT);
        // Leaders change it with a click; it lights up under the pointer.
        // Leaders and moderators may change it ("Edit Message of the Day").
        let message: Element<'a, Message> = if group.moderates() {
            button(words)
                .width(Fill)
                .padding([4, 6])
                .style(theme::social_item)
                .on_press(Message::EditMessageOfTheDay(group.id))
                .into()
        } else {
            container(words).padding([4, 6]).into()
        };
        channels = channels.push(container(message).padding(Padding::ZERO.top(10.0)));
    }
    // Members' suggestions waiting, for those who run the group.
    let waiting = chats.suggestions.get(&group.id).map(Vec::as_slice).unwrap_or_default();
    if let Some(words) = group.moderates().then(|| crate::chat::suggestions_banner(waiting)).flatten() {
        channels = channels.push(container(suggestions_banner(words, group.id)).padding(Padding::ZERO.top(10.0)));
    }
    channels = channels.push(
        container(
            row![
                text(t!("CHANNELS")).size(11).font(bold()).color(HEADING).width(Fill),
                plus(group.moderates().then_some(Message::NewChannel(group.id))),
            ]
            .align_y(Alignment::Center),
        )
        .padding(Padding::ZERO.top(18.0).bottom(8.0)),
    );
    for channel in &group.channels {
        let selected = channel.id == open;
        let room = Room::Channel { group: group.id, channel: channel.id };
        // Unread and not the open one (official `channel-list-item`
        // `unread()`): the name white and bold (`.channel-name-container
        // .unread-message`) and the orange dot left of the "#"
        // (`.channel-list-layout .unread`, `.gicon-presence.unread`).
        let unread = channel.unread && !selected;
        let name = text(&channel.name).size(13).width(Fill);
        let name = if unread { name.font(bold()).color(Color::WHITE) } else { name };
        let hash = text("#").size(13).color(if unread { Color::WHITE } else { theme::TEXT_SOFT.get() });
        let hash = if unread { hash.font(bold()) } else { hash };
        // Under the name those who are in voice, whether or not the account
        // is; the headset at the right lies over the row, see below.
        let speaks_here = app.calling.is_in(room);
        let space = speaks_here.then(|| Space::new().width(16));
        let label = row![hash, name, space].spacing(6).align_y(Alignment::Center);
        let company = super::voice_chat::company(app, room, CHANNELS.get());
        let lines = app.in_voice(room).len() + usize::from(app.calling.is_in(room));
        // Seven pictures fit beside each other.
        let height = 26.0 + company.is_some().then(|| lines.div_ceil(7) as f32 * 20.0).unwrap_or(0.0);
        let label = column![label, company].spacing(5);
        let item = button(label)
            .width(Fill)
            .height(Fill)
            .padding([4, 10])
            .style(move |theme, status| {
                let mut style = theme::social_item(theme, status);
                if selected {
                    style.background = Some(SELECTED.into());
                }
                style
            })
            .on_press(Message::OpenRoom(room));
        // The open one: a bar down its left edge, as in the rail.
        let marker = container(Space::new().width(3).height(Fill)).style(move |_| {
            container::Style {
                background: selected.then(|| SELECTED_MARK.into()),
                ..container::Style::default()
            }
        });
        let dot = unread.then(|| {
            let orange = container(Space::new().width(4).height(4)).style(|_| container::Style {
                background: Some(UNREAD_DOT.into()),
                border: border::rounded(2),
                ..container::Style::default()
            });
            container(orange).padding(Padding::new(0.0).left(3.0)).height(Fill).align_y(Alignment::Center)
        });
        let item = stack![item, marker, dot];
        // Official (`.channel-list-voice-button`): under the pointer only,
        // but always while the account is in the channel's voice.
        let item: Element<'a, Message> = if speaks_here {
            item.push(super::voice_chat::channel_headset(app, room)).into()
        } else if channel.voice {
            iced::widget::hover(item, super::voice_chat::channel_headset(app, room))
        } else {
            item.into()
        };
        let item = container(item).height(height);
        let which = (group.id, channel.id);
        let menu = (app.chats.channel_menu == Some(which)).then(|| channel_menu(group, which));
        let item = crate::popup::context_menu(
            item,
            menu,
            CHANNEL_MENU_WIDTH,
            Message::ChannelMenu(Some(which)),
            Message::ChannelMenu(None),
        );
        channels = channels.push(item);
    }
    let channels = container(channels)
        .width(CHANNELS_WIDTH)
        .height(Fill)
        .padding(Padding::new(12.0).top(26.0).left(10.0))
        .style(fill(CHANNELS));
    let found = group.channels.iter().find(|channel| channel.id == open);
    let name = found.map_or(String::new(), |channel| channel.name.clone());
    let tool = |symbol: Icon, tip: &'static str, press: Option<Message>| -> Element<'a, Message> {
        let control = button(center(icon(symbol, 16, theme::TEXT)))
            .width(30)
            .height(30)
            .padding(0)
            .style(theme::window_button)
            .on_press_maybe(press);
        iced::widget::tooltip(
            control,
            container(text(tip).size(11)).padding([3, 6]).style(theme::menu),
            iced::widget::tooltip::Position::Bottom,
        )
        .into()
    };
    // The bell opens what this channel notifies of, under it and ending
    // where it ends; struck through while the channel or the whole group
    // is silent, as the official `.gicon-action.bell.disabled`.
    let settings = chats.notifications.get(&group.id).cloned().unwrap_or_default();
    let which = (group.id, open);
    let bell_open = chats.bell_menu == Some(which);
    let bell_icon = if settings.silent(open) { Icon::BellOff } else { Icon::Bell };
    let bell = tool(bell_icon, t!("Notification Settings"), Some(Message::BellMenu((!bell_open).then_some(which))));
    let bell = crate::popup::popup(
        bell,
        bell_open.then(|| super::group_menu::bell_menu(group.id, open, &name, settings.of(open), None)),
        crate::popup::Width::EndAligned(super::group_menu::bell_menu_width(&name, false)),
        Message::BellMenu(None),
    );
    let tools = row![
        // Only for those who may change the channel.
        group.leads().then(|| tool(
            Icon::Gear,
            t!("Channel Settings"),
            Some(Message::EditChannel(group.id, open))
        )),
        // Official: "Add People", for everyone who may invite or suggest:
        // a plain member suggests (`InviteMembers` sends them there).
        tool(Icon::AddPeople, t!("Add People"), Some(Message::InviteMembers(group.id))),
        bell,
        super::voice_chat::headset(
            app,
            Room::Channel { group: group.id, channel: open },
            30.0,
            found.is_some_and(|channel| channel.voice),
        ),
    ]
    .spacing(2);
    // Official: `.channel-header … .channel-description`, 12px at
    // #ffffff7a on one line, cut short with an ellipsis.
    let about = found
        .map(|channel| channel.description.trim())
        .filter(|about| !about.is_empty())
        .map(|about| {
            text(super::group_settings::ellipsized(about, DESCRIPTION_CHARS))
                .size(12)
                .color(Shade::rgba(0xff, 0xff, 0xff, 0x7a as f32 / 255.0))
                .wrapping(text::Wrapping::None)
        });
    let title = column![text(name).size(15).font(semibold()), about].width(Fill);
    let header = row![title, tools].align_y(Alignment::End);
    let header = container(header).padding(Padding::new(18.0).top(30.0).bottom(12.0));
    let room = Room::Channel { group: group.id, channel: open };
    let look = Look::Window;
    let quiet = found.is_some_and(|channel| channel.loaded && channel.lines.is_empty());
    let said: Element<'a, Message> = if quiet {
        container(scrollable(super::group::welcome(group)).style(theme::scroll_bar))
            .padding(Padding::new(18.0).bottom(0.0))
            .height(Fill)
            .into()
    } else {
        messages(app, room, look)
    };
    let middle = column![said, composer(app, room, look)].width(Fill);
    let members = member_column(app, group, open);
    let edge = container(Space::new().width(1).height(Fill)).style(fill(DAY_RULE));
    // The channel's name, its buttons and the line under them go over the
    // members too.
    let right = column![
        header,
        container(rule()).padding(Padding::ZERO.left(18.0).right(18.0)),
        with_members(middle.into(), Some(edge), Some(members)),
    ]
    .width(Fill);
    if look::is_own() { row![right, channels].into() } else { row![channels, right].into() }
}

/// What is said in a room, and those in it beside that: at the right, or in
/// openbnet's own layout, which has its lists there, at the left.
pub(super) fn with_members<'a>(
    said: Element<'a, Message>,
    edge: Option<iced::widget::Container<'a, Message>>,
    members: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    if look::is_own() {
        row![members, edge, said].into()
    } else {
        row![said, edge, members].into()
    }
}

/// The members at the right of a group's channel or of a chat of several
/// friends: the account itself first, under a line of its own, then the
/// others; a right click on one opens the menu on them.
pub(super) fn member_column<'a>(app: &'a App, group: &'a Group, open: u64) -> Element<'a, Message> {
    let named = !app.chats.members_folded;
    // The account itself first, under a line of its own; then everyone
    // else, those online first, by name, as the official `compareUsers`.
    // Someone blocked counts as offline there.
    let own = app.account.as_ref().and_then(|account| account.profile.account_id);
    // In a chat of several friends, those invited and not joined yet too.
    let everyone = group.members.iter().chain(&group.invited);
    let mut others: Vec<_> = everyone.filter(|m| Some(m.account) != own).collect();
    // Those in the channel's voice before all.
    let room = Room::Channel { group: group.id, channel: open };
    others.sort_by_key(|member| {
        let there = super::voice_chat::is_there(app, room, member.account);
        (!there, !shown_online(app, member), member.name.to_lowercase())
    });
    let mine = group.members.iter().find(|m| Some(m.account) == own);
    let line = |member: &'a crate::chat::Member| -> Element<'a, Message> {
        let blocked = Some(member.account) != own && is_blocked(app, member.account);
        let badge = if shown_online(app, member) { Badge::Online } else { Badge::Offline };
        let picture =
            super::voice_chat::picture(app, room, member.account, 24.0, Some(badge), BODY.get());
        // A right click opens the menu on them.
        if !named {
            let anchor = container(picture).center_x(Fill);
            return super::member_menu::on(app, group, member, None, anchor);
        }
        let name = friend(app, member.account)
            .and_then(|found| super::social::real_name(app, found))
            .map_or_else(|| member.name.clone(), |full| format!("{} ({full})", member.name));
        let is_own = Some(member.account) == own;
        let (below, voice) = if is_own {
            (
                super::voice_chat::own_line(app, room),
                super::voice_chat::own_microphone(app, room),
            )
        } else {
            (None, super::voice_chat::speaker(app, room, member.account))
        };
        // Cut off with dots where the column ends, as in the official client.
        let room_for = MEMBER_NAME_CHARS - if voice.is_some() { 4 } else { 0 };
        let name = if name.chars().count() > room_for {
            let kept: String = name.chars().take(room_for - 3).collect();
            format!("{}...", kept.trim_end())
        } else {
            name
        };
        // A chat of several friends has no roles (`showMemberRole: false`).
        let crown = if group.multichat { None } else { crown(member.role, 11.0) };
        let name = row![text(name).size(12).color(NAME).wrapping(text::Wrapping::None), crown]
            .spacing(8)
            .align_y(Alignment::Center);
        // Official: `group.presence.blocked` in the member's `.status`
        // line, where their presence would be.
        let name = column![
            name,
            blocked.then(|| text("(Blocked)").size(11).color(theme::TEXT_SOFT)),
            below
        ]
        .width(Fill);
        let anchor = row![picture, name, voice].spacing(8).align_y(Alignment::Center);
        super::member_menu::on(app, group, member, None, container(anchor).width(Fill))
    };
    let mut members = column![].spacing(8);
    if let Some(mine) = mine {
        members = members.push(line(mine));
        members = members.push(container(rule()).padding([2, 0]));
    }
    for member in others {
        members = members.push(line(member));
    }
    // Open, the arrow points out to fold the column away; folded, back in.
    let fold = if named != look::is_own() { Icon::Collapse } else { Icon::Expand };
    let fold = button(center(icon(fold, 14, theme::TEXT_SOFT)))
        .width(28)
        .height(28)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ToggleMembers);
    let fold = container(fold).width(Fill);
    let fold = match named {
        true if look::is_own() => fold.align_left(Fill),
        true => fold.align_right(Fill),
        false => fold.center_x(Fill),
    };
    let members = column![
        scrollable(members).style(theme::scroll_bar).height(Fill),
        fold.padding(Padding::ZERO.bottom(12.0)),
    ];
    let members = container(members)
        .width(if named { MEMBERS_OPEN } else { MEMBERS_WIDTH })
        .height(Fill)
        .padding(if named { Padding::new(14.0).top(14.0).bottom(0.0) } else { Padding::ZERO.top(14.0) })
        .clip(true);
    members.into()
}

/// Whether the account blocked this player.
pub(super) fn is_blocked(app: &App, account: u64) -> bool {
    app.blocked.iter().any(|(found, _)| *found == account)
}

/// Whether a member shows as online: the official client takes someone
/// blocked for offline (`AVAILABILITY_OFFLINE` in `updateChatMember`).
fn shown_online(app: &App, member: &crate::chat::Member) -> bool {
    member.online && !is_blocked(app, member.account)
}

/// How many of the group show as online.
pub(super) fn online(app: &App, group: &Group) -> usize {
    group.members.iter().filter(|member| shown_online(app, member)).count()
}

/// The date between messages of different days, as "Thursday, December 17,
/// 2026".
fn day(time: u64) -> String {
    let days = (time / 86_400) as i64;
    // From days since 1970 to a date of the proleptic Gregorian calendar.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    const MONTHS: [&str; 12] = [
        mark!("January"), mark!("February"), mark!("March"), mark!("April"), mark!("May"), mark!("June"), mark!("July"), mark!("August"), mark!("September"),
        mark!("October"), mark!("November"), mark!("December"),
    ];
    const WEEKDAYS: [&str; 7] =
        [mark!("Thursday"), mark!("Friday"), mark!("Saturday"), mark!("Sunday"), mark!("Monday"), mark!("Tuesday"), mark!("Wednesday")];
    let weekday = WEEKDAYS[days.rem_euclid(7) as usize];
    t!(
        "{weekday}, {month} {day}, {year}",
        weekday = crate::tr::text(weekday),
        month = crate::tr::text(MONTHS[(m - 1) as usize]),
        day = d,
        year = y
    )
}

/// "12:57 AM", in the computer's time zone if it can be had.
fn clock(time: u64) -> String {
    let local = time as i64 + offset();
    let minutes = local.rem_euclid(86_400) / 60;
    let (hour, minute) = (minutes / 60, minutes % 60);
    let half = if hour < 12 { t!("AM") } else { t!("PM") };
    let whole = format!("{hour:02}");
    let hour = match hour % 12 {
        0 => 12,
        hour => hour,
    };
    // Other languages may use `{whole}`, the hour of the whole day.
    t!(
        "{hour}:{minute} {half}",
        hour = hour,
        minute = format!("{minute:02}"),
        half = half,
        whole = whole
    )
}

/// The local time zone's distance from UTC in seconds, from `date`.
fn offset() -> i64 {
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(|| {
        let output = std::process::Command::new("date").arg("+%z").output();
        let zone = output.ok().and_then(|output| String::from_utf8(output.stdout).ok());
        let zone = zone.unwrap_or_default();
        let zone = zone.trim();
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
        let hours: i64 = digits.get(0..2).and_then(|h| h.parse().ok()).unwrap_or(0);
        let minutes: i64 = digits.get(2..4).and_then(|m| m.parse().ok()).unwrap_or(0);
        sign * (hours * 3600 + minutes * 60)
    })
}

fn local_day(time: u64) -> String {
    day((time as i64 + offset()).max(0) as u64)
}

/// The chat window, or a conversation in a window of its own: the latter
/// shows messages without bubbles, on its own colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Window,
    Popout,
}

/// The messages of `room`, by day, those of one writer in a row together.
pub(super) fn messages(app: &App, room: Room, look: Look) -> Element<'_, Message> {
    let chats = &app.chats;
    let popped = look == Look::Popout;
    let mut list = column![].spacing(4).padding(Padding::new(16.0).top(0.0));
    let mut last: Option<&Line> = None;
    // In a channel, a right click on a picture or name opens the menu on
    // the one who wrote; not in a window of its own.
    let group = match room {
        Room::Channel { group, .. } if !popped => chats.group(group),
        _ => None,
    };
    let member_of = |account: u64| group.and_then(|g| Some((g, g.members.iter().find(|m| m.account == account)?)));
    for (index, line) in chats.lines(room).iter().enumerate() {
        let new_day = last.is_none_or(|last| local_day(last.time) != local_day(line.time));
        if new_day {
            let (rule_color, date_color) =
                if popped { (popout::RULE, popout::TIME) } else { (DAY_RULE, TIME) };
            let date = text(local_day(line.time)).size(11).color(date_color);
            list = list.push(
                row![line_of(rule_color.get()), date, line_of(rule_color.get())]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .padding([8, 0]),
            );
        }
        let continues = !new_day
            && last.is_some_and(|last| last.author == line.author && line.time - last.time < 300);
        // Official: a message of someone blocked keeps its place, but says
        // only `group.chat.blocked.message` under `group.chat.blocked.author`,
        // with the default picture and no embeds.
        let blocked = !line.own && is_blocked(app, line.author);
        let said = if blocked { t!("(Blocked message)") } else { line.text.as_str() };
        let words: Element<'_, Message> = if popped {
            let color = if line.sending { SENDING } else { popout::TEXT };
            with_emoji(said, color.get())
        } else {
            let (back, color) = match (line.sending, line.own) {
                (true, _) => (FOOT_RULE, SENDING),
                (false, true) => (OWN_BUBBLE, OWN_BUBBLE_TEXT),
                (false, false) => (BUBBLE, BUBBLE_TEXT),
            };
            container(with_emoji(said, color.get()))
                .padding([5, 10])
                .style(move |_| container::Style {
                    background: Some(back.into()),
                    border: border::rounded(6),
                    ..container::Style::default()
                })
                .into()
        };
        let words = match super::gif::under(app, room, line, popped).filter(|_| !blocked) {
            Some(gifs) => column![words, gifs].spacing(9).into(),
            None => words,
        };
        if continues {
            list = list.push(container(words).padding(Padding::ZERO.left(42.0)));
        } else {
            let (name_color, time_color) =
                if popped { (popout::NAME, popout::TIME) } else { (NAME, TIME) };
            let shown = if blocked { t!("(Blocked member)") } else { line.name.as_str() };
            let name: Element<'_, Message> = text(shown).size(13).font(semibold()).color(name_color).into();
            let face: Element<'_, Message> = if blocked {
                super::icons::chat_no_portrait(32.0)
            } else {
                picture(app, line.author, 32.0, None, BODY.get())
            };
            // Each its own place, so that one menu opens.
            let (name, face) = match member_of(line.author) {
                Some((group, member)) => (
                    super::member_menu::on(app, group, member, Some(2 * index + 1), name),
                    super::member_menu::on(app, group, member, Some(2 * index), face),
                ),
                None => (name, face),
            };
            let heading = row![name, text(clock(line.time)).size(11).color(time_color)]
                .spacing(8)
                .align_y(Alignment::Center);
            list = list.push(
                row![
                    face,
                    column![heading, words].spacing(4)
                ]
                .spacing(10)
                .padding(Padding::ZERO.top(6.0)),
            );
        }
        last = Some(line);
    }
    scrollable(list)
        .anchor_bottom()
        .style(theme::scroll_bar)
        .width(Fill)
        .height(Fill)
        .into()
}

/// A message's text, its emoji drawn as pictures; only an emoji or a few
/// show large, as in the official client.
fn with_emoji(message: &str, color: Color) -> Element<'_, Message> {
    use crate::emoji::{Piece, only_emoji, split};
    if only_emoji(message) {
        let mut big = row![].spacing(4);
        for piece in split(message.trim()) {
            if let Piece::Emoji(emoji) = piece {
                big = big.push(picker::drawn(emoji, 28.0));
            }
        }
        return big.into();
    }
    let pieces = split(message);
    if pieces.iter().all(|piece| matches!(piece, Piece::Text(_))) {
        return text(message).size(13).color(color).into();
    }
    // Word by word, so that the line still wraps.
    let mut words = row![].align_y(Alignment::Center);
    for piece in pieces {
        match piece {
            Piece::Emoji(emoji) => words = words.push(picker::drawn(emoji, 16.0)),
            Piece::Text(part) => {
                for word in part.split_inclusive(' ') {
                    words = words.push(text(word).size(13).color(color));
                }
            }
        }
    }
    words.wrap().into()
}

fn line_of<'a>(color: Color) -> Element<'a, Message> {
    line(color)
}

/// The emoji list, as the official client's: a search box and the skin
/// tone at the top, the emoji by group, and the groups to jump to below.
mod picker {
    use iced::widget::{
        Space, button, center, column, container, row, scrollable, stack, text, text_input,
    };
    use crate::look::Shade;
    use iced::{Alignment, Element, Fill, Padding, border};

    use super::super::icons::{Icon, icon};
    use super::super::bold;
    use crate::app::Message;
    use crate::chat::{Picker, Room};
    use crate::emoji::{self, GROUPS, TONES};
    use crate::theme;

    const BACK: Shade = Shade::rgb(0x1f, 0x22, 0x2d);
    const EDGE: Shade = Shade::rgb(0x32, 0x35, 0x3f);
    const SEARCH_EDGE: Shade = Shade::rgb(0x4a, 0x4d, 0x57);
    const TABS: Shade = Shade::rgb(0x17, 0x19, 0x21);
    const CHOSEN: Shade = Shade::rgb(0x00, 0x8c, 0xff);
    const COLUMNS: usize = 9;
    const CELL: f32 = 28.0;
    const HEADING: f32 = 30.0;
    const LIST: f32 = 200.0;
    pub const ID: &str = "emoji-list";

    /// An emoji's picture, as large as text of `size`.
    pub fn drawn<'a>(emoji: &str, size: f32) -> Element<'a, Message> {
        match emoji::picture(emoji) {
            Some(handle) => iced::widget::svg(handle).width(size).height(size).into(),
            None => text(emoji.to_owned()).size(size).into(),
        }
    }

    /// A section of the list: its heading and its emoji.
    struct Section {
        heading: &'static str,
        /// The group the tab below stands for; `None` for the recent ones.
        group: Option<usize>,
        emoji: Vec<String>,
    }

    fn sections(picker: &Picker) -> Vec<Section> {
        let tone = |found: &emoji::Emoji| emoji::toned(found, picker.tone);
        if !picker.search.trim().is_empty() {
            let found = emoji::find(&picker.search).into_iter().map(tone).collect();
            return vec![Section { heading: t!("SEARCH RESULTS"), group: None, emoji: found }];
        }
        let mut all = Vec::new();
        if !picker.recent.is_empty() {
            let recent = picker.recent.clone();
            all.push(Section { heading: t!("RECENTLY USED"), group: None, emoji: recent });
        }
        for (group, heading) in GROUPS.iter().enumerate() {
            let found = emoji::all().iter().filter(|e| e.group == group).map(tone).collect();
            let heading = crate::tr::text(heading);
            all.push(Section { heading, group: Some(group), emoji: found });
        }
        all
    }

    fn rows(section: &Section) -> usize {
        section.emoji.len().div_ceil(COLUMNS)
    }

    /// How far down the list a group starts.
    pub fn offset(picker: &Picker, group: Option<usize>) -> f32 {
        let mut at = 0.0;
        for section in sections(picker) {
            if section.group == group {
                return at;
            }
            at += HEADING + rows(&section) as f32 * CELL;
        }
        0.0
    }

    /// The group shown at the top of the list.
    fn current(picker: &Picker) -> Option<usize> {
        let mut at = 0.0;
        let mut shown = None;
        for section in sections(picker) {
            if at > picker.scrolled + 1.0 {
                break;
            }
            shown = section.group;
            at += HEADING + rows(&section) as f32 * CELL;
        }
        shown
    }

    pub fn view(picker: &Picker, room: Room) -> Element<'_, Message> {
        let search = text_input("", &picker.search)
            .on_input(Message::EmojiSearch)
            .size(12)
            .padding(Padding::new(6.0).right(24.0))
            .style(|theme, status| {
                let mut style = theme::friend_filter(theme, status);
                style.background = BACK.into();
                style.border = border::rounded(3).color(SEARCH_EDGE).width(1);
                style.value = theme::TEXT.get();
                style
            });
        let search = stack![
            search,
            container(icon(Icon::Search, 11, theme::TEXT_MUTED))
                .align_right(Fill)
                .align_y(Alignment::Center)
                .height(Fill)
                .padding([0, 7]),
        ];
        let hand = "✋";
        let shown_hand = match TONES.get(usize::from(picker.tone).wrapping_sub(1)) {
            Some(tone) => format!("{hand}{tone}"),
            None => hand.to_owned(),
        };
        let tone_button = button(center(drawn(&shown_hand, 20.0)))
            .width(30)
            .height(30)
            .padding(0)
            .style(theme::window_button)
            .on_press(Message::ToggleTones);
        let top = row![search, tone_button].spacing(8).align_y(Alignment::Center);
        let top = container(top).padding(8).height(46);

        // Only the rows near what shows are drawn; the rest is room.
        let near = (picker.scrolled - CELL * 2.0)..(picker.scrolled + LIST + CELL * 2.0);
        let mut list = column![].padding(Padding::new(0.0).left(8.0).right(8.0));
        let mut at = 0.0;
        for section in sections(picker) {
            list = list.push(
                container(text(section.heading).size(11).font(bold()).color(theme::TEXT))
                    .height(HEADING)
                    .align_y(Alignment::Center),
            );
            at += HEADING;
            let mut skipped = 0.0;
            for chunk in section.emoji.chunks(COLUMNS) {
                if !near.contains(&at) {
                    skipped += CELL;
                    at += CELL;
                    continue;
                }
                if skipped > 0.0 {
                    list = list.push(Space::new().height(skipped));
                    skipped = 0.0;
                }
                let mut line = row![];
                for found in chunk {
                    line = line.push(
                        button(center(drawn(found, 20.0)))
                            .width(CELL)
                            .height(CELL)
                            .padding(0)
                            .style(theme::window_button)
                            .on_press(Message::PickEmoji(room, found.clone())),
                    );
                }
                list = list.push(line);
                at += CELL;
            }
            if skipped > 0.0 {
                list = list.push(Space::new().height(skipped));
            }
        }
        let list = scrollable(list)
            .id(ID)
            .on_scroll(|view| Message::EmojiScrolled(view.absolute_offset().y))
            .style(theme::scroll_bar)
            .height(LIST);

        let shown = current(picker);
        let tab = |symbol: Icon, group: Option<usize>| -> Element<'_, Message> {
            let chosen = picker.search.trim().is_empty() && shown == group;
            let mark = container(Space::new().width(20).height(2))
                .style(move |_| container::Style {
                    background: chosen.then(|| CHOSEN.into()),
                    ..container::Style::default()
                });
            button(column![center(icon(symbol, 16, theme::TEXT_SOFT)).height(24), mark]
                .align_x(Alignment::Center))
                .width(Fill)
                .padding(Padding::ZERO.top(3.0))
                .style(theme::window_button)
                .on_press(Message::EmojiGroup(group))
                .into()
        };
        let mut tabs = row![];
        if !picker.recent.is_empty() {
            tabs = tabs.push(tab(Icon::Recent, None));
        }
        let symbols = [
            Icon::Face,
            Icon::Animal,
            Icon::Cup,
            Icon::Plane,
            Icon::Ball,
            Icon::Hammer,
            Icon::Heart,
            Icon::Flag,
        ];
        for (group, symbol) in symbols.into_iter().enumerate() {
            tabs = tabs.push(tab(symbol, Some(group)));
        }
        let tabs = container(tabs.padding([0, 4])).style(|_| container::Style {
            background: Some(TABS.into()),
            ..container::Style::default()
        });
        let rule = || container(Space::new().width(Fill).height(1)).style(|_| {
            container::Style { background: Some(EDGE.into()), ..container::Style::default() }
        });
        let mut body = column![top, rule(), list, rule(), tabs];
        if picker.choosing_tone {
            let mut tones = row![].spacing(2);
            for tone in 0..=5u8 {
                let shown = match TONES.get(usize::from(tone).wrapping_sub(1)) {
                    Some(modifier) => format!("{hand}{modifier}"),
                    None => hand.to_owned(),
                };
                tones = tones.push(
                    button(center(drawn(&shown, 20.0)))
                        .width(30)
                        .height(30)
                        .padding(0)
                        .style(theme::window_button)
                        .on_press(Message::PickTone(tone)),
                );
            }
            body = column![container(tones).align_right(Fill).padding([4, 8]), body];
        }
        container(body)
            .width(COLUMNS as f32 * CELL + 30.0)
            .style(|_| container::Style {
                background: Some(BACK.into()),
                border: border::rounded(4).color(EDGE).width(1),
                ..container::Style::default()
            })
            .into()
    }
}

/// Scrolls the emoji list to `offset`.
pub fn emoji_scroll_to(offset: f32) -> iced::Task<Message> {
    use iced::widget::operation::{AbsoluteOffset, scroll_to};
    scroll_to(picker::ID, AbsoluteOffset { x: 0.0, y: offset })
}

/// Where a group of the emoji list starts.
pub fn emoji_group_offset(picker: &crate::chat::Picker, group: Option<usize>) -> f32 {
    picker::offset(picker, group)
}

/// The GIF button while its list is open: `gif-activated.svg`, and
/// `gif-activated-hover.svg` under the pointer.
const GIF_OPEN: Shade = Shade::rgb(0xff, 0xb4, 0x00);
const GIF_OPEN_HOVER: Shade = Shade::rgb(0xff, 0xc3, 0x34);

/// The box to write in, with the GIF and emoji buttons inside it at the
/// right, the GIF chosen for it in it, and the list of GIFs above it while
/// that is open.
pub(super) fn composer(app: &App, room: Room, look: Look) -> Element<'_, Message> {
    let chats = &app.chats;
    let popped = look == Look::Popout;
    let attached = chats.gif_drafts.get(&room);
    let (back, lit, edge) = if popped {
        (popout::FIELD, popout::FIELD_HOVER, popout::FIELD_EDGE)
    } else {
        (FIELD, FIELD_HOVER, FIELD_EDGE)
    };
    let boxed_in = attached.is_some();
    // Official: `group.multichat.chat.message.placeholder` in a chat of
    // several friends.
    let multichat = matches!(room, Room::Channel { group, .. } if chats.group(group).is_some_and(|g| g.multichat));
    let placeholder = if multichat { t!("Type a message (not visible in-game)…") } else { t!("Type a message...") };
    let field = text_input(placeholder, chats.draft(room))
        .id(FIELD_ID)
        .on_input(move |draft| Message::ChatDraft(room, draft))
        .on_submit(Message::SendChat(room))
        .size(13)
        .padding(Padding::new(9.0).left(10.0).right(70.0))
        .style(move |theme, status| {
            let mut style = theme::friend_filter(theme, status);
            let hovered = matches!(status, text_input::Status::Hovered);
            let focused = matches!(status, text_input::Status::Focused { .. });
            style.placeholder = PLACEHOLDER.get();
            style.value = theme::TEXT.get();
            if boxed_in {
                // The box around it, with the GIF, has the colours.
                style.background = Color::TRANSPARENT.into();
                style.border = border::rounded(4).color(Color::TRANSPARENT).width(0);
                return style;
            }
            // Dark, lighter under the pointer, and edged once clicked into.
            style.background = if hovered || focused { lit } else { back }.into();
            style.border = if focused {
                border::rounded(4).color(edge).width(1.5)
            } else {
                border::rounded(4).color(Color::TRANSPARENT).width(1.5)
            };
            style
        });
    let small = |symbol: Icon, press: Option<Message>| {
        button(center(icon(symbol, 16, theme::TEXT)))
            .width(24)
            .height(24)
            .padding(0)
            .style(theme::window_button)
            .on_press_maybe(press)
    };
    let listing = chats.gif.as_ref().filter(|picker| picker.room == room);
    let has_key = app.giphy_key().is_some();
    let gif_button = button(center(if listing.is_some() {
        iced::widget::svg(iced::widget::svg::Handle::from_memory(GIF_SHAPE.as_bytes()))
            .width(16)
            .height(16)
            .style(|_, status| iced::widget::svg::Style {
                color: Some(if matches!(status, iced::widget::svg::Status::Hovered) {
                    GIF_OPEN_HOVER.get()
                } else {
                    GIF_OPEN.get()
                }),
            })
            .into()
    } else {
        icon(Icon::Gif, 16, theme::TEXT)
    }))
    .width(24)
    .height(24)
    .padding(0)
    .style(theme::window_button)
    .on_press_maybe(has_key.then_some(Message::Gif(crate::giphy::Event::Toggle(room))));
    let tip = if has_key {
        t!("Insert GIF").to_owned()
    } else {
        crate::giphy::no_key_notice()
    };
    let gif = iced::widget::tooltip(
        gif_button,
        container(text(tip).size(11)).padding([3, 6]).style(theme::menu),
        iced::widget::tooltip::Position::Top,
    );
    let buttons = row![gif, small(Icon::Smiley, Some(Message::ToggleEmoji(room)))]
        .spacing(4)
        .align_y(Alignment::Center);
    let boxed: Element<'_, Message> = match attached {
        // Taller, with the GIF above the line to write on and the buttons
        // at the top, as in the official client.
        Some(chosen) => {
            let inside = column![
                container(super::gif::attached(app, room, chosen)).padding(Padding::ZERO.left(10.0)),
                field,
            ];
            let inside = container(inside).width(Fill).style(move |_| container::Style {
                background: Some(lit.into()),
                border: border::rounded(4).color(edge).width(1.5),
                ..container::Style::default()
            });
            stack![inside, container(buttons).align_right(Fill).padding([5, 8])].into()
        }
        None => stack![
            field,
            container(buttons)
                .align_right(Fill)
                .align_y(Alignment::Center)
                .height(Fill)
                .padding([0, 8])
        ]
        .into(),
    };
    let list = listing.map(|picker| super::gif::picker(app, picker));
    let close = Message::Gif(crate::giphy::Event::Close);
    let boxed = crate::popup::popup(boxed, list, crate::popup::Width::Anchor, close);
    let mut parts = column![];
    if let Some((_, words)) = chats.chat_error.as_ref().filter(|(at, _)| *at == room) {
        parts = parts.push(container(super::gif::error(words)).padding(Padding::ZERO.bottom(6.0)));
    }
    if chats.emoji == Some(room) {
        let list = picker::view(&chats.picker, room);
        parts = parts.push(container(list).align_right(Fill).padding(Padding::ZERO.bottom(6.0)));
    }
    parts = parts.push(boxed);
    if popped {
        container(parts.padding(12))
            .style(fill(popout::HEADER.get()))
            .into()
    } else {
        column![container(line(FOOT_RULE.get())).padding([0, 16]), container(parts).padding(16)].into()
    }
}

/// The GIF button's drawing, to colour as it is.
const GIF_SHAPE: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none">"#,
    r#"<mask id="m"><rect width="16" height="16" fill="white"/>"#,
    r#"<path stroke="black" stroke-width="1.1" stroke-linecap="round" stroke-linejoin="round" "#,
    r#"d="M6 6.4H4.6v3.2H6V8.2h-.6M7.8 6.4v3.2M9.8 9.6V6.4h1.6M9.8 8h1.2"/></mask>"#,
    r#"<rect x="1" y="3.5" width="14" height="9" rx="2" fill="white" mask="url(#m)"/></svg>"#,
);

/// A conversation with one friend in a window of its own, as the official
/// client's "Open chat in a new window".
pub fn popout(app: &App, popout: crate::chat::Popout) -> Element<'_, Message> {
    let peer = popout.peer;
    let which = Window::Popout(peer);
    let name = app
        .chats
        .conversation(peer)
        .map(|c| c.battle_tag.split('#').next().unwrap_or_default().to_owned())
        .unwrap_or_default();
    let status = friend_status(app, peer);
    let mut words = column![
        row![
            text(name).size(15).font(semibold()).color(popout::NAME),
            icon(Icon::ChevronDown, 10, popout::NAME),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
    ];
    if let Some(line) = friend_line(app, peer) {
        words = words.push(text(line).size(11).color(popout::STATUS));
    }
    let header = row![picture(app, peer, 40.0, Some(Badge::of_status(&status)), popout::HEADER.get()), words]
        .spacing(10)
        .align_y(Alignment::Center);
    // Behind it, as in the official client, the picture large and faint.
    let banner = iced::widget::pin(faint_picture(app, peer, 120.0)).x(55.0).y(-40.0);
    let size = if popout.maximized { Icon::Restore } else { Icon::Maximize };
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(which)),
        top::window_button(size, Message::ToggleMaximize(which)),
        top::window_button(Icon::Close, Message::CloseWindow(which)),
    ]
    .padding(5)
    .height(top::STRIP_HEIGHT);
    let toggle = Message::ToggleMaximize(which);
    let bar = frame::bar(bar, Message::DragWindow(which), Some(toggle));
    let header = container(header).width(Fill).padding(Padding::new(12.0).top(20.0).bottom(10.0));
    let header = container(stack![banner, header])
        .width(Fill)
        .height(74)
        .clip(true)
        .style(fill(popout::HEADER.get()));
    let room = Room::Whisper(peer);
    let content = column![
        header,
        line(popout::RULE.get()),
        messages(app, room, Look::Popout),
        composer(app, room, Look::Popout),
    ];
    let corner = if popout.maximized { 0.0 } else { theme::CORNER };
    let window = container(stack![content, bar])
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(popout::BODY.into()),
            border: border::rounded(corner),
            ..container::Style::default()
        });
    if popout.maximized {
        window.into()
    } else {
        frame::resizable(window, move |edge| Message::ResizePopout(peer, edge))
    }
}

/// The box to write in, focused when a chat opens.
pub const FIELD_ID: &str = "chat-field";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_read_as_in_the_official_client() {
        // 2026-12-17 12:00 UTC.
        assert_eq!(day(1_797_508_800), "Thursday, December 17, 2026");
        assert_eq!(day(0), "Thursday, January 1, 1970");
        assert_eq!(day(951_782_400), "Tuesday, February 29, 2000");
    }
}
