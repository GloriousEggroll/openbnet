// SPDX-License-Identifier: GPL-3.0-or-later
//! The profile window and "Friends of …", small windows of their own as in
//! the official client. Its profile is a web page on a site of the
//! publisher's that talks to the client; openbnet draws the same thing
//! itself from what it knows of the friend.

use iced::widget::{
    Space, button, center, checkbox, column, container, row, scrollable, stack, svg,
    text, text_input,
};
use iced::{Alignment, Color, Element, Fill, Padding, Shrink, Size, border};

use super::icons::{Icon, icon};
use super::social::{self, Badge};
use super::{bold, top};
use crate::app::{App, FriendDo, FriendsOf, Message, ProfileWindow, SentRequests};
use crate::friends::Friend;
use crate::frame;
use crate::model::Window;
use crate::popup::{Width, popup};
use crate::theme;

pub const SIZE: Size = Size::new(264.0, 582.0);
pub const FRIENDS_OF_SIZE: Size = Size::new(397.0, 514.0);
pub const SENT_REQUESTS_SIZE: Size = Size::new(420.0, 420.0);
/// The friend note being written.
pub const NOTE: &str = "profile-note";
pub const FILTER: &str = "friends-of-filter";

/// Official: the profile window's background, `--blz-grey-600`.
const BODY: Color = theme::PAGE;
const CARD: Color = Color::from_rgb8(0x2e, 0x31, 0x3c);
const BANNER: f32 = 250.0;
/// Mutual friends shown on the profile; "View All" has the rest.
const MUTUAL_SHOWN: usize = 4;
const PICTURE: f32 = 100.0;
const MENU_WIDTH: f32 = 160.0;

/// Behind the picture: a blue glow with a faint watermark of the logo.
/// The official profile page (`.IdentitySection`) shows a picture there,
/// `battlenet.png`, drawn at the top, as wide as the window; its colours
/// are read from it, as values, and drawn here as openbnet's own
/// gradients: a deep blue body, `rgb(6, 58, 98)` nearly opaque, centred
/// about half way down, fading through `rgb(6, 40, 78)` to `rgb(6, 34,
/// 71)` at its edge, and a brighter core, `rgb(4, 104, 151)` at about 80%,
/// above it. The official puts its own logo's silhouette there; openbnet
/// puts OpenBattlenet's.
fn glow() -> svg::Handle {
    static GLOW: std::sync::OnceLock<svg::Handle> = std::sync::OnceLock::new();
    GLOW.get_or_init(|| {
        // The logo's drawing, without its outer `<svg>`, all in white.
        let logo = String::from_utf8_lossy(crate::ICON);
        let inner = logo
            .split_once("viewBox=\"0 0 128 128\">")
            .and_then(|(_, rest)| rest.rsplit_once("</svg>"))
            .map_or("", |(inner, _)| inner)
            .replace(r##"fill="#148eff""##, r##"fill="#fff""##);
        // Centred on the picture, whose middle is 80 pixels down.
        let (x, y, logo_size) = (132.0, 80.0, 220.0);
        let scale = logo_size / 128.0;
        let drawing = format!(
            concat!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 264 {h}" "##,
                r##"width="264" height="{h}" preserveAspectRatio="xMidYMin slice">"##,
                r##"<defs><radialGradient id="g" gradientUnits="userSpaceOnUse" "##,
                r##"cx="132" cy="105" r="132" "##,
                r##"gradientTransform="translate(132 105) scale(1 .85) translate(-132 -105)">"##,
                r##"<stop offset="0" stop-color="rgb(6,58,98)" stop-opacity=".97"/>"##,
                r##"<stop offset=".55" stop-color="rgb(6,40,78)" stop-opacity=".7"/>"##,
                r##"<stop offset="1" stop-color="rgb(6,34,71)" stop-opacity="0"/>"##,
                r##"</radialGradient>"##,
                r##"<radialGradient id="c" gradientUnits="userSpaceOnUse" "##,
                r##"cx="132" cy="55" r="80">"##,
                r##"<stop offset="0" stop-color="rgb(4,104,151)" stop-opacity=".85"/>"##,
                r##"<stop offset=".6" stop-color="rgb(5,80,122)" stop-opacity=".45"/>"##,
                r##"<stop offset="1" stop-color="rgb(6,64,103)" stop-opacity="0"/>"##,
                r##"</radialGradient></defs>"##,
                r##"<rect width="264" height="{h}" fill="url(#g)"/>"##,
                r##"<rect width="264" height="{h}" fill="url(#c)"/>"##,
                r##"<g opacity=".05" transform="translate({lx} {ly}) scale({scale})">"##,
                r##"{inner}</g></svg>"##,
            ),
            h = BANNER,
            lx = x - logo_size / 2.0,
            ly = y - logo_size / 2.0,
            scale = scale,
            inner = inner,
        );
        svg::Handle::from_memory(drawing.into_bytes())
    })
    .clone()
}

