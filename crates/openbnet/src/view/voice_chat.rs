// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice in the chat windows, as the official client shows it: the headset
//! that joins and leaves, who is in voice and how, the ring of a friend;
//! and the question before voice chat is switched on, which is openbnet's.

use iced::widget::{Space, button, center, column, container, mouse_area, opaque, row, space, stack, text};
use iced::{Alignment, Border, Color, Element, Fill, Padding, Shadow, Vector, border};

use super::chat::{BODY, NAME, RULE, SELECTED, TIME};
use super::icons::{Icon, icon, lit_icon};
use super::social::Badge;
use super::{bold, semibold};
use crate::app::calling::{Event, Place, Stage, Trouble};
use crate::app::{App, Message};
use crate::chat::Room;
use crate::look::Shade;
use crate::theme;
use crate::voice::Transmission;

/// The green of voice, as that of someone online.
const GREEN: Shade = theme::ONLINE;
/// Around the card of a ring.
const CARD_LINE: Shade = RULE;
/// Official: `.avatar-container.voice-features.speaking .overlay`, 1.5 px of
/// `--blz-blue-500` inside the picture's edge.
const SPEAKING: Shade = Shade::rgb(0x14, 0x8e, 0xff);

fn hint<'a>(content: impl Into<Element<'a, Message>>, words: String) -> Element<'a, Message> {
    super::tip::tip(
        content,
        container(text(words).size(11)).padding([3, 6]).style(theme::menu),
    )
    .into()
}

/// The headset of a room: joins its voice, green while in it, and leaves.
pub(super) fn headset<'a>(app: &App, room: Room, size: f32, has_voice: bool) -> Element<'a, Message> {
    let inside = app.calling.is_in(room);
    let color = if inside { GREEN } else { theme::TEXT };
    let words = if inside { t!("Leave Voice") } else { t!("Join Voice") };
    let control = button(center(icon(Icon::Headset, 16, color.get())))
        .width(size)
        .height(30)
        .padding(0)
        .style(theme::window_button)
        .on_press_maybe((has_voice || inside).then_some(Message::Call(Event::Turn(room))));
    hint(control, words.to_owned())
}

/// The small headset at the right of a channel's row, over it: joins the
/// channel's voice without opening the channel first, and leaves it.
pub(super) fn channel_headset<'a>(app: &App, room: Room) -> Element<'a, Message> {
    let inside = app.calling.is_in(room);
    let (color, words) =
        if inside { (GREEN, t!("Leave Voice")) } else { (theme::TEXT, t!("Join Voice")) };
    // Official: `.voice-button-small`, lit up #ffffff2e under the pointer.
    let control = button(center(icon(Icon::Headset, 13, color.get())))
        .width(20)
        .height(20)
        .padding(0)
        .style(|_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| Shade::rgba(0xff, 0xff, 0xff, 0x2e as f32 / 255.0).into()),
            border: border::rounded(4),
            ..button::Style::default()
        })
        .on_press(Message::Call(Event::Turn(room)));
    container(hint(control, words.to_owned()))
        .width(Fill)
        .align_x(Alignment::End)
        .padding(Padding::ZERO.top(3).right(6))
        .into()
}

/// The green headset at the top of the main window while in voice, which
/// opens the room.
pub(super) fn top_mark<'a>(app: &App) -> Option<Element<'a, Message>> {
    app.calling.current?;
    let mark = button(center(icon(Icon::Headset, 18, GREEN)))
        .width(32)
        .height(32)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::Call(Event::Show));
    Some(hint(mark, t!("In Voice Chat").to_owned()))
}

/// What stands for a room in the list while the account is in its voice: a
/// speaker in a green ring, round for chats and square for groups.
pub(super) fn rail_picture<'a>(size: f32, round: bool) -> Element<'a, Message> {
    let corner = if round { size / 2.0 } else { 4.0 };
    container(icon(Icon::Speaker, 15, GREEN))
        .center(size)
        .style(move |_| container::Style {
            background: Some(Color::BLACK.into()),
            border: Border { color: GREEN.get(), width: 2.0, radius: corner.into() },
            ..container::Style::default()
        })
        .into()
}

