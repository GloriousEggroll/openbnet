// SPDX-License-Identifier: GPL-3.0-or-later
//! The menu under a group's name in the "Chats and Groups" window, and its
//! dialogs, as in the official client: notification and privacy settings,
//! reporting the group, and leaving it, the owner by giving it away first.

use iced::widget::{Space, button, center, column, container, row, scrollable, stack, text};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink, border};

use super::bold;
use super::group::{BOX, BOX_HOVER, DIALOG, TAB_LINE, field, foot, frame, label, large_frame, rule};
use super::icons::{Icon, icon};
use super::social::{self, Badge, menu_entry, menu_panel};
use crate::app::{App, Message};
use crate::chat::{Group, Notifications, Notify};
use crate::popup::{Width, popup};
use crate::look::Shade;
use crate::theme;
use openbnet_social::report::Reason;

/// How wide the menu under a group's name is.
pub(super) const MENU_WIDTH: f32 = 150.0;

/// "Notification Settings" and "Transfer Ownership": as large as the
/// official ones, or less where the window is smaller.
const LARGE: iced::Size = iced::Size::new(548.0, 640.0);
/// "Privacy Settings" and "Leave Group".
const SMALL_WIDTH: f32 = 365.0;
/// "Report <group>", across most of the window.
const REPORT_WIDTH: f32 = 700.0;

/// Official: `.notification-settings-header`, `.notification-settings-row`,
/// a border of `#ffffff1f`; also `.filter-list .filter-body`,
/// `--blz-white-opacity-12`.
const TABLE_LINE: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.12);
/// The channels' part of the table: `th width="55%"` of it, the three
/// columns 15% each.
const CHANNEL_COLUMN: f32 = 242.0;
const CHOICE_COLUMN: f32 = 66.0;
/// Official: `.bn-radio-standin`, `#ffffff0f`; under the pointer
/// `#ffffff1f`.
const RADIO: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.06);
const RADIO_HOVER: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.12);
/// Official: `dot-blue.svg`, "Blue-500", `#148EFF`.
const RADIO_DOT: Shade = Shade::rgb(0x14, 0x8e, 0xff);
/// Official: `.notification-settings.disabled .bn-radio-label`,
/// `.channel-column`, `opacity: .4`.
const DISABLED_OPACITY: f32 = 0.4;
/// Official: `.filter-list li`, `--blz-white-opacity-72`; chosen or under
/// the pointer `#fff`.
const MEMBER_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: `.filter-list li:hover`, `#ffffff0d`; `li.active`,
/// `#ffffff1a`.
const MEMBER_HOVER: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.05);
const MEMBER_CHOSEN: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.10);
/// Official: `checked-green.svg`, `#7ED321`.
const CHOSEN_CHECK: Shade = Shade::rgb(0x7e, 0xd3, 0x21);

/// The menu under a group's name: what anyone may do, and what only those
/// who run it may.
pub(super) fn menu<'a>(group: &Group) -> Element<'a, Message> {
    let line = || -> Element<'a, Message> {
        container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
            .padding([5, 6])
            .into()
    };
    let id = group.id;
    let mut entries = Vec::new();
    if group.moderates() {
        entries.push(menu_entry(t!("Invite to Group..."), false, Some(Message::InviteMembers(id))));
        entries.push(line());
    } else {
        // Official: a member who may not invite suggests instead.
        entries.push(menu_entry(t!("Suggest to Group"), false, Some(Message::SuggestMembers(id))));
        entries.push(line());
    }
    if group.moderates() {
        entries.push(menu_entry(t!("Group Settings"), false, Some(Message::OpenGroupSettings(id))));
    }
    entries.push(menu_entry(t!("Notification Settings"), false, Some(Message::OpenNotifications(id))));
    entries.push(menu_entry(t!("Privacy Settings"), false, Some(Message::OpenPrivacy(id))));
    entries.push(line());
    entries.push(menu_entry(t!("Report Group"), false, Some(Message::ReportGroup(id))));
    entries.push(menu_entry(t!("Leave Group"), false, Some(Message::LeaveGroup(id))));
    menu_panel(entries)
}

