// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages and dialogs of groups in the "Chats and Groups" window, as in
//! the official client: what shows when nothing is open, a new group's
//! welcome, and the dialogs to create or join a group, invite to it, make a
//! channel and start a chat. The pictures are openbnet's own.

use iced::widget::{
    Space, button, center, column, container, mouse_area, opaque, row, scrollable, stack, svg,
    text, text_editor, text_input,
};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink, border};

use super::icons::{Icon, icon};
use super::social::{self, Badge};
use super::bold;
use crate::app::{App, Message};
use crate::chat::{Dialog, Group, InviteLink, LinkPick};
use crate::popup::{Width, popup};
use crate::look::{self, Shade};
use crate::theme;

/// The one field a dialog puts the cursor in when it opens.
pub const DIALOG_FIELD: &str = "chat-dialog-field";

/// Behind the dialogs, and their boxes.
pub(super) const DIALOG: Shade = Shade::rgb(0x24, 0x26, 0x30);
pub(super) const BOX: Shade = Shade::rgb(0x31, 0x33, 0x3d);
pub(super) const BOX_HOVER: Shade = Shade::rgb(0x3a, 0x3c, 0x47);
pub(super) const TAB_LINE: Shade = Shade::rgb(0x3b, 0x3e, 0x48);
const CHOSEN: Shade = Shade::rgb(0x3a, 0x3d, 0x48);
/// Official: `.checkmark`, `--blz-green-500`.
pub(super) const CHECK: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
/// Official: `.invite-list .friend-name`, `--blz-white-opacity-72`; when
/// it cannot be chosen `--blz-white-opacity-48`.
const NAME_SHOWN: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
const NAME_DISABLED: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.48);

/// People and two speech bubbles, one smiling.
const GROUPS_ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 140 140">
<g fill="#e4e6ec">
<circle cx="70" cy="96" r="12"/><path d="M48 136q0-22 22-22t22 22z"/>
<circle cx="38" cy="100" r="10"/><path d="M20 134q0-18 18-18q10 0 15 6q-8 6-8 12z"/>
<circle cx="102" cy="100" r="10"/><path d="M120 134q0-18-18-18q-10 0-15 6q8 6 8 12z"/>
</g>
<g fill="#2a2d37" stroke="#e4e6ec" stroke-width="3" stroke-linejoin="round">
<path d="M10 40h40v26h-22l-8 9v-9h-10z"/>
<path d="M58 12h70v48h-36l-14 14v-14h-20z"/>
</g>
<g stroke="#8a8f9c" stroke-width="2.5" stroke-linecap="round">
<path d="M18 49h24M18 57h16"/>
</g>
<circle cx="93" cy="36" r="12" fill="#f2c27a"/>
<g fill="#4b3a22"><circle cx="89" cy="33" r="1.8"/><circle cx="97" cy="33" r="1.8"/></g>
<path d="M87.5 39q5.5 5 11 0" fill="none" stroke="#4b3a22" stroke-width="2" stroke-linecap="round"/>
</svg>"##;

/// Two people and a speech bubble with dots.
const CHATS_ART: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 140 140">
<g fill="#e4e6ec">
<circle cx="54" cy="96" r="12"/><path d="M32 136q0-22 22-22t22 22z"/>
<circle cx="88" cy="94" r="12"/><path d="M66 136q0-24 22-24t22 24z"/>
</g>
<path d="M30 10h80v52h-36l-14 14v-14h-30z" fill="#2a2d37" stroke="#e4e6ec" stroke-width="3" stroke-linejoin="round"/>
<g fill="#ff5c8a"><circle cx="56" cy="36" r="4"/><circle cx="70" cy="36" r="4"/><circle cx="84" cy="36" r="4"/></g>
</svg>"##;

fn art<'a>(svg_text: &'static str, size: f32) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(look::drawing(svg_text).into_bytes())).width(size).height(size).into()
}

