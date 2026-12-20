// SPDX-License-Identifier: GPL-3.0-or-later
//! The panels under the icons at the right end of the top bar: the download
//! manager, what's new, and notifications.

use crate::look::Shade;
use iced::widget::{
    Space, button, center, column, container, hover, row, scrollable, space, stack, text,
    tooltip,
};
use std::time::Duration;

use iced::{Alignment, ContentFit, Element, Fill, Padding, Shrink};
use openbnet_content::HomeCard;

use super::downloads::{arrow, details};
use super::game::{blank, shown};
use super::home::game_line;
use super::icons::{self, Icon, icon};
use super::{bold, caption, picture, retry, semibold, tip};
use crate::app::{App, Menu, Message};
use crate::downloads::Entry;
use crate::moving::played;
use crate::media::Slot;
use crate::popup::{Width, popup};
use openbnet_social::notifications::{Id, Kind, Notification};
use crate::{news, strip, theme};

const WIDTH: f32 = 320.0;
const MARGIN: f32 = 16.0;
const INNER: f32 = WIDTH - 2.0 * MARGIN;

const NO_NOTIFICATIONS: &str = mark!("Notifications show once friends are connected");

/// The icons, each with its panel. As in the official client, the download
/// manager shows only while there is something in it, and What's New only
/// while it has announcements.
pub fn bar(app: &App) -> Element<'_, Message> {
    let downloads = has_downloads(app).then(|| {
        opener(app, Icon::Download, t!("Download Manager"), Menu::Downloads, Mark::None, downloads)
    });
    let news = app.whats_new().next().is_some().then(|| {
        opener(app, Icon::Sparkles, t!("What's New"), Menu::WhatsNew, news_mark(app), whats_new)
    });
    let mark = bell_mark(app);
    let bell = opener(app, Icon::Bell, t!("Notifications"), Menu::Notifications, mark, notifications);
    // Official: in voice, a green headset left of the bell.
    let voice = super::voice_chat::top_mark(app);
    row![downloads, news, voice, bell].spacing(2).into()
}

/// Whether the download manager has a game to show: one in the queue, one
/// paused, or one with an update.
fn has_downloads(app: &App) -> bool {
    let listed = |entry: &Entry| app.shelf.title_for_product(entry.product()).is_some();
    app.downloads.entries().iter().any(listed) || !app.updates().is_empty()
}

/// What is on an icon: something not yet seen, or how many unread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    Dot,
    /// How many there are, red while some are new.
    Count(usize, bool),
}

fn news_mark(app: &App) -> Mark {
    if app.has_unseen_news() { Mark::Dot } else { Mark::None }
}

/// The official client's number on the bell: how many notifications there
/// are, red while some are new and white once the bell was opened. It goes
/// down only as they are taken off.
fn bell_mark(app: &App) -> Mark {
    count_mark(app.notifications.list().len(), app.notifications.unread_count())
}

fn count_mark(listed: usize, unread: usize) -> Mark {
    match listed {
        0 => Mark::None,
        count => Mark::Count(count, unread > 0),
    }
}

