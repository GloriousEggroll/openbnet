// SPDX-License-Identifier: GPL-3.0-or-later
//! Voice chat as the window knows it: the question before it is switched
//! on and the library's download, the voice the account is in, and what
//! the buttons do. Battle.net's part is the connection's ([`crate::link`]);
//! the sound is the helper's ([`openbnet_voice`]).

use std::collections::{BTreeMap, BTreeSet};

use iced::futures::channel::mpsc;
use iced::keyboard::{Key, Modifiers};
use iced::{Subscription, Task};
use openbnet_social::club::{InVoice, MemberNow};
use openbnet_social::voice::{Access, Call, Credentials};
use openbnet_voice::helper::Helper;
use openbnet_voice::library;
use openbnet_voice::wire::{self, Command, Person};

use super::{App, Message};
use crate::alerts::Category;
use crate::chat::Room;
use crate::cues::Cue;
use crate::link;
use crate::model::Tone;
use crate::notify::Notice;
use crate::shortcuts::{self, Keys};
use crate::voice::{Binding, Transmission, VoiceSettings};

/// The name the voice library has for no microphone.
const NO_DEVICE: &str = "No Device";

/// For a key that the desktop does not name.
const SOME_KEY: &str = mark!("the key set in the desktop's settings");

/// What the pages of Unity's agreement are under.
pub const TERMS: &str = "https://unity.com/legal/terms-of-service";

/// The window with the question whether to switch voice chat on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Settings,
    Chats,
}

/// Why the library did not come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// On the way in.
    Joining,
    In,
}

/// The voice the account is in, or joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Current {
    pub room: Room,
    pub stage: Stage,
    number: u64,
}

#[derive(Debug, Default)]
pub struct Calling {
    /// "Turn on voice chat?" is asked.
    pub asked: Option<Place>,
    /// It was answered with yes, and the library is on its way.
    agreed: bool,
    /// It was in the questions of the first start, whose window is gone
    /// when the library is here.
    from_setup: bool,
    /// The room to join once it is on.
    wanted: Option<Room>,
    /// The bytes that came of the library, while it is downloaded.
    pub loading: Option<u64>,
    pub trouble: Option<Trouble>,
    /// The computer is on no network.
    pub offline: bool,
    pub current: Option<Current>,
    /// The user muted themselves.
    pub muted: bool,
    /// The service lets the account only listen.
    silenced: bool,
    /// The push-to-talk key is held.
    talking: bool,
    /// What the desktop says of the keys.
    pub keys: Keys,
    /// The shortcuts whose question the user closed without an answer: not
    /// asked again whenever they join, only from the settings.
    unanswered: Vec<shortcuts::Wanted>,
    /// Those the user muted for themselves in this voice.
    pub unheard: BTreeSet<u64>,
    /// Who the voice service says is there.
    people: Vec<Person>,
    /// Voice with friends, by account.
    pub calls: BTreeMap<u64, Call>,
    helper: Option<Helper>,
    /// Which helper it is, so that the end of one before is not its end.
    generation: u64,
    number: u64,
    /// The shapes of the names used to join, for when that fails.
    shapes: String,
    /// Whether it was told that the two services' names did not match.
    puzzled: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// "Turn on voice chat" is ticked, here.
    Ask(Place),
    /// The answer.
    Answer(bool),
    Off,
    Terms,
    Loaded(u64),
    Installed(Result<(), library::Error>),
    Network { offline: bool },
    /// A headset: joins the room's voice, or leaves it.
    Turn(Room),
    /// The own microphone.
    Mute,
    /// Someone's speaker.
    MuteOther(u64),
    CancelRing(u64),
    Ignore(u64),
    /// The green headset at the top of the main window.
    Show,
    Helper(u64, Option<wire::Event>),
    Pressed(Key, Modifiers),
    Released(Key),
    /// The desktop, about the keys while other windows are in front.
    Keys(shortcuts::Event),
    /// Opens the desktop's own settings of them.
    ChangeKeys,
}

/// Whether the computer has no way out to any network, by the kernel's
/// routes: asked so that nobody is contacted before the user agreed.
fn is_offline() -> bool {
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    has_no_route(&read("/proc/net/route"), &read("/proc/net/ipv6_route"))
}