/// What the window shows when no chat or group is open: what each is, and a
/// button to start one.
pub(super) fn empty_page<'a>() -> Element<'a, Message> {
    let side = |picture: &'static str,
                heading: &'static str,
                words: &[&'static str],
                label: &'static str,
                press: Message| {
        let mut said = column![].spacing(12);
        for line in words {
            said = said.push(text(*line).size(12).color(theme::TEXT));
        }
        column![
            container(art(picture, 140.0)).center_x(Fill),
            container(text(heading).size(17).font(bold()).color(theme::TEXT)).center_x(Fill),
            container(said).height(140),
            container(
                button(center(text(label).size(13).font(bold())))
                    .width(crate::fit::width(155.0, [label], 13.0, bold()))
                    .height(34)
                    .padding(0)
                    .style(theme::primary)
                    .on_press(press),
            )
            .center_x(Fill),
        ]
        .spacing(16)
        .width(250)
    };
    let groups = side(
        GROUPS_ART,
        t!("Groups"),
        &[
            t!("Groups are the social hub for you and your friends across Battle.net."),
            t!("Use groups to coordinate play time, discuss strategies, or just hang out and chat."),
            t!("They're also a great way to expand your circle of Battle.net friends."),
        ],
        t!("Create a Group"),
        Message::NewGroup,
    );
    let chats = side(
        CHATS_ART,
        t!("Chats"),
        &[
            t!("Chats are private conversations between you and a friend."),
            t!("Chat messages reach across Battle.net games and apps, even if your friend is offline."),
        ],
        t!("Start a Chat"),
        Message::NewChat,
    );
    center(row![groups, chats].spacing(64)).into()
}

/// A new group's channel with nothing said yet: what to do first.
pub(super) fn welcome<'a>(group: &'a Group) -> Element<'a, Message> {
    // The link and the rest are one text, so a wrapped line starts at
    // the left, as in the official client.
    let step = |label: &'static str, rest: &'static str, press: Option<Message>| {
        let link = iced::widget::span(label)
            .font(bold())
            .underline(true)
            .color(theme::TEXT)
            .link_maybe(press);
        let rest = iced::widget::span(rest).color(theme::TEXT);
        iced::widget::rich_text([link, rest]).size(12).on_link_click(|press: Message| press)
    };
    let id = group.id;
    column![
        text(t!("Welcome to {name}!", name = group.name)).size(14).font(bold()).color(theme::TEXT),
        container(art(GROUPS_ART, 130.0)).center_x(Fill).padding([14, 0]),
        step(
            t!("Invite some friends"),
            t!(" to fill out your roster."),
            group.moderates().then_some(Message::InviteMembers(id)),
        ),
        step(
            t!("Create channels"),
            t!(" to keep conversations organized."),
            group.moderates().then_some(Message::NewChannel(id)),
        ),
        step(
            t!("Customize your group"),
            t!(" to make it your own."),
            group.leads().then_some(Message::OpenGroupSettings(id)),
        ),
    ]
    .spacing(18)
    .padding(Padding::new(0.0).top(14.0))
    .into()
}

/// A dialog's frame: the content, a cross at the top right, over a dimmed
/// window.
pub(super) fn frame<'a>(content: Element<'a, Message>, width: f32) -> Element<'a, Message> {
    let panel = container(stack![content, close_cross()]).width(width).style(panel);
    // Room around it in a short window, where its empty room gives way.
    over_window(center(opaque(panel)).padding([16, 24]).into())
}

/// A large dialog, as Group Settings: `size`, or less where the window is
/// smaller.
pub(super) fn large_frame<'a>(
    content: Element<'a, Message>,
    size: iced::Size,
) -> Element<'a, Message> {
    let panel = container(stack![content, close_cross()])
        .width(Fill)
        .height(Fill)
        .max_width(size.width)
        .max_height(size.height)
        .clip(true)
        .style(panel);
    over_window(center(opaque(panel)).padding([28, 24]).into())
}

fn close_cross<'a>() -> Element<'a, Message> {
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CloseChatDialog);
    container(close).align_right(Fill).padding(8).into()
}

fn panel(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(DIALOG.into()),
        border: iced::Border { color: theme::LINE.get(), width: 1.0, radius: 4.0.into() },
        shadow: iced::Shadow {
            color: Shade::rgba(0, 0, 0, 0.5).get(),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        ..container::Style::default()
    }
}

/// The dialog over the dimmed window; a click beside it closes it.
fn over_window<'a>(dialog: Element<'a, Message>) -> Element<'a, Message> {
    let scrim = container(Space::new().width(Fill).height(Fill)).style(theme::scrim);
    stack![opaque(mouse_area(scrim).on_press(Message::CloseChatDialog)), dialog].into()
}

/// Why the server refused, at the top of a dialog. Official:
/// `.alert.alert-error`: `--blz-red-900` with an inner line of #551e21 and
/// an outer one of black, 13px text at #ffffffb8, `padding: 4px 20px`.
pub(super) fn refusal(words: &str) -> Element<'_, Message> {
    let inner = container(
        text(words).size(12).color(Shade::rgba(0xff, 0xff, 0xff, 0xb8 as f32 / 255.0)),
    )
    .width(Fill)
    .padding([4, 20])
    .style(|_| container::Style {
        background: Some(Shade::rgb(0x42, 0x00, 0x00).into()),
        border: iced::Border {
            color: Shade::rgb(0x55, 0x1e, 0x21).get(),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    });
    container(inner)
        .padding(1)
        .style(|_| container::Style {
            background: Some(Color::BLACK.into()),
            shadow: iced::Shadow {
                color: Shade::rgba(0, 0, 0, 0.75).get(),
                offset: iced::Vector::new(0.0, 5.0),
                blur_radius: 10.0,
            },
            ..container::Style::default()
        })
        .into()
}

pub(super) fn rule<'a>() -> Element<'a, Message> {
    container(Space::new().width(Fill).height(1))
        .style(|_| container::Style {
            background: Some(TAB_LINE.into()),
            ..container::Style::default()
        })
        .into()
}

