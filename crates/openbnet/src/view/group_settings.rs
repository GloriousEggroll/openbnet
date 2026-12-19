// SPDX-License-Identifier: GPL-3.0-or-later
//! "Group Settings", as in the official client: a large dialog over the
//! Chats and Groups window with its pages down the left (Profile, Members,
//! Permissions, Invite Links, and Delete Group for the owner) and the page
//! at the right.

use iced::widget::{Space, button, center, column, container, row, scrollable, stack, svg, text};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink, border};

use super::bold;
use super::group::{self, label};
use super::icons::{Icon, icon};
use super::social::Badge;
use crate::app::{App, Message};
use crate::chat::{self, Group, GroupSettings, MemberList, Section};
use crate::look::Shade;
use crate::theme;

/// How big the dialog is, as in the official client; less in a smaller
/// window.
pub const SIZE: iced::Size = iced::Size::new(770.0, 640.0);

/// Official: `.list-view .list-container`, `--blz-grey-600`, the pages'
/// column.
const NAV: Shade = Shade::rgb(0x15, 0x17, 0x1e);
/// Official: `.list-view`, `--blz-grey-500`, behind the page.
const BODY: Shade = Shade::rgb(0x1a, 0x1c, 0x23);
/// Official: `.list-view .nav-tabs>li.active a`, `#ffffff0f`, the chosen
/// page, and under the pointer.
const CHOSEN: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.06);
/// Official: `.list-view .nav-tabs>li.active a:after`, `--blz-blue-500`.
const MARK: Shade = Shade::rgb(0x14, 0x8e, 0xff);
/// Official: `.list-view .nav-tabs>li`, `#ffffffb8`; the chosen one white.
const NAV_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: `.member-tab-view.tab-view .nav-tabs li`, `#a9aeb8`.
const LIST_TEXT: Shade = Shade::rgb(0xa9, 0xae, 0xb8);
/// Official: the lines between rows, `.member-roles tr` and
/// `.permissions-table tbody tr`, `#ffffff1f`.
const ROW_LINE: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.12);
/// Official: `.member-tab-view .member-list-name`, `--blz-blue-200`.
const MEMBER_NAME: Shade = Shade::rgb(0xad, 0xd8, 0xff);
/// Official: `.member-tab-view .role-name`, `--blz-white-opacity-72`.
const ROLE_TEXT: Shade = Shade::rgba(0xff, 0xff, 0xff, 0.72);
/// Official: the check marks, `--blz-green-500`.
const CHECK: Shade = Shade::rgb(0x6c, 0xdb, 0x00);

/// The width of the pages' column, and of the lists of Members.
const NAV_WIDTH: f32 = 136.0;
const LIST_WIDTH: f32 = 126.0;
/// The width of "Role" in Members.
const ROLE_WIDTH: f32 = 150.0;
/// The width of each role's column in Permissions.
const ROLE_COLUMN: f32 = 118.0;
/// How much of an invite link shows before the dots.
const LINK_CHARS: usize = 23;

/// What each role may do, as Permissions lists it: leaders, moderators,
/// members.
const PERMISSIONS: [(&str, [bool; 3]); 12] = [
    (mark!("Edit Group Profile"), [true, false, false]),
    (mark!("Edit Message of the Day"), [true, true, false]),
    (mark!("Assign Roles"), [true, false, false]),
    (mark!("Invite Members"), [true, true, false]),
    (mark!("Create/Manage Links"), [true, true, false]),
    (mark!("Manage Pending Invites"), [true, true, false]),
    (mark!("Remove Members"), [true, true, false]),
    (mark!("Ban/Un-ban Members"), [true, false, false]),
    (mark!("Delete Member Messages"), [true, true, false]),
    (mark!("Remove Member from Voice"), [true, true, false]),
    (mark!("View/Send Messages"), [true, true, true]),
    (mark!("Use Voice Chat"), [true, true, true]),
];

/// The roles a leader may give, by name.
const ROLES: [(&str, u32); 3] = [(mark!("Leader"), 2), (mark!("Moderator"), 3), (mark!("Member"), 4)];