fn opener<'a>(
    app: &'a App,
    symbol: Icon,
    name: &'static str,
    menu: Menu,
    mark: Mark,
    panel: fn(&'a App) -> Element<'a, Message>,
) -> Element<'a, Message> {
    let open = app.menu == Some(menu);
    let dot: Option<Element<'a, Message>> = match mark {
        Mark::None => None,
        Mark::Dot => {
            let dot = container(Space::new().width(7).height(7)).style(theme::news_dot);
            Some(container(dot).width(Fill).align_x(Alignment::End).padding(3).into())
        }
        Mark::Count(count, new) => {
            let number = if count > 99 { "99+".to_owned() } else { count.to_string() };
            let wide = number.len() > 1;
            let number = text(number).size(9).font(bold()).color(theme::count_badge_text(new));
            // A circle for one digit, a pill for more.
            let badge = container(number)
                .width(if wide { iced::Length::Shrink } else { iced::Length::Fixed(13.0) })
                .height(13)
                .padding([0, if wide { 4 } else { 0 }])
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(theme::count_badge(new));
            // Over the corner of the icon, as in the official client.
            Some(container(badge).width(Fill).align_x(Alignment::End).into())
        }
    };
    // Each plays once when the pointer comes over it, like the official client's.
    let hovered = |drawing| played(drawing, 15.0, theme::TEXT.get(), Duration::from_millis(900)).into();
    let symbol = match menu {
        Menu::Downloads if app.downloads.is_loading() => arrow(15, true),
        Menu::Downloads => hovered(icons::download),
        Menu::WhatsNew => hovered(icons::sparkles),
        Menu::Notifications => hovered(icons::bell),
        _ => icon(symbol, 15, theme::TEXT),
    };
    let control = button(stack![center(symbol), dot])
        .width(26)
        .height(26)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::ToggleMenu(menu));
    // What's New tells how much there is, as the official client does.
    let count = match menu {
        Menu::WhatsNew => app.whats_new().count(),
        _ => 0,
    };
    let name = if count > 0 { format!("{name} ({count})") } else { name.to_owned() };
    let control = tip(control, (!open).then_some(name), tooltip::Position::Bottom);
    let panel = open.then(|| panel(app));
    popup(control, panel, Width::EndAligned(WIDTH), Message::CloseMenu)
}

/// A panel with its heading, and what is at the end of that.
fn panel<'a>(
    name: &'static str,
    end: Option<Element<'a, Message>>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let heading = row![text(name).size(13).font(bold()).width(Fill), end]
        .height(20)
        .align_y(Alignment::Center);
    let line = container(Space::new().width(Fill).height(1)).style(theme::hairline);
    container(column![heading, line, content.into()].spacing(11))
        .width(Fill)
        .padding(Padding::new(MARGIN).top(12))
        .style(theme::top_panel)
        .into()
}

fn clear_all<'a>(message: Message) -> Element<'a, Message> {
    button(text(t!("Clear all")).size(10))
        .padding(0)
        .style(theme::quiet_link)
        .on_press(message)
        .into()
}

/// Cards below each other, which scroll if there is not enough room.
fn list<'a>(cards: impl IntoIterator<Item = Element<'a, Message>>) -> Element<'a, Message> {
    scrollable(column(cards).spacing(14))
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .width(Fill)
        .height(Shrink)
        .into()
}

fn nothing<'a>(symbol: Icon, words: &'static str) -> Element<'a, Message> {
    let content = column![icon(symbol, 34, theme::TEXT_MUTED), text(words).size(13)]
        .spacing(14)
        .align_x(Alignment::Center);
    container(content).width(Fill).padding([34, 0]).align_x(Alignment::Center).into()
}

fn downloads(app: &App) -> Element<'_, Message> {
    let settings = button(center(icon(Icon::Gear, 13, theme::TEXT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::OpenDownloadSettings);
    let settings = tip(settings, Some(t!("Settings").to_owned()), tooltip::Position::Bottom);
    let cards = app.downloads.entries().iter().filter_map(|entry| {
        let (_, variant) = app.shelf.title_for_product(entry.product())?;
        Some((entry.stage().is_active(), download(app, variant.product, Some(entry))))
    });
    let (queue, paused): (Vec<_>, Vec<_>) = cards.partition(|(is_active, _)| *is_active);
    let others = app.updates().into_iter().filter(|product| app.downloads.get(product).is_none());
    let available: Vec<_> = paused
        .into_iter()
        .map(|(_, card)| card)
        .chain(others.map(|product| download(app, product, None)))
        .collect();
    if queue.is_empty() && available.is_empty() {
        let content = nothing(Icon::Download, t!("Your installed games are up to date"));
        return panel(t!("Download Manager"), Some(settings), content);
    }
    let queue = queue.into_iter().map(|(_, card)| card).collect();
    let sections = [
        section(t!("IN QUEUE"), t!("Pause all"), Message::PauseDownloads, queue),
        section(t!("AVAILABLE"), t!("Start all"), Message::StartDownloads, available),
    ];
    panel(t!("Download Manager"), Some(settings), list(sections.into_iter().flatten()))
}

fn section<'a>(
    name: &'static str,
    action: &'static str,
    message: Message,
    cards: Vec<Element<'a, Message>>,
) -> Option<Element<'a, Message>> {
    let action =
        button(text(action).size(12)).padding(0).style(theme::quiet_link).on_press(message);
    let heading =
        row![container(caption(name)).width(Fill), action].align_y(Alignment::Center);
    let cards = (!cards.is_empty()).then(|| column(cards).spacing(8))?;
    Some(column![heading, cards].spacing(7).into())
}