/// Two tabs side by side, the chosen one underlined.
fn tabs<'a>(
    left: &'static str,
    right: &'static str,
    right_chosen: bool,
    choose: impl Fn(bool) -> Message,
) -> Element<'a, Message> {
    let tab = |label: &'static str, chosen: bool, press: Message| {
        let mark = container(Space::new().width(Fill).height(2)).style(move |_| {
            container::Style {
                background: chosen.then(|| theme::TEXT.into()),
                ..container::Style::default()
            }
        });
        button(column![
            container(text(label).size(14).font(bold()).color(theme::TEXT))
                .center_x(Fill)
                .padding([14, 0]),
            mark,
        ])
        .width(Fill)
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(press)
    };
    column![
        row![tab(left, !right_chosen, choose(false)), tab(right, right_chosen, choose(true))],
        rule(),
    ]
    .into()
}

pub(super) fn label<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(12).color(theme::TEXT).into()
}

pub(super) fn field<'a>(
    placeholder: &'a str,
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
    submit: Option<Message>,
) -> Element<'a, Message> {
    text_input(placeholder, value)
        .id(DIALOG_FIELD)
        .size(12)
        .padding([8, 8])
        .style(box_field)
        .on_input(on_input)
        .on_submit_maybe(submit)
        .into()
}

/// The dialogs' boxes: lighter than the dialog, a little lighter under the
/// pointer, edged in white when typed in.
pub(super) fn box_field(_: &iced::Theme, status: text_input::Status) -> text_input::Style {
    let (back, edge) = match status {
        text_input::Status::Focused { .. } => (BOX_HOVER, theme::TEXT),
        text_input::Status::Hovered => (BOX_HOVER, BOX_HOVER),
        _ => (BOX, BOX),
    };
    text_input::Style {
        background: back.into(),
        border: iced::Border { color: edge.get(), width: 1.0, radius: 2.0.into() },
        icon: theme::TEXT_SOFT.get(),
        placeholder: theme::TEXT_SOFT.get(),
        value: theme::TEXT.get(),
        selection: theme::ACCENT.get(),
    }
}

pub(super) fn description<'a>(app: &'a App, placeholder: &'a str) -> Element<'a, Message> {
    text_editor(&app.dialog_text)
        .placeholder(placeholder)
        .height(64)
        .size(12)
        .padding(8)
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_action(Message::DialogEdit)
        .style(|_, status| text_editor::Style {
            background: match status {
                text_editor::Status::Active => BOX.into(),
                _ => BOX_HOVER.into(),
            },
            border: iced::Border {
                color: match status {
                    text_editor::Status::Focused { .. } => theme::TEXT.get(),
                    _ => BOX.get(),
                },
                width: 1.0,
                radius: 2.0.into(),
            },
            placeholder: theme::TEXT_SOFT.get(),
            value: theme::TEXT.get(),
            selection: theme::ACCENT.get(),
        })
        .into()
}

/// A box that opens a list to choose from, as "Who can see this
/// channel?": what is chosen, and an arrow. The list is `list_width`
/// wide; `toggle` opens and closes it.
pub(super) fn dropdown<'a>(
    shown: String,
    open: bool,
    toggle: Message,
    close: Message,
    choices: Vec<(String, Message)>,
    list_width: f32,
) -> Element<'a, Message> {
    let pick = button(
        row![
            text(shown).size(12).color(theme::TEXT).width(Fill).wrapping(text::Wrapping::None),
            icon(Icon::ChevronDown, 12, theme::TEXT),
        ]
        .height(Fill)
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(32)
    .padding([0, 8])
    .style(|_, status| button::Style {
        background: Some(
            if matches!(status, button::Status::Hovered) { BOX_HOVER } else { BOX }.into(),
        ),
        border: border::rounded(2),
        ..button::Style::default()
    })
    .on_press(toggle);
    let choices = open.then(|| {
        let mut list = column![];
        for (words, press) in choices {
            list = list.push(
                button(text(words).size(12).color(theme::TEXT))
                    .width(Fill)
                    .padding([7, 8])
                    .style(theme::app_menu_item)
                    .on_press(press),
            );
        }
        container(list)
            .width(Fill)
            .padding(2)
            .style(|_| container::Style {
                background: Some(BOX.into()),
                border: iced::Border { color: TAB_LINE.get(), width: 1.0, radius: 2.0.into() },
                ..container::Style::default()
            })
            .into()
    });
    popup(pick, choices, Width::StartAligned(list_width), close)
}

/// "Delete Channel" at the right of the foot: a plain word that asks.
fn delete_link<'a>(press: Message) -> Element<'a, Message> {
    button(text(t!("Delete Channel")).size(12).color(theme::TEXT))
        .padding([4, 0])
        .style(theme::quiet_link)
        .on_press(press)
        .into()
}

/// The two buttons at the foot of a dialog.
pub(super) fn foot<'a>(go: String, press: Option<Message>) -> Element<'a, Message> {
    foot_with(go, press, None)
}