/// The choices under a channel's bell. Official:
/// `.channel-notifications-dropdown`, `min-width: 170px`,
/// `max-width: 250px`; as wide as its heading needs between those.
pub(super) fn bell_menu_width(channel: &str, chat: bool) -> f32 {
    // A character of 14px text, with room to spare: the font the desktop
    // gives may be wider than the one tests draw with. The heading has
    // `padding: 0 16px` on both sides, the link 10px and 5px, and the
    // edges 2px.
    let wide = |words: &str, padding: f32| words.chars().count() as f32 * 8.2 + padding + 4.0;
    let heading = wide(&bell_heading(channel, chat), 32.0);
    // The push checkbox: its box, 8px, and its words.
    let last = if chat { wide(t!("Mobile Push Notifications"), 50.0) } else { wide(t!("Manage group notifications"), 30.0) };
    heading.max(last).clamp(170.0, 320.0)
}

/// Official: `group.notification.setting.dropdown.header`, or for a chat
/// of several friends `…header.multichat`, which names nothing.
fn bell_heading(channel: &str, chat: bool) -> String {
    if chat { t!("Notifications").to_owned() } else { t!("Notifications for {channel}", channel = channel) }
}

/// Official: `.bn-dropdown .menu`, `--blz-grey-500`.
const BELL_MENU: Shade = Shade::rgb(0x1a, 0x1c, 0x23);
/// Official: `.bn-dropdown`, `border: 1px solid #000`.
const BELL_MENU_EDGE: Shade = Shade::rgb(0, 0, 0);
/// Official: `.bn-dropdown .menu`, `box-shadow: 0 0 0 1px
/// var(--blz-white-opacity-12) inset`; also `.item.divider`,
/// `--blz-white-opacity-12`.
const BELL_MENU_LINE: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.12);
/// Official: `.bn-dropdown .menu`, `box-shadow: 0 5px 10px #000000bf`.
const BELL_MENU_SHADOW: Shade = Shade::rgba(0, 0, 0, 0.75);
/// Official: `.bn-dropdown .menu`, `--blz-white-opacity-72`; also
/// `.bn-radio-label-text` and `.pseudo-link`, `#ffffffb8`.
const BELL_MENU_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: `.bn-dropdown .item:hover`, `--blz-white-opacity-06`, and
/// `#fff` text (`.pseudo-link:hover` too).
const BELL_ITEM_HOVER: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.06);