/// A game in the queue, or one that has an update.
fn download<'a>(
    app: &'a App,
    product: &'static str,
    entry: Option<&'a Entry>,
) -> Element<'a, Message> {
    let title = app.shelf.title_for_product(product).map(|(title, _)| title);
    let symbol = title
        .and_then(|title| app.gallery.get(&app.icon(title)?))
        .map(|symbol| picture(symbol, ContentFit::Contain, 1.0));
    let name = button(
        row![
            container(symbol.unwrap_or_else(|| space().into())).width(24).height(24),
            text(app.shelf.product_name(product)).size(14).font(bold()),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding([5, 6])
    .style(theme::app_menu_item)
    .on_press(Message::SelectVersion(product));
    let state = match entry.zip(title) {
        Some((entry, _)) => details(app, entry, product, INNER - 32.0),
        None => {
            let start = button(center(icon(Icon::Download, 10, theme::TEXT)))
                .width(18)
                .height(18)
                .padding(0)
                .style(theme::panel_button)
                .on_press(Message::Update(product));
            row![
                text(t!("Update Available")).size(12).font(semibold()).width(Fill),
                tip(start, Some(t!("Update").to_owned()), tooltip::Position::Bottom),
            ]
            .align_y(Alignment::Center)
            .into()
        }
    };
    container(column![name, container(state).padding([0, 6])].spacing(8))
        .width(Fill)
        .padding(10)
        .style(theme::panel_card)
        .into()
}

fn whats_new(app: &App) -> Element<'_, Message> {
    let mut cards = app.whats_new().peekable();
    if cards.peek().is_some() {
        let cards = list(cards.map(|card| news_card(app, card)));
        return panel(t!("What's New"), Some(clear_all(Message::ClearWhatsNew)), cards);
    }
    let content = if app.news_fetch.failed() {
        let words = text(t!("Could not load what is new")).size(13).color(theme::TEXT_MUTED);
        let words = row![words, retry(Message::RetryWhatsNew)].spacing(10);
        container(words).center_x(Fill).padding([34, 0]).into()
    } else if app.news_fetch.answered() {
        nothing(Icon::Sparkles, t!("You're all caught up!"))
    } else {
        nothing(Icon::Sparkles, t!("Loading…"))
    };
    panel(t!("What's New"), None, content)
}

