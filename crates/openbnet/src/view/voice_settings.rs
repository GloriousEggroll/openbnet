// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Voice Chat, laid out as in the official client: "Speakers &
//! Headphones" and "Microphone", each with a device and its volume, the
//! microphone's level meter and test, the transmission mode, and the keys.

use iced::widget::{
    Space, button, center, column, container, mouse_area, opaque, row, slider, space, stack, text,
};
use iced::{Alignment, Border, Color, Element, Fill, Padding, Shadow, Vector};

use super::icons::{Icon, icon};
use super::{bold, caption, menu, tip};
use crate::app::calling::Event as Call;
use crate::app::{App, Message};
use crate::model::MenuEntry;
use crate::popup::{Width, popup};
use crate::shortcuts::Keys;
use crate::theme;
use crate::voice::{Binding, Event, Input, List, SEGMENTS, Transmission, VoiceSettings};

/// The official widths: the device lists, the transmission mode, the volumes.
const DEVICE_WIDTH: f32 = 233.0;
const MODE_WIDTH: f32 = 180.0;
const CONTROL_HEIGHT: f32 = 28.0;
/// The space between a heading and the controls under it.
const INDENT: f32 = 20.0;
const SYSTEM_DEFAULT: &str = mark!("System Default Device");
const NO_MICROPHONE: &str = mark!("None (Disable Microphone)");
/// Official `Phoenix--VoiceSettingsWidget #keyChordLabel`: its border, on
/// hover and focus, and while it waits for a key.
const KEY_LINE: Color = Color::from_rgb8(0x4d, 0x4e, 0x54);
const KEY_LINE_HOVER: Color = Color::from_rgb8(0x69, 0x6b, 0x6f);
const KEY_LINE_LISTENING: Color = Color::from_rgb8(0x3f, 0x41, 0x47);
/// The meter's pills, as the official client's pictures colour them
/// (`resources/controls/darktheme/power_meter_pill_*.svg`, 8 by 20 with
/// corners of 2): unlit `inactive` #292B33; lit by sound too quiet to be
/// speech `disabled` #5A5D70; lit by speech `active` #148EFF.
const METER_OFF: Color = Color::from_rgb8(0x29, 0x2b, 0x33);
const METER_QUIET: Color = Color::from_rgb8(0x5a, 0x5d, 0x70);
const METER_SPEECH: Color = Color::from_rgb8(0x14, 0x8e, 0xff);
/// The slider: the part up to the handle is `--blz-blue-500` (as
/// `theme::ACCENT_HOVER`), the rest the key button's border colour, and the
/// handle the official `slider-thumb:active` `#b3d7ff`.
const SLIDER_REST: Color = KEY_LINE;
const SLIDER_HANDLE: Color = Color::from_rgb8(0xb3, 0xd7, 0xff);

/// The page.
pub fn page(app: &App) -> Element<'_, Message> {
    let settings = &app.settings.voice;
    let voice = &app.voice;
    let speakers = column![
        heading(t!("Speakers & Headphones")),
        indent(row![
            labelled(t!("OUTPUT DEVICE"), None, output_list(app)),
            labelled(t!("VOLUME"), None, volume(settings.output_volume, Event::OutputVolume)),
        ]
        .spacing(14)),
    ]
    .spacing(10);
    let test = button(fitted(
        text(if voice.testing { t!("End Test") } else { t!("Test Microphone") }).size(12).font(bold()),
    ))
    .padding([0, 16])
    .height(26)
    .style(theme::secondary)
    .on_press_maybe((!settings.microphone_off).then_some(Message::Voice(Event::Test)));
    let mut microphone = column![
        row![
            labelled(t!("INPUT DEVICE"), None, input_list(app)),
            labelled(t!("VOLUME"), None, volume(settings.input_volume, Event::InputVolume)),
        ]
        .spacing(14),
        meter(voice.lit(settings)),
        test,
    ]
    .spacing(14);
    if let Some(error) = &voice.test_error {
        microphone = microphone.push(text(error.as_str()).size(12).color(theme::WARNING));
    }
    let mode = labelled(
        t!("TRANSMISSION MODE"),
        Some(t!("Choose how voice should be activated.")),
        transmission_list(app),
    );
    let mut keys = column![mode].spacing(14);
    if settings.transmission == Transmission::PushToTalk {
        let mut push = column![key_control(app, Binding::PushToTalk)].spacing(6);
        if settings.push_to_talk_key.is_none() {
            push = push.push(
                text(t!("Assign a key to use this feature.")).size(12).color(theme::WARNING),
            );
        }
        push = push.push(reach(app, Binding::PushToTalk));
        keys = keys.push(labelled(t!("PUSH TO TALK KEY"), None, push));
    }
    keys = keys.push(labelled(
        t!("TOGGLE MUTE KEY"),
        Some(t!("Choose a key that will mute/unmute your microphone.")),
        column![key_control(app, Binding::ToggleMute), reach(app, Binding::ToggleMute)].spacing(6),
    ));
    if let Keys::Given { desk: Some(_), .. } = &app.calling.keys
        && app.settings.voice.enabled
    {
        keys = keys.push(
            button(text(t!("Change in the desktop's settings")).size(12).font(bold()))
                .padding(0)
                .style(theme::link)
                .on_press(Message::Call(Call::ChangeKeys)),
        );
    }
    let microphone =
        column![heading(t!("Microphone")), indent(column![microphone, keys].spacing(14))].spacing(10);
    column![super::voice_chat::setting(app), speakers, microphone].spacing(20).padding(Padding::new(0.0).top(12)).into()
}