/// The two buttons, and maybe something at the far right.
pub(super) fn foot_with<'a>(
    go: String,
    press: Option<Message>,
    right: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let go = button(center(text(go).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::primary)
        .on_press_maybe(press);
    let cancel = button(center(text(t!("Cancel")).size(13).font(bold())))
        .width(crate::fit::width(100.0, [t!("Cancel")], 13.0, bold()))
        .height(32)
        .padding(0)
        .style(theme::social_button)
        .on_press(Message::CloseChatDialog);
    let buttons = row![go, cancel, Space::new().width(Fill), right]
        .spacing(8)
        .align_y(Alignment::Center);
    column![rule(), buttons].spacing(16).into()
}

/// "Message of the Day": what everyone in the group sees above the
/// channels.
fn message_of_the_day<'a>(app: &'a App, busy: bool) -> Element<'a, Message> {
    let content = column![
        container(text(t!("Message of the Day")).size(15).font(bold()).color(theme::TEXT))
            .padding(Padding::ZERO.top(4.0)),
        rule(),
        writing_box(app, t!("Daily message for everyone in the group to see.")),
        crate::elastic::elastic(140.0),
        foot(t!("Save").to_owned(), (!busy).then_some(Message::SaveMessageOfTheDay)),
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), 400.0)
}

/// "Ban <name>?": why, which only the group's leaders and moderators see.
/// Official: `groupBanMemberModal`, a small modal; the reason a
/// `BnRichTextarea` of 200 characters under "Reason:".
pub(super) fn ban_member<'a>(
    app: &'a App,
    name: &'a str,
    busy: bool,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let placeholder = t!("Provide details for this member’s ban. This will only be visible to \
                       the group’s leaders and moderators.");
    let content = column![
        container(text(t!("Ban {name}?", name = name)).size(15).font(bold()).color(theme::TEXT))
            .padding(Padding::ZERO.top(4.0)),
        rule(),
        error.map(refusal),
        column![text(t!("Reason:")).size(12).color(theme::TEXT), writing_box(app, placeholder)].spacing(6),
        crate::elastic::elastic(140.0),
        foot(t!("Ban").to_owned(), (!busy).then_some(Message::ConfirmBanMember)),
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0));
    // As wide as "Remove Group Member": both `size: "small"`.
    frame(content.into(), 365.0)
}

/// A box to write a few lines in, [`App::dialog_text`], with the smiley in
/// its corner, as the official `BnRichTextarea`.
fn writing_box<'a>(app: &'a App, placeholder: &'a str) -> Element<'a, Message> {
    let field = text_editor(&app.dialog_text)
        .id(DIALOG_FIELD)
        .placeholder(placeholder)
        .height(64)
        .size(12)
        .padding(Padding::new(8.0).right(28.0))
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_action(Message::DialogEdit)
        .style(|_, status| text_editor::Style {
            background: match status {
                text_editor::Status::Active => BOX.into(),
                _ => BOX_HOVER.into(),
            },
            border: iced::Border {
                color: match status {
                    text_editor::Status::Focused { .. } => theme::TEXT.get(),
                    _ => BOX.get(),
                },
                width: 1.0,
                radius: 2.0.into(),
            },
            placeholder: theme::TEXT_SOFT.get(),
            value: theme::TEXT.get(),
            selection: theme::ACCENT.get(),
        });
    // The smiley sits in the box's corner, as in the official client.
    let smiley = container(icon(Icon::Smiley, 14, theme::TEXT))
        .width(Fill)
        .align_right(Fill)
        .padding([7, 8]);
    stack![field, smiley].into()
}

/// Asks before a channel and what was said in it are deleted.
fn delete_channel<'a>(name: &'a str, busy: bool, error: Option<&'a str>) -> Element<'a, Message> {
    let content = column![
        container(text(t!("Delete Channel")).size(15).font(bold()).color(theme::TEXT))
            .padding(Padding::ZERO.top(4.0)),
        rule(),
        error.map(refusal),
        text(t!("Are you sure you want to delete {name}? This can't be undone.", name = name))
            .size(12)
            .color(theme::TEXT),
        // As tall as the official box, the buttons at its foot.
        crate::elastic::elastic(200.0),
        foot(t!("Delete Channel").to_owned(), (!busy).then_some(Message::DeleteChannel)),
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), 400.0)
}

/// Asks before a group is ended: "DELETE" must be typed first.
fn delete_group<'a>(name: &'a str, typed: &'a str, busy: bool) -> Element<'a, Message> {
    let ready = !busy && typed == crate::chat::DELETE_WORD;
    let content = column![
        container(text(t!("Delete Group")).size(15).font(bold()).color(theme::TEXT))
            .padding(Padding::ZERO.top(4.0)),
        rule(),
        column![
            text(t!("Are you sure you want to delete {name}? This can't be undone.", name = name))
                .size(12)
                .color(theme::TEXT),
            text(t!("Type DELETE below to confirm.")).size(12).color(theme::TEXT),
        ]
        .spacing(12),
        field("", typed, Message::DeleteGroupTyped, ready.then_some(Message::DeleteGroup)),
        crate::elastic::elastic(124.0),
        foot(t!("Delete Group").to_owned(), ready.then_some(Message::DeleteGroup)),
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), 400.0)
}