/// The picture of someone who may be in the voice of `room`, in a blue ring
/// while they speak there.
pub(super) fn picture<'a>(
    app: &'a App,
    room: Room,
    account: u64,
    size: f32,
    badge: Option<Badge>,
    on: Color,
) -> Element<'a, Message> {
    let picture = super::chat::picture(app, account, size, badge, on);
    if !app.calling.is_in(room) || !app.speaks(account) {
        return picture;
    }
    let ring = container(Space::new().width(size).height(size)).style(move |_| container::Style {
        border: Border { color: SPEAKING.get(), width: 1.5, radius: (size / 2.0).into() },
        ..container::Style::default()
    });
    stack![picture, ring].into()
}

/// The small pictures of those in a channel's voice, under its name.
pub(super) fn company<'a>(app: &'a App, room: Room, on: Color) -> Option<Element<'a, Message>> {
    let mut there = app.in_voice(room);
    if app.calling.current.is_some_and(|now| now.room == room && now.stage == Stage::In) {
        let own = app.own_account().unwrap_or(0);
        there.insert(0, (own, app.calling.is_muted(&app.settings.voice)));
    }
    if there.is_empty() {
        return None;
    }
    let pictures = there.into_iter().map(|(account, muted)| {
        if muted {
            // Official: a crossed microphone in a ring in their place.
            return container(icon(Icon::MicrophoneOff, 9, theme::TEXT_SOFT))
                .center(16)
                .style(|_| container::Style {
                    border: Border { color: theme::TEXT_SOFT.get(), width: 1.0, radius: 8.0.into() },
                    ..container::Style::default()
                })
                .into();
        }
        picture(app, room, account, 16.0, None, on)
    });
    Some(row(pictures).spacing(4).wrap().into())
}

/// Whether `account` is in the voice of `room`, for those in it to stand
/// first.
pub(super) fn is_there(app: &App, room: Room, account: u64) -> bool {
    app.in_voice(room).iter().any(|(found, _)| *found == account)
}

/// Under the account's own name in voice: how its microphone is let
/// through.
pub(super) fn own_line<'a>(app: &App, room: Room) -> Option<Element<'a, Message>> {
    let current = app.calling.current.filter(|current| current.room == room)?;
    let words = match (current.stage, app.settings.voice.transmission) {
        (Stage::Joining, _) => t!("Joining voice…"),
        (Stage::In, Transmission::OpenMic) => t!("Open Mic"),
        (Stage::In, Transmission::PushToTalk) => t!("Push to talk"),
    };
    Some(text(words).size(11).color(TIME).into())
}

/// A small button with how someone's voice stands.
fn state<'a>(symbol: Icon, color: Color, words: String, press: Option<Message>) -> Element<'a, Message> {
    let control = button(center(lit_icon(symbol, 13, color, theme::TEXT.get())))
        .width(22)
        .height(22)
        .padding(0)
        .style(theme::window_button)
        .on_press_maybe(press);
    hint(control, words)
}

/// The account's own microphone, at the right of its row while in voice:
/// mutes it and opens it again, for everyone to see.
pub(super) fn own_microphone<'a>(app: &App, room: Room) -> Option<Element<'a, Message>> {
    let in_it = app.calling.current.filter(|current| current.room == room && current.stage == Stage::In);
    in_it?;
    let muted = app.calling.is_muted(&app.settings.voice);
    let symbol = if muted { Icon::MicrophoneOff } else { Icon::Microphone };
    let color = if app.own_account().is_some_and(|own| app.speaks(own)) && !muted { GREEN } else { NAME };
    let words = if muted { t!("Unmute") } else { t!("Mute") };
    Some(state(symbol, color.get(), words.to_owned(), Some(Message::Call(Event::Mute))))
}

/// Someone else's speaker, at the right of theirs while they are in voice:
/// mutes them for the user only.
pub(super) fn speaker<'a>(app: &App, room: Room, account: u64) -> Option<Element<'a, Message>> {
    let (_, muted) = app.in_voice(room).into_iter().find(|(found, _)| *found == account)?;
    let inside = app.calling.current.is_some_and(|now| now.room == room && now.stage == Stage::In);
    let unheard = inside && app.calling.unheard.contains(&account);
    let speaks = inside && app.speaks(account);
    let (symbol, color) = if unheard {
        (Icon::SpeakerOff, theme::TEXT_SOFT)
    } else if muted {
        (Icon::MicrophoneOff, theme::TEXT_SOFT)
    } else if speaks {
        (Icon::SpeakerLoud, GREEN)
    } else {
        (Icon::Speaker, NAME)
    };
    let words = match (inside, unheard) {
        (false, _) => t!("In Voice Chat"),
        (true, false) => t!("Mute for me"),
        (true, true) => t!("Unmute for me"),
    };
    let press = inside.then_some(Message::Call(Event::MuteOther(account)));
    Some(state(symbol, color.get(), words.to_owned(), press))
}

