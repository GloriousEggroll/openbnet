// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Voice Chat, as in the official client: the speakers and the
//! microphone with their volumes, a microphone test with a level meter,
//! open mic or push to talk, and the keys for push to talk and for muting.
//!
//! Being in voice is `app::calling`'s. The keys work while one of
//! openbnet's windows has the keyboard; reaching them while a game is in
//! front needs the desktop's global shortcuts (on Wayland, the
//! `GlobalShortcuts` portal), which openbnet does not use yet.

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, StreamExt};
use iced::keyboard::{self, Key, key::Named};
use iced::Subscription;
use serde::{Deserialize, Serialize};

use crate::app::Message;
use crate::audio::{self, Devices};

/// The volumes' places after "Reset to Defaults" in the official client, as
/// shares of their sliders: half way for the speakers, further for the
/// microphone.
pub const DEFAULT_OUTPUT_VOLUME: u8 = 50;
pub const DEFAULT_INPUT_VOLUME: u8 = 83;
/// The squares of the level meter, as many as the official client has.
pub const SEGMENTS: usize = 49;
/// From how many lit segments the meter takes the sound for speech and
/// lights blue rather than grey: in the official client's meter, quiet
/// sound lights two grey and speech three or more blue. The official
/// decides by its voice library's voice detection, which openbnet does
/// not have; this level stands in for it.
pub const SPEECH_SEGMENTS: usize = 3;

/// Whether `lit` segments are lit by speech.
pub fn is_speech(lit: usize) -> bool {
    lit >= SPEECH_SEGMENTS
}
/// The quietest the meter shows, in decibels below full scale.
const FLOOR_DB: f32 = -60.0;
/// How long after Escape was taken as a key the same press may still come
/// as "close the settings".
const ESCAPE_GRACE: std::time::Duration = std::time::Duration::from_millis(250);

/// Settings › Voice Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    /// The user agreed to voice chat and to its library, see
    /// [`crate::app::calling`]. Not in the official client.
    pub enabled: bool,
    /// "OUTPUT DEVICE": the sound server's name for it; `None` is "System
    /// Default Device".
    pub output_device: Option<String>,
    /// "VOLUME" of the speakers, 0 to 100.
    pub output_volume: u8,
    /// "INPUT DEVICE", the same way.
    pub input_device: Option<String>,
    /// "None (Disable Microphone)" was chosen as the input device.
    pub microphone_off: bool,
    /// "VOLUME" of the microphone, 0 to 100.
    pub input_volume: u8,
    /// "TRANSMISSION MODE".
    pub transmission: Transmission,
    /// "PUSH TO TALK KEY", as shown, such as `Ctrl+V`.
    pub push_to_talk_key: Option<String>,
    /// "TOGGLE MUTE KEY".
    pub toggle_mute_key: Option<String>,
}

impl Default for VoiceSettings {
    fn default() -> VoiceSettings {
        VoiceSettings {
            enabled: false,
            output_device: None,
            output_volume: DEFAULT_OUTPUT_VOLUME,
            input_device: None,
            microphone_off: false,
            input_volume: DEFAULT_INPUT_VOLUME,
            transmission: Transmission::OpenMic,
            push_to_talk_key: None,
            toggle_mute_key: None,
        }
    }
}

impl VoiceSettings {
    pub fn key(&self, binding: Binding) -> Option<&str> {
        match binding {
            Binding::PushToTalk => self.push_to_talk_key.as_deref(),
            Binding::ToggleMute => self.toggle_mute_key.as_deref(),
        }
    }

    fn key_mut(&mut self, binding: Binding) -> &mut Option<String> {
        match binding {
            Binding::PushToTalk => &mut self.push_to_talk_key,
            Binding::ToggleMute => &mut self.toggle_mute_key,
        }
    }
}

/// How the microphone is let through.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transmission {
    #[default]
    OpenMic,
    PushToTalk,
}