/// The dialog over the window, if one is open.
pub(super) fn dialog<'a>(app: &'a App, open: &'a Dialog) -> Element<'a, Message> {
    match open {
        Dialog::Create { joining, name, link, busy, error } => {
            create(app, *joining, name, link, *busy, error.as_deref())
        }
        Dialog::Invite {
            group, link_tab, filter, chosen, pending, link, options, life, uses, picking, busy,
        } => {
            let Some(group) = app.chats.group(*group) else { return Space::new().into() };
            let body = if *link_tab {
                invite_link(link, *options, *life, *uses, *picking)
            } else {
                direct_invite(app, group, filter, chosen, pending, *busy)
            };
            let content = column![
                tabs(t!("Invite Link"), t!("Direct Invite"), !*link_tab, |direct| Message::InviteTab(
                    !direct
                )),
                column![
                    text(t!("Invite to {name}", name = group.name))
                        .size(13)
                        .font(bold())
                        .color(theme::TEXT),
                    body,
                ]
                .spacing(16)
                .height(if *link_tab { Shrink } else { Fill })
                .padding(Padding::new(20.0).top(18.0)),
            ];
            if *link_tab {
                frame(content.into(), 600.0)
            } else {
                // Direct Invite stands tall, its list down to the buttons.
                large_frame(content.height(Fill).into(), iced::Size::new(600.0, 640.0))
            }
        }
        Dialog::CreateChannel { name, everyone, picking, busy, .. } => {
            create_channel(app, name, *everyone, *picking, *busy, None, None)
        }
        Dialog::ChannelSettings { group, channel, was, name, everyone, picking, busy, error } => {
            let delete = Message::AskDeleteChannel(*group, *channel);
            let settings = Some((was.as_str(), delete));
            create_channel(app, name, *everyone, *picking, *busy, settings, error.as_deref())
        }
        Dialog::DeleteChannel { name, busy, error, .. } => {
            delete_channel(name, *busy, error.as_deref())
        }
        Dialog::MessageOfTheDay { busy, .. } => message_of_the_day(app, *busy),
        Dialog::Suggest { group, filter, chosen, busy, error } => {
            let Some(group) = app.chats.group(*group) else { return Space::new().into() };
            suggest_members(app, group, filter, chosen, *busy, error.as_deref())
        }
        Dialog::SuggestNote { name, busy, error, .. } => {
            suggest_note(app, name, *busy, error.as_deref())
        }
        Dialog::GroupSettings(settings) => super::group_settings::view(app, settings),
        Dialog::DeleteGroup { name, typed, busy, .. } => delete_group(name, typed, *busy),
        Dialog::Invitation { invitation } => super::group_invite::dialog(app, *invitation)
            .unwrap_or_else(|| Space::new().into()),
        other => super::multichat::dialog(app, other)
            .or_else(|| super::group_menu::dialog(app, other))
            .unwrap_or_else(|| Space::new().into()),
    }
}

fn create<'a>(
    app: &'a App,
    joining: bool,
    name: &'a str,
    link: &'a str,
    busy: bool,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let error = error.map(|why| text(why).size(12).color(theme::ERROR));
    let body: Element<'a, Message> = if joining {
        let ready = !busy && !link.trim().is_empty();
        column![
            column![
                label(t!("Invite Link")),
                field(t!("Enter an invite link"), link, Message::GroupLink, Some(Message::SubmitGroup)),
            ]
            .spacing(8),
            error,
            Space::new().height(70),
            foot(t!("Join Group").to_owned(), ready.then_some(Message::SubmitGroup)),
        ]
        .spacing(14)
        .into()
    } else {
        let picture = container(center(icon(Icon::People, 56, theme::ON_ACCENT)))
            .width(100)
            .height(100)
            .style(|_| container::Style {
                background: Some(theme::ACCENT.into()),
                border: border::rounded(2),
                ..container::Style::default()
            });
        let avatar = column![
            label(t!("Avatar")),
            picture,
            container(text(t!("Select")).size(12).color(theme::TEXT_SOFT)).center_x(100),
        ]
        .spacing(8)
        .width(100);
        let ready = !busy && !name.trim().is_empty();
        let fields = column![
            label(t!("Name (required)")),
            field(
                t!("Enter a name for your group"),
                name,
                Message::GroupName,
                ready.then_some(Message::SubmitGroup)
            ),
            Space::new().height(6),
            label(t!("Description")),
            description(app, t!("Tell us what your group is about")),
            error,
        ]
        .spacing(8)
        .width(Fill);
        column![
            row![avatar, fields].spacing(20),
            Space::new().height(14),
            foot(t!("Create Group").to_owned(), ready.then_some(Message::SubmitGroup)),
        ]
        .spacing(10)
        .into()
    };
    let content = column![
        tabs(t!("Create Group"), t!("Join Group"), joining, Message::GroupTab),
        container(body).padding(Padding::new(20.0).top(18.0)),
    ];
    frame(content.into(), 600.0)
}