fn role_name(role: u32) -> &'static str {
    match role {
        1 => t!("Owner"),
        2 => t!("Leader"),
        3 => t!("Moderator"),
        _ => t!("Member"),
    }
}

fn fill(color: impl Into<Color>) -> impl Fn(&iced::Theme) -> container::Style {
    let color = color.into();
    move |_| container::Style { background: Some(color.into()), ..container::Style::default() }
}

fn line<'a>() -> Element<'a, Message> {
    container(Space::new().width(Fill).height(1)).style(fill(ROW_LINE)).into()
}

/// Cut off with dots after `chars` characters.
pub(super) fn ellipsized(words: &str, chars: usize) -> String {
    if words.chars().count() <= chars {
        return words.to_owned();
    }
    let kept: String = words.chars().take(chars).collect();
    format!("{kept}...")
}

pub(super) fn view<'a>(app: &'a App, settings: &'a GroupSettings) -> Element<'a, Message> {
    let Some(found) = app.chats.group(settings.group) else { return Space::new().into() };
    let page = match settings.section {
        Section::Profile if found.leads() => profile(app, found, settings),
        Section::Profile => read_only_profile(found),
        Section::Members => members(app, found, settings),
        Section::Permissions => permissions(),
        Section::InviteLinks => invite_links(found, settings),
    };
    let heading = container(text(t!("Group Settings")).size(15).font(bold()).color(theme::TEXT))
        .height(56)
        .align_y(Alignment::Center)
        .padding(Padding::new(0.0).left(20.0));
    let body = row![
        nav(found, settings.section),
        container(page).width(Fill).height(Fill).style(fill(BODY)),
    ]
    .height(Fill);
    // The line under the title runs the whole width.
    let content = column![heading, line(), body];
    group::large_frame(content.into(), SIZE)
}

/// An entry of a column of pages: the chosen one lit, with a blue bar at
/// its left.
fn entry<'a>(
    words: String,
    chosen: bool,
    color: Color,
    press: Message,
) -> Element<'a, Message> {
    let item = button(text(words).size(12).color(if chosen { theme::TEXT.get() } else { color }))
        .width(Fill)
        .padding([3, 12])
        .style(move |_, status| {
            let lit = chosen || matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: lit.then(|| CHOSEN.into()),
                border: border::rounded(4),
                ..button::Style::default()
            }
        })
        .on_press(press);
    let mark = container(Space::new().width(3).height(Fill)).style(move |_| container::Style {
        background: chosen.then(|| MARK.into()),
        border: border::rounded(border::left(4)),
        ..container::Style::default()
    });
    container(stack![item, mark]).height(Shrink).padding([0, 7]).into()
}

/// The pages, down the left.
fn nav<'a>(found: &Group, section: Section) -> Element<'a, Message> {
    let page = |words: &str, which: Section| {
        entry(words.to_owned(), section == which, NAV_TEXT.get(), Message::SettingsSection(which))
    };
    let mut pages = column![
        page(t!("Profile"), Section::Profile),
        page(t!("Members"), Section::Members),
        page(t!("Permissions"), Section::Permissions),
        page(t!("Invite Links"), Section::InviteLinks),
    ]
    .spacing(8);
    // Only the owner may end the group; the line stands over that alone.
    if found.role == 1 {
        let rule = container(line()).padding(Padding::new(0.0).left(25.0).right(25.0).top(2.0));
        pages = pages.push(rule);
        pages = pages.push(Space::new().height(18));
        pages = pages.push(entry(
            t!("Delete Group").to_owned(),
            false,
            NAV_TEXT.get(),
            Message::AskDeleteGroup,
        ));
    }
    container(pages)
        .width(NAV_WIDTH)
        .height(Fill)
        .padding(Padding::ZERO.top(20.0))
        .style(fill(NAV))
        .into()
}