fn news_card<'a>(app: &'a App, entry: &'a HomeCard) -> Element<'a, Message> {
    let card = &entry.card;
    let image = stack![
        blank(theme::placeholder),
        shown(app, &card.image, Slot::Tile).map(|image| picture(image, ContentFit::Cover, 1.0)),
    ]
    .width(Fill)
    .height(INNER * 9.0 / 16.0)
    .clip(true);
    let action = card.action.as_ref().filter(|action| app.shelf.is_usable(&action.target));
    let action = action.map(|action| {
        let leaves = news::leaves(&action.target)
            .then(|| icon(Icon::External, 11, theme::ON_ACCENT));
        let label = text(&action.label).size(12).font(bold()).wrapping(text::Wrapping::None);
        button(row![label, leaves].spacing(7).align_y(Alignment::Center))
            .padding([5, 16])
            .style(theme::primary)
            .on_press(Message::Follow(action.target.clone()))
    });
    let words = column![
        game_line(app, entry, INNER - 24.0),
        text(strip::ellipsis(&card.title, 120)).size(13).font(bold()),
        action.map(|action| container(action).padding(Padding::ZERO.top(7))),
    ]
    .spacing(4);
    container(column![image, container(words).padding(Padding::new(11.0).top(9))])
        .width(Fill)
        .style(theme::panel_card)
        .into()
}

/// The official client has the notifications of the account here, which come
/// over its own connection to the service: friend requests and chats, each
/// under its heading with a "Clear all" of its own.
fn notifications(app: &App) -> Element<'_, Message> {
    if app.notifications.list().is_empty() {
        let words = if app.friends.is_some() { t!("You're all caught up!") } else { crate::tr::text(NO_NOTIFICATIONS) };
        return panel(t!("Notifications"), None, nothing(Icon::Bell, words));
    }
    let now = crate::app::unix_now();
    let sections = [
        notice_section(app, t!("FRIEND REQUESTS"), Kind::FriendRequest, now),
        notice_section(app, t!("REQUESTS"), Kind::GroupInvite, now),
        notice_section(app, t!("CHATS"), Kind::Whisper, now),
    ];
    let clear = clear_all(Message::ClearNotifications(None));
    panel(t!("Notifications"), Some(clear), list(sections.into_iter().flatten()))
}

fn notice_section<'a>(
    app: &'a App,
    name: &'static str,
    kind: Kind,
    now: u64,
) -> Option<Element<'a, Message>> {
    // CHATS has whispers and channels alike (official
    // `getChatNotifications`), newest first.
    let shown = app.notifications.list().iter().filter(|shown| {
        shown.kind() == kind || (kind.is_chat() && shown.kind().is_chat())
    });
    let cards: Vec<_> = shown.map(|shown| notice(app, shown, now)).collect();
    if cards.is_empty() {
        return None;
    }
    let name = text(name).size(10).font(bold()).color(theme::TEXT_SOFT).width(Fill);
    let heading = row![name, clear_all(Message::ClearNotifications(Some(kind)))]
        .align_y(Alignment::Center);
    Some(column![heading, column(cards).spacing(8)].spacing(11).into())
}