fn shell<'a>(which: Window, content: Element<'a, Message>) -> Element<'a, Message> {
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(which)),
        top::window_button(Icon::Close, Message::CloseWindow(which)),
    ]
    .padding(4)
    .height(top::STRIP_HEIGHT);
    let bar = frame::bar(bar, Message::DragWindow(which), None);
    container(stack![content, bar])
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(|_| container::Style {
            background: Some(BODY.into()),
            border: border::rounded(theme::CORNER),
            ..container::Style::default()
        })
        .into()
}

/// "Sent Friend Requests": who each went to, when and from where, and
/// "Cancel".
pub fn sent_requests<'a>(app: &'a App, sent: &'a SentRequests) -> Element<'a, Message> {
    let which = Window::SentRequests;
    let heading = text(t!("Sent Friend Requests")).size(15).font(bold()).color(theme::TEXT);
    let rule = container(Space::new().width(Fill).height(1)).style(theme::hairline);
    let now = crate::app::unix_now();
    let body: Element<'a, Message> = match &sent.items {
        None => text(t!("Loading...")).size(12).color(theme::TEXT_MUTED).into(),
        Some(items) if items.is_empty() => {
            text(t!("You have no pending friend requests.")).size(12).color(theme::TEXT_MUTED).into()
        }
        Some(items) => {
            let rows = items.iter().map(|item| {
                // An email address is named once the request is accepted.
                let to = if item.to.contains('@') {
                    t!("{name} (name pending)", name = item.to)
                } else {
                    item.to.clone()
                };
                let mut line = match item.created {
                    Some(created) if now.saturating_sub(created) < 60 => {
                        t!("Sent less than a minute ago").to_owned()
                    }
                    Some(created) => t!("Sent {time} ago", time = crate::friends::span(now, created)),
                    None => t!("Sent").to_owned(),
                };
                if let Some(from) = &item.from {
                    line.push_str(&format!(" {}", t!("from {name}", name = from)));
                }
                let cancel = button(center(text(t!("Cancel")).size(11).font(bold())))
                    .width(crate::fit::width(62.0, [t!("Cancel")], 11.0, bold()))
                    .height(20)
                    .padding(0)
                    .style(theme::social_button)
                    .on_press(Message::CancelSentRequest(item.id));
                row![
                    social::avatar_picture(app, 0, 26.0, Badge::None, None),
                    column![
                        text(to).size(12).color(theme::FRIEND_ONLINE),
                        text(line).size(11).color(theme::TEXT),
                    ]
                    .width(Fill),
                    cancel,
                ]
                .spacing(8)
                .padding(Padding::new(6.0).right(6.0))
                .align_y(Alignment::Center)
                .into()
            });
            scrollable(column(rows)).style(theme::scroll_bar).height(Fill).into()
        }
    };
    let content = column![heading, rule, body]
        .spacing(10)
        .padding(Padding::new(18.0).top(26.0));
    let size = Icon::Maximize;
    let bar = row![
        Space::new().width(Fill),
        top::window_button(Icon::Minimize, Message::Minimize(which)),
        top::window_button(size, Message::ToggleMaximize(which)),
        top::window_button(Icon::Close, Message::CloseWindow(which)),
    ]
    .padding(4)
    .height(top::STRIP_HEIGHT);
    let bar = frame::bar(bar, Message::DragWindow(which), None);
    let window = container(stack![content, bar])
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(|_| container::Style {
            background: Some(theme::PAGE.into()),
            border: iced::Border { color: theme::LINE, width: 1.0, radius: theme::CORNER.into() },
            ..container::Style::default()
        });
    frame::resizable(window, Message::ResizeSentRequests)
}

/// A box with a heading in capitals, as "Friend Note" and "About" are.
fn section<'a>(
    heading: &'a str,
    action: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    section_owned(heading.to_owned(), action, body)
}