fn has_no_route(v4: &str, v6: &str) -> bool {
    let words = |line: &str| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let out4 = v4.lines().skip(1).map(words).any(|line| line.get(1).is_some_and(|to| to == "00000000"));
    let out6 = v6.lines().map(words).any(|line| {
        let to = line.first().is_some_and(|to| to.bytes().all(|digit| digit == b'0'));
        let all = line.get(1).is_some_and(|length| length == "00");
        // The kernel keeps a route to nowhere on the loopback device.
        to && all && line.last().is_some_and(|device| device != "lo")
    });
    // A system without these files says nothing.
    !(v4.is_empty() && v6.is_empty()) && !out4 && !out6
}

/// The service's loudness for the microphone's slider: as recorded (50) at
/// the slider's own default, and a little louder above it.
fn microphone_level(volume: u8) -> u8 {
    let (volume, usual) = (u32::from(volume.min(100)), u32::from(crate::voice::DEFAULT_INPUT_VOLUME));
    let level = if volume <= usual {
        volume * 50 / usual
    } else {
        50 + (volume - usual) * 20 / (100 - usual)
    };
    level as u8
}

/// The shape of a name, for telling that two do not match without telling
/// them: digits as 9, letters as a.
fn shape(name: &str) -> String {
    let shape = name.chars().map(|character| match character {
        '0'..='9' => '9',
        character if character.is_alphabetic() => 'a',
        character => character,
    });
    let mut short = String::new();
    for character in shape {
        if !short.ends_with(character) {
            short.push(character);
        }
    }
    short
}

impl Calling {
    /// Whether the account is in the voice of `room`, or on the way.
    pub fn is_in(&self, room: Room) -> bool {
        self.current.is_some_and(|current| current.room == room)
    }

    /// Whether the user said yes and waits for the library.
    pub fn agreed(&self) -> bool {
        self.agreed
    }

    fn inside(&self) -> Option<Room> {
        self.current.filter(|current| current.stage == Stage::In).map(|current| current.room)
    }

    /// What the voice service calls `account`, if it is there. `voice` is
    /// what the group says of them; with a friend, there is only one other.
    fn person(&self, account: u64, voice: Option<&InVoice>) -> Option<&Person> {
        let mut others = self.people.iter().filter(|person| !person.own);
        match (self.current?.room, voice) {
            (Room::Whisper(peer), _) => others.next().filter(|_| peer == account),
            (Room::Channel { .. }, Some(voice)) if !voice.id.is_empty() => {
                others.find(|person| person.account.contains(&voice.id) || person.uri.contains(&voice.id))
            }
            _ => None,
        }
    }

    fn own_speaking(&self) -> bool {
        self.people.iter().any(|person| person.own && person.speaking)
    }

    /// The microphone lets nothing through for good, which the others see.
    pub fn is_muted(&self, settings: &VoiceSettings) -> bool {
        self.muted || self.silenced || settings.microphone_off
    }

    /// Whether the microphone is open now.
    fn is_open(&self, settings: &VoiceSettings) -> bool {
        !self.is_muted(settings)
            && (settings.transmission == Transmission::OpenMic || self.talking)
    }

    /// What is heard while in voice, or on its page.
    pub fn subscription(&self, settings: &VoiceSettings, page_shown: bool) -> Subscription<Message> {
        let mut all = Vec::new();
        if (page_shown || self.asked.is_some()) && !settings.enabled {
            all.push(Subscription::run(watch_network));
        }
        let keys = settings.toggle_mute_key.is_some() || settings.push_to_talk_key.is_some();
        if self.current.is_some() && keys {
            all.push(iced::event::listen_with(|event, status, _| {
                use iced::keyboard::Event as Key;
                let iced::Event::Keyboard(event) = event else { return None };
                let event = match event {
                    // Not while it is typed into something.
                    Key::KeyPressed { key, modifiers, repeat: false, .. }
                        if status == iced::event::Status::Ignored =>
                    {
                        Event::Pressed(key, modifiers)
                    }
                    Key::KeyReleased { key, .. } => Event::Released(key),
                    _ => return None,
                };
                Some(Message::Call(event))
            }));
        }
        Subscription::batch(all)
    }
}

fn watch_network() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::SinkExt;
    iced::stream::channel(1, async |mut output: mpsc::Sender<Message>| {
        loop {
            let network = Event::Network { offline: is_offline() };
            if output.send(Message::Call(network)).await.is_err() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    })
}

