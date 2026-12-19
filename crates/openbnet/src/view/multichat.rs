// SPDX-License-Identifier: GPL-3.0-or-later
//! Chats of several friends, as the official client has them under CHATS
//! in the "Chats and Groups" window: on the server a club of the kind
//! `multi-chat` with one channel and no roles. Its entry in the list at the
//! left, the chat itself (its header with the menu under its name, the
//! messages, the members at the right), and its dialogs: "Add People",
//! "Rename Chat" and "Leave Chat".

use iced::widget::{Space, button, center, column, container, row, scrollable, stack, text};
use iced::{Alignment, Color, Element, Fill, Padding, border};

use super::chat::{
    BODY, CLOSE_ROOM, Look, RAIL, SELECTED, composer, entry, fill, member_column, with_members, messages,
    online, picture, rule,
};
use super::group::{CHECK, field, foot, foot_with, frame, large_frame, refusal};
use super::icons::{Icon, icon};
use super::social::{self, Badge, menu_entry, menu_panel};
use super::{bold, semibold};
use crate::app::{App, Message};
use crate::chat::{Dialog, Group, Room};
use crate::look::Shade;
use crate::theme;

/// How wide the menu under the chat's name is.
const MENU_WIDTH: f32 = 130.0;
/// "Add People" and "Start a Chat": the official medium modal, expanded to
/// the window's height.
const PICK_SIZE: iced::Size = iced::Size::new(600.0, 640.0);
/// "Rename Chat" and "Leave Chat": the official small modal.
const SMALL_WIDTH: f32 = 365.0;
/// Official: `.invite-multichat-modal .invite-list .friend-name.disabled`,
/// `--blz-white-opacity-48`.
const DISABLED_NAME: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.48);
/// Official: `.invite-multichat-modal .invite-list .friend-name`,
/// `--blz-white-opacity-72`.
const LIST_NAME: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: `.filter-list li.active`, `#ffffff1a`.
const CHOSEN: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.10);

/// Two members' pictures, one behind the other, as the official
/// `AvatarStacked`: the first at the top left, the second in front at the
/// bottom right, ringed in what it lies on. With one member, only theirs.
pub(super) fn stacked<'a>(app: &'a App, group: &Group, box_size: f32, size: f32, on: Color) -> Element<'a, Message> {
    let own = app.own_account();
    let shown: Vec<u64> = group.chat_members(own).iter().take(2).map(|member| member.account).collect();
    match shown[..] {
        [] => super::chat::group_picture(box_size),
        [one] => container(picture(app, one, box_size, None, on)).into(),
        [back, front, ..] => {
            let back = container(picture(app, back, size, None, on));
            let ring = 2.0;
            let front = container(picture(app, front, size, None, on))
                .padding(ring)
                .style(move |_| container::Style {
                    background: Some(on.into()),
                    border: border::rounded(size),
                    ..container::Style::default()
                });
            let front = container(front).width(box_size).height(box_size).align_right(box_size).align_bottom(box_size);
            let back = container(back).width(box_size).height(box_size);
            stack![back, front].width(box_size).height(box_size).into()
        }
    }
}

/// The chat in the list under CHATS: its short name and how many it has,
/// lit when open, with a cross to leave it under the pointer, as the
/// official `whisper-list` shows a multichat.
pub(super) fn rail_entry<'a>(app: &'a App, group: &'a Group, open: bool) -> Element<'a, Message> {
    let chats = &app.chats;
    let own = app.own_account();
    let selected = matches!(chats.open, Some(Room::Channel { group: id, .. }) if id == group.id);
    let behind = if selected { SELECTED } else { RAIL };
    let first = group.channels.first().map_or(0, |channel| channel.id);
    let room = Room::Channel { group: group.id, channel: first };
    let name = open.then(|| {
        (group.chat_compact_name(own), Some(crate::chat::chat_count_words(group.chat_count())))
    });
    let picture = if app.calling.is_in(room) {
        super::voice_chat::rail_picture(32.0, true)
    } else {
        stacked(app, group, 32.0, 24.0, behind.get())
    };
    let item = entry(picture, name, group.unread(), selected, Message::OpenRoom(room));
    // Its whole name under the pointer.
    let item = super::tip::tip(
        item,
        container(text(group.chat_name(own)).size(12)).padding([3, 6]).style(theme::menu),
    );
    if !open {
        return item.into();
    }
    // Official: `dismissMultiChat`, "Leave Chat" asked first.
    let cross = super::icons::lit_icon(Icon::Close, 10, theme::TEXT_MUTED, theme::TEXT);
    let close = button(center(cross))
        .width(CLOSE_ROOM)
        .height(22)
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(Message::LeaveGroup(group.id));
    let close = container(close)
        .height(Fill)
        .align_right(Fill)
        .align_y(Alignment::Center)
        .padding(Padding::ZERO.right(14.0));
    iced::widget::hover(item, close)
}