/// What a channel's bell offers, as the official client's
/// `channelNotificationsDropdown`: "Notifications for <channel>", what that
/// channel notifies of, and a way to all of the group's settings. For a
/// chat of several friends (`push` given: whether its "Mobile Push
/// Notifications" is on), "Notifications" and that checkbox instead.
pub(super) fn bell_menu<'a>(
    group: u64,
    channel: u64,
    name: &str,
    shown: Notify,
    push: Option<bool>,
) -> Element<'a, Message> {
    let divider = || -> Element<'a, Message> {
        // Official: `.bn-dropdown .item.divider`, `margin: 6px 0`.
        container(container(Space::new().width(Fill).height(1)).style(|_| container::Style {
            background: Some(BELL_MENU_LINE.into()),
            ..container::Style::default()
        }))
        .padding([6, 0])
        .into()
    };
    // Official: `.bn-dropdown .item`, `padding: 0 10px`, lit under the
    // pointer.
    let item = |content: Element<'a, Message>, press: Message| -> Element<'a, Message> {
        button(content)
            .width(Fill)
            .padding([0, 10])
            .style(|_, status| {
                let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: lit.then(|| BELL_ITEM_HOVER.into()),
                    text_color: if lit { Color::WHITE } else { BELL_MENU_TEXT.get() },
                    ..button::Style::default()
                }
            })
            .on_press(press)
            .into()
    };
    // Official: `.bn-radio-standin`, 20px round, `#ffffff0f`; the chosen
    // one with `dot-blue.svg` at 10px.
    let choice = |label: &'static str, notify: Notify| -> Element<'a, Message> {
        let dot = (shown == notify).then(|| {
            container(Space::new().width(10).height(10)).style(|_| container::Style {
                background: Some(RADIO_DOT.into()),
                border: border::rounded(5),
                ..container::Style::default()
            })
        });
        let mark = container(center(dot)).width(20).height(20).style(|_| container::Style {
            background: Some(RADIO.into()),
            border: border::rounded(10),
            ..container::Style::default()
        });
        // Official: `.channel-notifications-dropdown li.item
        // .bn-radio-label`, `margin: 8px 16px 8px 0`; the label 14px, 8px
        // from the circle.
        let line = row![mark, text(label).size(14)].spacing(8).align_y(Alignment::Center);
        item(
            container(line).padding(Padding::ZERO.top(8.0).bottom(8.0).right(16.0)).into(),
            Message::BellNotify(group, channel, notify),
        )
    };
    // Official: `.notifications-header`, 14px, `margin: 8px 0`,
    // `padding: 0 16px`, cut off where it ends.
    let heading = container(
        text(bell_heading(name, push.is_some())).size(14).color(BELL_MENU_TEXT).wrapping(text::Wrapping::None),
    )
    .width(Fill)
    .clip(true)
    .padding([8, 16]);
    // Official: `.pseudo-link`, `padding: 0 5px`, in a 30px line.
    let manage = container(text(t!("Manage group notifications")).size(14).wrapping(text::Wrapping::None))
        .height(30)
        .padding([0, 5])
        .align_y(Alignment::Center);
    let last = match push {
        None => item(manage.into(), Message::OpenNotifications(group)),
        // Official: a `phx-checkbox`, "Mobile Push Notifications".
        Some(on) => {
            let mark = container(on.then(|| icon(Icon::Check, 10, Color::WHITE)))
                .width(16)
                .height(16)
                .center_x(16)
                .center_y(16)
                .style(move |_| container::Style {
                    background: Some(if on { RADIO_DOT } else { RADIO }.into()),
                    border: border::rounded(2),
                    ..container::Style::default()
                });
            let line = row![mark, text(t!("Mobile Push Notifications")).size(14).wrapping(text::Wrapping::None)]
                .spacing(8)
                .align_y(Alignment::Center);
            item(container(line).padding([7, 6]).into(), Message::PushNotify(group))
        }
    };
    let entries = column![
        heading,
        divider(),
        choice(t!("All"), Notify::All),
        choice(t!("Mentions Only"), Notify::Mentions),
        choice(t!("None"), Notify::Nothing),
        divider(),
        last,
    ];
    // Official: `.bn-dropdown .menu`, `padding: 8px 0`, inside a black
    // edge.
    let inner = container(entries).width(Fill).padding([8, 1]).style(|_| container::Style {
        background: Some(BELL_MENU.into()),
        border: border::width(1).color(BELL_MENU_LINE),
        ..container::Style::default()
    });
    container(inner)
        .width(Fill)
        .padding(1)
        .style(|_| container::Style {
            background: Some(BELL_MENU_EDGE.into()),
            shadow: iced::Shadow {
                color: BELL_MENU_SHADOW.get(),
                offset: iced::Vector::new(0.0, 5.0),
                blur_radius: 10.0,
            },
            ..container::Style::default()
        })
        .into()
}

/// A dialog's title and the line under it.
fn heading<'a>(words: String) -> Element<'a, Message> {
    column![
        container(text(words).size(15).font(bold()).color(theme::TEXT))
            .padding(Padding::ZERO.top(4.0)),
        rule(),
    ]
    .spacing(16)
    .into()
}

/// `color`, as faded as a disabled part of the table.
fn faded(color: Color, enabled: bool) -> Color {
    if enabled { color } else { color.scale_alpha(DISABLED_OPACITY) }
}

