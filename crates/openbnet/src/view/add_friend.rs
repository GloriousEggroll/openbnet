// SPDX-License-Identifier: GPL-3.0-or-later
//! "Add a Friend", a small window of its own as in the official client: a
//! BattleTag or email address, "Send Request", a confirmation, and what came
//! of it along the bottom. Under them, "Suggested friends": friends of the
//! user's friends, and players they recently played with.

use iced::widget::{
    Space, button, center, checkbox, column, container, opaque, row, scrollable, stack, text,
    text_input,
};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink, Size, border};

use super::icons::{Icon, icon};
use super::social::{self, Badge};
use super::{bold, semibold, top};
use crate::app::{AddFriend, AddFriendResult, App, Message};
use crate::link::Suggested;
use crate::frame;
use crate::model::Window;
use crate::theme;

pub const SIZE: Size = Size::new(320.0, 430.0);
/// The BattleTag or email field, focused when the window opens.
pub const FIELD: &str = "add-friend-field";
/// The field that filters the suggested friends.
pub const FILTER: &str = "add-friend-filter";

/// Colours of the official window.
/// Official: a dark styled dialog's background, `--blz-grey-600`.
const BODY: Color = theme::PAGE;
/// Official: the edges of the tabs of the Add Friend dialog, white at 12%
/// over the window.
const RULE: Color = Color::from_rgb8(0x31, 0x33, 0x39);
/// Official: the chosen tab's underline, `--blz-blue-500`.
const UNDERLINE: Color = Color::from_rgb8(0x14, 0x8e, 0xff);
/// Official: the result of a friend request, rgba(84, 168, 0, 12%) over the
/// window, with `--blz-green-500` writing.
const SENT_BACK: Color = Color::from_rgb8(0x1d, 0x28, 0x1a);
const SENT_TEXT: Color = Color::from_rgb8(0x6c, 0xdb, 0x00);
const SENT_NAME: Color = Color::from_rgb8(0xc4, 0xcf, 0xd6);
/// Official: the same as an error, rgba(255, 180, 0, 12%) over the window,
/// with `--blz-yellow-500` writing.
const REFUSED_BACK: Color = Color::from_rgb8(0x31, 0x2a, 0x1a);
const REFUSED_TEXT: Color = Color::from_rgb8(0xff, 0xb4, 0x00);
const PANEL: Color = Color::from_rgb8(0x26, 0x29, 0x34);

pub fn window<'a>(app: &'a App, add: &'a AddFriend) -> Element<'a, Message> {
    let which = Window::AddFriend;
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(which)),
        top::window_button(Icon::Close, Message::CloseWindow(which)),
    ]
    .padding(4)
    .height(top::STRIP_HEIGHT);
    let bar = frame::bar(bar, Message::DragWindow(which), None);

    let heading = text(t!("Add a Friend")).size(15).font(bold()).color(theme::TEXT);
    let field = text_input(t!("BattleTag or email"), &add.target)
        .id(FIELD)
        .size(12)
        .padding([5, 8])
        .style(theme::field)
        .on_input(Message::AddFriendTarget)
        .on_submit(Message::AddFriendRequest);
    let ready = !add.target.trim().is_empty() && !add.sending;
    let send = button(center(text(t!("Send Request")).size(12).font(bold())))
        .width(crate::fit::width(104.0, [t!("Send Request")], 12.0, bold()))
        .height(28)
        .padding(0)
        .style(theme::primary)
        .on_press_maybe(ready.then_some(Message::AddFriendRequest));
    let ask = row![field, send].spacing(8).align_y(Alignment::Center);

    let content = column![heading, tabs(), ask, suggested(app, add)]
        .spacing(16)
        .height(Fill)
        .padding(Padding::new(16.0).top(30.0).bottom(8.0));
    let mut layers = stack![column![content, result(add)], bar];
    if add.confirming {
        layers = layers.push(confirmation(app, add));
    }
    let window = container(layers).width(Fill).height(Fill).clip(true).style(|_| {
        container::Style {
            background: Some(BODY.into()),
            border: border::rounded(theme::CORNER),
            ..container::Style::default()
        }
    });
    window.into()
}

/// "Battle.net", the only kind openbnet has, and "Facebook", which needs a
/// Facebook account linked and is not there yet.
fn tabs<'a>() -> Element<'a, Message> {
    let tab = |label, chosen: bool| {
        let color = if chosen { theme::TEXT } else { theme::TEXT_MUTED };
        let words = container(text(label).size(12).font(bold()).color(color))
            .width(Fill)
            .height(30)
            .center_x(Fill)
            .align_y(Alignment::Center);
        let mark = container(Space::new().width(Fill).height(2)).style(move |_| {
            container::Style {
                background: chosen.then(|| UNDERLINE.into()),
                ..container::Style::default()
            }
        });
        column![words, mark].width(Fill)
    };
    let rule = container(Space::new().width(Fill).height(1)).style(|_| container::Style {
        background: Some(RULE.into()),
        ..container::Style::default()
    });
    column![row![tab("Battle.net", true), tab("Facebook", false)], rule].into()
}