impl Transmission {
    pub const ALL: [Transmission; 2] = [Transmission::OpenMic, Transmission::PushToTalk];

    pub fn name(self) -> &'static str {
        match self {
            Transmission::OpenMic => t!("Open Mic"),
            Transmission::PushToTalk => t!("Push to talk"),
        }
    }
}

/// What a key can be set for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    PushToTalk,
    ToggleMute,
}

impl Binding {
    /// As the official client names it when one key would do both.
    pub fn name(self) -> &'static str {
        match self {
            Binding::PushToTalk => t!("Push-To-Talk"),
            Binding::ToggleMute => t!("Toggle Mute/Unmute"),
        }
    }

    fn other(self) -> Binding {
        match self {
            Binding::PushToTalk => Binding::ToggleMute,
            Binding::ToggleMute => Binding::PushToTalk,
        }
    }
}

/// The dropdowns of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Output,
    Input,
    Transmission,
}

/// A choice of microphone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Default,
    Device(String),
    Off,
}

/// A key that would do both things, waiting for the user's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub key: String,
    /// What the key is wanted for; it is set for the other now.
    pub wanted: Binding,
}

/// What the page shows that is not saved.
#[derive(Debug, Clone, Default)]
pub struct Voice {
    /// The devices, once the sound server told them, or why not.
    pub devices: Option<Result<Devices, String>>,
    pub open: Option<List>,
    /// "Test Microphone" was pressed and not ended.
    pub testing: bool,
    /// How loud the microphone last was (0 to 1), while testing.
    pub level: f32,
    /// Why the microphone could not be heard.
    pub test_error: Option<String>,
    /// The key button waiting for a key.
    pub listening: Option<Binding>,
    /// A modifier key held while listening, which is the key if nothing
    /// else is pressed with it.
    held: Option<String>,
    pub conflict: Option<Conflict>,
    /// "Are you sure you want to reset your Voice Settings…?"
    pub asking_reset: bool,
    /// When Escape was taken as a key, so it does not also close the
    /// settings.
    escape_taken: Option<std::time::Instant>,
}

/// Something done on the page, or heard from the sound server.
#[derive(Debug, Clone)]
pub enum Event {
    Devices(Result<Devices, String>),
    Toggle(List),
    CloseList,
    Output(Option<String>),
    Input(Input),
    Transmission(Transmission),
    OutputVolume(u8),
    InputVolume(u8),
    /// A volume slider was let go of.
    VolumeSet,
    /// "Test Microphone", or "End Test".
    Test,
    Level(f32),
    TestFailed(String),
    Listen(Binding),
    Pressed(Key, keyboard::Modifiers),
    Released(Key),
    Clear(Binding),
    /// The answer to "That key is bound to …".
    UseAnyway(bool),
    AskReset,
    /// The answer to "Are you sure…?".
    Reset(bool),
}

impl Voice {
    /// The page is left: the test ends, and so does waiting for a key.
    pub fn leave(&mut self) {
        let devices = self.devices.take();
        *self = Voice { devices, ..Voice::default() };
    }

    /// Whether Escape is for the page: a key button waits for a key, it
    /// was such a key just now, or it answers a question with "no".
    pub fn escape(&mut self) -> bool {
        let just = self.escape_taken.take().is_some_and(|when| when.elapsed() < ESCAPE_GRACE);
        let asked = self.conflict.take().is_some() | std::mem::take(&mut self.asking_reset);
        just || asked || self.listening.is_some()
    }

    /// Lit squares of the meter.
    pub fn lit(&self, settings: &VoiceSettings) -> usize {
        if self.testing && !settings.microphone_off {
            lit_segments(self.level, gain(settings.input_volume))
        } else {
            0
        }
    }