/// A round choice: a faint circle, with a blue dot when chosen.
fn radio<'a>(chosen: bool, press: Option<Message>, width: f32) -> Element<'a, Message> {
    let enabled = press.is_some();
    let dot = chosen.then(|| {
        container(Space::new().width(7).height(7)).style(move |_| container::Style {
            background: Some(faded(RADIO_DOT.get(), enabled).into()),
            border: border::rounded(3.5),
            ..container::Style::default()
        })
    });
    let mark = button(center(dot))
        .width(14)
        .height(14)
        .padding(0)
        .style(move |_, status| button::Style {
            background: Some(
                faded(
                    if matches!(status, button::Status::Hovered) { RADIO_HOVER.get() } else { RADIO.get() },
                    enabled,
                )
                .into(),
            ),
            border: border::rounded(7),
            ..button::Style::default()
        })
        .on_press_maybe(press);
    container(mark).center_x(width).into()
}

/// "Notification Settings for <group>": whether the group notifies at all,
/// and of what in each channel.
fn notifications<'a>(group: &'a Group, settings: &'a Notifications, busy: bool) -> Element<'a, Message> {
    let enabled = settings.enabled;
    let check = iced::widget::checkbox(enabled)
        .label(t!("Enable notifications for this group"))
        .text_size(12)
        .size(15)
        .spacing(8)
        .on_toggle(Message::NotificationsEnabled);
    // The headings set every channel at once, as in the official client.
    let column_width =
        crate::fit::width(CHOICE_COLUMN, Notify::ALL.map(Notify::name), 13.0, iced::Font::DEFAULT);
    let heading_of = |notify: Notify| -> Element<'a, Message> {
        let words = text(notify.name()).size(13).color(theme::TEXT);
        let words = button(words)
            .padding([0, 4])
            .style(theme::bare)
            .on_press_maybe(enabled.then_some(Message::ChannelNotify(None, notify)));
        container(words).center_x(column_width).into()
    };
    let shade = faded(theme::TEXT.get(), enabled);
    let underlined = |content: Element<'a, Message>| -> Element<'a, Message> {
        column![content, container(Space::new().width(Fill).height(1)).style(|_| container::Style {
            background: Some(TABLE_LINE.into()),
            ..container::Style::default()
        })]
        .into()
    };
    let mut head = row![text(t!("Channel")).size(13).color(shade).width(CHANNEL_COLUMN)];
    for notify in Notify::ALL {
        head = head.push(heading_of(notify));
    }
    let mut table = column![underlined(container(head.align_y(Alignment::Center)).padding(Padding::ZERO.bottom(7.0)).into())];
    for channel in &group.channels {
        let shown = settings.of(channel.id);
        let mut line = row![text(&channel.name).size(12).color(shade).width(CHANNEL_COLUMN)];
        for notify in Notify::ALL {
            let press = enabled.then_some(Message::ChannelNotify(Some(channel.id), notify));
            line = line.push(radio(shown == notify, press, column_width));
        }
        table = table.push(underlined(
            container(line.align_y(Alignment::Center)).height(30).align_y(Alignment::Center).into(),
        ));
    }
    let table = container(table).width(CHANNEL_COLUMN + 3.0 * column_width);
    let content = column![
        heading(t!("Notification Settings for {name}", name = group.name)),
        column![check, scrollable(table).style(theme::scroll_bar).height(Fill)].spacing(8),
        foot(t!("Save").to_owned(), (!busy).then_some(Message::SaveNotifications)),
    ]
    .spacing(16)
    .height(Fill)
    .padding(Padding::new(20.0).top(18.0));
    large_frame(content.into(), LARGE)
}

/// One button at the foot of a dialog, under a line.
fn lone_foot<'a>(go: &'static str, press: Option<Message>) -> Element<'a, Message> {
    let go = button(center(text(go).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::primary)
        .on_press_maybe(press);
    column![rule(), go].spacing(16).into()
}