/// Profile: the picture, the name and the description.
/// Profile for those who may not change it, as the official client shows a
/// moderator: the picture, and beside it the name and the description.
fn read_only_profile(found: &Group) -> Element<'_, Message> {
    let words = column![
        text(found.name.trim()).size(13).font(bold()).color(theme::TEXT),
        Space::new().height(40),
        text(found.description.trim()).size(12).color(theme::TEXT),
    ]
    .spacing(4)
    .width(Fill);
    row![super::chat::group_picture(100.0), words]
        .spacing(18)
        .padding(Padding::new(20.0).top(20.0))
        .into()
}

fn profile<'a>(app: &'a App, found: &'a Group, settings: &'a GroupSettings) -> Element<'a, Message> {
    let avatar = column![
        label(t!("Avatar")),
        super::chat::group_picture(100.0),
        // Not yet: choosing another picture.
        container(text(t!("Edit")).size(12).color(theme::TEXT)).center_x(100),
    ]
    .spacing(8)
    .width(100);
    let smiley = container(icon(Icon::Smiley, 14, theme::TEXT))
        .width(Fill)
        .align_right(Fill)
        .padding([7, 8]);
    let fields = column![
        label(t!("Name")),
        group::field("", &settings.name, Message::GroupSettingsName, None),
        Space::new().height(8),
        label(t!("Description")),
        stack![group::description(app, ""), smiley],
    ]
    .spacing(8)
    .width(Fill);
    let (name, description) =
        chat::profile_changes(found, &settings.name, &app.dialog_text.text());
    let changed = name.is_some() || description.is_some();
    let save = button(center(text(t!("Save Changes")).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::primary)
        .on_press_maybe((changed && !settings.busy).then_some(Message::SaveGroupProfile));
    let undo = button(center(text(t!("Undo Changes")).size(13).font(bold())))
        .width(Shrink)
        .height(32)
        .padding([0, 26])
        .style(theme::social_button)
        .on_press_maybe(changed.then_some(Message::UndoGroupProfile));
    column![
        row![avatar, fields].spacing(18),
        Space::new().height(Fill),
        group::rule(),
        row![save, undo].spacing(8),
    ]
    .spacing(16)
    .padding(Padding::new(20.0).top(18.0))
    .into()
}

/// A table's heading: its words in white.
fn heading<'a>(words: &'static str) -> Element<'a, Message> {
    text(words).size(12).color(theme::TEXT).into()
}

/// Members: the lists at the left, the chosen one at the right.
fn members<'a>(app: &'a App, found: &'a Group, settings: &'a GroupSettings) -> Element<'a, Message> {
    let lists = settings.lists.as_ref();
    let count = |list: MemberList| match list {
        MemberList::All => found.members.len(),
        MemberList::Pending => lists.map_or(0, |lists| lists.pending.len()),
        MemberList::Suggested => app.chats.suggestions.get(&found.id).map_or(0, Vec::len),
        MemberList::Ban => lists.map_or(0, |lists| lists.banned.len()),
    };
    let tab = |words: &str, which: MemberList| {
        entry(
            format!("{words} ({})", count(which)),
            settings.list == which,
            LIST_TEXT.get(),
            Message::SettingsList(which),
        )
    };
    let side = column![
        tab(t!("All"), MemberList::All),
        tab(t!("Pending"), MemberList::Pending),
        tab(t!("Suggested"), MemberList::Suggested),
        tab(t!("Ban"), MemberList::Ban),
    ]
    .spacing(8);
    let side = container(side).width(LIST_WIDTH).padding(Padding::ZERO.top(20.0));
    let names = |names: Vec<String>| -> Element<'a, Message> {
        let mut rows = column![heading(t!("Name|person")), Space::new().height(12), line()];
        for name in names {
            rows = rows.push(container(text(name).size(12).color(MEMBER_NAME)).padding([12, 0]));
            rows = rows.push(line());
        }
        rows.into()
    };
    let table: Element<'a, Message> = match settings.list {
        MemberList::All => all_members(app, found, settings),
        MemberList::Pending => names(lists.map(|lists| lists.pending.clone()).unwrap_or_default()),
        MemberList::Ban => banned(app, found, lists.map(|lists| lists.banned.as_slice()).unwrap_or_default()),
        MemberList::Suggested => suggested(app, found),
    };
    let table = scrollable(container(table).padding(Padding::new(20.0).top(20.0)))
        .style(theme::scroll_bar)
        .height(Fill);
    row![side, table].into()
}

