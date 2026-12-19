// SPDX-License-Identifier: GPL-3.0-or-later
//! What to ask of the library and when: connect, sign in, join a channel;
//! and what its answers mean. It only makes and reads text, so it is tested
//! without the library.

use std::collections::BTreeMap;

use openbnet_voice::wire::{Command, Event, Person, Step};

/// Stands for a code where the library took no request.
pub const NOT_TAKEN: i64 = -1;

/// The library's names for the devices the sound server uses by itself, and
/// for none.
const DEFAULT_DEVICE: &str = "Default System Device";

/// `vx_session_media_state`.
const DISCONNECTED: &str = "1";
const CONNECTED: &str = "2";

/// Something to ask, with its elements in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: String,
    pub action: &'static str,
    elements: Vec<(&'static str, String)>,
}

impl Request {
    pub fn xml(&self) -> String {
        let mut xml = format!("<Request requestId=\"{}\" action=\"{}.1\">", self.id, self.action);
        for (name, value) in &self.elements {
            xml.push_str(&format!("<{name}>{}</{name}>", escaped(value)));
        }
        xml.push_str("</Request>");
        xml
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            character => out.push(character),
        }
    }
    out
}

/// A channel to join, with everything it needs.
struct Join {
    number: u64,
    server: String,
    account: String,
    login_token: String,
    channel: String,
    channel_token: String,
}

/// How far the way into a channel is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Asked(Step),
    /// Of the channel, its media not yet there.
    Entering,
    In,
}

pub struct Engine {
    /// The server connected to, and the account signed in with.
    server: Option<String>,
    account: Option<String>,
    /// Counts connections and sign-ins, for their names.
    connections: u32,
    logins: u32,
    sessions: u32,
    requests: u32,
    stage: Stage,
    /// What the request underway is of.
    awaited: Option<String>,
    /// The server or account it is about, known once it is done.
    about: String,
    join: Option<Join>,
    /// The number of the channel being joined or in.
    number: u64,
    people: BTreeMap<String, Person>,
    muted: bool,
    input: String,
    output: String,
    levels: (u8, u8),
    events: Vec<Event>,
}

impl Default for Engine {
    fn default() -> Engine {
        Engine {
            server: None,
            account: None,
            connections: 0,
            logins: 0,
            sessions: 0,
            requests: 0,
            stage: Stage::Idle,
            awaited: None,
            about: String::new(),
            join: None,
            number: 0,
            people: BTreeMap::new(),
            muted: false,
            input: DEFAULT_DEVICE.to_owned(),
            output: DEFAULT_DEVICE.to_owned(),
            levels: (50, 50),
            events: Vec::new(),
        }
    }
}

/// The account's name without the address around it.
fn bare_account(account: &str) -> &str {
    let account = account.strip_prefix("sip:").unwrap_or(account);
    account.split('@').next().unwrap_or(account)
}

impl Engine {
    fn connector(&self) -> String {
        format!("c{}", self.connections)
    }

    fn login(&self) -> String {
        format!("a{}", self.logins)
    }

    fn session(&self) -> String {
        format!("s{}", self.sessions)
    }