/// Who may be invited: the friends, those invited already and members
/// greyed.
fn direct_invite<'a>(
    app: &'a App,
    group: &'a Group,
    filter: &'a str,
    chosen: &'a std::collections::BTreeSet<u64>,
    pending: &'a std::collections::BTreeSet<u64>,
    busy: bool,
) -> Element<'a, Message> {
    let wanted = filter.trim().to_lowercase();
    let mut list = column![].spacing(2);
    let mut friends: Vec<_> = app.friends.iter().flatten().collect();
    friends.sort_by_key(|friend| friend.name().to_lowercase());
    for friend in friends {
        let Ok(account) = friend.id.parse::<u64>() else { continue };
        let name = social::shown_name(app, friend);
        if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
            continue;
        }
        let member = group.members.iter().any(|member| member.account == account);
        let invited = pending.contains(&account);
        if member || invited {
            // Greyed, and not to be chosen.
            let why = if member { t!("Already a member") } else { t!("Invite pending") };
            let line = row![
                social::faded_picture(app, account, 32.0),
                text(format!("{name} - {why}")).size(13).color(NAME_DISABLED),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            list = list.push(container(line).padding([4, 6]).width(Fill));
            continue;
        }
        let picture = social::avatar_picture(app, account, 32.0, Badge::None, None);
        let on = chosen.contains(&account);
        let check = on.then(|| icon(Icon::Check, 12, CHECK));
        let line = row![picture, text(name).size(13).color(NAME_SHOWN).width(Fill), check]
            .spacing(8)
            .align_y(Alignment::Center);
        let item = button(line)
            .width(Fill)
            .padding([4, 6])
            .style(move |theme, status| {
                let mut style = theme::social_item(theme, status);
                if on {
                    style.background = Some(CHOSEN.into());
                }
                style
            })
            .on_press(Message::InviteToggle(account));
        list = list.push(item);
    }
    let count = chosen.len();
    let go = tn!(count, "Send 1 Invite", "Send {count} Invites");
    column![
        field(t!("Friend Filter"), filter, Message::InviteFilter, None),
        rule(),
        scrollable(list).style(theme::scroll_bar).height(Fill),
        foot(go, (count > 0 && !busy).then_some(Message::SendInvites)),
    ]
    .spacing(12)
    .height(Fill)
    .into()
}

/// The time left, as "23:59:59".
pub(super) fn time_left(until: u64) -> String {
    let left = until.saturating_sub(crate::app::unix_now());
    format!("{:02}:{:02}:{:02}", left / 3600, left / 60 % 60, left % 60)
}