/// "Privacy Settings - <group>": what members who are not friends may see
/// and do. Each change is saved at once; "Done" only closes.
fn privacy<'a>(group: &'a Group, saved: bool) -> Element<'a, Message> {
    let choice = |words: &'static str, on: bool, toggle: fn(bool) -> Message| {
        iced::widget::checkbox(on).label(words).text_size(12).size(15).spacing(8).on_toggle(toggle)
    };
    let saved = saved.then(|| {
        row![
            text(t!("Changes saved")).size(12).color(theme::TEXT),
            icon(Icon::Check, 12, CHOSEN_CHECK),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
    });
    let done = lone_foot(t!("Done"), Some(Message::CloseChatDialog));
    let done = stack![
        done,
        container(saved).width(Fill).height(Fill).align_right(Fill).align_bottom(Fill).padding([8, 0])
    ];
    let content = column![
        heading(t!("Privacy Settings - {name}", name = group.name)),
        column![
            label(t!("Allow non-friend group members to:")),
            column![
                choice(t!("See what game I’m playing"), group.privacy.game, Message::PrivacyGame),
                choice(t!("Whisper Me"), group.privacy.whisper, Message::PrivacyWhisper),
            ]
            .spacing(8),
        ]
        .spacing(10),
        crate::elastic::elastic(130.0),
        done,
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), SMALL_WIDTH)
}

/// What the box of "Report <group>" asks for, by the reason chosen.
fn report_hint(reason: Option<Reason>) -> &'static str {
    match reason {
        None => "",
        Some(Reason::Spam) => {
            t!("Please enter a description of how the player is spamming you (repeated messaging, \
             sending multiple invites, etc.)")
        }
        Some(Reason::Harassment) => t!("Please leave a comment to help specify the type of harassment."),
        Some(Reason::Inappropriate) => t!("Additional comments (Optional)"),
    }
}

/// "Report <group>": a reason from a list and what happened.
fn report<'a>(
    app: &'a App,
    name: &'a str,
    reason: Option<Reason>,
    picking: bool,
    sending: bool,
) -> Element<'a, Message> {
    let chosen = reason.map_or(t!("Select a Reason"), |reason| crate::tr::text(reason.name()));
    let pick = button(
        row![
            text(chosen).size(12).color(theme::TEXT).width(Fill),
            icon(Icon::ChevronDown, 11, theme::TEXT),
        ]
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(24)
    .padding([0, 6])
    .style(|_, status| button::Style {
        background: Some(
            if matches!(status, button::Status::Hovered) { BOX_HOVER } else { BOX }.into(),
        ),
        border: border::rounded(2),
        ..button::Style::default()
    })
    .on_press(Message::GroupReportPicking(!picking));
    let reasons = picking.then(|| {
        let entry = |words: &'static str, press: Option<Message>, selected: bool| {
            let mark = container(Space::new().width(2).height(18)).style(move |_| {
                container::Style {
                    background: selected.then(|| theme::ACCENT.into()),
                    ..container::Style::default()
                }
            });
            let color = if press.is_some() { theme::TEXT } else { theme::TEXT_MUTED };
            button(row![mark, text(words).size(12).color(color)].spacing(8).align_y(Alignment::Center))
                .width(Fill)
                .height(26)
                .padding([0, 6])
                .style(theme::app_menu_item)
                .on_press_maybe(press)
                .into()
        };
        let mut entries: Vec<Element<'a, Message>> =
            vec![entry(t!("Select a Reason"), None, reason.is_none())];
        for each in Reason::ALL {
            entries.push(entry(crate::tr::text(each.name()), Some(Message::GroupReportReason(each)), reason == Some(each)));
        }
        container(column(entries))
            .width(Fill)
            .padding(4)
            .style(|_| container::Style {
                background: Some(DIALOG.into()),
                border: iced::Border { color: TAB_LINE.get(), width: 1.0, radius: 2.0.into() },
                ..container::Style::default()
            })
            .into()
    });
    let pick = popup(
        pick,
        reasons,
        Width::StartAligned(REPORT_WIDTH - 40.0),
        Message::GroupReportPicking(false),
    );
    let written = iced::widget::text_editor(&app.dialog_text)
        .placeholder(report_hint(reason))
        .height(88)
        .size(12)
        .padding(8)
        .wrapping(text::Wrapping::WordOrGlyph)
        .on_action(Message::DialogEdit)
        .style(|_, status| iced::widget::text_editor::Style {
            background: match status {
                iced::widget::text_editor::Status::Active => BOX.into(),
                _ => BOX_HOVER.into(),
            },
            border: iced::Border {
                color: match status {
                    iced::widget::text_editor::Status::Focused { .. } => theme::TEXT.get(),
                    _ => BOX.get(),
                },
                width: 1.0,
                radius: 2.0.into(),
            },
            placeholder: theme::TEXT_SOFT.get(),
            value: theme::TEXT.get(),
            selection: theme::ACCENT.get(),
        });
    let small = |words: &'static str, style: fn(&iced::Theme, button::Status) -> button::Style| {
        button(center(text(words).size(12).font(bold())))
            .width(Shrink)
            .height(26)
            .padding([0, 20])
            .style(style)
    };
    let ready = reason.is_some() && !sending;
    let send = small(t!("Send Report"), theme::primary).on_press_maybe(ready.then_some(Message::SendGroupReport));
    let cancel = small(t!("Cancel"), theme::social_button).on_press(Message::CloseChatDialog);
    let content = column![
        heading(t!("Report {name}", name = name)),
        column![text(t!("REASON:")).size(10).font(bold()).color(theme::TEXT), pick].spacing(6),
        written,
        rule(),
        row![send, cancel].spacing(8),
    ]
    .spacing(14)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), REPORT_WIDTH)
}