/// A question over the settings: resetting them, or a key already set.
pub fn question(app: &App) -> Option<Element<'_, Message>> {
    let voice = &app.voice;
    let (words, yes, no, answer): (String, &str, &str, fn(bool) -> Event) =
        if let Some(conflict) = &voice.conflict {
            let other = match conflict.wanted {
                Binding::PushToTalk => Binding::ToggleMute,
                Binding::ToggleMute => Binding::PushToTalk,
            };
            let words = t!("That key is bound to {old}. Do you want to use it for {new} instead?", old = other.name(), new = conflict.wanted.name());
            (words, t!("Yes"), t!("No"), Event::UseAnyway)
        } else if voice.asking_reset {
            let words =
                t!("Are you sure you want to reset your Voice Settings back to their default values?");
            (words.to_owned(), t!("Reset"), t!("Cancel"), Event::Reset)
        } else {
            return None;
        };
    let close = button(center(icon(Icon::Close, 10, theme::TEXT_SOFT)))
        .width(20)
        .height(20)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::Voice(answer(false)));
    let words = text(words).size(13).color(theme::TEXT).width(Fill);
    let button_of = |label: &'static str, primary: bool, yes: bool| {
        button(center(text(label).size(12).font(bold())))
            .width(crate::fit::width(90.0, [label], 12.0, bold()))
            .height(26)
            .padding(0)
            .style(if primary { theme::primary } else { theme::secondary })
            .on_press(Message::Voice(answer(yes)))
    };
    let yes = button_of(yes, true, true);
    let no = button_of(no, false, false);
    let card = column![
        row![words, close].spacing(8),
        row![yes, no].spacing(6),
    ]
    .spacing(14)
    .padding(Padding::new(20.0).top(14).right(8));
    let card = container(card).width(330).style(|_| container::Style {
        background: Some(theme::PANEL_RAISED.into()),
        border: Border { color: theme::LINE, width: 1.0, radius: 4.0.into() },
        shadow: Shadow {
            color: Color::from_rgba8(0, 0, 0, 0.48),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        ..container::Style::default()
    });
    let scrim = container(space()).width(Fill).height(Fill).style(|_| container::Style {
        background: Some(Color::from_rgba8(0, 0, 0, 0.35).into()),
        border: iced::border::rounded(4),
        ..container::Style::default()
    });
    let scrim = opaque(mouse_area(scrim).on_press(Message::Voice(answer(false))));
    Some(stack![scrim, center(opaque(card))].into())
}

/// Words in a button as wide as they are, in the middle of its height.
fn fitted<'a>(words: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(words).height(Fill).align_y(Alignment::Center).into()
}

fn heading(name: &str) -> Element<'_, Message> {
    text(name).size(15).font(bold()).color(theme::TEXT).into()
}

fn indent<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).padding(Padding::new(0.0).left(INDENT)).into()
}