/// "Suggested friends": a filter, then "Friends of Friends" and "Recently
/// Played With", each closed until its heading is pressed.
fn suggested<'a>(app: &'a App, add: &'a AddFriend) -> Element<'a, Message> {
    let filter = text_input(t!("Filter"), &add.filter)
        .id(FILTER)
        .size(12)
        .padding(Padding::new(5.0).left(28.0).right(8.0))
        .style(theme::field)
        .on_input(Message::AddFriendFilter);
    let glass = container(icon(Icon::Search, 13, theme::TEXT_SOFT))
        .height(Fill)
        .padding(Padding::new(0.0).left(9.0))
        .align_y(Alignment::Center);
    let filter = stack![filter, glass].height(Shrink);

    let wanted = add.filter.trim().to_lowercase();
    let found = add.suggestions.as_ref();
    let lists = [
        (t!("Friends of Friends"), found.map(|found| found.friends_of.as_deref())),
        (t!("Recently Played With"), found.map(|found| found.recent.as_deref())),
    ];
    let mut body = column![].spacing(2);
    for (at, (name, list)) in lists.into_iter().enumerate() {
        let shown: Vec<&Suggested> = list
            .flatten()
            .unwrap_or_default()
            .iter()
            .filter(|them| wanted.is_empty() || them.battle_tag.to_lowercase().contains(&wanted))
            .collect();
        let label = match list {
            // Still being gathered.
            None => name.to_owned(),
            Some(_) => format!("{name} ({})", shown.len()),
        };
        let open = add.open[at];
        let arrow = if open { Icon::Open } else { Icon::Folded };
        let heading = button(
            row![
                icon(arrow, 10, theme::TEXT_SOFT),
                text(label).size(12).color(theme::TEXT),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Fill)
        .padding([5, 6])
        .style(theme::social_item)
        .on_press(Message::AddFriendList(at));
        body = body.push(heading);
        if !open {
            continue;
        }
        let note = |words: &'a str| {
            container(text(words).size(11).color(theme::TEXT_MUTED)).padding([4, 24])
        };
        body = match list {
            None => body.push(note(t!("Loading..."))),
            Some(None) => body.push(note(t!("This list could not be loaded."))),
            Some(Some(_)) => body.extend(shown.into_iter().map(|them| person(app, add, them))),
        };
    }
    column![
        text(t!("Suggested friends")).size(12).font(bold()).color(theme::TEXT),
        filter,
        scrollable(body).style(theme::scroll_bar).height(Fill),
    ]
    .spacing(8)
    .height(Fill)
    .into()
}

/// Someone suggested: their picture, name, the friends they have in common
/// with the user, and "Add".
fn person<'a>(app: &'a App, add: &'a AddFriend, them: &'a Suggested) -> Element<'a, Message> {
    let name = them.battle_tag.split('#').next().unwrap_or(&them.battle_tag);
    let common = match them.mutual.len() {
        0 => None,
        count => Some(tn!(count, "1 mutual friend", "{count} mutual friends")),
    };
    let sent = add.sent.contains(&them.account);
    let action = button(center(text(if sent { t!("Sent") } else { t!("Add") }).size(11).font(bold())))
        .width(crate::fit::width(52.0, [t!("Sent"), t!("Add")], 11.0, bold()))
        .height(20)
        .padding(0)
        .style(theme::secondary)
        .on_press_maybe((!sent).then_some(Message::AddFriendAdd(them.account)));
    let line = row![
        social::avatar_picture(app, them.account, 26.0, Badge::None, None),
        column![
            text(name).size(12).color(theme::FRIEND_ONLINE),
            common.clone().map(|common| text(common).size(11).color(theme::TEXT_MUTED)),
        ]
        .width(Fill),
        action,
    ]
    .spacing(10)
    .height(40)
    .padding(Padding::new(0.0).left(18.0).right(14.0))
    .align_y(Alignment::Center);
    if them.mutual.is_empty() {
        return line.into();
    }
    // Over the row: who they have in common.
    let names = them.mutual.iter().map(|name| text(name.as_str()).size(11).color(theme::TEXT_SOFT));
    let card = container(
        column![
            row![
                text(name).size(12).font(bold()),
                text(format!("#{}", them.battle_tag.split_once('#').map_or("", |(_, n)| n)))
                    .size(10)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(2)
            .align_y(Alignment::End),
            text(format!("{}:", common.unwrap_or_default())).size(11).color(theme::TEXT),
            column(names.map(Element::from)).spacing(2),
        ]
        .spacing(4),
    )
    .width(170)
    .padding(8)
    .style(theme::menu);
    super::tip::tip(line, card).into()
}