/// Beside a conversation with a friend once one of the two is in voice:
/// the account, the ring if there is one, and the friend.
pub(super) fn beside<'a>(app: &'a App, peer: u64, width: f32) -> Option<Element<'a, Message>> {
    let room = Room::Whisper(peer);
    let call = app.calling.calls.get(&peer).copied().unwrap_or_default();
    if !app.calling.is_in(room) && !call.theirs.active && !call.incoming {
        return None;
    }
    let person = |account: u64, name: String, badge, below, end: Option<Element<'a, Message>>| {
        let picture = picture(app, room, account, 24.0, Some(badge), BODY.get());
        let name = text(name).size(12).color(NAME).wrapping(text::Wrapping::None);
        let words = container(column![name, below]).width(Fill).clip(true);
        row![picture, words, end].spacing(8).align_y(Alignment::Center)
    };
    let own = app.own_account().unwrap_or(0);
    let own_name = app.account.as_ref().map(|account| crate::model::display_name(&account.profile));
    let own_name = own_name.unwrap_or_default().split('#').next().unwrap_or_default().to_owned();
    let mut rows = column![
        person(own, own_name, Badge::Online, own_line(app, room), own_microphone(app, room)),
        container(super::chat::rule()).padding([2, 0]),
    ]
    .spacing(10);
    let friend = super::chat::friend(app, peer);
    let name = friend.map(|friend| friend.name().to_owned()).unwrap_or_else(|| {
        let tag = app.chats.conversation(peer).map(|found| found.battle_tag.as_str());
        tag.unwrap_or_default().split('#').next().unwrap_or_default().to_owned()
    });
    if call.ringing {
        let cancel = button(text(t!("Cancel")).size(11).font(bold()))
            .padding([3, 8])
            .style(theme::secondary)
            .on_press(Message::Call(Event::CancelRing(peer)));
        let ring = row![
            icon(Icon::Headset, 13, GREEN),
            text(t!("Notifying…")).size(11).color(NAME).width(Fill),
            cancel
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        rows = rows.push(card(ring));
    } else if call.incoming && !app.calling.is_in(room) {
        let answer = |words: &'static str, primary: bool, event: Event| {
            button(center(text(words).size(11).font(bold())))
                .width(Fill)
                .height(22)
                .padding(0)
                .style(if primary { theme::primary } else { theme::secondary })
                .on_press(Message::Call(event))
        };
        let ring = column![
            text(t!("{name} wants to voice chat with you", name = name)).size(11).font(semibold()).color(NAME),
            row![
                answer(t!("Join"), true, Event::Turn(room)),
                answer(t!("Ignore"), false, Event::Ignore(peer)),
            ]
            .spacing(6),
        ]
        .spacing(8);
        rows = rows.push(card(ring));
    }
    let badge = Badge::of_status(&super::chat::friend_status(app, peer));
    rows = rows.push(person(peer, name, badge, None, speaker(app, room, peer)));
    let column = container(rows).width(width).height(Fill).padding(Padding::new(14.0)).clip(true);
    Some(column.into())
}

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Fill)
        .padding(9)
        .style(|_| container::Style {
            background: Some(SELECTED.into()),
            border: Border { color: CARD_LINE.get(), width: 1.0, radius: 3.0.into() },
            ..container::Style::default()
        })
        .into()
}

/// What voice chat is and whom it tells what.
pub(super) const MEANS: &str = mark!("Voice chat uses Vivox, a service of Unity, like the official app does. \
    OpenBattlenet downloads Unity's own Vivox library (about 13 MB) and runs it on this computer. \
    It is not free software, and Unity's terms apply to it.");
pub(super) const RISK: &str = mark!("Vivox receives your voice, your internet address and your voice chat \
    account. Vivox or Blizzard may be able to tell that you use a Linux client, and your account \
    could be suspended or closed. This is at your own risk.");
pub(super) const NEEDS_NETWORK: &str = mark!("Being online is required to download the Vivox voice library.");
const NEEDS_SERVICES: &str = mark!("Voice chat needs Battle.net's social and login services, which \
    are off. You can turn them on in Settings › App.");