    /// What runs while the page is open: the device lists are read when it
    /// opens, the microphone is heard while it is tested, and the keyboard
    /// while a key is awaited.
    pub fn subscription(&self, settings: &VoiceSettings, shown: bool) -> Subscription<Message> {
        if !shown {
            return Subscription::none();
        }
        let mut all = vec![Subscription::run(read_devices)];
        if self.testing && !settings.microphone_off {
            all.push(Subscription::run_with(settings.input_device.clone(), hear));
        }
        if self.listening.is_some() {
            all.push(iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    Some(Message::Voice(Event::Pressed(key, modifiers)))
                }
                iced::Event::Keyboard(keyboard::Event::KeyReleased { key, .. }) => {
                    Some(Message::Voice(Event::Released(key)))
                }
                _ => None,
            }));
        }
        Subscription::batch(all)
    }
}

/// Carries out `event`; true when the settings changed and are to be saved.
pub fn update(voice: &mut Voice, settings: &mut VoiceSettings, event: Event) -> bool {
    if !matches!(event, Event::Pressed(..)) {
        voice.escape_taken = None;
    }
    let changed = match event {
        Event::Devices(devices) => {
            voice.devices = Some(devices);
            false
        }
        Event::Toggle(list) => {
            voice.open = (voice.open != Some(list)).then_some(list);
            false
        }
        Event::CloseList => {
            voice.open = None;
            false
        }
        Event::Output(device) => {
            voice.open = None;
            settings.output_device = device;
            true
        }
        Event::Input(input) => {
            voice.open = None;
            (settings.input_device, settings.microphone_off) = match input {
                Input::Default => (None, false),
                Input::Device(name) => (Some(name), false),
                Input::Off => (None, true),
            };
            if settings.microphone_off {
                voice.testing = false;
            }
            true
        }
        Event::Transmission(transmission) => {
            voice.open = None;
            settings.transmission = transmission;
            true
        }
        Event::OutputVolume(volume) => {
            settings.output_volume = volume.min(100);
            false
        }
        Event::InputVolume(volume) => {
            settings.input_volume = volume.min(100);
            false
        }
        Event::VolumeSet => true,
        Event::Test => {
            voice.testing = !voice.testing && !settings.microphone_off;
            voice.level = 0.0;
            voice.test_error = None;
            false
        }
        Event::Level(level) => {
            if voice.testing {
                voice.level = level;
            }
            false
        }
        Event::TestFailed(error) => {
            voice.testing = false;
            voice.level = 0.0;
            voice.test_error = Some(error);
            false
        }
        Event::Listen(binding) => {
            // Pressing the button again stops waiting.
            voice.listening = (voice.listening != Some(binding)).then_some(binding);
            voice.held = None;
            false
        }
        Event::Pressed(key, modifiers) => {
            let Some(binding) = voice.listening else { return false };
            match modifier_name(&key) {
                Some(name) => {
                    voice.held.get_or_insert_with(|| name.to_owned());
                    false
                }
                None => {
                    let Some(name) = key_name(&key, modifiers) else { return false };
                    voice.escape_taken = (key == Key::Named(Named::Escape))
                        .then(std::time::Instant::now);
                    bind(voice, settings, binding, name)
                }
            }
        }
        Event::Released(key) => {
            // A modifier pressed and let go alone is the key.
            match (voice.listening, voice.held.take()) {
                (Some(binding), Some(name)) if modifier_name(&key) == Some(name.as_str()) => {
                    bind(voice, settings, binding, name)
                }
                (_, held) => {
                    voice.held = held;
                    false
                }
            }
        }
        Event::Clear(binding) => {
            voice.listening = None;
            settings.key_mut(binding).take().is_some()
        }
        Event::UseAnyway(yes) => match voice.conflict.take() {
            Some(conflict) if yes => {
                *settings.key_mut(conflict.wanted.other()) = None;
                *settings.key_mut(conflict.wanted) = Some(conflict.key);
                true
            }
            _ => false,
        },
        Event::AskReset => {
            voice.asking_reset = true;
            false
        }
        Event::Reset(yes) => {
            voice.asking_reset = false;
            if yes {
                *settings = VoiceSettings::default();
                voice.testing = false;
                voice.listening = None;
            }
            yes
        }
    };
    changed
}