/// "Send Friend Request": who to, who from, and whether to share the real
/// name, before the request goes.
fn confirmation<'a>(app: &'a App, add: &'a AddFriend) -> Element<'a, Message> {
    let target = add.target.trim();
    let pending = target.contains('@').then(|| {
        text(t!(" (name pending)")).size(12).font(semibold()).wrapping(text::Wrapping::None)
    });
    let to = row![
        text(t!("To: ")).size(12).color(theme::TEXT_SOFT),
        text(target).size(12).font(semibold()).color(theme::TEXT).wrapping(text::Wrapping::Glyph),
        pending,
    ];
    let own = app
        .account
        .as_ref()
        .and_then(|account| account.profile.battle_tag.as_deref())
        .map(|tag| tag.split('#').next().unwrap_or(tag).to_owned())
        .unwrap_or_default();
    let from = row![
        text(t!("From: ")).size(12).color(theme::TEXT_SOFT),
        text(own).size(12).font(semibold()).color(theme::TEXT),
    ];
    let share = checkbox(add.share_name)
        .label(t!("Share my real name"))
        .text_size(11)
        .size(14)
        .on_toggle(Message::AddFriendShareName);
    let explain = super::tip(
        container(icon(Icon::Info, 11, theme::TEXT_SOFT)).padding([0, 4]),
        Some(t!("Sharing your real name makes this a Real ID friend request.").to_owned()),
        iced::widget::tooltip::Position::Bottom,
    );
    let rule = || {
        container(Space::new().width(Fill).height(1)).style(|_| container::Style {
            background: Some(RULE.into()),
            ..container::Style::default()
        })
    };
    let action = |label, style: fn(&iced::Theme, button::Status) -> button::Style, message| {
        button(center(text(label).size(12).font(bold())))
            .width(crate::fit::width(76.0, [label], 12.0, bold()))
            .height(24)
            .padding(0)
            .style(style)
            .on_press(message)
    };
    let close = button(center(icon(Icon::Close, 9, theme::TEXT_SOFT)))
        .width(18)
        .height(18)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::AddFriendCancel);
    let heading = row![
        text(t!("Send Friend Request")).size(14).font(bold()).color(theme::TEXT).width(Fill),
        close,
    ]
    .align_y(Alignment::Center);
    let panel = column![
        heading,
        rule(),
        column![to, from].spacing(6),
        row![share, explain].align_y(Alignment::Center),
        rule(),
        row![
            action(t!("Send"), theme::primary, Message::AddFriendSend),
            action(t!("Cancel"), theme::secondary, Message::AddFriendCancel),
        ]
        .spacing(8),
    ]
    .spacing(10);
    let panel = container(panel).width(270).padding([12, 14]).style(|_| container::Style {
        background: Some(PANEL.into()),
        border: iced::Border { color: RULE, width: 1.0, radius: 3.0.into() },
        shadow: iced::Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.5),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        ..container::Style::default()
    });
    container(opaque(panel)).width(Fill).padding(Padding::new(16.0).top(78.0)).align_right(Fill).into()
}

/// Along the bottom: that the request went, or why it did not.
fn result<'a>(add: &'a AddFriend) -> Element<'a, Message> {
    let Some(result) = &add.result else {
        return Space::new().height(0).into();
    };
    let (back, line): (Color, Element<'a, Message>) = match result {
        AddFriendResult::Sent(target) => {
            let (before, after) = crate::tr::around(t!("Friend request sent to {name}!"), "name");
            let words: text::Rich<'a, (), Message> = iced::widget::rich_text![
                iced::widget::span(before).color(SENT_TEXT),
                iced::widget::span(target.as_str()).color(SENT_NAME),
                iced::widget::span(after).color(SENT_TEXT),
            ]
            .size(11);
            let line = row![icon(Icon::Check, 12, SENT_TEXT), words]
            .spacing(8)
            .align_y(Alignment::Center);
            (SENT_BACK, line.into())
        }
        AddFriendResult::Refused(why) => (
            REFUSED_BACK,
            row![
                icon(Icon::Warning, 12, REFUSED_TEXT),
                text(why.as_str()).size(11).color(REFUSED_TEXT),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        ),
    };
    container(line)
        .width(Fill)
        .padding([7, 14])
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(back.into()),
            border: border::rounded(border::bottom(theme::CORNER)),
            ..container::Style::default()
        })
        .into()
}