/// What keeps the library from coming, or how far it is.
fn progress<'a>(app: &App) -> Option<Element<'a, Message>> {
    let calling = &app.calling;
    let (words, color) = if let Some(bytes) = calling.loading {
        let percent = bytes * 100 / openbnet_voice::library::DOWNLOAD;
        (t!("Downloading the Vivox voice library… {percent}%", percent = percent), theme::TEXT)
    } else if app.settings.voice.enabled {
        return None;
    } else if calling.offline || calling.trouble == Some(Trouble::Offline) {
        (crate::tr::text(NEEDS_NETWORK).to_owned(), theme::WARNING)
    } else if let Some(Trouble::Other(why)) = &calling.trouble {
        (t!("The Vivox voice library could not be installed: {why}", why = why), theme::WARNING)
    } else {
        return None;
    };
    Some(text(words).size(12).color(color).into())
}

/// The first part of Settings › Voice Chat: whether there is any.
pub(super) fn setting<'a>(app: &App) -> Element<'a, Message> {
    let services = app.settings.client.online_services;
    let on = app.settings.voice.enabled;
    let mut tick = iced::widget::checkbox(on)
        .label(t!("Turn on voice chat"))
        .text_size(12)
        .size(15)
        .spacing(10);
    // It can always be turned off.
    if app.calling.loading.is_none() && (services || on) {
        tick = tick.on_toggle(|on| {
            Message::Call(if on { Event::Ask(Place::Settings) } else { Event::Off })
        });
    }
    let mut about = column![text(crate::tr::text(MEANS)).size(12).color(theme::TEXT_SOFT)].spacing(6);
    if !services {
        about = about.push(text(crate::tr::text(NEEDS_SERVICES)).size(12).color(theme::WARNING));
    }
    about = about.push(progress(app));
    column![
        super::settings::section(t!("Voice Chat")),
        tick,
        container(about).padding(Padding::ZERO.left(25)),
    ]
    .spacing(12)
    .into()
}

/// Asked before voice chat is switched on, over the window it was asked
/// in.
pub(super) fn question<'a>(app: &App, place: Place) -> Option<Element<'a, Message>> {
    if app.calling.asked != Some(place) {
        return None;
    }
    let loading = app.calling.loading.is_some();
    let services = app.settings.client.online_services;
    let no = Message::Call(Event::Answer(false));
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(no.clone());
    let title = text(t!("Turn on voice chat?")).size(15).font(bold()).color(theme::TEXT).width(Fill);
    let choice = |label: &'static str, least: f32, primary: bool, press: Option<Message>| {
        button(center(text(label).size(12).font(bold())))
            .width(crate::fit::width(least, [label], 12.0, bold()))
            .height(28)
            .padding(0)
            .style(if primary { theme::primary } else { theme::secondary })
            .on_press_maybe(press)
    };
    let yes = (!(loading && app.calling.agreed()) && services && !app.calling.offline).then_some(Message::Call(Event::Answer(true)));
    let terms = button(text(t!("Read Unity's terms")).size(12).font(bold()))
        .padding(0)
        .style(theme::link)
        .on_press(Message::Call(Event::Terms));
    let mut panel = column![
        row![title, close].align_y(Alignment::Start),
        text(crate::tr::text(MEANS)).size(12).color(theme::TEXT_SOFT),
        terms,
        text(crate::tr::text(RISK)).size(12).color(theme::WARNING),
    ]
    .spacing(12);
    if !services {
        panel = panel.push(text(crate::tr::text(NEEDS_SERVICES)).size(12).color(theme::WARNING));
    }
    panel = panel.push(progress(app));
    panel = panel.push(
        row![
            choice(t!("I Agree, Turn On"), 150.0, true, yes),
            choice(t!("Cancel"), 80.0, false, Some(no.clone())),
            Space::new().width(Fill)
        ]
        .spacing(8)
        .padding(Padding::ZERO.top(4)),
    );
    let panel = container(panel).width(430).padding(18).style(|_| container::Style {
        background: Some(Shade::rgb(0x15, 0x17, 0x1e).into()),
        border: Border { color: theme::LINE.get(), width: 1.0, radius: 3.0.into() },
        shadow: Shadow {
            color: Shade::rgba(0, 0, 0, 0.5).get(),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..container::Style::default()
    });
    let scrim = container(space()).width(Fill).height(Fill).style(|_| container::Style {
        background: Some(Shade::rgba(0, 0, 0, 0.35).into()),
        border: border::rounded(4),
        ..container::Style::default()
    });
    Some(stack![opaque(mouse_area(scrim).on_press(no)), center(opaque(panel))].into())
}