/// Members › Ban: each banned account with the reason under its name
/// (`.ban-column`), and "Remove Ban" for those who may lift bans.
fn banned<'a>(app: &'a App, found: &'a Group, bans: &'a [crate::chat::BanRow]) -> Element<'a, Message> {
    let mut rows = column![heading(t!("Name|person")), Space::new().height(12), line()];
    for ban in bans {
        let name = super::chat::friend(app, ban.account)
            .and_then(|friend| super::social::real_name(app, friend))
            .map_or_else(|| ban.name.clone(), |full| format!("{} ({full})", ban.name));
        // Official: `group.ban.user.reason.default` when none was given.
        let reason = if ban.reason.trim().is_empty() {
            t!("No reason was provided for this member’s ban.")
        } else {
            ban.reason.as_str()
        };
        let who = column![
            text(name).size(12).color(MEMBER_NAME).wrapping(text::Wrapping::None),
            // Official: `.ban-column .ban-reason`, `--blz-white-opacity-72`.
            text(reason).size(12).color(ROLE_TEXT),
        ]
        .spacing(6);
        // Official: `phx-button` secondary, small; only with `can_remove_ban`,
        // which Permissions gives leaders ("Ban/Un-ban Members").
        let lift = found.leads().then(|| {
            button(center(text(t!("Remove Ban")).size(11).font(bold())))
                .width(Shrink)
                .height(22)
                .padding([0, 12])
                .style(theme::social_button)
                .on_press(Message::Unban(ban.account))
        });
        let picture = super::chat::picture(app, ban.account, 24.0, None, BODY.get());
        // Official: `.ban-column`, `padding: 8px 0`; the picture 10px from
        // the name, the name 20px from the button.
        rows = rows.push(
            row![picture, container(who).width(Fill).clip(true), lift]
                .spacing(10)
                .padding([8, 0])
                .align_y(Alignment::Center),
        );
        rows = rows.push(line());
    }
    rows.into()
}

/// Official: `.member-list-name`, `width: 120px`, cut short with dots.
const SUGGESTED_NAME_CHARS: usize = 17;
/// How much of a note a row shows before the dots; the whole of it is
/// under the pointer.
const NOTE_CHARS: usize = 22;

/// Members › Suggested: who members suggested, with their note, and
/// "Invite" and "Deny" for those who may invite.
fn suggested<'a>(app: &'a App, found: &'a Group) -> Element<'a, Message> {
    let mut rows = column![
        row![
            container(heading(t!("Name|person"))).width(NAME_COLUMN),
            container(heading(t!("Note"))).width(Fill),
        ],
        Space::new().height(12),
        line(),
    ];
    let suggestions = app.chats.suggestions.get(&found.id).map(Vec::as_slice).unwrap_or_default();
    for suggestion in suggestions {
        let short = suggestion.battle_tag.split('#').next().unwrap_or_default();
        let name = super::chat::friend(app, suggestion.account)
            .and_then(|friend| super::social::real_name(app, friend))
            .map_or_else(|| short.to_owned(), |full| format!("{short} ({full})"));
        let picture = super::chat::picture(app, suggestion.account, 24.0, None, BODY.get());
        let who = row![
            picture,
            text(ellipsized(&name, SUGGESTED_NAME_CHARS))
                .size(12)
                .color(MEMBER_NAME)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        // Official: the note and "Suggested by <name>" under the pointer.
        let by = suggestion.by_battle_tag.split('#').next().unwrap_or_default();
        let mut hover = String::new();
        if !suggestion.note.is_empty() {
            hover.push_str(&suggestion.note);
            hover.push_str("\n\n");
        }
        hover.push_str(&t!("Suggested by {by}", by = by));
        let hover = container(text(hover).size(12)).padding([3, 6]).max_width(260).style(theme::menu);
        // Official: `.member-list-note`, 13px, on one line.
        let note = text(ellipsized(&suggestion.note, NOTE_CHARS))
            .size(13)
            .color(ROLE_TEXT)
            .wrapping(text::Wrapping::None);
        let note = super::tip::tip(container(note).width(Fill).clip(true), hover);
        let act = |words: &'static str, style: fn(&iced::Theme, button::Status) -> button::Style, accept| {
            button(center(text(words).size(13).font(bold())))
                .width(Shrink)
                .height(28)
                .padding([0, 18])
                .style(style)
                .on_press(Message::AnswerSuggestion { suggestion: suggestion.id, accept })
        };
        // Official: only for those who may send invitations; `.btn-primary`
        // 10px from the next.
        let buttons = found.moderates().then(|| {
            row![act(t!("Invite"), theme::primary, true), act(t!("Deny"), theme::social_button, false)]
                .spacing(10)
        });
        rows = rows.push(
            row![container(who).width(NAME_COLUMN).clip(true), note, buttons]
                .height(56)
                .spacing(8)
                .align_y(Alignment::Center),
        );
        rows = rows.push(line());
    }
    rows.into()
}