fn invite_link<'a>(
    link: &'a InviteLink,
    options: bool,
    life: usize,
    uses: usize,
    picking: Option<LinkPick>,
) -> Element<'a, Message> {
    let (url, about): (String, Element<'a, Message>) = match link {
        InviteLink::Loading => (String::new(), label(t!("Loading..."))),
        InviteLink::Failed => (
            String::new(),
            text(t!("The invite link could not be made.")).size(12).color(theme::ERROR).into(),
        ),
        InviteLink::Ready { url, expires, uses_left } => {
            let expires = expires.map_or(t!("Never").to_owned(), time_left);
            let uses = uses_left.map_or(t!("Unlimited").to_owned(), |n| n.to_string());
            (
                url.clone(),
                row![label(t!("Expires: {expires}", expires = expires)), label(t!("Remaining Uses: {uses}", uses = uses))]
                    .spacing(20)
                    .into(),
            )
        }
    };
    let shown = text_input("", &url).size(11).padding([8, 8]).style(box_field);
    let copy = button(center(text(t!("Copy")).size(13).font(bold())))
        .width(crate::fit::width(88.0, [t!("Copy")], 13.0, bold()))
        .height(38)
        .padding(0)
        .style(theme::primary)
        .on_press_maybe(matches!(link, InviteLink::Ready { .. }).then_some(Message::CopyInviteLink));
    // The arrow points down while the options show.
    let arrow = if options { Icon::ChevronDown } else { Icon::ChevronRight };
    let more = button(
        row![icon(arrow, 8, theme::TEXT), label(t!("Link Options"))]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(|_, _| button::Style::default())
    .on_press(Message::LinkOptions(!options));
    let choices = options.then(|| {
        let list = |which: LinkPick,
                    title: &'static str,
                    chosen: usize,
                    all: &[(&'static str, Option<u64>)],
                    choose: fn(usize) -> Message| {
            let open = picking == Some(which);
            let toggle = Message::LinkPicking((!open).then_some(which));
            let entries =
                all.iter().enumerate().map(|(at, (words, _))| ((*words).to_owned(), choose(at)));
            column![
                label(title),
                dropdown(
                    all[chosen].0.to_owned(),
                    open,
                    toggle,
                    Message::LinkPicking(None),
                    entries.collect(),
                    150.0,
                ),
            ]
            .spacing(8)
            .width(150)
        };
        let lives: Vec<_> = crate::chat::LINK_LIVES
            .iter()
            .map(|(words, life)| (crate::tr::text(words), *life))
            .collect();
        let counts: Vec<_> = crate::chat::LINK_USES
            .iter()
            .map(|(words, count)| (crate::tr::text(words), count.map(u64::from)))
            .collect();
        let generate = button(center(text(t!("Generate New Link")).size(13).font(bold())))
            .width(Shrink)
            .height(32)
            .padding([0, 26])
            .style(theme::primary)
            .on_press_maybe(
                (!matches!(link, InviteLink::Loading)).then_some(Message::GenerateLink),
            );
        let manage = button(text(t!("Manage Links")).size(12).color(theme::TEXT))
            .padding([2, 0])
            .style(theme::quiet_link)
            .on_press(Message::ManageLinks);
        column![
            row![
                list(LinkPick::Expires, t!("Expires After"), life, &lives, Message::LinkLife),
                list(LinkPick::Uses, t!("Number of Uses"), uses, &counts, Message::LinkUses),
                generate,
            ]
            .spacing(8)
            .align_y(Alignment::End),
            manage,
        ]
        .spacing(12)
    });
    column![
        label(t!("Share this link to invite people to your group")),
        row![shown, copy].spacing(8).align_y(Alignment::Center),
        about,
        rule(),
        more,
        choices,
    ]
    .spacing(10)
    .padding(Padding::ZERO.bottom(8.0))
    .into()
}

/// "Create Channel", or with `settings` "Channel Settings - <name>" of
/// the channel by that name.
fn create_channel<'a>(
    app: &'a App,
    name: &'a str,
    everyone: bool,
    picking: bool,
    busy: bool,
    settings: Option<(&'a str, Message)>,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    const ALL: &str = mark!("All Members");
    const LEADERS: &str = mark!("Leaders and Moderators");
    let ready = !busy && !name.trim().is_empty();
    let shown = crate::tr::text(if everyone { ALL } else { LEADERS });
    let choices = vec![
        (crate::tr::text(ALL).to_owned(), Message::ChannelEveryone(true)),
        (crate::tr::text(LEADERS).to_owned(), Message::ChannelEveryone(false)),
    ];
    let pick = dropdown(
        shown.to_owned(),
        picking,
        Message::ChannelPicking(!picking),
        Message::ChannelPicking(false),
        choices,
        560.0,
    );
    let (title, go, submit) = match &settings {
        Some((was, _)) => (t!("Channel Settings - {was}", was = was), t!("Save"), Message::SaveChannel),
        None => (t!("Create Channel").to_owned(), t!("Create Channel"), Message::SubmitChannel),
    };
    let ready = ready.then_some(submit);
    let settings_open = settings.is_some();
    let foot = match settings {
        Some((_, delete)) => foot_with(go.to_owned(), ready.clone(), Some(delete_link(delete))),
        None => foot(go.to_owned(), ready.clone()),
    };
    let content = column![
        container(text(title).size(15).font(bold()).color(theme::TEXT))
            .padding(Padding::ZERO.top(4.0)),
        rule(),
        error.map(refusal),
        column![
            label(t!("Name (required)")),
            field(
                t!("Enter a name for your channel"),
                name,
                Message::ChannelName,
                ready.clone()
            ),
        ]
        .spacing(8),
        column![label(t!("Description")), description(app, t!("Enter a description of what your channel is about"))]
            .spacing(8),
        column![label(t!("Who can see this channel?")), pick].spacing(8),
        // Channel Settings stands taller, with room above its buttons.
        crate::elastic::elastic(if settings_open { 190.0 } else { 10.0 }),
        foot,
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), 600.0)
}

/// Official: `.SuggestMemberBody .filterListItem--battleTag`, `#ffffffb8`.
const SUGGEST_NAME: Shade = Shade::rgba(0xff, 0xff, 0xff, 0xb8 as f32 / 255.0);
/// Official: `.suggest-note-modal .bTag`, `@blue-light`, `#82c5ff`.
const SUGGESTED_NAME: Shade = Shade::rgb(0x82, 0xc5, 0xff);
/// How big "Suggest a Member" is, as the official one: its list with the
/// filter `.SuggestableMembers` `height: 388px`. Less in a shorter window,
/// where the list gives way.
const SUGGEST_SIZE: iced::Size = iced::Size::new(600.0, 478.0);

/// The heading of the suggestion dialogs: a title, and a line under it.
fn suggest_heading<'a>(title: String, under: Element<'a, Message>) -> Element<'a, Message> {
    column![text(title).size(15).font(bold()).color(theme::TEXT), under].spacing(2).into()
}