/// Sets `name` for `binding`, or asks first when it is set for the other.
fn bind(voice: &mut Voice, settings: &mut VoiceSettings, binding: Binding, name: String) -> bool {
    voice.listening = None;
    voice.held = None;
    if settings.key(binding.other()) == Some(name.as_str()) {
        voice.conflict = Some(Conflict { key: name, wanted: binding });
        return false;
    }
    *settings.key_mut(binding) = Some(name);
    true
}

/// A modifier key's name, as part of a key and alone.
fn modifier_name(key: &Key) -> Option<&'static str> {
    match key {
        Key::Named(Named::Control) => Some("Ctrl"),
        Key::Named(Named::Alt) => Some("Alt"),
        Key::Named(Named::Shift) => Some("Shift"),
        Key::Named(Named::Super | Named::Meta) => Some("Meta"),
        _ => None,
    }
}

/// A key as the settings name it, a modifier alone too.
pub fn pressed_name(key: &Key, modifiers: keyboard::Modifiers) -> Option<String> {
    modifier_name(key).map(str::to_owned).or_else(|| key_name(key, modifiers))
}

/// How a key is shown, with the modifiers held, as the official client
/// writes them: `Ctrl+Shift+V`, `Escape`, `F5`.
pub fn key_name(key: &Key, modifiers: keyboard::Modifiers) -> Option<String> {
    let base = match key {
        Key::Character(character) => {
            let character = character.as_str();
            if character == " " { "Space".to_owned() } else { character.to_uppercase() }
        }
        Key::Named(named) => match named {
            Named::Escape => "Escape".to_owned(),
            Named::Space => "Space".to_owned(),
            Named::Enter => "Return".to_owned(),
            Named::Tab => "Tab".to_owned(),
            Named::Backspace => "Backspace".to_owned(),
            Named::Delete => "Del".to_owned(),
            Named::Insert => "Ins".to_owned(),
            Named::Home => "Home".to_owned(),
            Named::End => "End".to_owned(),
            Named::PageUp => "PgUp".to_owned(),
            Named::PageDown => "PgDown".to_owned(),
            Named::ArrowUp => "Up".to_owned(),
            Named::ArrowDown => "Down".to_owned(),
            Named::ArrowLeft => "Left".to_owned(),
            Named::ArrowRight => "Right".to_owned(),
            Named::CapsLock => "CapsLock".to_owned(),
            Named::NumLock => "NumLock".to_owned(),
            Named::ScrollLock => "ScrollLock".to_owned(),
            Named::Pause => "Pause".to_owned(),
            Named::PrintScreen => "Print".to_owned(),
            other => {
                let name = format!("{other:?}");
                // F1 to F35 come as such; others by their names.
                name.strip_prefix('F')
                    .filter(|number| number.parse::<u8>().is_ok())
                    .map_or(name.clone(), |number| format!("F{number}"))
            }
        },
        Key::Unidentified => return None,
    };
    let mut name = String::new();
    for (held, label) in [
        (modifiers.control(), "Ctrl+"),
        (modifiers.alt(), "Alt+"),
        (modifiers.shift(), "Shift+"),
        (modifiers.logo(), "Meta+"),
    ] {
        if held {
            name.push_str(label);
        }
    }
    name.push_str(&base);
    Some(name)
}

/// The microphone's volume as a factor on its loudness: 1 at the default.
pub fn gain(volume: u8) -> f32 {
    f32::from(volume) / f32::from(DEFAULT_INPUT_VOLUME)
}