/// A small dialog that says something and asks for one thing.
fn ask<'a>(title: &'static str, said: String, go: &'static str, press: Option<Message>) -> Element<'a, Message> {
    let content = column![
        heading(title.to_owned()),
        text(said).size(12).color(theme::TEXT),
        Space::new().height(Fill),
        foot(go.to_owned(), press),
    ]
    .spacing(16)
    .height(340)
    .padding(Padding::new(20.0).top(18.0));
    frame(content.into(), SMALL_WIDTH)
}

/// "Transfer Ownership": every other member, one to own the group.
fn transfer<'a>(
    app: &'a App,
    group: &'a Group,
    filter: &'a str,
    chosen: Option<u64>,
    busy: bool,
) -> Element<'a, Message> {
    let own = app.account.as_ref().and_then(|account| account.profile.account_id);
    let wanted = filter.trim().to_lowercase();
    let mut members: Vec<_> = group.members.iter().filter(|m| Some(m.account) != own).collect();
    members.sort_by_key(|member| member.name.to_lowercase());
    let mut list = column![].spacing(6);
    for member in members {
        let name = super::chat::friend(app, member.account)
            .and_then(|found| social::real_name(app, found))
            .map_or_else(|| member.name.clone(), |full| format!("{} ({full})", member.name));
        if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
            continue;
        }
        let on = chosen == Some(member.account);
        let badge = if member.online { Badge::Online } else { Badge::Offline };
        let picture = super::chat::picture(app, member.account, 26.0, Some(badge), DIALOG.get());
        let check = on.then(|| icon(Icon::Check, 14, CHOSEN_CHECK));
        let line = row![
            picture,
            text(name).size(13).width(Fill).wrapping(text::Wrapping::None),
            check,
        ]
        .spacing(8)
        .height(Fill)
        .align_y(Alignment::Center);
        let item = button(line)
            .width(Fill)
            .height(40)
            .padding([0, 6])
            .style(move |_, status| {
                let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if on {
                        Some(MEMBER_CHOSEN.into())
                    } else {
                        over.then(|| MEMBER_HOVER.into())
                    },
                    text_color: if on || over { theme::TEXT.get() } else { MEMBER_TEXT.get() },
                    border: border::rounded(3),
                    ..button::Style::default()
                }
            })
            .on_press(Message::TransferChoose(member.account));
        list = list.push(item);
    }
    let ready = chosen.is_some() && !busy;
    let content = column![
        heading(t!("Transfer Ownership").to_owned()),
        container(field(t!("Friend Filter"), filter, Message::TransferFilter, None))
            .padding([14, 24]),
        rule(),
        scrollable(list).style(theme::scroll_bar).height(Fill),
        foot(t!("Assign Owner").to_owned(), ready.then_some(Message::AssignOwner)),
    ]
    .spacing(16)
    .height(Fill)
    .padding(Padding::new(20.0).top(18.0));
    large_frame(content.into(), LARGE)
}