/// One notification, as the official client draws it: a picture, who it is
/// from and what, two buttons and "…", how long ago, and a cross that shows
/// under the pointer.
fn notice<'a>(app: &'a App, shown: &'a Notification, now: u64) -> Element<'a, Message> {
    let id = shown.id;
    let (line, first, second) = match id {
        Id::Whisper(_) | Id::Channel { .. } => (
            t!("Unread messages"),
            (t!("View"), Message::ViewNotification(id)),
            (t!("Dismiss"), Message::DismissNotification(id)),
        ),
        Id::FriendRequest(invitation) => (
            shown.text.as_str(),
            (t!("Accept"), Message::AnswerFriendRequest { invitation, accept: true }),
            (t!("Decline"), Message::AnswerFriendRequest { invitation, accept: false }),
        ),
        Id::GroupInvite(invitation) => (
            shown.text.as_str(),
            (t!("Accept"), Message::AnswerGroupInvite { invitation, accept: true }),
            (t!("Decline"), Message::AnswerGroupInvite { invitation, accept: false }),
        ),
    };
    let label = |words| text(words).size(10).font(bold());
    let first = button(center(label(first.0)))
        .width(crate::fit::width(54.0, [first.0], 10.0, bold()))
        .height(22)
        .padding(0)
        .style(theme::primary)
        .on_press(first.1);
    let second = button(center(label(second.0)))
        .width(crate::fit::width(68.0, [second.0], 10.0, bold()))
        .height(22)
        .padding(0)
        .style(theme::notice_button)
        .on_press(second.1);
    let when = (shown.time > 0)
        .then(|| text(age(now, shown.time)).size(11).color(theme::TEXT_SOFT));
    let buttons = row![first, second, more(app, id), space::horizontal(), when]
        .spacing(6)
        .align_y(Alignment::Center);
    let words = match id {
        Id::Channel { group, channel } => channel_words(app, shown, group, channel),
        _ => column![
            text(sender(app, shown)).size(11).font(bold()),
            text(line).size(11).color(theme::TEXT_SOFT),
        ]
        .spacing(3),
    };
    let multichat = |group| app.chats.group(group).is_some_and(|found| found.multichat);
    let picture: Element<'a, Message> = if let Id::Channel { group, .. } = id
        && !multichat(group)
    {
        super::chat::group_picture(26.0)
    } else if let Id::Channel { group, .. } = id
        && let Some(found) = app.chats.group(group)
    {
        super::multichat::stacked(app, found, 28.0, 20.0, theme::NOTICE.get())
    } else if matches!(id, Id::GroupInvite(_)) {
        container(center(icon(Icon::People, 16, theme::ON_ACCENT)))
            .width(26)
            .height(26)
            .style(|_| container::Style {
                background: Some(theme::ACCENT.into()),
                border: iced::border::rounded(3),
                ..container::Style::default()
            })
            .into()
    } else {
        icon(Icon::NoPortrait, 28, theme::TEXT).into()
    };
    let picture = container(picture).padding(Padding::ZERO.top(1));
    let card = container(row![picture, column![words, buttons].spacing(10)].spacing(4))
        .width(Fill)
        .padding(Padding { top: 8.0, right: 11.0, bottom: 10.0, left: 10.0 })
        .style(theme::notice);
    let close = button(center(icon(Icon::Close, 11, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::notice_close)
        .on_press(Message::DismissNotification(id));
    let close = container(close).width(Fill).align_x(Alignment::End).padding([7, 4]);
    hover(card, close)
}

/// The words of a channel's notification, as the official `ClubMessage`
/// card: the group's name, then "Unread messages in <channel>", both names
/// `.notification-card .content-section .highlight` (bold, #ADD8FF). A chat
/// of several friends (`MultichatMessage`) has its name over "Unread
/// messages". The names are the group's as it is now, else those kept.
fn channel_words<'a>(
    app: &'a App,
    shown: &'a Notification,
    group: u64,
    channel: u64,
) -> iced::widget::Column<'a, Message> {
    let found = app.chats.group(group);
    let own = app.own_account();
    let title = match found {
        Some(found) if found.multichat => found.chat_name(own),
        Some(found) => found.name.clone(),
        None => shown.title.clone(),
    };
    let channel_name = found
        .and_then(|found| found.channels.iter().find(|c| c.id == channel))
        .map_or_else(|| shown.text.clone(), |c| c.name.clone());
    let heading = text(title).size(11).font(bold()).color(HIGHLIGHT);
    let line: Element<'a, Message> = if found.is_some_and(|found| found.multichat) {
        text(t!("Unread messages")).size(11).color(theme::TEXT_SOFT).into()
    } else {
        let (before, after) = crate::tr::around(t!("Unread messages in {channel}"), "channel");
        let line: iced::widget::text::Rich<'a, (), Message> = iced::widget::rich_text![
            iced::widget::span(before),
            iced::widget::span(channel_name).color(HIGHLIGHT).font(bold()),
            iced::widget::span(after),
        ]
        .size(11)
        .color(theme::TEXT_SOFT);
        line.into()
    };
    column![heading, line].spacing(3)
}

/// `.notification-card .content-section .highlight{font-weight:700;color:#add8ff}`.
const HIGHLIGHT: Shade = Shade::rgb(0xad, 0xd8, 0xff);