impl App {
    /// Whether voice chat can be used: the user agreed to it, to Battle.net's
    /// services too, and its library is here.
    fn voice_ready(&self) -> bool {
        self.settings.voice.enabled
            && self.settings.client.online_services
            && library::installed(&self.paths.data_dir)
    }

    /// Those in the voice of a room, without the account itself, and
    /// whether they muted themselves.
    pub fn in_voice(&self, room: Room) -> Vec<(u64, bool)> {
        match room {
            Room::Whisper(peer) => {
                let call = self.calling.calls.get(&peer).filter(|call| call.theirs.active);
                call.map(|call| (peer, call.theirs.muted)).into_iter().collect()
            }
            Room::Channel { group, channel } => {
                let own = self.own_account();
                let members = self.chats.group(group).map(|group| group.members.as_slice());
                let members = members.unwrap_or_default().iter();
                members
                    .filter(|member| Some(member.account) != own)
                    .filter_map(|member| {
                        let voice = member.voice.as_ref().filter(|voice| voice.stream == channel)?;
                        Some((member.account, voice.muted))
                    })
                    .collect()
            }
        }
    }

    /// Whether someone in the voice the account is in speaks now; itself
    /// too.
    pub fn speaks(&self, account: u64) -> bool {
        if Some(account) == self.own_account() {
            return self.calling.own_speaking();
        }
        self.person_of(account).is_some_and(|person| person.speaking)
    }

    fn person_of(&self, account: u64) -> Option<&Person> {
        let voice = match self.calling.current?.room {
            Room::Whisper(_) => None,
            Room::Channel { group, .. } => {
                let members = &self.chats.group(group)?.members;
                members.iter().find(|member| member.account == account)?.voice.as_ref()
            }
        };
        self.calling.person(account, voice)
    }

