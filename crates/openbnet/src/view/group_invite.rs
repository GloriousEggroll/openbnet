// SPDX-License-Identifier: GPL-3.0-or-later
//! Invitations to groups in the "Chats and Groups" window, as in the
//! official client: listed under GROUPS above the groups, a picture of an
//! envelope with "Invitation to:" and the group's name; a click shows the
//! invitation, with Accept, Decline and Report. The picture is openbnet's
//! own.

use iced::widget::{Space, button, center, column, container, row, svg, text};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink};

use super::bold;
use super::group::frame;
use crate::app::{App, Message};
use crate::chat::GroupInvitation;
use crate::look::{self, Shade};
use crate::theme;

/// Official: `.inline-invite:hover`, #148eff3d, with a line of
/// `--blz-blue-500`.
const HOVER: Shade = Shade::rgba(0x14, 0x8e, 0xff, 0x3d as f32 / 255.0);
/// Official: `.inline-invite-invitation-string`, `--blz-white-opacity-72`.
const LEAD: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: `.invite-modal-inviter-name`, #ffffffb8.
const INVITER: Shade = Shade::rgba(0xff, 0xff, 0xff, 0xb8 as f32 / 255.0);
/// Official: `.invite-group-info .invite-member-count`, #ffffff7a.
const MEMBERS: Shade = Shade::rgba(0xff, 0xff, 0xff, 0x7a as f32 / 255.0);

/// How wide the invitation's dialog is: the official `.modal` is 480px.
const DIALOG_WIDTH: f32 = 420.0;

/// A white envelope, sealed, on a blue rounded square. Drawn for openbnet,
/// in `--blz-blue-400` to `--blz-blue-700` and `--blz-yellow-500`.
const ENVELOPE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
<defs><linearGradient id="b" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#47a6ff"/><stop offset="1" stop-color="#005aad"/></linearGradient></defs>
<rect width="32" height="32" rx="4" fill="url(#b)"/>
<rect x="6.5" y="10" width="19" height="13" rx="1.6" fill="none" stroke="#ffffff" stroke-width="1.7"/>
<path d="M7 10.8l9 6.6 9-6.6" fill="none" stroke="#ffffff" stroke-width="1.7" stroke-linejoin="round"/>
<circle cx="16" cy="17" r="2.4" fill="#ffb400" stroke="#ffffff" stroke-width="0.8"/>
</svg>"##;

fn envelope<'a>(size: f32) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(look::drawing(ENVELOPE).into_bytes())).width(size).height(size).into()
}

/// The invitation in the list at the left; only its picture, and the
/// official "Invite to <group>" under the pointer, when the list is folded.
pub(super) fn rail_entry<'a>(invite: &'a GroupInvitation, open: bool) -> Element<'a, Message> {
    let picture = envelope(32.0);
    let content: Element<'a, Message> = if open {
        // Cut off rather than wrapped, as the official `ElidingText`. The
        // official client shows the name in capitals.
        let line = |words: String, size: f32, font: iced::Font, color: Color| {
            text(words)
                .size(size)
                .font(font)
                .color(color)
                .wrapping(iced::widget::text::Wrapping::None)
                .width(Fill)
        };
        let words = column![
            line(t!("Invitation to:").to_owned(), 10.5, iced::Font::DEFAULT, LEAD.get()),
            line(invite.name.trim().to_owned(), 12.0, super::semibold(), theme::TEXT.get()),
        ];
        let words = container(words.width(Fill)).width(Fill).clip(true);
        row![picture, words].spacing(9).align_y(Alignment::Center).into()
    } else {
        // Where the groups' pictures are.
        container(picture).height(Fill).align_y(Alignment::Center).into()
    };
    let item = button(content)
        .width(Fill)
        .height(44)
        .padding([4, 8])
        .style(|_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| HOVER.into()),
            border: iced::Border {
                color: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    theme::ACCENT_HOVER.get()
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: 4.0.into(),
            },
            ..button::Style::default()
        })
        .on_press(Message::OpenGroupInvitation(invite.id));
    let item: Element<'a, Message> = if open {
        item.into()
    } else {
        iced::widget::tooltip(
            item,
            container(text(t!("Invite to {name}", name = invite.name.trim())).size(12))
                .padding([3, 6])
                .style(theme::menu),
            iced::widget::tooltip::Position::Right,
        )
        .into()
    };
    container(item).padding(Padding::new(1.0).left(5.0).right(6.0)).into()
}

/// The invitation, opened from the list: who sent it, the group, and
/// Accept, Decline and Report.
pub(super) fn dialog(app: &App, invitation: u64) -> Option<Element<'_, Message>> {
    let invite = app.chats.invitations.iter().find(|i| i.id == invitation)?;
    let name = invite.name.trim();
    let inviter = invite.inviter.split('#').next().unwrap_or_default();
    let suggester = invite.suggester.split('#').next().unwrap_or_default();
    // Official: a member's suggestion a leader took up names the member.
    let caption: Element<'_, Message> = if !suggester.is_empty() {
        let (before, after) = crate::tr::around(t!("{name} suggested you join"), "name");
        row![
            text(before).size(15).color(theme::TEXT),
            text(suggester).size(15).color(INVITER),
            text(after).size(15).color(theme::TEXT),
        ]
        .into()
    } else if inviter.is_empty() {
        Space::new().height(18).into()
    } else {
        let (before, after) = crate::tr::around(t!("{name} invited you to join"), "name");
        row![
            text(before).size(15).color(theme::TEXT),
            text(inviter).size(15).color(INVITER),
            text(after).size(15).color(theme::TEXT),
        ]
        .into()
    };
    let members = match invite.members {
        count => tn!(count, "1 member", "{count} members"),
    };
    let light = iced::Font { weight: iced::font::Weight::Light, ..iced::Font::DEFAULT };
    let info = column![
        caption,
        Space::new().height(8),
        super::chat::group_picture(70.0),
        Space::new().height(16),
        text(name).size(26).font(light).color(theme::TEXT).center(),
        text(members).size(13).color(MEMBERS),
    ]
    .spacing(4)
    .align_x(Alignment::Center)
    .width(Fill);
    let description = (!invite.description.trim().is_empty())
        .then(|| text(invite.description.trim()).size(13).color(theme::TEXT).width(Fill));
    // Official: "Led by:" and the leaders' names, without their numbers,
    // in `.invite-modal-inviter-name` (#ffffffb8), between commas.
    let leaders = invite
        .leaders
        .iter()
        .map(|tag| tag.split('#').next().unwrap_or_default())
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let led_by = (!leaders.is_empty()).then(|| {
        row![
            text(t!("Led by: ")).size(13).color(theme::TEXT),
            text(leaders).size(13).color(INVITER),
        ]
        .wrap()
    });
    // Official: an `hr` between the group and what it is about.
    let about = column![super::group::rule(), description, led_by].spacing(10);
    let accept = button(center(text(t!("Accept")).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::primary)
        .on_press(Message::AnswerGroupInvite { invitation, accept: true });
    let decline = button(center(text(t!("Decline")).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::social_button)
        .on_press(Message::AnswerGroupInvite { invitation, accept: false });
    let report = button(text(t!("Report")).size(12).color(theme::TEXT))
        .padding([4, 0])
        .style(theme::quiet_link)
        .on_press(Message::ReportGroup(invite.group));
    let buttons =
        row![accept, decline, Space::new().width(Fill), report].spacing(8).align_y(Alignment::Center);
    let content = column![info, about, Space::new().height(8), buttons]
        .spacing(16)
        .padding(Padding::new(20.0).top(28.0));
    Some(frame(content.into(), DIALOG_WIDTH))
}