/// "Suggest a Member to <group>": the friends not in the group, any of
/// them to be chosen, as the official `SuggestMemberCreate`.
fn suggest_members<'a>(
    app: &'a App,
    group: &'a Group,
    filter: &'a str,
    chosen: &'a std::collections::BTreeSet<u64>,
    busy: bool,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let wanted = filter.trim().to_lowercase();
    // Official: friends who are not members, by BattleTag.
    let mut friends: Vec<_> = app.friends.iter().flatten().collect();
    friends.sort_by_key(|friend| friend.battle_tag.to_lowercase());
    let mut list = column![].spacing(2);
    for friend in friends {
        let Ok(account) = friend.id.parse::<u64>() else { continue };
        if group.members.iter().any(|member| member.account == account) {
            continue;
        }
        let name = social::shown_name(app, friend);
        if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
            continue;
        }
        let picture = social::avatar_picture(app, account, 28.0, Badge::None, None);
        let on = chosen.contains(&account);
        let check = on.then(|| icon(Icon::Check, 14, CHECK));
        let line = row![picture, text(name).size(14).color(SUGGEST_NAME).width(Fill), check]
            .spacing(8)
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
            .on_press(Message::SuggestToggle(account));
        list = list.push(item);
    }
    let under = text(t!("Select friends to suggest")).size(14).color(theme::TEXT).into();
    let content = column![
        suggest_heading(t!("Suggest a Member to {name}", name = group.name), under),
        rule(),
        error.map(refusal),
        field(t!("Friend Filter"), filter, Message::SuggestFilter, None),
        rule(),
        scrollable(list).style(theme::scroll_bar).height(Fill),
        foot(t!("Suggest").to_owned(), (!chosen.is_empty() && !busy).then_some(Message::SendSuggestions)),
    ]
    .spacing(14)
    .height(Fill)
    .padding(Padding::new(24.0).top(20.0).bottom(16.0));
    large_frame(content.into(), SUGGEST_SIZE)
}

/// "Add a Note": what the leaders should know of the one friend suggested,
/// up to 100 characters, as the official `SuggestNoteCreate`.
fn suggest_note<'a>(app: &'a App, name: &'a str, busy: bool, error: Option<&'a str>) -> Element<'a, Message> {
    let short = name.split('#').next().unwrap_or_default();
    let (before, after) =
        crate::tr::around(t!("Anything the group leader should know about {name}?"), "name");
    let under: iced::widget::text::Rich<'a, (), Message> = iced::widget::rich_text![
        iced::widget::span(before),
        iced::widget::span(short.to_owned()).color(SUGGESTED_NAME),
        iced::widget::span(after),
    ]
    .size(13)
    .color(theme::TEXT);
    let field = text_editor(&app.dialog_text)
        .id(DIALOG_FIELD)
        .placeholder(t!("Type a message…"))
        .height(64)
        .size(12)
        .padding(Padding::new(8.0).right(28.0).bottom(18.0))
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_action(Message::DialogEdit)
        .style(|_, status| text_editor::Style {
            background: match status {
                text_editor::Status::Active => BOX.into(),
                _ => BOX_HOVER.into(),
            },
            border: iced::Border {
                color: match status {
                    text_editor::Status::Focused { .. } => theme::TEXT.get(),
                    _ => BOX.get(),
                },
                width: 1.0,
                radius: 2.0.into(),
            },
            placeholder: theme::TEXT_SOFT.get(),
            value: theme::TEXT.get(),
            selection: theme::ACCENT.get(),
        });
    // The smiley in the box's corner, the count at its foot.
    let smiley = container(icon(Icon::Smiley, 14, theme::TEXT)).align_right(Fill).padding([7, 8]);
    let written = app.dialog_text.text();
    let written = written.strip_suffix('\n').unwrap_or(&written).chars().count();
    let count = container(
        text(format!("{written} / {}", crate::chat::NOTE_LIMIT)).size(10).color(theme::TEXT),
    )
    .align_right(Fill)
    .align_bottom(64)
    .padding([4, 8]);
    let go = button(center(text(t!("Suggest")).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::primary)
        .on_press_maybe((!busy).then_some(Message::SubmitSuggestNote));
    let cancel = button(center(text(t!("Cancel")).size(13).font(bold())))
        .width(crate::fit::width(100.0, [t!("Cancel")], 13.0, bold()))
        .height(32)
        .padding(0)
        .style(theme::social_button)
        .on_press(Message::CloseChatDialog);
    let content = column![
        suggest_heading(t!("Add a Note").to_owned(), under.into()),
        rule(),
        error.map(refusal),
        stack![field, smiley, count],
        row![go, cancel].spacing(8),
        // Official: `.button-wrapper`, `margin-bottom: 28px`, in a box
        // taller than what it holds.
        crate::elastic::elastic(88.0),
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(24.0).bottom(0.0));
    frame(content.into(), 400.0)
}