/// The width of "Name" in Suggested: the picture and the name's 120px.
const NAME_COLUMN: f32 = 150.0;

/// The arrow after "Name": up from A to Z, down back.
fn sort_arrow<'a>(descending: bool) -> Element<'a, Message> {
    let shape = if descending { "M2 4h8l-4 5z" } else { "M2 8h8l-4-5z" };
    let drawing = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path d="{shape}" fill="#ffffff"/></svg>"##
    );
    svg(svg::Handle::from_memory(drawing.into_bytes())).width(10).height(10).into()
}

/// Members › All: each member with their role, which a leader above them
/// may change.
fn all_members<'a>(app: &'a App, found: &'a Group, settings: &'a GroupSettings) -> Element<'a, Message> {
    let sort = button(
        row![heading(t!("Name|person")), sort_arrow(settings.descending)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(|_, _| button::Style::default())
    .on_press(Message::SortMembers);
    let mut rows = column![
        row![container(sort).width(Fill), container(heading(t!("Role"))).width(ROLE_WIDTH)]
            .align_y(Alignment::Center),
        Space::new().height(12),
        line(),
    ];
    let mut everyone: Vec<_> = found.members.iter().collect();
    everyone.sort_by_key(|member| member.name.to_lowercase());
    if settings.descending {
        everyone.reverse();
    }
    for member in everyone {
        let badge = if member.online { Badge::Online } else { Badge::Offline };
        let picture = super::chat::picture(app, member.account, 24.0, Some(badge), BODY.get());
        let name = super::chat::friend(app, member.account)
            .and_then(|friend| super::social::real_name(app, friend))
            .map_or_else(|| member.name.clone(), |full| format!("{} ({full})", member.name));
        let who = row![
            picture,
            text(name).size(12).color(MEMBER_NAME).wrapping(text::Wrapping::None),
            super::chat::crown(member.role, 12.0),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let role: Element<'a, Message> = if member.role != 1 && chat::may_assign(found, member.role)
        {
            let open = settings.picking_role == Some(member.account);
            let account = member.account;
            let choices = ROLES
                .iter()
                .map(|(words, role)| (crate::tr::text(words).to_owned(), Message::SetRole(account, *role)))
                .collect();
            group::dropdown(
                role_name(member.role).to_owned(),
                open,
                Message::PickRole((!open).then_some(account)),
                Message::PickRole(None),
                choices,
                ROLE_WIDTH,
            )
        } else {
            container(text(role_name(member.role)).size(12).color(ROLE_TEXT))
                .padding(Padding::ZERO.left(4.0))
                .into()
        };
        rows = rows.push(
            row![container(who).width(Fill).clip(true), container(role).width(ROLE_WIDTH)]
                .height(48)
                .align_y(Alignment::Center),
        );
        rows = rows.push(line());
    }
    rows.into()
}

/// Permissions: what each role may do. It cannot be changed.
fn permissions<'a>() -> Element<'a, Message> {
    let column_head = |words: &'static str| container(heading(words)).center_x(ROLE_COLUMN);
    let mut rows = column![
        row![
            container(heading(t!("Permissions"))).width(Fill),
            column_head(t!("Leaders")),
            column_head(t!("Moderators")),
            column_head(t!("Members")),
        ],
        Space::new().height(14),
        line(),
    ];
    for (what, allowed) in PERMISSIONS {
        let what = crate::tr::text(what);
        let mut cells = row![container(text(what).size(12).color(theme::TEXT)).width(Fill)]
            .align_y(Alignment::Center);
        for may in allowed {
            let mark = may.then(|| icon(Icon::Check, 14, CHECK));
            cells = cells.push(container(mark).center_x(ROLE_COLUMN));
        }
        rows = rows.push(container(cells).height(32).align_y(Alignment::Center));
        rows = rows.push(line());
    }
    scrollable(container(rows).padding(Padding::new(20.0).top(20.0)))
        .style(theme::scroll_bar)
        .height(Fill)
        .into()
}

/// Invite Links: the group's links, each with a cross that ends it.
fn invite_links<'a>(found: &'a Group, settings: &'a GroupSettings) -> Element<'a, Message> {
    // Official: `.invite-table`, its columns.
    let columns = |channel: Element<'a, Message>,
                   creator: Element<'a, Message>,
                   link: Element<'a, Message>,
                   expires: Element<'a, Message>,
                   uses: Element<'a, Message>,
                   cross: Element<'a, Message>| {
        row![
            container(channel).width(Fill).clip(true),
            container(creator).width(98).clip(true),
            container(link).width(166).clip(true),
            container(expires).width(84),
            container(uses).width(44),
            container(cross).width(16),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    };
    let space = || -> Element<'a, Message> { Space::new().into() };
    let mut rows = column![
        columns(
            heading(t!("Channel")),
            heading(t!("Creator")),
            heading(t!("Link")),
            heading(t!("Expires")),
            heading(t!("Uses")),
            space(),
        ),
        Space::new().height(12),
        line(),
    ];
    let cell = |words: String| -> Element<'a, Message> {
        text(words).size(12).color(theme::TEXT).wrapping(text::Wrapping::None).into()
    };
    for link in settings.lists.as_ref().map(|lists| lists.links.as_slice()).unwrap_or_default() {
        let channel = link
            .channel
            .and_then(|id| found.channels.iter().find(|channel| channel.id == id))
            .map_or_else(|| found.name.clone(), |channel| channel.name.clone());
        let expires = link.expires.map_or(t!("Never").to_owned(), group::time_left);
        let uses = match link.allowed {
            Some(allowed) => format!("{}/{allowed}", link.uses),
            None => link.uses.to_string(),
        };
        let cross = button(center(icon(Icon::Close, 10, theme::TEXT)))
            .width(16)
            .height(16)
            .padding(0)
            .style(theme::window_button)
            .on_press(Message::RevokeLink(link.id.clone()));
        rows = rows.push(
            container(columns(
                cell(channel),
                cell(link.creator.clone()),
                cell(ellipsized(&link.url, LINK_CHARS)),
                cell(expires),
                cell(uses),
                cross.into(),
            ))
            .height(34)
            .align_y(Alignment::Center),
        );
        rows = rows.push(line());
    }
    scrollable(container(rows).padding(Padding::new(20.0).top(20.0)))
        .style(theme::scroll_bar)
        .height(Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_links_are_cut_off_with_dots() {
        assert_eq!(ellipsized("short", 23), "short");
        let url = "https://launch.battle.net/invite/AbC123";
        assert_eq!(ellipsized(url, LINK_CHARS), "https://launch.battle.n...");
    }

    #[test]
    fn roles_are_named_as_the_official_client_names_them() {
        let names: Vec<_> = (1..=4).map(role_name).collect();
        assert_eq!(names, ["Owner", "Leader", "Moderator", "Member"]);
    }
}
