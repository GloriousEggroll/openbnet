// SPDX-License-Identifier: GPL-3.0-or-later
//! The menu on a person in a group, from a right click on them in the
//! members at the right of a channel or on their message, as the official
//! client builds it: what may be done with them, by the account's role and
//! theirs.

use iced::widget::{Space, button, container, row, text};
use iced::{Alignment, Element, Fill};

use super::semibold;
use super::social::{menu_entry, menu_panel};
use crate::app::{App, Message};
use crate::chat::{Group, Member, MemberEntry, MemberMenu, member_menu};
use crate::theme;

/// How wide the menu is: as the official one, "Remove from Group" with
/// room after it.
pub(super) const WIDTH: f32 = 140.0;

/// The words of an entry, as the official client's (`group.context.*`).
fn words(entry: MemberEntry) -> &'static str {
    match entry {
        MemberEntry::JoinVoice => t!("Join Voice Chat"),
        MemberEntry::ViewProfile => t!("View Profile"),
        MemberEntry::StartChat => t!("Start Chat"),
        MemberEntry::WishList => t!("View Wish List"),
        MemberEntry::SendFriendRequest => t!("Send Friend Request"),
        MemberEntry::InviteToGroup => t!("Invite to Group…"),
        MemberEntry::Role { role: 2, .. } => t!("Leader"),
        MemberEntry::Role { role: 3, .. } => t!("Moderator"),
        MemberEntry::Role { .. } => t!("Member"),
        MemberEntry::Remove => t!("Remove from Group"),
        MemberEntry::RemoveFromChat => t!("Remove from Chat"),
        MemberEntry::Ban => t!("Ban from Group"),
        MemberEntry::Report => t!("Report…"),
        MemberEntry::Block => t!("Block…"),
        MemberEntry::Unblock => t!("Unblock"),
    }
}

/// `anchor`, which opens the menu on `member` when right-clicked; `line`
/// is the message it is on, `None` in the members at the right.
pub(super) fn on<'a>(
    app: &'a App,
    group: &'a Group,
    member: &'a Member,
    line: Option<usize>,
    anchor: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let here = MemberMenu { group: group.id, account: member.account, line };
    let menu = (app.chats.member_menu == Some(here)).then(|| menu(app, group, member, here));
    crate::popup::context_menu(anchor, menu, WIDTH, Message::MemberMenu(Some(here)), Message::MemberMenu(None))
}

/// The menu itself.
pub(super) fn menu<'a>(app: &App, group: &Group, member: &Member, here: MemberMenu) -> Element<'a, Message> {
    let own = app.account.as_ref().and_then(|account| account.profile.account_id) == Some(member.account);
    let friend = super::chat::friend(app, member.account).is_some();
    let blocked = app.blocked.iter().any(|(account, _)| *account == member.account);
    let entries = member_menu(group, member, own, friend, here.line.is_some(), blocked);
    let shown = entries
        .into_iter()
        .map(|entry| match entry {
            None => container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
                .padding([5, 6])
                .into(),
            Some(entry) => {
                // Voice where a channel has it; a chat or a wish list only with a
                // friend (the official client's without "non-friend
                // whispers").
                let enabled = match entry {
                    MemberEntry::JoinVoice => group.channels.iter().any(|channel| channel.voice),
                    MemberEntry::StartChat | MemberEntry::WishList => friend,
                    _ => true,
                };
                let press = enabled.then_some(Message::MemberDo(here, entry));
                match entry {
                    MemberEntry::Role { checked, .. } => role_entry(words(entry), checked, press),
                    _ => menu_entry(words(entry), false, press),
                }
            }
        })
        .collect();
    menu_panel(shown)
}

/// A role, its bar at the left and lit when it is theirs, as the official
/// menu checks it.
fn role_entry<'a>(label: &'static str, checked: bool, press: Option<Message>) -> Element<'a, Message> {
    let font = if checked { semibold() } else { iced::Font::DEFAULT };
    button(
        row![
            container(Space::new().width(2).height(Fill)).style(theme::menu_marker(checked)),
            text(label).size(12).font(font).wrapping(iced::widget::text::Wrapping::None).width(Fill),
        ]
        .spacing(6)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(25)
    .padding(0)
    .style(move |theme, status| {
        // The others as plain entries, white like the rest of the menu.
        if checked { theme::menu_item(true)(theme, status) } else { theme::app_menu_item(theme, status) }
    })
    .on_press_maybe(press)
    .into()
}