fn section_owned<'a>(
    heading: String,
    action: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let top = row![text(heading).size(11).font(bold()), Space::new().width(Fill), action]
        .align_y(Alignment::Center);
    container(column![top, body].spacing(6))
        .width(Fill)
        .padding([10, 10])
        .style(|_| container::Style {
            background: Some(CARD.into()),
            border: border::rounded(3),
            ..container::Style::default()
        })
        .into()
}

pub fn window<'a>(app: &'a App, profile: &'a ProfileWindow) -> Element<'a, Message> {
    let friend = profile
        .friend
        .as_ref()
        .and_then(|id| app.friends.iter().flatten().find(|friend| &friend.id == id));
    let (picture, tag) = match friend {
        Some(friend) => (social::friend_picture(app, friend, PICTURE), friend.battle_tag.clone()),
        None => {
            let (badge, _) = social::shown_status(app);
            let own = app.account.as_ref().and_then(|a| a.profile.battle_tag.clone());
            (social::own_picture(app, PICTURE, badge), own.unwrap_or_default())
        }
    };
    let name = match tag.split_once('#') {
        Some((name, number)) => format!("{} #{number}", name.to_uppercase()),
        None => tag.to_uppercase(),
    };
    // A Real ID friend's real name under the BattleTag, unless Settings ›
    // Friends & Chat hides real names (the official page is told
    // `hide_real_id` along with the profile's `real_id`).
    let real = friend.and_then(|friend| social::real_name(app, friend));
    let names = column![text(name).size(12).font(bold()).color(theme::TEXT)]
        // `.Identity--realId` of the official profile page: #bfbfc1.
        .push(real.map(|real| text(real).size(11).font(bold()).color(Color::from_rgb8(0xbf, 0xbf, 0xc1))))
        .spacing(5)
        .align_x(Alignment::Center);
    let mut head = column![Space::new().height(30), picture, names]
        .spacing(10)
        .align_x(Alignment::Center)
        .width(Fill);
    if let Some(friend) = friend {
        head = head.push(actions(app, profile, friend));
    }
    head = head.push(Space::new().height(29));
    let banner = stack![svg(glow()).width(Fill).height(BANNER), head];

    let about = section(
        t!("ABOUT|person"),
        None,
        text(t!("No information to show")).size(12).color(theme::TEXT_SOFT).into(),
    );
    let mut cards = column![].spacing(7).padding(Padding::new(9.0).top(0.0));
    if let Some(friend) = friend {
        cards = cards.push(note(app, profile, friend));
        cards = cards.push(mutual(app, profile, friend));
    }
    cards = cards.push(about);
    shell(Window::Profile, column![banner, cards].into())
}

/// The user's friends who are the friend's friends too, those
/// `(account, friend)` on the friend's list that are on the user's.
fn mutual_friends<'a>(app: &'a App, profile: &ProfileWindow) -> Option<Vec<&'a Friend>> {
    let theirs = profile.their_friends.as_ref()?;
    let own = app.account.as_ref().and_then(|account| account.profile.account_id);
    let mine = app.friends.as_ref()?;
    Some(
        theirs
            .iter()
            .filter(|(account, _)| Some(*account) != own)
            .filter_map(|(account, _)| {
                let account = account.to_string();
                mine.iter().find(|friend| friend.id == account)
            })
            .collect(),
    )
}

/// "MUTUAL FRIENDS: n", with "View All" for the friend's whole list and
/// the first few in a row. Nothing until the friend's list is known, nor
/// when there is no one in common.
fn mutual<'a>(app: &'a App, profile: &'a ProfileWindow, friend: &'a Friend) -> Element<'a, Message> {
    let Some(shared) = mutual_friends(app, profile).filter(|shared| !shared.is_empty()) else {
        return Space::new().width(0).height(0).into();
    };
    let view_all = button(text(t!("View All")).size(10).font(bold()))
        .padding(0)
        .style(theme::strong_link)
        .on_press(Message::FriendDo(friend.id.clone(), FriendDo::ViewFriends));
    let people = shared.iter().take(MUTUAL_SHOWN).map(|them| {
        let name = them.name();
        let short = if name.chars().count() > 7 {
            format!("{}...", name.chars().take(6).collect::<String>())
        } else {
            name.to_owned()
        };
        let picture = match them.id.parse() {
            Ok(account) => social::avatar_picture(app, account, 40.0, Badge::None, None),
            Err(_) => social::friend_picture(app, them, 40.0),
        };
        button(
            column![picture, text(short).size(10).font(bold()).color(theme::TEXT)].spacing(8),
        )
        .width(52)
        .padding(0)
        .style(theme::bare)
        .on_press(Message::FriendDo(them.id.clone(), FriendDo::ViewProfile))
        .into()
    });
    let heading = t!("MUTUAL FRIENDS: {count}", count = shared.len());
    let people = container(row(people).spacing(6)).padding(Padding::new(0.0).top(8.0).bottom(6.0));
    section_owned(heading, Some(view_all.into()), people.into())
}