    /// Does what was asked about voice chat.
    pub(super) fn call(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Ask(place) => {
                self.calling.asked = Some(place);
                self.calling.agreed = false;
                if place == Place::Settings {
                    self.calling.wanted = None;
                }
                self.calling.trouble = None;
                self.calling.offline = !cfg!(test) && is_offline();
                Task::none()
            }
            Event::Answer(false) => {
                self.calling.asked = None;
                self.calling.wanted = None;
                self.calling.trouble = None;
                Task::none()
            }
            Event::Answer(true) => self.install_voice(),
            Event::Off => self.voice_off(),
            Event::Terms => super::open_in_browser(TERMS.to_owned()),
            Event::Loaded(bytes) => {
                if let Some(loading) = &mut self.calling.loading {
                    *loading = bytes;
                }
                Task::none()
            }
            Event::Installed(result) => self.voice_installed(result),
            Event::Network { offline } => {
                self.calling.offline = offline;
                if !offline && self.calling.trouble == Some(Trouble::Offline) {
                    self.calling.trouble = None;
                }
                Task::none()
            }
            Event::Turn(room) if self.calling.is_in(room) => self.leave_voice(),
            Event::Turn(room) => self.join_voice(room),
            Event::Mute => self.toggle_mute(),
            Event::MuteOther(account) => self.mute_other(account),
            Event::CancelRing(peer) => {
                self.ask_link(link::Request::CancelRing(peer));
                Task::none()
            }
            Event::Ignore(peer) => {
                self.ask_link(link::Request::IgnoreRing(peer));
                Task::none()
            }
            Event::Show => match self.calling.current {
                Some(current) => self.update(Message::OpenRoom(current.room)),
                None => Task::none(),
            },
            Event::Helper(generation, event) => {
                if generation != self.calling.generation {
                    return Task::none();
                }
                self.helper_told(event)
            }
            Event::Pressed(key, modifiers) => {
                let Some(name) = crate::voice::pressed_name(&key, modifiers) else {
                    return Task::none();
                };
                let settings = &self.settings.voice;
                // Those the desktop tells of are not to count twice.
                let here = |binding| {
                    settings.key(binding) == Some(name.as_str()) && !self.calling.keys.has(binding)
                };
                if here(Binding::ToggleMute) {
                    return self.toggle_mute();
                }
                let talk = settings.transmission == Transmission::PushToTalk
                    && here(Binding::PushToTalk);
                if talk && !self.calling.talking { self.talk(true) } else { Task::none() }
            }
            Event::Released(key) => {
                // The key itself, or one of those held with it.
                let bound = self.settings.voice.push_to_talk_key.as_deref().unwrap_or_default();
                let released = crate::voice::pressed_name(&key, Modifiers::empty());
                let ends = released.is_some_and(|name| bound.split('+').any(|part| part == name))
                    && !self.calling.keys.has(Binding::PushToTalk);
                if ends && self.calling.talking { self.talk(false) } else { Task::none() }
            }
            Event::Keys(event) => self.keys_told(event),
            Event::ChangeKeys => {
                if let Keys::Given { desk: Some(desk), .. } = &self.calling.keys {
                    let desk = desk.clone();
                    std::thread::spawn(move || desk.open());
                }
                Task::none()
            }
        }
    }

    /// The shortcuts to ask the desktop for now: while in voice, so that
    /// games have their keys else, and while the settings show which keys
    /// they are; not while a new key is awaited, which might be one of them.
    pub fn shortcuts(&self, page_shown: bool) -> Option<Vec<shortcuts::Wanted>> {
        let settings = &self.settings.voice;
        let now = settings.enabled
            && self.settings.client.online_services
            && self.voice.listening.is_none()
            && (page_shown || self.calling.current.is_some());
        now.then(|| shortcuts::wanted(settings)).filter(|wanted| {
            !wanted.is_empty() && (page_shown || *wanted != self.calling.unanswered)
        })
    }

    fn keys_told(&mut self, event: shortcuts::Event) -> Task<Message> {
        self.calling.keys = match event {
            shortcuts::Event::Down(binding) => {
                // Bound by the user where the desktop names no key
                // (Hyprland): known from here on.
                if let Keys::Given { keys, .. } = &mut self.calling.keys {
                    let key = keys.entry(binding).or_default();
                    if key.is_empty() {
                        *key = crate::tr::text(SOME_KEY).to_owned();
                    }
                }
                if self.calling.current.is_none() {
                    return Task::none();
                }
                return match binding {
                    Binding::ToggleMute => self.toggle_mute(),
                    Binding::PushToTalk if !self.calling.talking => self.talk(true),
                    Binding::PushToTalk => Task::none(),
                };
            }
            shortcuts::Event::Up(Binding::PushToTalk) if self.calling.talking => {
                return self.talk(false);
            }
            shortcuts::Event::Up(_) => return Task::none(),
            shortcuts::Event::Asked => Keys::Asked,
            shortcuts::Event::Refused => Keys::Refused,
            shortcuts::Event::Unanswered => {
                self.calling.unanswered = shortcuts::wanted(&self.settings.voice);
                Keys::Refused
            }
            shortcuts::Event::Unknown => Keys::Unknown,
            shortcuts::Event::Given(keys, desk) => {
                // Turned off, perhaps while held: ends below.
                let talks = keys.contains_key(&Binding::PushToTalk);
                let given = Keys::Given { keys, desk };
                if talks {
                    self.calling.keys = given;
                    return Task::none();
                }
                given
            }
        };
        // The desktop will not tell when the key is let go of.
        if self.calling.talking { self.talk(false) } else { Task::none() }
    }

    /// The user agreed: gets the library, then switches voice chat on.
    /// Voice chat as it was answered in the questions of the first start.
    pub(super) fn voice_from_setup(&mut self, on: bool) -> Task<Message> {
        match (on, self.settings.voice.enabled) {
            (true, false) => {
                self.calling.from_setup = true;
                self.install_voice()
            }
            (false, true) => self.voice_off(),
            _ => Task::none(),
        }
    }

    /// Looks whether there is a network, before anybody has to wait for it.
    pub(super) fn look_for_network(&mut self) {
        self.calling.offline = !cfg!(test) && is_offline();
    }

    fn install_voice(&mut self) -> Task<Message> {
        if !self.settings.client.online_services {
            return Task::none();
        }
        self.calling.agreed = true;
        self.calling.trouble = None;
        // Still coming from a question closed before.
        if self.calling.loading.is_some() {
            return Task::none();
        }
        if library::installed(&self.paths.data_dir) {
            return self.voice_installed(Ok(()));
        }
        self.calling.loading = Some(0);
        if cfg!(test) {
            return Task::none();
        }
        let (told, steps) = mpsc::unbounded();
        let (transport, data_dir) = (self.transport.clone(), self.paths.data_dir.clone());
        std::thread::spawn(move || {
            let result = library::install(&transport, &data_dir, |bytes| {
                let _ = told.unbounded_send(Event::Loaded(bytes));
            });
            let _ = told.unbounded_send(Event::Installed(result));
        });
        Task::run(steps, Message::Call)
    }

    fn voice_installed(&mut self, result: Result<(), library::Error>) -> Task<Message> {
        self.calling.loading = None;
        if let Err(error) = result {
            eprintln!("openbnet: the voice library was not installed: {error}");
            self.calling.trouble = Some(match error {
                // Nobody answered at all, or somebody did.
                library::Error::Offline(why) if !why.contains("http status") && !why.contains("(HTTP") => {
                    Trouble::Offline
                }
                error => Trouble::Other(error.to_string()),
            });
            // Nobody looks at the question any more, which would say so.
            if std::mem::take(&mut self.calling.from_setup) && self.calling.asked.is_none() {
                self.calling.agreed = false;
                let text = t!("Voice chat could not be turned on. You can try again in Settings › Voice Chat.");
                return self.notify(Notice::new(Tone::Warning, text));
            }
            return Task::none();
        }
        // The question was closed meanwhile, or the services switched off.
        let waits = std::mem::take(&mut self.calling.from_setup) || self.calling.asked.is_some();
        let agreed = std::mem::take(&mut self.calling.agreed) && waits;
        if !agreed || !self.settings.client.online_services {
            if !self.settings.voice.enabled
                && let Err(error) = library::remove(&self.paths.data_dir)
            {
                eprintln!("openbnet: the voice library could not be removed: {error}");
            }
            return Task::none();
        }
        self.calling.asked = None;
        self.settings.voice.enabled = true;
        self.ask_link(link::Request::Voice(true));
        let saved = self.saved_changes();
        match self.calling.wanted.take() {
            Some(room) => Task::batch([saved, self.join_voice(room)]),
            None => saved,
        }
    }

    /// Voice chat is switched off: it is left, and the library goes.
    pub(super) fn voice_off(&mut self) -> Task<Message> {
        let left = self.leave_voice();
        self.calling.helper = None;
        self.settings.voice.enabled = false;
        self.calling.calls.clear();
        self.ask_link(link::Request::Voice(false));
        if let Err(error) = library::remove(&self.paths.data_dir) {
            eprintln!("openbnet: the voice library could not be removed: {error}");
        }
        Task::batch([left, self.saved_changes()])
    }

    fn join_voice(&mut self, room: Room) -> Task<Message> {
        if !self.voice_ready() {
            self.calling.wanted = Some(room);
            return self.call(Event::Ask(Place::Chats));
        }
        if self.link.is_none() && !cfg!(test) {
            return self.voice_failed(t!("Voice chat is not available right now.").to_owned());
        }
        // One at a time.
        let left = self.leave_voice();
        let calling = &mut self.calling;
        calling.number += 1;
        calling.current = Some(Current { room, stage: Stage::Joining, number: calling.number });
        calling.muted = false;
        calling.silenced = false;
        calling.talking = false;
        self.ask_link(link::Request::JoinVoice(room));
        left
    }

    /// What is needed to join came, or why not.
    pub(super) fn voice_access(
        &mut self,
        room: Room,
        access: Result<(Credentials, Access), String>,
    ) -> Task<Message> {
        let joining = |current: &Current| current.room == room && current.stage == Stage::Joining;
        let Some(current) = self.calling.current.filter(joining) else { return Task::none() };
        let (login, access) = match access {
            Ok(access) => access,
            Err(why) => return self.voice_failed(why),
        };
        self.calling.silenced = access.credentials.muted;
        let started = match self.start_helper() {
            Ok(task) => task,
            Err(error) => {
                eprintln!("openbnet: voice chat could not start: {error}");
                return self.voice_failed(t!("Voice chat could not be started.").to_owned());
            }
        };
        self.tell_helper_settings();
        let claim = |name| openbnet_voice::token::claim(&login.token, name).map(|text| shape(&text));
        self.calling.shapes = format!(
            "account {:?}, its token's {:?} by {:?}, channel {:?}",
            shape(&login.account),
            claim("f"),
            claim("iss"),
            shape(&access.uri)
        );
        self.tell_helper(Command::Join {
            number: current.number,
            server: login.url,
            account: login.account,
            login_token: login.token,
            channel: access.uri,
            channel_token: access.credentials.token,
        });
        started
    }

    fn start_helper(&mut self) -> std::io::Result<Task<Message>> {
        if self.calling.helper.is_some() || cfg!(test) {
            return Ok(Task::none());
        }
        let (told, events) = mpsc::unbounded();
        let path = library::path(&self.paths.data_dir);
        self.calling.generation += 1;
        let generation = self.calling.generation;
        self.calling.helper = Some(Helper::start(&path, move |event| {
            let _ = told.unbounded_send(event);
        })?);
        Ok(Task::run(events, move |event| Message::Call(Event::Helper(generation, event))))
    }

    fn tell_helper(&mut self, command: Command) {
        if let Some(helper) = &mut self.calling.helper
            && !helper.send(&command)
        {
            self.calling.helper = None;
        }
    }

    /// The devices, the volumes and the microphone, as Settings › Voice Chat
    /// has them.
    pub(super) fn tell_helper_settings(&mut self) {
        let settings = &self.settings.voice;
        let input = if settings.microphone_off {
            Some(NO_DEVICE.to_owned())
        } else {
            settings.input_device.clone()
        };
        let devices = Command::Devices { input, output: settings.output_device.clone() };
        let levels = Command::Levels {
            input: microphone_level(settings.input_volume),
            output: settings.output_volume,
        };
        self.tell_helper(devices);
        self.tell_helper(levels);
        self.tell_microphone();
    }

    fn tell_microphone(&mut self) {
        let open = self.calling.is_open(&self.settings.voice);
        self.tell_helper(Command::Mute { on: !open });
    }

    /// Tells the others that the account is in this voice, and whether it
    /// muted itself.
    fn tell_room(&mut self) {
        if let Some(room) = self.calling.inside() {
            let muted = self.calling.is_muted(&self.settings.voice);
            self.ask_link(link::Request::InVoice { room, muted });
        }
    }

    /// Settings › Voice Chat changed while in voice.
    pub(super) fn voice_settings_changed(&mut self) {
        if self.calling.current.is_some() {
            self.tell_helper_settings();
            self.tell_room();
        }
    }

    fn helper_told(&mut self, event: Option<wire::Event>) -> Task<Message> {
        let current = self.calling.current;
        let ours = |number: u64| current.is_some_and(|current| current.number == number);
        match event {
            Some(wire::Event::Joined { number }) if ours(number) => {
                if let Some(current) = &mut self.calling.current {
                    current.stage = Stage::In;
                }
                self.tell_room();
                self.cue(Category::VoiceJoinLeave, Cue::Join);
                Task::none()
            }
            Some(wire::Event::Left { number }) if ours(number) => self.leave_voice(),
            Some(wire::Event::Failed { number, step, code }) if ours(number) => {
                eprintln!("openbnet: the voice service refused: {step:?}, code {code}; {}", self.calling.shapes);
                self.voice_failed(t!("Voice chat could not be joined.").to_owned())
            }
            Some(wire::Event::People { people }) => {
                self.people_changed(people);
                Task::none()
            }
            Some(wire::Event::Unusable { why }) => {
                eprintln!("openbnet: the voice library could not be used: {why}");
                self.voice_failed(t!("Voice chat could not be started.").to_owned())
            }
            Some(_) => Task::none(),
            // It ended: by itself when long unused, else it broke.
            None => {
                self.calling.helper = None;
                match current.map(|current| current.stage) {
                    // It ended just as it was asked for something.
                    Some(Stage::Joining) => {
                        self.voice_failed(t!("Voice chat could not be started.").to_owned())
                    }
                    Some(Stage::In) => self.leave_voice(),
                    None => Task::none(),
                }
            }
        }
    }

    fn people_changed(&mut self, people: Vec<Person>) {
        let known: BTreeSet<String> =
            self.calling.people.iter().map(|person| person.uri.clone()).collect();
        self.calling.people = people;
        // Someone who came back is heard again by the service: muted anew.
        let unheard: Vec<u64> = self.calling.unheard.iter().copied().collect();
        for account in unheard {
            let uri = self.person_of(account).map(|person| person.uri.clone());
            if let Some(who) = uri.filter(|uri| !known.contains(uri)) {
                self.tell_helper(Command::MuteOther { who, on: true });
            }
        }
        self.puzzle();
    }

    /// Tells once if someone who speaks is none of those the group says are
    /// in voice: the shapes of the names only.
    fn puzzle(&mut self) {
        let Some(Room::Channel { group, channel }) = self.calling.inside() else { return };
        let Some(group) = self.chats.group(group) else { return };
        let voices = group.members.iter().filter_map(|member| member.voice.as_ref());
        let ids: Vec<&str> =
            voices.filter(|voice| voice.stream == channel).map(|voice| voice.id.as_str()).collect();
        let is_known = |person: &Person| {
            let names = |id: &&str| person.account.contains(id) || person.uri.contains(id);
            ids.iter().filter(|id| !id.is_empty()).any(|id| names(id))
        };
        let mut others = self.calling.people.iter().filter(|person| !person.own && person.speaking);
        let Some(person) = others.find(|person| !is_known(person)) else { return };
        if !self.calling.puzzled {
            let shapes: Vec<String> = ids.iter().map(|id| shape(id)).collect();
            eprintln!(
                "openbnet: someone speaking is not among the group's: theirs are like {shapes:?}, this one like {:?}",
                shape(&person.account)
            );
            self.calling.puzzled = true;
        }
    }

    /// Leaves the voice the account is in, if any.
    fn leave_voice(&mut self) -> Task<Message> {
        let Some(current) = self.calling.current else { return Task::none() };
        self.tell_helper(Command::Leave);
        self.ask_link(link::Request::LeaveVoice(current.room));
        self.forget_voice();
        if current.stage == Stage::In {
            self.cue(Category::VoiceJoinLeave, Cue::Leave);
        }
        Task::none()
    }

    fn forget_voice(&mut self) {
        self.calling.current = None;
        self.calling.people.clear();
        self.calling.unheard.clear();
        self.calling.talking = false;
    }

    /// The connection is gone, and with it the voice.
    pub(super) fn end_voice(&mut self) {
        if self.calling.current.is_some() {
            self.tell_helper(Command::Leave);
        }
        self.forget_voice();
        self.calling.calls.clear();
        self.calling.helper = None;
    }

    fn voice_failed(&mut self, why: String) -> Task<Message> {
        if let Some(current) = self.calling.current {
            self.tell_helper(Command::Leave);
            self.ask_link(link::Request::LeaveVoice(current.room));
        }
        self.forget_voice();
        self.cue(Category::VoiceJoinLeave, Cue::Error);
        let mut notice = Notice::new(Tone::Error, why);
        notice.silent = true;
        self.notify(notice)
    }

    fn toggle_mute(&mut self) -> Task<Message> {
        // Nothing to switch: the settings or the service keep it off.
        if self.calling.current.is_none()
            || self.calling.silenced
            || self.settings.voice.microphone_off
        {
            return Task::none();
        }
        self.calling.muted = !self.calling.muted;
        self.tell_microphone();
        self.tell_room();
        let cue = if self.calling.muted { Cue::MicrophoneOff } else { Cue::MicrophoneOn };
        self.cue(Category::VoiceMuteToggles, cue);
        Task::none()
    }

    fn mute_other(&mut self, account: u64) -> Task<Message> {
        if self.calling.inside().is_none() {
            return Task::none();
        }
        let on = self.calling.unheard.insert(account);
        if !on {
            self.calling.unheard.remove(&account);
        }
        if let Some(who) = self.person_of(account).map(|person| person.uri.clone()) {
            self.tell_helper(Command::MuteOther { who, on });
        }
        let cue = if on { Cue::OtherMuted } else { Cue::OtherHeard };
        self.cue(Category::VoiceMuteToggles, cue);
        Task::none()
    }

    fn talk(&mut self, on: bool) -> Task<Message> {
        self.calling.talking = on;
        self.tell_microphone();
        if !self.calling.is_muted(&self.settings.voice) {
            self.cue(Category::VoicePushToTalk, if on { Cue::TalkOn } else { Cue::TalkOff });
        }
        Task::none()
    }

    /// How voice with friends stands now.
    pub(super) fn calls_changed(&mut self, calls: BTreeMap<u64, Call>) -> Task<Message> {
        let before = self.voice_company();
        let was = std::mem::replace(&mut self.calling.calls, calls);
        self.company_changed(before);
        let rings: Vec<u64> = self
            .calling
            .calls
            .iter()
            .filter(|(peer, call)| call.incoming && !was.get(peer).is_some_and(|was| was.incoming))
            .map(|(&peer, _)| peer)
            .collect();
        let mut tasks = Vec::new();
        for peer in rings {
            let id = peer.to_string();
            let friend = self.friends.iter().flatten().find(|friend| friend.id == id);
            let Some(friend) = friend else { continue };
            let (tag, name, favorite) =
                (friend.battle_tag.clone(), friend.name().to_owned(), friend.favorite);
            // It is answered in the chat with them.
            self.chats.conversation_mut(peer, &tag);
            let text = t!("wants to voice chat with you").to_owned();
            tasks.push(self.raise(Category::WhisperVoice, favorite, name, text));
        }
        Task::batch(tasks)
    }

    /// Members of a group came or went, or their voice changed.
    pub(super) fn members_now(&mut self, group: u64, states: Vec<MemberNow>) {
        let before = self.voice_company();
        let Some(group) = self.chats.groups.iter_mut().find(|found| found.id == group) else {
            return;
        };
        for state in states {
            let mut members = group.members.iter_mut();
            let Some(member) = members.find(|member| member.account == state.account) else {
                continue;
            };
            if let Some(active) = state.active {
                member.online = active;
            }
            if let Some(voice) = state.voice {
                member.voice = voice;
            }
            // One who is gone is in no voice.
            if state.active == Some(false) {
                member.voice = None;
            }
        }
        self.company_changed(before);
    }

    /// The others in the voice the account is in.
    fn voice_company(&self) -> BTreeSet<u64> {
        let room = self.calling.inside();
        let others = room.map(|room| self.in_voice(room)).unwrap_or_default();
        others.into_iter().map(|(account, _)| account).collect()
    }

    /// Sounds for those who came or went since `before`.
    fn company_changed(&mut self, before: BTreeSet<u64>) {
        let now = self.voice_company();
        if now.difference(&before).next().is_some() {
            self.cue(Category::VoiceOtherJoinLeave, Cue::OtherJoins);
        } else if before.difference(&now).next().is_some() {
            self.cue(Category::VoiceOtherJoinLeave, Cue::OtherLeaves);
        }
    }

    /// The groups were read again: a voice in one that is gone is left.
    pub(super) fn voice_groups_changed(&mut self) -> Task<Message> {
        match self.calling.current.map(|current| current.room) {
            Some(Room::Channel { group, channel }) => {
                let found = self.chats.group(group);
                if found.is_some_and(|group| group.channels.iter().any(|one| one.id == channel)) {
                    Task::none()
                } else {
                    self.leave_voice()
                }
            }
            _ => Task::none(),
        }
    }

    /// The server ended the voice with a friend.
    pub(super) fn voice_lost(&mut self) -> Task<Message> {
        match self.calling.current.map(|current| current.room) {
            Some(Room::Whisper(_)) => self.leave_voice(),
            _ => Task::none(),
        }
    }

    /// Plays a sound of voice chat, as Settings › Notifications allows.
    fn cue(&mut self, category: Category, cue: Cue) {
        let decision = self.settings.notify.decide(category, false, false);
        #[cfg(test)]
        self.cues.push((cue, decision.sound));
        #[cfg(not(test))]
        if decision.sound {
            let (cache_dir, volume) = (self.paths.cache_dir.clone(), self.settings.notify.volume);
            crate::notify::play_file(volume, move || crate::cues::file(cue, &cache_dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_without_a_way_out_is_offline() {
        let head = "Iface\tDestination\tGateway\n";
        let home = "eth0\t0001A8C0\t00000000\n";
        let out = "eth0\t00000000\t0101A8C0\n";
        let nowhere = format!("{} 00 {} 00 {} ffffffff 1 0 200200 lo\n", "0".repeat(32), "0".repeat(32), "0".repeat(32));
        assert!(has_no_route(&format!("{head}{home}"), &nowhere));
        assert!(!has_no_route(&format!("{head}{home}{out}"), &nowhere));
        assert!(!has_no_route(head, &nowhere.replace(" lo", " wlan0")));
        assert!(!has_no_route("", ""));
    }

    #[test]
    fn the_microphone_is_as_recorded_at_its_usual_volume() {
        assert_eq!([0, 83, 100].map(microphone_level), [0, 50, 70]);
    }

    #[test]
    fn a_shape_tells_no_name() {
        assert_eq!(shape(".BLZ5P.bnet_id.123456.@x"), ".a9a.a_a.9.@a");
    }
}