/// What the arrow by the chat's name offers, as the official
/// `multiChatDropdown`.
fn menu<'a>(group: &Group) -> Element<'a, Message> {
    let id = group.id;
    menu_panel(vec![
        menu_entry(t!("Rename Chat"), false, Some(Message::RenameChat(id))),
        menu_entry(t!("Report Chat"), false, Some(Message::ReportGroup(id))),
        menu_entry(t!("Leave Chat"), false, Some(Message::LeaveGroup(id))),
    ])
}

/// A chat of several friends, open: its header, its messages and the box
/// to write in, and its members at the right.
pub(super) fn view<'a>(app: &'a App, group: &'a Group, open: u64) -> Element<'a, Message> {
    let chats = &app.chats;
    let own = app.own_account();
    // Its whole name and the arrow open the menu under them.
    let name = row![
        text(group.chat_name(own)).size(15).font(bold()).wrapping(text::Wrapping::None),
        icon(Icon::ChevronDown, 10, theme::TEXT),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let open_menu = chats.group_menu == Some(group.id);
    let name = button(name)
        .padding(0)
        .style(theme::bare)
        .on_press(Message::GroupMenu((!open_menu).then_some(group.id)));
    let name = crate::popup::popup(
        name,
        open_menu.then(|| menu(group)),
        crate::popup::Width::StartAligned(MENU_WIDTH),
        Message::GroupMenu(None),
    );
    // Official: `group.group.groupPanel.membersOnline`, of everyone and
    // those invited.
    let status = text(t!("{online} of {total} online", online = online(app, group), total = group.chat_count()))
        .size(11)
        .color(theme::TEXT_SOFT);
    let title = column![name, status].spacing(2).width(Fill).clip(true);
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
    let settings = chats.notifications.get(&group.id).cloned().unwrap_or_default();
    let which = (group.id, open);
    let bell_open = chats.bell_menu == Some(which);
    let bell_icon = if settings.silent(open) { Icon::BellOff } else { Icon::Bell };
    let bell = tool(bell_icon, t!("Notification Settings"), Some(Message::BellMenu((!bell_open).then_some(which))));
    let push = Some(settings.push.unwrap_or(true));
    let bell = crate::popup::popup(
        bell,
        bell_open.then(|| super::group_menu::bell_menu(group.id, open, "", settings.of(open), push)),
        crate::popup::Width::EndAligned(super::group_menu::bell_menu_width("", push.is_some())),
        Message::BellMenu(None),
    );
    let tools = row![
        tool(Icon::AddPeople, t!("Add People"), Some(Message::AddPeopleTo(group.id))),
        bell,
        super::voice_chat::headset(
            app,
            Room::Channel { group: group.id, channel: open },
            30.0,
            group.channels.iter().any(|channel| channel.id == open && channel.voice),
        ),
    ]
    .spacing(2);
    let header = row![stacked(app, group, 40.0, 30.0, BODY.get()), title, tools]
        .spacing(10)
        .align_y(Alignment::Center);
    let header = container(header).padding(Padding::new(18.0).top(26.0).bottom(10.0));
    let room = Room::Channel { group: group.id, channel: open };
    let found = group.channels.iter().find(|channel| channel.id == open);
    let quiet = found.is_some_and(|channel| channel.loaded && channel.lines.is_empty());
    let said: Element<'a, Message> = if quiet { start_chatting() } else { messages(app, room, Look::Window) };
    let middle = column![said, composer(app, room, Look::Window)].width(Fill);
    let edge = container(Space::new().width(1).height(Fill)).style(fill(super::chat::DAY_RULE));
    column![
        header,
        container(rule()).padding(Padding::ZERO.left(18.0).right(18.0)),
        with_members(middle.into(), Some(edge), Some(member_column(app, group, open))),
    ]
    .width(Fill)
    .into()
}

/// A speech bubble with three dots, drawn for openbnet.
const BUBBLE_ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 56">
<path d="M4 4h56v34H30l-12 12V38H4z" fill="none" stroke="#ffffff" stroke-width="2.4" stroke-linejoin="round"/>
<circle cx="21" cy="21" r="3" fill="#ffffff" fill-opacity="0.72"/><circle cx="32" cy="21" r="3" fill="#ffffff" fill-opacity="0.72"/><circle cx="43" cy="21" r="3" fill="#ffffff" fill-opacity="0.72"/>
</svg>"##;

/// What a chat with no messages shows: `group.chat.multichat.empty`.
fn start_chatting<'a>() -> Element<'a, Message> {
    let art = iced::widget::svg(iced::widget::svg::Handle::from_memory(BUBBLE_ART.as_bytes()))
        .width(64)
        .height(56);
    let words = text(t!("Start chatting now!")).size(13).font(semibold()).color(theme::TEXT);
    container(column![art, words].spacing(14).align_x(Alignment::Center))
        .center_x(Fill)
        .height(Fill)
        .padding(Padding::ZERO.top(70.0))
        .into()
}

/// A dialog's title and the line under it.
fn heading<'a>(words: &'a str) -> Element<'a, Message> {
    column![text(words).size(15).font(bold()).color(theme::TEXT), super::group::rule()]
    .spacing(16)
    .into()
}