/// "Start Chat", and "…" with what else can be done.
fn actions<'a>(app: &App, profile: &ProfileWindow, friend: &Friend) -> Element<'a, Message> {
    let id = friend.id.clone();
    let chat = button(center(text(t!("Start Chat")).size(11).font(bold())))
        .width(crate::fit::width(80.0, [t!("Start Chat")], 11.0, bold()))
        .height(20)
        .padding(0)
        .style(theme::secondary)
        .on_press(Message::FriendDo(id.clone(), FriendDo::StartChat));
    let more = button(center(icon(Icon::Dots, 12, theme::TEXT)))
        .width(22)
        .height(20)
        .padding(0)
        .style(theme::secondary)
        .on_press(Message::ProfileMenu(!profile.menu));
    let menu = profile.menu.then(|| {
        let does = |act| Some(Message::FriendDo(id.clone(), act));
        let rule = || -> Element<'a, Message> {
            container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
                .padding([5, 6])
                .into()
        };
        let mut entries: Vec<Element<'a, Message>> = Vec::new();
        if !friend.real_id {
            let upgrade = does(FriendDo::UpgradeToRealId);
            entries.push(social::menu_entry(t!("Upgrade to Real ID friend"), false, upgrade));
            entries.push(rule());
        }
        let groups = app.chats.groups.iter().any(|group| !group.multichat);
        let invite = groups.then(|| does(FriendDo::InviteToGroup)).flatten();
        entries.push(social::menu_entry(t!("Invite to Group"), false, invite));
        entries.push(rule());
        entries.push(if friend.favorite {
            social::menu_entry(t!("Remove from Favorites"), false, does(FriendDo::Favorite(false)))
        } else {
            social::menu_entry(t!("Add to Favorites"), false, does(FriendDo::Favorite(true)))
        });
        entries.push(social::menu_entry(t!("Remove Friend"), false, does(FriendDo::Remove)));
        entries.push(social::menu_entry(t!("Report..."), false, does(FriendDo::Report)));
        entries.push(social::menu_entry(t!("Block..."), false, does(FriendDo::Block)));
        social::menu_panel(entries)
    });
    let more = popup(more, menu, Width::EndAligned(MENU_WIDTH), Message::ProfileMenu(false));
    row![chat, more].spacing(6).into()
}

/// The note the user keeps about the friend, written in place.
fn note<'a>(app: &App, profile: &'a ProfileWindow, friend: &'a Friend) -> Element<'a, Message> {
    let current = friend.note.clone().filter(|note| !note.is_empty());
    let pencil = button(icon(Icon::Pencil, 12, theme::TEXT_SOFT))
        .padding(2)
        .style(theme::window_button)
        .on_press(match &profile.note {
            Some(_) => Message::ProfileNote(None),
            None => Message::ProfileNote(Some(current.clone().unwrap_or_default())),
        });
    let body: Element<'a, Message> = match &profile.note {
        Some(draft) => text_input("", draft)
            .id(NOTE)
            .size(12)
            .padding([4, 6])
            .style(theme::field)
            .on_input(|draft| Message::ProfileNote(Some(draft.chars().take(128).collect())))
            .on_submit(Message::ProfileNoteSave)
            .into(),
        None => match current {
            Some(note) => text(note).size(12).color(theme::TEXT).into(),
            // The real name when it may be shown, as the official has it.
            None => text(t!("Enter a note for {name}", name = social::real_name(app, friend).unwrap_or(friend.name())))
                .size(12)
                .color(theme::TEXT_SOFT)
                .into(),
        },
    };
    section(t!("FRIEND NOTE"), Some(pencil.into()), body)
}