/// The dialogs of the menu under a group's name; `None` for the others.
pub(super) fn dialog<'a>(app: &'a App, open: &'a crate::chat::Dialog) -> Option<Element<'a, Message>> {
    use crate::chat::Dialog;
    let group = |id: u64| app.chats.group(id);
    let shown = match open {
        Dialog::Notifications { group: id, settings, busy } => {
            notifications(group(*id)?, settings, *busy)
        }
        Dialog::Privacy { group: id, saved } => privacy(group(*id)?, *saved),
        Dialog::Report { name, reason, picking, sending, .. } => {
            report(app, name, *reason, *picking, *sending)
        }
        Dialog::LeaveOwner { .. } => ask(
            t!("Leave Group"),
            t!("You’re the group owner, so you need to transfer ownership before leaving.")
                .to_owned(),
            t!("Transfer Ownership"),
            Some(Message::TransferOwnership),
        ),
        Dialog::TransferOwner { group: id, filter, chosen, busy } => {
            transfer(app, group(*id)?, filter, *chosen, *busy)
        }
        Dialog::Leave { name, busy, .. } => ask(
            t!("Leave Group"),
            t!("Are you sure you want to leave {name}?", name = name),
            t!("Leave"),
            (!*busy).then_some(Message::ConfirmLeave),
        ),
        Dialog::LeaveAndDelete { busy, .. } => ask(
            t!("Leave and Delete Group?"),
            t!("Leaving the group will also delete it. Are you sure you want to delete the group? \
             This can’t be undone.")
                .to_owned(),
            t!("Leave and Delete"),
            (!*busy).then_some(Message::ConfirmLeave),
        ),
        Dialog::RemoveMember { group: id, name, busy, error, .. } => {
            // Official: `groupRemoveMemberConfirmModal`, a small modal;
            // titled `group.multichat.remove.member.title` in a chat.
            let chat = group(*id).is_some_and(|found| found.multichat);
            let title = if chat { t!("Remove from Chat") } else { t!("Remove Group Member") };
            let content = column![
                heading(title.to_owned()),
                error.as_deref().map(super::group::refusal),
                text(t!("Are you sure you want to remove {name}?", name = name)).size(12).color(theme::TEXT),
                Space::new().height(Fill),
                foot(t!("Remove").to_owned(), (!*busy).then_some(Message::ConfirmRemoveMember)),
            ]
            .spacing(16)
            .height(340)
            .padding(Padding::new(20.0).top(18.0));
            frame(content.into(), SMALL_WIDTH)
        }
        Dialog::BanMember { name, busy, error, .. } => {
            super::group::ban_member(app, name, *busy, error.as_deref())
        }
        Dialog::Removed { group: name, banned, chat } => {
            // Official: the info modal, `group.kicked.confirmation.*` or
            // `group.ban.confirmation.*`, with only "Close"; in a chat of
            // several friends `group.multichat.kicked.confirmation.*`.
            let (title, said) = if *chat {
                (t!("You’ve been removed"), t!("A member removed you from {name}.", name = name))
            } else if *banned {
                (t!("You’ve been banned"), t!("A moderator has banned and removed you from {name}.", name = name))
            } else {
                (t!("You’ve been removed"), t!("A moderator has removed you from {name}.", name = name))
            };
            let close = button(center(text(t!("Close")).size(13).font(bold())))
                .width(Shrink)
                .height(32)
                .padding([0, 26])
                .style(theme::primary)
                .on_press(Message::CloseChatDialog);
            let content = column![
                heading(title.to_owned()),
                text(said).size(12).color(theme::TEXT),
                Space::new().height(Fill),
                column![rule(), close].spacing(16),
            ]
            .spacing(16)
            .height(340)
            .padding(Padding::new(20.0).top(18.0));
            frame(content.into(), SMALL_WIDTH)
        }
        _ => return None,
    };
    Some(shown)
}