/// A control with its caption above, and an (i) with what it is for.
fn labelled<'a>(
    label: &'a str,
    explanation: Option<&str>,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut caption_row = row![caption(label)].align_y(Alignment::Center);
    if let Some(explanation) = explanation {
        let mark = tip(
            container(icon(Icon::Info, 11, theme::TEXT_SOFT)).padding([0, 5]),
            Some(explanation.to_owned()),
            iced::widget::tooltip::Position::Top,
        );
        caption_row = caption_row.push(mark);
    }
    column![caption_row, control.into()].spacing(5).into()
}

/// What the sound server calls `name`, or the name if it has no such
/// device now.
fn device_label<'a>(devices: Option<&'a [crate::audio::Device]>, name: &'a str) -> &'a str {
    devices
        .and_then(|devices| devices.iter().find(|device| device.name == name))
        .map_or(name, |device| device.label.as_str())
}

fn output_list(app: &App) -> Element<'_, Message> {
    let settings = &app.settings.voice;
    let outputs = app.voice.devices.as_ref().and_then(|found| found.as_ref().ok());
    let outputs = outputs.map(|found| found.outputs.as_slice());
    let shown = settings
        .output_device
        .as_deref()
        .map_or(crate::tr::text(SYSTEM_DEFAULT), |name| device_label(outputs, name));
    let mut entries = vec![entry(crate::tr::text(SYSTEM_DEFAULT), settings.output_device.is_none(), Event::Output(None))];
    for device in outputs.unwrap_or_default() {
        let chosen = settings.output_device.as_deref() == Some(device.name.as_str());
        entries.push(entry(&device.label, chosen, Event::Output(Some(device.name.clone()))));
    }
    dropdown(app, List::Output, shown, entries, DEVICE_WIDTH)
}

fn input_list(app: &App) -> Element<'_, Message> {
    let settings = &app.settings.voice;
    let inputs = app.voice.devices.as_ref().and_then(|found| found.as_ref().ok());
    let inputs = inputs.map(|found| found.inputs.as_slice());
    let shown = if settings.microphone_off {
        crate::tr::text(NO_MICROPHONE)
    } else {
        settings.input_device.as_deref().map_or(crate::tr::text(SYSTEM_DEFAULT), |name| device_label(inputs, name))
    };
    let default = settings.input_device.is_none() && !settings.microphone_off;
    let mut entries = vec![entry(crate::tr::text(SYSTEM_DEFAULT), default, Event::Input(Input::Default))];
    for device in inputs.unwrap_or_default() {
        let chosen = !settings.microphone_off
            && settings.input_device.as_deref() == Some(device.name.as_str());
        entries.push(entry(&device.label, chosen, Event::Input(Input::Device(device.name.clone()))));
    }
    entries.push(entry(crate::tr::text(NO_MICROPHONE), settings.microphone_off, Event::Input(Input::Off)));
    dropdown(app, List::Input, shown, entries, DEVICE_WIDTH)
}

fn transmission_list(app: &App) -> Element<'_, Message> {
    let chosen = app.settings.voice.transmission;
    let entries = Transmission::ALL
        .into_iter()
        .map(|mode| entry(mode.name(), mode == chosen, Event::Transmission(mode)))
        .collect();
    dropdown(app, List::Transmission, chosen.name(), entries, MODE_WIDTH)
}

fn entry(label: &str, selected: bool, event: Event) -> MenuEntry<Message> {
    MenuEntry::Item { label: label.to_owned(), selected, value: Message::Voice(event) }
}

/// What is chosen, and an arrow; the list opens under it.
fn dropdown<'a>(
    app: &App,
    list: List,
    shown: &str,
    entries: Vec<MenuEntry<Message>>,
    width: f32,
) -> Element<'a, Message> {
    let open = app.voice.open == Some(list);
    let control = button(
        row![
            container(text(shown.to_owned()).size(12).wrapping(text::Wrapping::None))
                .width(Fill)
                .clip(true),
            icon(Icon::ChevronDown, 12, theme::TEXT_SOFT),
        ]
        .spacing(6)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(width)
    .height(CONTROL_HEIGHT)
    .padding([0, 10])
    .style(theme::control(open))
    .on_press(Message::Voice(Event::Toggle(list)));
    let list = open.then(|| menu(entries));
    popup(control, list, Width::StartAligned(width), Message::Voice(Event::CloseList))
}