/// Lit squares of the meter for a loudness `level` (0 to 1) heard at
/// `gain`: none at 60 dB below full scale or less, all at full scale.
pub fn lit_segments(level: f32, gain: f32) -> usize {
    let level = level * gain;
    if !level.is_finite() || level <= 0.0 {
        return 0;
    }
    let decibels = 20.0 * level.log10();
    let share = ((decibels - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0);
    (share * SEGMENTS as f32).round() as usize
}

/// Asks the sound server for its devices, once.
fn read_devices() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(1, async |mut output: mpsc::Sender<Message>| {
        let devices = crate::backend::blocking(audio::devices).await;
        let _ = output.send(Message::Voice(Event::Devices(devices))).await;
        std::future::pending::<()>().await;
    })
}

/// Hears the microphone `device` until the test ends, which drops the
/// receiving end and so stops the listening thread.
fn hear(device: &Option<String>) -> impl iced::futures::Stream<Item = Message> + use<> {
    let device = device.clone();
    iced::stream::channel(4, async move |mut output: mpsc::Sender<Message>| {
        let (levels, mut heard) = mpsc::channel::<Result<f32, String>>(4);
        std::thread::spawn(move || {
            let mut levels = levels;
            let result = audio::listen(device.as_deref(), |level| {
                // Full: the window is busy, and this moment is skipped.
                match levels.try_send(Ok(level)) {
                    Ok(()) => true,
                    Err(error) => !error.is_disconnected(),
                }
            });
            if let Err(error) = result {
                let _ = levels.try_send(Err(error));
            }
        });
        while let Some(level) = heard.next().await {
            let event = match level {
                Ok(level) => Event::Level(level),
                Err(error) => Event::TestFailed(error),
            };
            if output.send(Message::Voice(event)).await.is_err() {
                break;
            }
        }
        std::future::pending::<()>().await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_official_ones() {
        let settings = VoiceSettings::default();
        assert_eq!(settings.output_device, None);
        assert_eq!(settings.input_device, None);
        assert!(!settings.microphone_off);
        assert_eq!((settings.output_volume, settings.input_volume), (50, 83));
        assert_eq!(settings.transmission, Transmission::OpenMic);
        assert_eq!((settings.push_to_talk_key, settings.toggle_mute_key), (None, None));
    }

    #[test]
    fn settings_survive_saving_and_missing_fields_are_defaults() {
        let settings = VoiceSettings {
            enabled: true,
            output_device: Some("alsa_output.usb-headset".to_owned()),
            output_volume: 20,
            input_device: Some("alsa_input.usb-headset".to_owned()),
            microphone_off: false,
            input_volume: 100,
            transmission: Transmission::PushToTalk,
            push_to_talk_key: Some("Ctrl+V".to_owned()),
            toggle_mute_key: Some("F9".to_owned()),
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""transmission":"push_to_talk""#), "{json}");
        assert_eq!(serde_json::from_str::<VoiceSettings>(&json).unwrap(), settings);

        let partial: VoiceSettings = serde_json::from_str(r#"{"output_volume":10}"#).unwrap();
        assert_eq!(partial, VoiceSettings { output_volume: 10, ..VoiceSettings::default() });

        // Files from before voice settings have the defaults.
        let old: crate::settings::Settings = serde_json::from_str(r#"{"region":"eu"}"#).unwrap();
        assert_eq!(old.voice, VoiceSettings::default());
    }

    #[test]
    fn the_meter_follows_decibels() {
        assert_eq!(lit_segments(0.0, 1.0), 0);
        assert_eq!(lit_segments(f32::NAN, 1.0), 0);
        assert_eq!(lit_segments(0.001, 1.0), 0); // -60 dB
        assert_eq!(lit_segments(0.0001, 1.0), 0);
        assert_eq!(lit_segments(1.0, 1.0), SEGMENTS);
        assert_eq!(lit_segments(4.0, 1.0), SEGMENTS);
        // -30 dB: half way.
        assert_eq!(lit_segments(0.031_622_8, 1.0), SEGMENTS / 2 + 1);
        // Turned up to double, 6 dB louder: a tenth of the squares more.
        assert_eq!(lit_segments(0.031_622_8, 2.0) - lit_segments(0.031_622_8, 1.0), 4);
        assert_eq!(lit_segments(0.5, 0.0), 0);
        assert_eq!(gain(DEFAULT_INPUT_VOLUME), 1.0);
    }

    #[test]
    fn the_meter_is_dark_unless_testing() {
        let settings = VoiceSettings::default();
        let mut voice = Voice { level: 1.0, ..Voice::default() };
        assert_eq!(voice.lit(&settings), 0);
        voice.testing = true;
        assert_eq!(voice.lit(&settings), SEGMENTS);
        let off = VoiceSettings { microphone_off: true, ..VoiceSettings::default() };
        assert_eq!(voice.lit(&off), 0);
    }

    #[test]
    fn keys_are_named_as_the_official_client_does() {
        let none = keyboard::Modifiers::empty();
        let name = |key: Key, modifiers| key_name(&key, modifiers).unwrap();
        assert_eq!(name(Key::Named(Named::Escape), none), "Escape");
        assert_eq!(name(Key::Character("v".into()), keyboard::Modifiers::CTRL), "Ctrl+V");
        assert_eq!(
            name(Key::Character("b".into()), keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT),
            "Ctrl+Shift+B"
        );
        assert_eq!(name(Key::Named(Named::F5), none), "F5");
        assert_eq!(name(Key::Named(Named::Space), none), "Space");
        assert_eq!(key_name(&Key::Unidentified, none), None);
    }

    fn press(voice: &mut Voice, settings: &mut VoiceSettings, key: Key) -> bool {
        update(voice, settings, Event::Pressed(key, keyboard::Modifiers::empty()))
    }

    #[test]
    fn a_key_is_taken_when_listening() {
        let mut voice = Voice::default();
        let mut settings = VoiceSettings::default();
        // Not listening: keys are not taken.
        assert!(!press(&mut voice, &mut settings, Key::Character("k".into())));
        update(&mut voice, &mut settings, Event::Listen(Binding::ToggleMute));
        assert!(press(&mut voice, &mut settings, Key::Named(Named::Escape)));
        assert_eq!(settings.toggle_mute_key.as_deref(), Some("Escape"));
        assert_eq!(voice.listening, None);
        // Escape was the key, so it does not close the settings too.
        assert!(voice.escape());
        assert!(!voice.escape());
        assert!(update(&mut voice, &mut settings, Event::Clear(Binding::ToggleMute)));
        assert_eq!(settings.toggle_mute_key, None);
        // Pressing the button again stops listening.
        update(&mut voice, &mut settings, Event::Listen(Binding::PushToTalk));
        update(&mut voice, &mut settings, Event::Listen(Binding::PushToTalk));
        assert_eq!(voice.listening, None);
    }

    #[test]
    fn a_modifier_alone_is_a_key_and_with_another_a_part_of_it() {
        let mut voice = Voice::default();
        let mut settings = VoiceSettings::default();
        update(&mut voice, &mut settings, Event::Listen(Binding::PushToTalk));
        assert!(!press(&mut voice, &mut settings, Key::Named(Named::Control)));
        assert!(update(&mut voice, &mut settings, Event::Released(Key::Named(Named::Control))));
        assert_eq!(settings.push_to_talk_key.as_deref(), Some("Ctrl"));

        update(&mut voice, &mut settings, Event::Listen(Binding::PushToTalk));
        press(&mut voice, &mut settings, Key::Named(Named::Alt));
        let modifiers = keyboard::Modifiers::ALT;
        update(&mut voice, &mut settings, Event::Pressed(Key::Character("t".into()), modifiers));
        assert_eq!(settings.push_to_talk_key.as_deref(), Some("Alt+T"));
        // Letting go of Alt afterwards changes nothing.
        assert!(!update(&mut voice, &mut settings, Event::Released(Key::Named(Named::Alt))));
        assert_eq!(settings.push_to_talk_key.as_deref(), Some("Alt+T"));
    }

    #[test]
    fn a_key_set_for_the_other_is_asked_about() {
        let mut voice = Voice::default();
        let mut settings =
            VoiceSettings { toggle_mute_key: Some("F9".to_owned()), ..VoiceSettings::default() };
        update(&mut voice, &mut settings, Event::Listen(Binding::PushToTalk));
        assert!(!press(&mut voice, &mut settings, Key::Named(Named::F9)));
        let conflict = voice.conflict.clone().unwrap();
        assert_eq!((conflict.key.as_str(), conflict.wanted), ("F9", Binding::PushToTalk));
        assert!(!update(&mut voice, &mut settings, Event::UseAnyway(false)));
        assert_eq!(settings.push_to_talk_key, None);
        assert_eq!(settings.toggle_mute_key.as_deref(), Some("F9"));

        update(&mut voice, &mut settings, Event::Listen(Binding::PushToTalk));
        press(&mut voice, &mut settings, Key::Named(Named::F9));
        assert!(update(&mut voice, &mut settings, Event::UseAnyway(true)));
        assert_eq!(settings.push_to_talk_key.as_deref(), Some("F9"));
        assert_eq!(settings.toggle_mute_key, None);
    }

    #[test]
    fn reset_asks_first_and_ends_the_test() {
        let mut voice = Voice::default();
        let mut settings = VoiceSettings {
            output_volume: 5,
            transmission: Transmission::PushToTalk,
            ..VoiceSettings::default()
        };
        update(&mut voice, &mut settings, Event::Test);
        assert!(voice.testing);
        assert!(!update(&mut voice, &mut settings, Event::AskReset));
        assert!(voice.asking_reset);
        assert!(!update(&mut voice, &mut settings, Event::Reset(false)));
        assert_eq!(settings.output_volume, 5);
        // Escape says no too.
        update(&mut voice, &mut settings, Event::AskReset);
        assert!(voice.escape() && !voice.asking_reset);
        update(&mut voice, &mut settings, Event::AskReset);
        assert!(update(&mut voice, &mut settings, Event::Reset(true)));
        assert_eq!(settings, VoiceSettings::default());
        assert!(!voice.testing && !voice.asking_reset);
    }

    #[test]
    fn choosing_no_microphone_ends_the_test_and_leaving_ends_everything() {
        let mut voice = Voice::default();
        let mut settings = VoiceSettings::default();
        update(&mut voice, &mut settings, Event::Test);
        assert!(update(&mut voice, &mut settings, Event::Input(Input::Off)));
        assert!(settings.microphone_off && !voice.testing);
        // No test without a microphone.
        update(&mut voice, &mut settings, Event::Test);
        assert!(!voice.testing);
        update(&mut voice, &mut settings, Event::Input(Input::Device("mic".to_owned())));
        assert_eq!((settings.input_device.as_deref(), settings.microphone_off), (Some("mic"), false));

        update(&mut voice, &mut settings, Event::Devices(Ok(Devices::default())));
        update(&mut voice, &mut settings, Event::Test);
        update(&mut voice, &mut settings, Event::Listen(Binding::ToggleMute));
        voice.leave();
        assert!(!voice.testing && voice.listening.is_none());
        assert!(voice.devices.is_some());
    }

    #[test]
    fn volumes_are_saved_when_let_go() {
        let mut voice = Voice::default();
        let mut settings = VoiceSettings::default();
        assert!(!update(&mut voice, &mut settings, Event::OutputVolume(70)));
        assert!(!update(&mut voice, &mut settings, Event::InputVolume(200)));
        assert_eq!((settings.output_volume, settings.input_volume), (70, 100));
        assert!(update(&mut voice, &mut settings, Event::VolumeSet));
    }
}