/// Who a notification is from: a BattleTag without its number, as the
/// official client shows it, or a real name.
fn sender<'a>(app: &'a App, shown: &'a Notification) -> &'a str {
    let title = match shown.id {
        Id::Whisper(peer) if shown.title.is_empty() => {
            app.chats.conversation(peer).map_or("", |found| found.battle_tag.as_str())
        }
        _ => shown.title.as_str(),
    };
    title.split('#').next().unwrap_or(title)
}

/// "…" on a notification, with what the official client has there. Report
/// and Block of a whisper's do nothing yet.
fn more(app: &App, id: Id) -> Element<'_, Message> {
    let open = app.notification_more == Some(id);
    let control = button(center(icon(Icon::Dots, 12, theme::TEXT)))
        .width(18)
        .height(18)
        .padding(0)
        .style(theme::notice_button)
        .on_press(Message::NotificationMore((!open).then_some(id)));
    let entry = |words| {
        button(text(words).size(11))
            .width(Fill)
            .padding([4, 9])
            .style(theme::app_menu_item)
    };
    // Official (native strings): a chat's notification offers "Chat
    // Notification Settings" (`Open Chat Settings`); that it opens Settings
    // › Notifications at Chats is thought, not seen.
    let settings = matches!(id, Id::Whisper(_)).then(|| {
        entry(t!("Chat Notification Settings"))
            .on_press(Message::OpenNotifySettings(Some(crate::alerts::Section::Chats)))
    });
    // Official (native strings, and seen): a group channel's notification
    // has "Dismiss" and "Group Notification Settings". A chat of several
    // friends' is thought to have "Chat Notification Settings", not seen.
    let entries = if let Id::Channel { group, .. } = id {
        let multichat = app.chats.group(group).is_some_and(|found| found.multichat);
        let settings =
            if multichat { t!("Chat Notification Settings") } else { t!("Group Notification Settings") };
        column![
            entry(t!("Dismiss")).on_press(Message::DismissNotification(id)),
            entry(settings).on_press(Message::BellGroupSettings(group)),
        ]
    } else {
        column![entry(t!("Report...")), entry(t!("Block...")), settings]
    };
    let menu = open.then(|| {
        container(entries.spacing(2))
            .width(Fill)
            .padding(4)
            .style(theme::top_panel)
            .into()
    });
    let width = if matches!(id, Id::Whisper(_) | Id::Channel { .. }) { 170.0 } else { 84.0 };
    popup(control, menu, Width::StartAligned(width), Message::NotificationMore(None))
}

/// How long ago, as the official client writes it under the bell: "<1m",
/// then "~5m", "~2h", "~3d".
fn age(now: u64, time: u64) -> String {
    let seconds = now.saturating_sub(time);
    match seconds {
        0..60 => "<1m".to_owned(),
        60..3_600 => format!("~{}m", seconds / 60),
        3_600..86_400 => format!("~{}h", seconds / 3_600),
        _ => format!("~{}d", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_counts_what_is_listed_and_is_red_while_some_are_new() {
        assert_eq!(count_mark(0, 0), Mark::None);
        assert_eq!(count_mark(2, 1), Mark::Count(2, true));
        assert_eq!(count_mark(2, 0), Mark::Count(2, false), "seen: white, same number");
    }

    #[test]
    fn ages_are_written_as_the_official_client_does() {
        assert_eq!(age(100, 100), "<1m");
        assert_eq!(age(159, 100), "<1m");
        assert_eq!(age(160, 100), "~1m");
        assert_eq!(age(100 + 5 * 60 + 30, 100), "~5m");
        assert_eq!(age(100 + 2 * 3_600, 100), "~2h");
        assert_eq!(age(100 + 3 * 86_400, 100), "~3d");
        assert_eq!(age(50, 100), "<1m", "a clock behind the server's");
    }
}