/// A volume, 0 to 100, saved when let go of.
fn volume<'a>(value: u8, change: fn(u8) -> Event) -> Element<'a, Message> {
    let slider = slider(0..=100u8, value, move |value| Message::Voice(change(value)))
        .on_release(Message::Voice(Event::VolumeSet))
        .width(Fill)
        .style(|_, _| slider::Style {
            rail: slider::Rail {
                backgrounds: (theme::ACCENT_HOVER.into(), SLIDER_REST.into()),
                width: 4.0,
                border: iced::border::rounded(2),
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius: 7.0 },
                background: SLIDER_HANDLE.into(),
                border_width: 0.0,
                border_color: Color::TRANSPARENT,
            },
        });
    container(slider).height(CONTROL_HEIGHT).align_y(Alignment::Center).into()
}

/// The level meter: a row of squares, `lit` of them lit from the left.
/// Those lit are blue once the sound is loud enough to be speech, grey
/// below that, as the official meter shows them.
fn meter<'a>(lit: usize) -> Element<'a, Message> {
    let on = if crate::voice::is_speech(lit) { METER_SPEECH } else { METER_QUIET };
    row((0..SEGMENTS).map(|index| {
        let color = if index < lit { on } else { METER_OFF };
        container(Space::new().width(Fill).height(17))
            .style(move |_| container::Style {
                background: Some(color.into()),
                border: iced::border::rounded(2),
                ..container::Style::default()
            })
            .into()
    }))
    .spacing(4)
    .width(Fill)
    .into()
}

/// Under a key: whether it works in games too, and as which key, which the
/// desktop decides.
fn reach(app: &App, binding: Binding) -> Option<Element<'_, Message>> {
    let settings = &app.settings.voice;
    if !settings.enabled || settings.key(binding).is_none() {
        return None;
    }
    let only_here = || t!("Works only while a window of OpenBattlenet is active.").to_owned();
    let words = match &app.calling.keys {
        Keys::Asked => return None,
        Keys::Refused => only_here(),
        Keys::Unknown => {
            t!("To use it in games too, install OpenBattlenet's entry in the application menu.").to_owned()
        }
        Keys::Given { keys, .. } => match keys.get(&binding) {
            None => only_here(),
            Some(key) if !key.is_empty() => t!("Works in games too: {key}", key = key),
            Some(_) => match crate::shortcuts::hyprland_name(binding) {
                Some(name) => {
                    t!("To use it in games too, bind a key to this in Hyprland: {name}", name = name)
                }
                None => t!("To use it in games too, give it a key in the desktop's settings.").to_owned(),
            },
        },
    };
    Some(text(words).size(12).color(theme::TEXT_SOFT).into())
}

/// The button showing a key, which waits for a new one when pressed, and
/// "Clear" beside it once one is set.
fn key_control(app: &App, binding: Binding) -> Element<'_, Message> {
    let settings: &VoiceSettings = &app.settings.voice;
    let listening = app.voice.listening == Some(binding);
    let words = if listening {
        t!("Press a new key binding...").to_owned()
    } else {
        settings.key(binding).unwrap_or(t!("Click to set")).to_owned()
    };
    let control = button(fitted(text(words).size(12).font(bold()).wrapping(text::Wrapping::None)))
        .height(CONTROL_HEIGHT)
        .padding([0, 38])
        .style(move |_, status| {
            let (line, width) = match status {
                _ if listening => (KEY_LINE_LISTENING, 1.0),
                button::Status::Hovered => (KEY_LINE_HOVER, 2.0),
                button::Status::Pressed => (KEY_LINE_LISTENING, 2.0),
                _ => (KEY_LINE, 1.0),
            };
            button::Style {
                background: None,
                text_color: theme::TEXT,
                border: Border { color: line, width, radius: 4.0.into() },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(Message::Voice(Event::Listen(binding)));
    let mut line = row![control].spacing(8).align_y(Alignment::Center);
    if settings.key(binding).is_some() && !listening {
        line = line.push(
            button(text(t!("Clear")).size(12).font(bold()))
                .padding(0)
                .style(theme::link)
                .on_press(Message::Voice(Event::Clear(binding))),
        );
    }
    line.into()
}