/// "Friends of …": a friend's friends, to send requests to.
pub fn friends_of<'a>(app: &'a App, of: &'a FriendsOf) -> Element<'a, Message> {
    let (before, after) = crate::tr::around(t!("Friends of {name}"), "name");
    let heading = row![
        text(before).size(15).font(bold()).color(theme::TEXT),
        text(of.name.as_str()).size(15).font(bold()).color(social::DIALOG_NAME),
        text(after).size(15).font(bold()).color(theme::TEXT),
    ];
    let rule = container(Space::new().width(Fill).height(1)).style(theme::hairline);
    let mutual = checkbox(of.mutual)
        .label(t!("Show mutual friends"))
        .text_size(12)
        .size(14)
        .on_toggle(Message::FriendsOfMutual);
    let filter = text_input(t!("Filter"), &of.filter)
        .id(FILTER)
        .size(12)
        .padding(Padding::new(5.0).left(28.0).right(8.0))
        .style(theme::field)
        .on_input(Message::FriendsOfFilter);
    let glass = container(icon(Icon::Search, 13, theme::TEXT_SOFT))
        .height(Fill)
        .padding(Padding::new(0.0).left(9.0))
        .align_y(Alignment::Center);
    let filter = stack![filter, glass].height(Shrink);

    let own = app.account.as_ref().and_then(|account| account.profile.account_id);
    let mine = |account: u64| {
        app.friends.iter().flatten().any(|friend| friend.id == account.to_string())
    };
    let wanted = of.filter.trim().to_lowercase();
    let body: Element<'a, Message> = match &of.friends {
        None => center(text(t!("Loading...")).size(12).color(theme::TEXT_MUTED)).into(),
        Some(None) => center(
            text(t!("This list could not be loaded.")).size(12).color(theme::TEXT_MUTED),
        )
        .into(),
        Some(Some(list)) => {
            let shown: Vec<&(u64, String)> = list
                .iter()
                .filter(|(account, _)| Some(*account) != own)
                .filter(|(account, _)| of.mutual || !mine(*account))
                .filter(|(_, tag)| wanted.is_empty() || tag.to_lowercase().contains(&wanted))
                .collect();
            let count = match shown.len() {
                count => tn!(count, "1 result", "{count} results"),
            };
            let rows = shown.into_iter().map(|(account, tag)| {
                person(app, of, *account, tag, mine(*account))
            });
            column![
                text(count).size(11).color(theme::TEXT_MUTED),
                scrollable(column(rows).spacing(0))
                    .style(theme::scroll_bar)
                    .height(Fill),
            ]
            .spacing(8)
            .into()
        }
    };
    let content = column![heading, rule, mutual, filter, body]
        .spacing(12)
        .padding(Padding::new(18.0).top(30.0).bottom(8.0));
    shell(Window::FriendsOf, content.into())
}

/// Someone on the list, with "Add" for those who are not friends yet, and
/// over them who they have in common with the user.
fn person<'a>(
    app: &'a App,
    of: &'a FriendsOf,
    account: u64,
    tag: &'a str,
    mine: bool,
) -> Element<'a, Message> {
    let (name, number) = tag.split_once('#').unwrap_or((tag, ""));
    let add: Option<Element<'a, Message>> = (!mine).then(|| {
        let sent = of.sent.contains(&account);
        let label = if sent { t!("Sent") } else { t!("Add") };
        button(center(text(label).size(11).font(bold())))
            .width(crate::fit::width(52.0, [t!("Sent"), t!("Add")], 11.0, bold()))
            .height(20)
            .padding(0)
            .style(theme::secondary)
            .on_press_maybe((!sent).then_some(Message::FriendsOfAdd(account)))
            .into()
    });
    let line = row![
        social::avatar_picture(app, account, 26.0, Badge::None, None),
        text(name).size(12).color(theme::TEXT).width(Fill),
        add,
    ]
    .spacing(10)
    .height(47)
    .padding(Padding::new(0.0).right(14.0))
    .align_y(Alignment::Center);
    // The user and they are both friends of the friend whose list it is.
    let card = container(
        column![
            row![
                social::avatar_picture(app, account, 26.0, Badge::None, None),
                row![
                    text(name).size(12).font(bold()),
                    text(format!("#{number}")).size(10).color(theme::TEXT_MUTED),
                ]
                .spacing(2)
                .align_y(Alignment::End),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            container(
                column![
                    text(t!("1 mutual friend:")).size(11).color(theme::TEXT),
                    text(of.name.as_str()).size(11).color(theme::TEXT_SOFT),
                ]
                .spacing(2),
            )
            .width(Fill)
            .padding(6)
            .style(|_| container::Style {
                background: Some(CARD.into()),
                ..container::Style::default()
            }),
        ]
        .spacing(8),
    )
    .width(170)
    .padding(8)
    .style(theme::menu);
    super::tip::tip(line, card).into()
}