    fn request(&mut self, action: &'static str, elements: Vec<(&'static str, String)>) -> Request {
        self.requests += 1;
        Request { id: self.requests.to_string(), action, elements }
    }

    /// Whether a channel is joined or on the way.
    pub fn is_busy(&self) -> bool {
        self.stage != Stage::Idle || self.join.is_some()
    }

    /// Whether there is nothing to say goodbye to.
    pub fn is_gone(&self) -> bool {
        self.account.is_none()
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn command(&mut self, command: Command) -> Vec<Request> {
        match command {
            Command::Join { number, server, account, login_token, channel, channel_token } => {
                let mut asked = self.leave();
                self.join = Some(Join { number, server, account, login_token, channel, channel_token });
                // Connecting or signing in already goes on to this one.
                if self.stage == Stage::Idle {
                    asked.extend(self.next_step());
                }
                asked
            }
            Command::Leave => self.leave(),
            Command::Mute { on } => {
                self.muted = on;
                self.account.is_some().then(|| self.mute_request()).into_iter().collect()
            }
            Command::MuteOther { who, on } => {
                if self.stage != Stage::In {
                    return Vec::new();
                }
                let session = self.session();
                let mute = if on { "1" } else { "0" }.to_owned();
                vec![self.request(
                    "Session.SetParticipantMuteForMe",
                    vec![
                        ("SessionHandle", session),
                        ("ParticipantURI", who),
                        ("Mute", mute),
                        ("Scope", "0".to_owned()),
                    ],
                )]
            }
            Command::Devices { input, output } => {
                let or_default =
                    |name: Option<String>| name.unwrap_or_else(|| DEFAULT_DEVICE.to_owned());
                (self.input, self.output) = (or_default(input), or_default(output));
                if self.account.is_some() { self.device_requests() } else { Vec::new() }
            }
            Command::Levels { input, output } => {
                self.levels = (input.min(100), output.min(100));
                if self.account.is_some() { self.level_requests() } else { Vec::new() }
            }
        }
    }

    fn mute_request(&mut self) -> Request {
        let account = self.login();
        let muted = self.muted.to_string();
        self.request("Connector.MuteLocalMic", vec![("Value", muted), ("AccountHandle", account)])
    }

    fn device_requests(&mut self) -> Vec<Request> {
        let (account, input, output) = (self.login(), self.input.clone(), self.output.clone());
        vec![
            self.request(
                "Aux.SetCaptureDevice",
                vec![("CaptureDeviceSpecifier", input), ("AccountHandle", account.clone())],
            ),
            self.request(
                "Aux.SetRenderDevice",
                vec![("RenderDeviceSpecifier", output), ("AccountHandle", account)],
            ),
        ]
    }

    fn level_requests(&mut self) -> Vec<Request> {
        let (account, (input, output)) = (self.login(), self.levels);
        vec![
            self.request(
                "Aux.SetMicLevel",
                vec![("Level", input.to_string()), ("AccountHandle", account.clone())],
            ),
            self.request(
                "Aux.SetSpeakerLevel",
                vec![("Level", output.to_string()), ("AccountHandle", account)],
            ),
        ]
    }

    /// Leaves the channel, or stops on the way to one.
    fn leave(&mut self) -> Vec<Request> {
        self.join = None;
        let there = matches!(self.stage, Stage::Entering | Stage::In | Stage::Asked(Step::Channel));
        if !there {
            return Vec::new();
        }
        let request = self.request(
            "SessionGroup.RemoveSession",
            vec![("SessionGroupHandle", self.group()), ("SessionHandle", self.session())],
        );
        self.end_channel();
        vec![request]
    }

    fn group(&self) -> String {
        format!("g{}", self.sessions)
    }

    fn end_channel(&mut self) {
        self.stage = Stage::Idle;
        self.awaited = None;
        self.people.clear();
        self.events.push(Event::Left { number: self.number });
    }

    fn step(
        &mut self,
        step: Step,
        action: &'static str,
        elements: Vec<(&'static str, String)>,
    ) -> Request {
        let request = self.request(action, elements);
        self.stage = Stage::Asked(step);
        self.awaited = Some(request.id.clone());
        request
    }

    /// The next thing to ask on the way to the channel wanted.
    fn next_step(&mut self) -> Vec<Request> {
        let Some(join) = self.join.take() else { return Vec::new() };
        self.number = join.number;
        let mut asked = Vec::new();
        let account = bare_account(&join.account).to_owned();
        // Another account, or another server, starts over.
        let moved = self.server.as_ref().is_some_and(|server| *server != join.server);
        if moved || self.account.as_ref().is_some_and(|signed_in| *signed_in != account) {
            if self.account.take().is_some() {
                let handle = self.login();
                asked.push(self.request("Account.Logout", vec![("AccountHandle", handle)]));
            }
        }
        if moved {
            let handle = self.connector();
            asked.push(
                self.request("Connector.InitiateShutdown", vec![("ConnectorHandle", handle)]),
            );
            self.server = None;
        }
        if self.server.is_none() {
            self.connections += 1;
            self.about = join.server.clone();
            let handle = self.connector();
            let elements =
                vec![("AccountManagementServer", join.server.clone()), ("ConnectorHandle", handle)];
            asked.push(self.step(Step::Connect, "Connector.Create", elements));
            self.join = Some(join);
        } else if self.account.is_none() {
            self.logins += 1;
            self.about = account.clone();
            let elements = vec![
                ("ConnectorHandle", self.connector()),
                ("EnableBuddiesAndPresence", "false".to_owned()),
                ("AccountHandle", self.login()),
                ("AcctName", account),
                ("DisplayName", String::new()),
                ("AccessToken", join.login_token.clone()),
            ];
            asked.push(self.step(Step::Login, "Account.AnonymousLogin", elements));
            self.join = Some(join);
        } else {
            self.sessions += 1;
            let elements = vec![
                ("SessionGroupHandle", self.group()),
                ("URI", join.channel),
                ("ConnectAudio", "true".to_owned()),
                ("ConnectText", "false".to_owned()),
                ("SessionHandle", self.session()),
                ("AccessToken", join.channel_token),
                ("AccountHandle", self.login()),
            ];
            asked.push(self.step(Step::Channel, "SessionGroup.AddSession", elements));
        }
        asked
    }

    /// The request `id` was answered, with `code`: 0 for done.
    pub fn answered(&mut self, id: &str, code: i64) -> Vec<Request> {
        if self.awaited.as_deref() != Some(id) {
            return Vec::new();
        }
        self.awaited = None;
        let Stage::Asked(step) = self.stage else { return Vec::new() };
        if code != 0 {
            self.stage = Stage::Idle;
            // The user may have left already, and wants nothing anymore.
            if step == Step::Channel || self.join.take().is_some() {
                self.events.push(Event::Failed { number: self.number, step, code });
            }
            return Vec::new();
        }
        let mut asked = Vec::new();
        self.stage = Stage::Idle;
        match step {
            Step::Connect => self.server = Some(std::mem::take(&mut self.about)),
            Step::Login => {
                self.account = Some(std::mem::take(&mut self.about));
                // Before anyone can hear: the right microphone, or none.
                asked.push(self.mute_request());
                asked.extend(self.device_requests());
                asked.extend(self.level_requests());
            }
            Step::Channel => {
                self.stage = Stage::Entering;
                return asked;
            }
        }
        asked.extend(self.next_step());
        asked
    }

    /// Takes in what the library told.
    pub fn message(&mut self, xml: &str) -> Vec<Request> {
        let Ok(document) = roxmltree::Document::parse(xml) else { return Vec::new() };
        let root = document.root_element();
        let find = |name: &str| {
            root.descendants().find(|node| node.has_tag_name(name)).and_then(|node| node.text())
        };
        let code = |name: &str| find(name).and_then(|code| code.parse::<i64>().ok()).unwrap_or(0);
        if root.has_tag_name("Response") {
            let failed = code("ReturnCode") != 0;
            let status = code("StatusCode");
            let id = root.attribute("requestId").unwrap_or_default();
            return self.answered(id, if failed && status == 0 { NOT_TAKEN } else { status });
        }
        let is = |name: &str| matches!(find(name), Some("true" | "1"));
        let ours = find("SessionHandle") == Some(self.session().as_str())
            && matches!(self.stage, Stage::Asked(Step::Channel) | Stage::Entering | Stage::In);
        match root.attribute("type").unwrap_or_default() {
            "MediaStreamUpdatedEvent" if ours => match find("State") {
                Some(CONNECTED | "Connected") if self.stage != Stage::In => {
                    self.stage = Stage::In;
                    self.awaited = None;
                    self.events.push(Event::Joined { number: self.number });
                    self.tell_people();
                }
                Some(DISCONNECTED | "Disconnected") if self.stage == Stage::In => {
                    self.end_channel();
                }
                Some(DISCONNECTED | "Disconnected") if code("StatusCode") != 0 => {
                    let failed = Event::Failed {
                        number: self.number,
                        step: Step::Channel,
                        code: code("StatusCode"),
                    };
                    self.stage = Stage::Idle;
                    self.awaited = None;
                    self.people.clear();
                    self.events.push(failed);
                }
                _ => {}
            },
            "ParticipantAddedEvent" if ours => {
                let Some(uri) = find("ParticipantUri") else { return Vec::new() };
                let person = Person {
                    uri: uri.to_owned(),
                    account: find("AccountName").unwrap_or(uri).to_owned(),
                    own: is("IsCurrentUser"),
                    speaking: false,
                };
                self.people.insert(uri.to_owned(), person);
                self.tell_people();
            }
            "ParticipantUpdatedEvent" if ours => {
                let speaking = is("IsSpeaking");
                let person = find("ParticipantUri").and_then(|uri| self.people.get_mut(uri));
                if let Some(person) = person
                    && person.speaking != speaking
                {
                    person.speaking = speaking;
                    self.tell_people();
                }
            }
            "ParticipantRemovedEvent" if ours => {
                let uri = find("ParticipantUri").unwrap_or_default();
                if self.people.remove(uri).is_some() {
                    self.tell_people();
                }
            }
            "AccountLoginStateChangeEvent"
                if find("AccountHandle") == Some(self.login().as_str())
                    && matches!(find("State"), Some("0" | "LoggedOut"))
                    && self.account.take().is_some()
                    && self.stage != Stage::Idle =>
            {
                self.end_channel();
            }
            _ => {}
        }
        Vec::new()
    }

    fn tell_people(&mut self) {
        if self.stage == Stage::In {
            let people = self.people.values().cloned().collect();
            self.events.push(Event::People { people });
        }
    }

    /// Leaves everything.
    pub fn goodbye(&mut self) -> Vec<Request> {
        let mut asked = self.leave();
        if self.account.is_some() {
            let handle = self.login();
            asked.push(self.request("Account.Logout", vec![("AccountHandle", handle)]));
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(number: u64) -> Command {
        Command::Join {
            number,
            server: "https://voice.example/api2/".to_owned(),
            account: "sip:.made.up.@voice.example".to_owned(),
            login_token: "login&token".to_owned(),
            channel: format!("sip:room{number}@voice.example"),
            channel_token: "channel-token".to_owned(),
        }
    }

    fn answer(request: &Request, code: i64) -> String {
        format!(
            "<Response requestId=\"{}\" action=\"{}.1\"><ReturnCode>{}</ReturnCode><Results>\
             <StatusCode>{code}</StatusCode><StatusString /></Results></Response>",
            request.id,
            request.action,
            i32::from(code != 0)
        )
    }

    fn event(kind: &str, rest: &str) -> String {
        format!("<Event type=\"{kind}\">{rest}</Event>")
    }

    fn actions(asked: &[Request]) -> Vec<&str> {
        asked.iter().map(|request| request.action).collect()
    }

    /// In the first channel.
    fn inside() -> Engine {
        let mut engine = Engine::default();
        engine.command(Command::Mute { on: true });
        let asked = engine.command(join(1));
        assert_eq!(actions(&asked), ["Connector.Create"]);
        let asked = engine.message(&answer(&asked[0], 0));
        assert_eq!(actions(&asked), ["Account.AnonymousLogin"]);
        assert!(asked[0].xml().contains("<AcctName>.made.up.</AcctName>"));
        assert!(asked[0].xml().contains("<AccessToken>login&amp;token</AccessToken>"));
        let asked = engine.message(&answer(&asked[0], 0));
        // Muted before the channel is joined.
        assert_eq!(asked[0].action, "Connector.MuteLocalMic");
        assert!(asked[0].xml().contains("<Value>true</Value>"));
        let last = asked.last().unwrap();
        assert_eq!(last.action, "SessionGroup.AddSession");
        engine.message(&answer(last, 0));
        assert_eq!(engine.take_events(), []);
        let there = "<SessionHandle>s1</SessionHandle><State>2</State>";
        engine.message(&event("MediaStreamUpdatedEvent", there));
        assert_eq!(engine.take_events()[0], Event::Joined { number: 1 });
        engine
    }

    #[test]
    fn a_channel_is_joined_step_by_step_and_left() {
        let mut engine = inside();
        let asked = engine.command(Command::Leave);
        assert_eq!(actions(&asked), ["SessionGroup.RemoveSession"]);
        assert_eq!(engine.take_events(), [Event::Left { number: 1 }]);
        assert!(!engine.is_busy());
        // What still comes of it is of no interest.
        engine.message(&event(
            "MediaStreamUpdatedEvent",
            "<SessionHandle>s1</SessionHandle><State>1</State>",
        ));
        assert_eq!(engine.take_events(), []);
        // Signed in still: straight to the next.
        let asked = engine.command(join(2));
        assert_eq!(actions(&asked), ["SessionGroup.AddSession"]);
        assert!(asked[0].xml().contains("sip:room2@voice.example"));
    }

    #[test]
    fn who_is_there_and_speaks_is_told() {
        let mut engine = inside();
        let who = "<SessionHandle>s1</SessionHandle><ParticipantUri>sip:x@y</ParticipantUri>";
        engine.message(&event(
            "ParticipantAddedEvent",
            &format!("{who}<AccountName>.x.</AccountName><IsCurrentUser>false</IsCurrentUser>"),
        ));
        engine.message(&event(
            "ParticipantUpdatedEvent",
            &format!("{who}<IsSpeaking>true</IsSpeaking>"),
        ));
        let person = |speaking| Person {
            uri: "sip:x@y".to_owned(),
            account: ".x.".to_owned(),
            own: false,
            speaking,
        };
        let told = |speaking| Event::People { people: vec![person(speaking)] };
        assert_eq!(engine.take_events(), [told(false), told(true)]);
        let asked = engine.command(Command::MuteOther { who: "sip:x@y".to_owned(), on: true });
        assert!(asked[0].xml().contains("<Mute>1</Mute>"));
        engine.message(&event("ParticipantRemovedEvent", who));
        assert_eq!(engine.take_events(), [Event::People { people: Vec::new() }]);
    }

    #[test]
    fn a_step_that_fails_is_told_once() {
        let mut engine = Engine::default();
        let asked = engine.command(join(1));
        assert!(engine.message(&answer(&asked[0], 10007)).is_empty());
        let failed = Event::Failed { number: 1, step: Step::Connect, code: 10007 };
        assert_eq!(engine.take_events(), [failed]);
        assert!(!engine.is_busy());
        // The next try connects again.
        assert_eq!(actions(&engine.command(join(2))), ["Connector.Create"]);
    }

    #[test]
    fn leaving_on_the_way_ends_there() {
        let mut engine = Engine::default();
        let asked = engine.command(join(1));
        assert!(engine.command(Command::Leave).is_empty());
        assert!(engine.message(&answer(&asked[0], 0)).is_empty());
        assert!(!engine.is_busy());
        // Another, asked for while one is on its way, takes its place.
        let asked = engine.command(join(2));
        assert_eq!(actions(&asked), ["Account.AnonymousLogin"]);
        engine.command(join(3));
        let asked = engine.message(&answer(&asked[0], 0));
        assert!(asked.last().unwrap().xml().contains("sip:room3@"));
    }
}