/// The friends to choose from, as the official `FilterableList`: each with
/// their picture and name ("BattleTag (Real Name)"); those who may not be
/// chosen greyed, with why after their name.
fn friend_list<'a>(
    app: &'a App,
    filter: &str,
    chosen: &std::collections::BTreeSet<u64>,
    why_not: impl Fn(u64) -> Option<&'static str>,
    toggle: impl Fn(u64) -> Message,
) -> Element<'a, Message> {
    let wanted = filter.trim().to_lowercase();
    let mut friends: Vec<_> = app.friends.iter().flatten().collect();
    friends.sort_by_key(|friend| friend.name().to_lowercase());
    let mut list = column![].spacing(2);
    for friend in friends {
        let Ok(account) = friend.id.parse::<u64>() else { continue };
        let name = social::shown_name(app, friend);
        if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
            continue;
        }
        let not = why_not(account);
        let on = chosen.contains(&account);
        let words = match not {
            Some(why) => format!("{name} - {why}"),
            None => name,
        };
        let color = if not.is_some() { DISABLED_NAME } else { LIST_NAME };
        let picture = social::avatar_picture(app, account, 24.0, Badge::None, None);
        let check = on.then(|| icon(Icon::Check, 14, CHECK));
        let line = row![
            picture,
            text(words).size(13).color(color).width(Fill).wrapping(text::Wrapping::None),
            check,
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let item = button(line)
            .width(Fill)
            .height(40)
            .padding([0, 8])
            .style(move |theme, status| {
                let mut style = theme::social_item(theme, status);
                if on {
                    style.background = Some(CHOSEN.into());
                }
                style
            })
            .on_press_maybe(not.is_none().then(|| toggle(account)));
        list = list.push(item);
    }
    scrollable(list).style(theme::scroll_bar).height(Fill).into()
}

/// "Start a Chat": friends to write to; several start a chat of several
/// friends. Official: `create-whisper`, its list multi-select.
pub(super) fn start_chat<'a>(
    app: &'a App,
    filter: &'a str,
    chosen: &'a std::collections::BTreeSet<u64>,
    busy: bool,
) -> Element<'a, Message> {
    let content = column![
        heading(t!("Start a Chat")),
        field(t!("Friend Filter"), filter, Message::ChatFilter, None),
        super::group::rule(),
        friend_list(app, filter, chosen, |_| None, Message::StartChatToggle),
        foot(t!("Start Chat").to_owned(), (!chosen.is_empty() && !busy).then_some(Message::StartChosen)),
    ]
    .spacing(14)
    .height(Fill)
    .padding(Padding::new(20.0).top(18.0).bottom(16.0));
    large_frame(content.into(), PICK_SIZE)
}

/// "Add People" (`inviteCreateModal`): friends to add to a chat of several
/// friends, those in it already greyed; or, from a conversation, a new chat
/// with its friend, who is already chosen.
#[allow(clippy::too_many_arguments)]
fn add_people<'a>(
    app: &'a App,
    group: Option<&'a Group>,
    with: Option<u64>,
    filter: &'a str,
    chosen: &'a std::collections::BTreeSet<u64>,
    busy: bool,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let warning = with.map(|_| {
        t!("This will start a new chat. Your current voice chat and chat history won’t be transferred over.")
    });
    let inside = move |account: u64| {
        Some(account) == with
            || group.is_some_and(|group| {
                group.members.iter().chain(&group.invited).any(|member| member.account == account)
            })
    };
    let why_not = move |account| inside(account).then_some(t!("Already in chat"));
    let count = chosen.iter().filter(|&&account| !inside(account)).count();
    let content = column![
        // Official: `.invite-multichat-modal .modal-header h2`, 18px bold,
        // with no line under the header (`:after{display:none}`).
        column![
            text(t!("Add People")).size(18).font(bold()).color(theme::TEXT),
            warning.map(|words| text(words).size(12).color(theme::TEXT_SOFT)),
        ]
        .spacing(6),
        error.map(refusal),
        field(t!("Friend Filter"), filter, Message::AddPeopleFilter, None),
        super::group::rule(),
        friend_list(app, filter, chosen, why_not, Message::AddPeopleToggle),
        foot(t!("Add {count}", count = count), (count > 0 && !busy).then_some(Message::SendAddPeople)),
    ]
    .spacing(14)
    .height(Fill)
    .padding(Padding::new(20.0).top(18.0).bottom(16.0));
    large_frame(content.into(), PICK_SIZE)
}

/// "Rename Chat": the name, with "Save", "Cancel" and "Reset Name".
fn rename<'a>(name: &'a str, busy: bool, error: Option<&'a str>) -> Element<'a, Message> {
    let save = (!busy && !name.trim().is_empty()).then_some(Message::SaveChatName(false));
    let reset = button(text(t!("Reset Name")).size(12).color(theme::TEXT))
        .padding([4, 0])
        .style(theme::quiet_link)
        .on_press_maybe((!busy).then_some(Message::SaveChatName(true)));
    let content = column![
        heading(t!("Rename Chat")),
        error.map(refusal),
        field("", name, Message::ChatNameEdit, save.clone()),
        Space::new().height(Fill),
        foot_with(t!("Save").to_owned(), save, Some(reset.into())),
    ]
    .spacing(16)
    .height(300)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), SMALL_WIDTH)
}

/// "Leave Chat": asks first.
fn leave<'a>(busy: bool) -> Element<'a, Message> {
    let content = column![
        heading(t!("Leave Chat")),
        text(t!("Are you sure you want to leave this chat?")).size(12).color(theme::TEXT),
        Space::new().height(Fill),
        foot(t!("Leave").to_owned(), (!busy).then_some(Message::ConfirmLeave)),
    ]
    .spacing(16)
    .height(300)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), SMALL_WIDTH)
}

/// The dialogs of chats of several friends; `None` for the others.
pub(super) fn dialog<'a>(app: &'a App, open: &'a Dialog) -> Option<Element<'a, Message>> {
    Some(match open {
        Dialog::StartChat { filter, chosen, busy } => start_chat(app, filter, chosen, *busy),
        Dialog::AddPeople { group, with, filter, chosen, busy, error } => {
            let group = group.and_then(|id| app.chats.group(id));
            add_people(app, group, *with, filter, chosen, *busy, error.as_deref())
        }
        Dialog::RenameChat { name, busy, error, .. } => rename(name, *busy, error.as_deref()),
        Dialog::LeaveChat { busy, .. } => leave(*busy),
        _ => return None,
    })
}
