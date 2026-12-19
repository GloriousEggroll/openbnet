// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys for push to talk and for muting while another window, such as a
//! game, has the keyboard: the desktop watches for them and tells openbnet,
//! by the `org.freedesktop.portal.GlobalShortcuts` portal. openbnet never
//! sees any other key. Which keys they are is the desktop's to say; those
//! of the settings are a suggestion.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::futures::{SinkExt, StreamExt};
use zbus::blocking::{Connection, MessageIterator, connection, fdo::DBusProxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{MatchRule, message};

use crate::app::Message;
use crate::voice::{Binding, Transmission, VoiceSettings};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const REGISTRY: &str = "org.freedesktop.host.portal.Registry";
/// The base name of `openbattlenet.desktop`, by which desktops remember the
/// shortcuts.
const APP_ID: &str = "openbattlenet";
/// What the portal says to programs it cannot name.
const NO_APP: &str = "org.freedesktop.portal.Error.NotAllowed";
/// How long the portal may take to answer. Questions to the user are not
/// part of it.
const PATIENCE: Duration = Duration::from_secs(10);
/// The desktops' own programs behind the portal, each by its name. When one
/// ends the portal says nothing, and its sessions are dead.
const BACKENDS: &str = "org.freedesktop.impl.portal.desktop";
/// Of those, the one that never has shortcuts and comes and goes.
const GTK: &str = "org.freedesktop.impl.portal.desktop.gtk";
/// How often to begin again when the portal ends, counted anew once the
/// shortcuts were there for a while, and how long after.
const RETURNS: usize = 3;
const A_WHILE: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_secs(2);
/// A key held down may be told over and over, the first time after this
/// long at most.
const REPEATS: Duration = Duration::from_secs(1);

/// A shortcut to ask the desktop for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub binding: Binding,
    description: String,
    /// The key of the settings as the shortcuts specification writes it.
    trigger: Option<String>,
}

/// What the desktop said.
#[derive(Debug, Clone)]
pub enum Event {
    /// It is being asked, or the shortcuts ended.
    Asked,
    /// It has no such portal, or refused.
    Refused,
    /// The user closed the question without an answer.
    Unanswered,
    /// It has one, but not for programs without an installed desktop file.
    Unknown,
    /// The shortcuts it agreed to, with how it describes their keys; empty
    /// when it gave none.
    Given(BTreeMap<Binding, String>, Option<Desk>),
    Down(Binding),
    Up(Binding),
}

/// How things stand with the desktop.
#[derive(Debug, Clone, Default)]
pub enum Keys {
    #[default]
    Asked,
    Refused,
    Unknown,
    Given {
        keys: BTreeMap<Binding, String>,
        desk: Option<Desk>,
    },
}

impl Keys {
    /// Whether the desktop tells of this key, so that the window's own
    /// keyboard is not to be heard for it too.
    pub fn has(&self, binding: Binding) -> bool {
        matches!(self, Keys::Given { keys, .. } if keys.get(&binding).is_some_and(|key| !key.is_empty()))
    }
}

/// The desktop's own window for changing the shortcuts (version 2 of the
/// portal).
#[derive(Debug, Clone)]
pub struct Desk {
    connection: Connection,
    session: OwnedObjectPath,
}

impl Desk {
    /// Opens it. Blocks.
    pub fn open(&self) {
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        let arguments = (&self.session, "", options);
        if let Err(error) = call(&self.connection, SHORTCUTS, "ConfigureShortcuts", &arguments) {
            eprintln!("openbnet: the desktop's shortcuts did not open: {error}");
        }
    }
}

/// The name of a shortcut, the same forever: desktops remember it, and on
/// Hyprland users write it into their configuration.
pub fn id(binding: Binding) -> &'static str {
    match binding {
        Binding::PushToTalk => "push-to-talk",
        Binding::ToggleMute => "toggle-mute",
    }
}

fn binding(id: &str) -> Option<Binding> {
    [Binding::PushToTalk, Binding::ToggleMute].into_iter().find(|&binding| self::id(binding) == id)
}

/// What Hyprland's users bind a key to, if this is Hyprland: there the
/// portal gives no keys by itself.
pub fn hyprland_name(binding: Binding) -> Option<String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let is = desktop.split(':').any(|name| name.eq_ignore_ascii_case("hyprland"));
    is.then(|| format!("{APP_ID}:{}", id(binding)))
}

/// The shortcuts the settings call for: of the keys that are set, those
/// that do something.
pub fn wanted(settings: &VoiceSettings) -> Vec<Wanted> {
    [Binding::PushToTalk, Binding::ToggleMute]
        .into_iter()
        .filter(|&binding| {
            binding != Binding::PushToTalk || settings.transmission == Transmission::PushToTalk
        })
        .filter_map(|binding| {
            let key = settings.key(binding)?;
            Some(Wanted {
                binding,
                description: binding.name().to_owned(),
                trigger: trigger(key),
            })
        })
        .collect()
}

/// A key of the settings (`Ctrl+V`) as the shortcuts specification writes
/// it (`CTRL+v`): modifiers, and the key's name in `xkbcommon-keysyms.h`.
/// `None` where that depends on the keyboard's layout.
fn trigger(key: &str) -> Option<String> {
    let mut rest = key;
    let mut modifiers = String::new();
    let mut shifted = false;
    while let Some((name, after)) = rest.split_once('+').filter(|(_, after)| !after.is_empty()) {
        modifiers.push_str(match name {
            "Ctrl" => "CTRL+",
            "Alt" => "ALT+",
            "Shift" => {
                shifted = true;
                "SHIFT+"
            }
            "Meta" => "LOGO+",
            _ => return None,
        });
        rest = after;
    }
    let mut characters = rest.chars();
    let base = match (characters.next()?, characters.next()) {
        (letter, None) if letter.is_ascii_alphabetic() => letter.to_ascii_lowercase().to_string(),
        // With Shift this is the upper sign of a key, not the key.
        (_, None) if shifted => return None,
        (digit, None) if digit.is_ascii_digit() => digit.to_string(),
        (sign, None) => match sign {
            '`' => "grave",
            '-' => "minus",
            '=' => "equal",
            '[' => "bracketleft",
            ']' => "bracketright",
            '\\' => "backslash",
            ';' => "semicolon",
            '\'' => "apostrophe",
            ',' => "comma",
            '.' => "period",
            '/' => "slash",
            '+' => "plus",
            '*' => "asterisk",
            '#' => "numbersign",
            '<' => "less",
            _ => return None,
        }
        .to_owned(),
        _ => match rest {
            "Ctrl" => "Control_L",
            "Alt" => "Alt_L",
            "Shift" => "Shift_L",
            "Meta" => "Super_L",
            "Escape" => "Escape",
            "Space" => "space",
            "Return" => "Return",
            "Tab" => "Tab",
            "Backspace" => "BackSpace",
            "Del" => "Delete",
            "Ins" => "Insert",
            "Home" => "Home",
            "End" => "End",
            "PgUp" => "Page_Up",
            "PgDown" => "Page_Down",
            "Up" => "Up",
            "Down" => "Down",
            "Left" => "Left",
            "Right" => "Right",
            "CapsLock" => "Caps_Lock",
            "NumLock" => "Num_Lock",
            "ScrollLock" => "Scroll_Lock",
            "Pause" => "Pause",
            "Print" => "Print",
            function => {
                let number: u8 = function.strip_prefix('F')?.parse().ok()?;
                return (1..=35).contains(&number).then(|| format!("{modifiers}F{number}"));
            }
        }
        .to_owned(),
    };
    Some(modifiers + &base)
}

/// The connection to the bus while it is in use. Closing it ends the
/// session, gives the keys back, and ends the thread that listens.
#[derive(Default)]
struct Line {
    connection: Option<Connection>,
    over: bool,
}

struct Guard(Arc<Mutex<Line>>);

impl Drop for Guard {
    fn drop(&mut self) {
        let mut line = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        line.over = true;
        if let Some(connection) = line.connection.take() {
            let _ = connection.close();
        }
    }
}

/// Has the shortcuts for as long as the stream is kept.
pub fn run(wanted: &Vec<Wanted>) -> impl iced::futures::Stream<Item = Message> + use<> {
    let wanted = wanted.clone();
    iced::stream::channel(8, async move |mut output: mpsc::Sender<Message>| {
        let (events, mut told) = mpsc::unbounded();
        let line = Arc::new(Mutex::new(Line::default()));
        let _guard = Guard(line.clone());
        let thread = std::thread::Builder::new().name("openbnet-shortcuts".to_owned());
        let _ = thread.spawn(move || {
            let connect = || connection::Builder::session()?.method_timeout(PATIENCE).build();
            listen(connect, &line, &wanted, &events);
        });
        while let Some(event) = told.next().await {
            let message = Message::Call(crate::app::calling::Event::Keys(event));
            if output.send(message).await.is_err() {
                return;
            }
        }
        std::future::pending::<()>().await;
    })
}

/// Why listening ended.
enum End {
    /// The portal's program ended, or the desktop's behind it; another may
    /// start.
    PortalGone,
    /// The user closed the question.
    Unanswered,
    /// The desktop answered that it failed.
    Failed,
    /// The desktop or the user wants no shortcuts, or openbnet no more.
    Closed,
}

/// Whether a call failed because nobody is there to answer it (any more).
fn is_gone(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::MethodError(name, ..) => [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.Disconnected",
        ]
        .contains(&name.as_str()),
        zbus::Error::InputOutput(_) => true,
        _ => false,
    }
}

fn listen(
    connect: impl FnOnce() -> zbus::Result<Connection>,
    line: &Mutex<Line>,
    wanted: &[Wanted],
    events: &UnboundedSender<Event>,
) {
    let _ = events.unbounded_send(Event::Asked);
    let connection = match connect() {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("openbnet: no keys in other windows: {error}");
            let _ = events.unbounded_send(Event::Refused);
            return;
        }
    };
    {
        let mut line = line.lock().unwrap_or_else(PoisonError::into_inner);
        if line.over {
            return;
        }
        line.connection = Some(connection.clone());
    }
    let over = || line.lock().unwrap_or_else(PoisonError::into_inner).over;
    // When the shortcuts last came, and how often they were asked for since.
    let mut since: Option<Instant> = None;
    let mut returns = 0;
    for round in 0u32.. {
        let mut came = None;
        let end = serve(&connection, round, wanted, events, &mut came);
        if over() {
            return;
        }
        if came.is_some_and(|came| came.elapsed() >= A_WHILE) {
            returns = 0;
        }
        since = came.or(since);
        // On a desktop that had them, a failure is one of starting again.
        let again = match &end {
            Ok(End::PortalGone) => true,
            Ok(End::Failed) => since.is_some(),
            Err(error) => since.is_some() && is_gone(error),
            _ => false,
        };
        if again && returns < RETURNS {
            returns += 1;
            // Now, so that nobody stays on the air meanwhile.
            let _ = events.unbounded_send(Event::Asked);
            std::thread::sleep(PAUSE);
            if over() {
                return;
            }
            continue;
        }
        match end {
            Ok(End::Unanswered) => {
                let _ = events.unbounded_send(Event::Unanswered);
                return;
            }
            Ok(_) => break,
            Err(zbus::Error::MethodError(name, ..)) if name.as_str() == NO_APP => {
                eprintln!("openbnet: keys in other windows need its desktop file installed");
                let _ = events.unbounded_send(Event::Unknown);
                return;
            }
            Err(error) => {
                eprintln!("openbnet: no keys in other windows: {error}");
                break;
            }
        }
    }
    let _ = events.unbounded_send(Event::Refused);
}

fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(
    connection: &Connection,
    interface: &str,
    method: &str,
    arguments: &B,
) -> zbus::Result<message::Message> {
    connection.call_method(Some(PORTAL), PORTAL_PATH, Some(interface), method, arguments)
}

/// Asks for the shortcuts and passes on when they are used.
fn serve(
    connection: &Connection,
    round: u32,
    wanted: &[Wanted],
    events: &UnboundedSender<Event>,
    came: &mut Option<Instant>,
) -> zbus::Result<End> {
    // Everything is heard from here on, so no answer is missed.
    let mut messages = MessageIterator::from(connection);
    let bus = DBusProxy::new(connection)?;
    let signals = || MatchRule::builder().msg_type(message::Type::Signal);
    bus.add_match_rule(signals().sender(PORTAL)?.build())?;
    let owner = || signals().sender("org.freedesktop.DBus")?.member("NameOwnerChanged");
    bus.add_match_rule(owner()?.add_arg(PORTAL)?.build())?;
    bus.add_match_rule(owner()?.arg0ns(BACKENDS)?.build())?;

    // Who openbnet is, for programs started outside a sandbox; must come
    // before anything else. Without it the desktop makes a guess.
    let none: HashMap<&str, Value<'_>> = HashMap::new();
    if let Err(error) = call(connection, REGISTRY, "Register", &(APP_ID, &none))
        && round == 0
    {
        eprintln!("openbnet: the desktop does not know openbnet by its name: {error}");
    }
    let version = call(connection, "org.freedesktop.DBus.Properties", "Get", &(SHORTCUTS, "version"))?;
    let version: OwnedValue = version.body().deserialize()?;
    let version = u32::try_from(version)?;

    // Another name each time: the portal may still have the session before.
    let options = HashMap::from([
        ("handle_token", Value::from(format!("openbnet_session{round}"))),
        ("session_handle_token", Value::from(format!("openbnet{round}"))),
    ]);
    let request = call(connection, SHORTCUTS, "CreateSession", &(options,))?;
    let request: OwnedObjectPath = request.body().deserialize()?;
    let results = match answer(&mut messages, &request)? {
        Answer::Yes(results) => results,
        Answer::End(end) => return Ok(end),
    };
    // A string by mistake, says the specification, and to stay one.
    let session = match results.get("session_handle").map(|value| &**value) {
        Some(Value::Str(path)) => ObjectPath::try_from(path.as_str())?.into(),
        Some(Value::ObjectPath(path)) => path.to_owned().into(),
        _ => return Err(zbus::Error::Failure("no session came".to_owned())),
    };
    let session: OwnedObjectPath = session;

    let asked: Vec<(&str, HashMap<&str, Value<'_>>)> = wanted
        .iter()
        .map(|wanted| {
            let mut about = HashMap::from([("description", Value::from(&wanted.description))]);
            if let Some(trigger) = &wanted.trigger {
                about.insert("preferred_trigger", Value::from(trigger));
            }
            (id(wanted.binding), about)
        })
        .collect();
    let options = HashMap::from([("handle_token", Value::from(format!("openbnet_bind{round}")))]);
    let request = call(connection, SHORTCUTS, "BindShortcuts", &(&session, asked, "", options))?;
    let request: OwnedObjectPath = request.body().deserialize()?;
    let given = match answer(&mut messages, &request)? {
        Answer::Yes(results) => results.get("shortcuts").map(|value| keys(value)).unwrap_or_default(),
        Answer::End(end) => return Ok(end),
    };
    *came = Some(Instant::now());
    let desk = (version >= 2)
        .then(|| Desk { connection: connection.clone(), session: session.clone() });
    let _ = events.unbounded_send(Event::Given(given, desk.clone()));

    let mut held: BTreeMap<Binding, Instant> = BTreeMap::new();
    for message in messages {
        let message = message?;
        if let Some(end) = ended(&message, &session) {
            // Should the portal still have it, though it is dead.
            let path = session.as_str();
            let _ = connection.call_method(Some(PORTAL), path, Some(SESSION), "Close", &());
            return Ok(end);
        }
        let header = message.header();
        if header.interface().is_none_or(|interface| interface != SHORTCUTS)
            || header.message_type() != message::Type::Signal
        {
            continue;
        }
        let body = message.body();
        let event = match header.member().map(|member| member.as_str()) {
            Some(member @ ("Activated" | "Deactivated")) => {
                type Used<'a> = (ObjectPath<'a>, &'a str, u64, HashMap<&'a str, Value<'a>>);
                let Ok((from, id, ..)) = body.deserialize::<Used<'_>>() else { continue };
                let Some(binding) = binding(id).filter(|_| from == *session) else { continue };
                if member == "Deactivated" {
                    held.remove(&binding);
                    Event::Up(binding)
                } else {
                    let before = held.insert(binding, Instant::now());
                    if before.is_some_and(|before| before.elapsed() < REPEATS) {
                        continue;
                    }
                    Event::Down(binding)
                }
            }
            Some("ShortcutsChanged") => {
                let Ok((from, changed)) = body.deserialize::<(ObjectPath<'_>, Vec<Told<'_>>)>()
                else {
                    continue;
                };
                if from != *session {
                    continue;
                }
                // All there are now: one that was turned off is missing.
                let now = changed.iter().filter_map(|(id, about)| {
                    let key = about.get("trigger_description");
                    let key = key.and_then(|key| key.downcast_ref::<&str>().ok());
                    Some((binding(id)?, key.unwrap_or_default().to_owned()))
                });
                Event::Given(now.collect(), desk.clone())
            }
            _ => continue,
        };
        if events.unbounded_send(event).is_err() {
            return Ok(End::Closed);
        }
    }
    Ok(End::Closed)
}

type Told<'a> = (&'a str, HashMap<&'a str, Value<'a>>);

/// The keys in an answer's `a(sa{sv})`.
fn keys(shortcuts: &Value<'_>) -> BTreeMap<Binding, String> {
    let Value::Array(shortcuts) = shortcuts else { return BTreeMap::new() };
    let one = |shortcut: &Value<'_>| {
        let Value::Structure(shortcut) = shortcut else { return None };
        let [Value::Str(id), Value::Dict(about)] = shortcut.fields() else { return None };
        let key = about.iter().find_map(|(name, value)| {
            let value = if let Value::Value(inner) = value { inner } else { value };
            match (name, value) {
                (Value::Str(name), Value::Str(key)) if name == "trigger_description" => {
                    Some(key.to_string())
                }
                _ => None,
            }
        });
        Some((binding(id)?, key.unwrap_or_default()))
    };
    shortcuts.iter().filter_map(one).collect()
}

enum Answer {
    Yes(HashMap<String, OwnedValue>),
    End(End),
}

/// Waits for the answer to `request`, which may be the user's.
fn answer(messages: &mut MessageIterator, request: &OwnedObjectPath) -> zbus::Result<Answer> {
    for message in messages {
        let message = message?;
        if let Some(end) = ended(&message, request) {
            return Ok(Answer::End(end));
        }
        let header = message.header();
        let is = header.interface().is_some_and(|interface| interface == REQUEST)
            && header.member().is_some_and(|member| member == "Response")
            && header.path().is_some_and(|path| *path == **request);
        if is {
            let (code, results): (u32, HashMap<String, OwnedValue>) = message.body().deserialize()?;
            return Ok(match code {
                0 => Answer::Yes(results),
                1 => Answer::End(End::Unanswered),
                _ => Answer::End(End::Failed),
            });
        }
    }
    Ok(Answer::End(End::Closed))
}

/// Whether `message` says that the portal, or its session, is gone.
fn ended(message: &message::Message, session: &OwnedObjectPath) -> Option<End> {
    let header = message.header();
    if header.message_type() != message::Type::Signal {
        return None;
    }
    match header.member()?.as_str() {
        "NameOwnerChanged" => {
            let body = message.body();
            let (name, _, new) = body.deserialize::<(&str, &str, &str)>().ok()?;
            let backend = name.starts_with(BACKENDS) && name != GTK;
            ((name == PORTAL || backend) && new.is_empty()).then_some(End::PortalGone)
        }
        "Closed" => {
            let is = header.interface()? == SESSION && *header.path()? == **session;
            is.then_some(End::Closed)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    use super::*;

    #[test]
    fn keys_are_written_as_the_specification_has_them() {
        for (key, expected) in [
            ("V", "v"),
            ("Ctrl+V", "CTRL+v"),
            ("Ctrl+Alt+Shift+Meta+F12", "CTRL+ALT+SHIFT+LOGO+F12"),
            ("Ctrl+Alt+Return", "CTRL+ALT+Return"),
            ("5", "5"),
            ("`", "grave"),
            ("+", "plus"),
            ("Ctrl++", "CTRL+plus"),
            ("PgDown", "Page_Down"),
            ("Ctrl", "Control_L"),
            ("F35", "F35"),
        ] {
            assert_eq!(trigger(key).as_deref(), Some(expected), "{key}");
        }
        // The key under these depends on the layout, or it has no name.
        for key in ["Shift+!", "É", "F36", "AudioVolumeUp", ""] {
            assert_eq!(trigger(key), None, "{key}");
        }
    }

    #[test]
    fn only_keys_that_do_something_are_wanted() {
        let mut settings = VoiceSettings {
            push_to_talk_key: Some("V".to_owned()),
            ..VoiceSettings::default()
        };
        assert_eq!(wanted(&settings), []);
        settings.transmission = Transmission::PushToTalk;
        settings.toggle_mute_key = Some("Ctrl+M".to_owned());
        let all = wanted(&settings);
        assert_eq!(all.iter().map(|wanted| id(wanted.binding)).collect::<Vec<_>>(), [
            "push-to-talk",
            "toggle-mute"
        ]);
        assert_eq!(all[1].trigger.as_deref(), Some("CTRL+m"));
    }

    /// A bus of its own, so that the user's desktop is never asked.
    struct Bus(Child, String);

    impl Bus {
        fn start() -> Bus {
            // Without the system's list of services, or the bus would start
            // the portals that are installed.
            let dir = tempfile::tempdir().unwrap();
            let config = dir.path().join("bus.conf");
            std::fs::write(
                &config,
                "<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>\
                 <policy context=\"default\"><allow send_destination=\"*\"/><allow own=\"*\"/>\
                 <allow eavesdrop=\"true\"/>\
                 </policy></busconfig>",
            )
            .unwrap();
            let mut child = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("dbus-daemon");
            let mut address = String::new();
            BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Bus(child, address.trim().to_owned())
        }

        fn connect(&self) -> zbus::Result<Connection> {
            connection::Builder::address(self.1.as_str())?.method_timeout(PATIENCE).build()
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    type Bound = Vec<(String, HashMap<String, OwnedValue>)>;

    /// A desktop that gives every key asked for, or says no.
    struct Portal {
        agrees: bool,
        log: std::sync::mpsc::Sender<String>,
        bound: Arc<Mutex<Bound>>,
    }

    const SESSION_PATH: &str = "/org/freedesktop/portal/desktop/session/1_1/openbnet0";

    async fn respond(
        connection: &zbus::Connection,
        path: &str,
        code: u32,
        results: HashMap<&str, Value<'_>>,
    ) {
        let body = (code, results);
        connection.emit_signal(None::<&str>, path, REQUEST, "Response", &body).await.unwrap();
    }

    #[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
    impl Portal {
        #[zbus(property, name = "version")]
        fn version(&self) -> u32 {
            2
        }

        async fn create_session(
            &self,
            #[zbus(connection)] connection: &zbus::Connection,
            _options: HashMap<String, OwnedValue>,
        ) -> OwnedObjectPath {
            let path = "/request/one";
            // Before the method's own answer, as a portal may.
            let results = HashMap::from([("session_handle", Value::from(SESSION_PATH))]);
            respond(connection, path, 0, results).await;
            ObjectPath::try_from(path).unwrap().into()
        }

        async fn bind_shortcuts(
            &self,
            #[zbus(connection)] connection: &zbus::Connection,
            session: OwnedObjectPath,
            shortcuts: Bound,
            _parent: String,
            _options: HashMap<String, OwnedValue>,
        ) -> OwnedObjectPath {
            assert_eq!(session.as_str(), SESSION_PATH);
            let given: Vec<(&str, HashMap<&str, Value<'_>>)> = shortcuts
                .iter()
                .map(|(id, about)| {
                    let key = about.get("preferred_trigger").map_or("", |key| key.downcast_ref().unwrap());
                    (id.as_str(), HashMap::from([("trigger_description", Value::from(key))]))
                })
                .collect();
            let results = HashMap::from([("shortcuts", Value::from(given))]);
            respond(connection, "/request/two", u32::from(!self.agrees), results).await;
            *self.bound.lock().unwrap() = shortcuts;
            ObjectPath::try_from("/request/two").unwrap().into()
        }

        fn configure_shortcuts(
            &self,
            session: OwnedObjectPath,
            _parent: String,
            _options: HashMap<String, OwnedValue>,
        ) {
            self.log.send(format!("configure {}", session.as_str())).unwrap();
        }
    }

    struct Registry(std::sync::mpsc::Sender<String>);

    #[zbus::interface(name = "org.freedesktop.host.portal.Registry")]
    impl Registry {
        fn register(&self, app: String, _options: HashMap<String, OwnedValue>) {
            self.0.send(format!("register {app}")).unwrap();
        }
    }

    fn both() -> Vec<Wanted> {
        wanted(&VoiceSettings {
            transmission: Transmission::PushToTalk,
            push_to_talk_key: Some("Ctrl+V".to_owned()),
            toggle_mute_key: Some("F9".to_owned()),
            ..VoiceSettings::default()
        })
    }

    struct Desktop {
        connection: Connection,
        log: std::sync::mpsc::Receiver<String>,
        bound: Arc<Mutex<Bound>>,
    }

    fn desktop(bus: &Bus, agrees: bool) -> Desktop {
        let (sender, log) = std::sync::mpsc::channel();
        let bound = Arc::new(Mutex::new(Vec::new()));
        let portal = Portal { agrees, log: sender.clone(), bound: bound.clone() };
        let connection = connection::Builder::address(bus.1.as_str())
            .unwrap()
            .serve_at(PORTAL_PATH, portal)
            .unwrap()
            .serve_at(PORTAL_PATH, Registry(sender))
            .unwrap()
            .name(PORTAL)
            .unwrap()
            .build()
            .unwrap();
        Desktop { connection, log, bound }
    }

    impl Desktop {
        fn signal(&self, member: &str, session: &str, id: &str) {
            let options: HashMap<&str, Value<'_>> = HashMap::new();
            let body = (ObjectPath::try_from(session).unwrap(), id, 5u64, options);
            let sent = self.connection.emit_signal(None::<&str>, PORTAL_PATH, SHORTCUTS, member, &body);
            sent.unwrap();
        }
    }

    type Listening = (mpsc::UnboundedReceiver<Event>, Guard, std::thread::JoinHandle<()>);

    fn start(bus: &Bus) -> Listening {
        let (events, told) = mpsc::unbounded();
        let line = Arc::new(Mutex::new(Line::default()));
        let guard = Guard(line.clone());
        let connection = bus.connect();
        let thread = std::thread::spawn(move || listen(|| connection, &line, &both(), &events));
        (told, guard, thread)
    }

    fn next(told: &mut mpsc::UnboundedReceiver<Event>) -> Event {
        // Not forever, should the desktop's answer get lost.
        let end = Instant::now() + 2 * PATIENCE;
        loop {
            match iced::futures::FutureExt::now_or_never(told.next()) {
                Some(event) => return event.expect("an event"),
                None if Instant::now() > end => panic!("the desktop said nothing"),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    #[test]
    fn the_desktop_tells_of_the_keys_until_they_are_given_back() {
        let bus = Bus::start();
        let desktop = desktop(&bus, true);
        let (mut told, guard, thread) = start(&bus);
        assert!(matches!(next(&mut told), Event::Asked));
        let Event::Given(keys, Some(desk)) = next(&mut told) else { panic!("not given") };
        assert_eq!(keys[&Binding::PushToTalk], "CTRL+v");
        assert_eq!(keys[&Binding::ToggleMute], "F9");
        assert_eq!(desktop.log.recv().unwrap(), "register openbattlenet");
        assert_eq!(desktop.bound.lock().unwrap().len(), 2);

        // Someone else's, and one that is not known, are nothing.
        desktop.signal("Activated", "/org/another", "toggle-mute");
        desktop.signal("Activated", SESSION_PATH, "dance");
        desktop.signal("Activated", SESSION_PATH, "push-to-talk");
        // Held down.
        desktop.signal("Activated", SESSION_PATH, "push-to-talk");
        desktop.signal("Deactivated", SESSION_PATH, "push-to-talk");
        desktop.signal("Activated", SESSION_PATH, "toggle-mute");
        assert!(matches!(next(&mut told), Event::Down(Binding::PushToTalk)));
        assert!(matches!(next(&mut told), Event::Up(Binding::PushToTalk)));
        assert!(matches!(next(&mut told), Event::Down(Binding::ToggleMute)));

        // Another key was chosen in the desktop's settings, and the other
        // shortcut turned off.
        let about = HashMap::from([("trigger_description", Value::from("Pause"))]);
        let body = (ObjectPath::try_from(SESSION_PATH).unwrap(), vec![("toggle-mute", about)]);
        let changed = "ShortcutsChanged";
        desktop.connection.emit_signal(None::<&str>, PORTAL_PATH, SHORTCUTS, changed, &body).unwrap();
        let Event::Given(keys, _) = next(&mut told) else { panic!("not changed") };
        assert_eq!(keys[&Binding::ToggleMute], "Pause");
        assert_eq!(keys.get(&Binding::PushToTalk), None);

        desk.open();
        assert_eq!(desktop.log.recv().unwrap(), format!("configure {SESSION_PATH}"));

        // No more wanted: the thread ends, and says nothing more.
        drop(guard);
        thread.join().unwrap();
        assert!(iced::futures::executor::block_on(told.next()).is_none());
    }

    #[test]
    fn a_portal_that_starts_anew_is_asked_anew() {
        let bus = Bus::start();
        let first = desktop(&bus, true);
        let (mut told, guard, thread) = start(&bus);
        assert!(matches!(next(&mut told), Event::Asked));
        assert!(matches!(next(&mut told), Event::Given(..)));
        first.connection.close().unwrap();
        assert!(matches!(next(&mut told), Event::Asked));
        let _second = desktop(&bus, true);
        assert!(matches!(next(&mut told), Event::Given(..)));
        drop(guard);
        thread.join().unwrap();
    }

    /// The portal itself stays, and says nothing of it.
    #[test]
    fn a_desktop_that_ends_behind_the_portal_is_noticed() {
        let bus = Bus::start();
        let desktop = desktop(&bus, true);
        let backend = |name: &str| {
            let name = format!("{BACKENDS}.{name}");
            let builder = connection::Builder::address(bus.1.as_str()).unwrap();
            builder.name(name).unwrap().build().unwrap()
        };
        let (other, own) = (backend("gtk"), backend("example"));
        let (mut told, guard, thread) = start(&bus);
        assert!(matches!(next(&mut told), Event::Asked));
        assert!(matches!(next(&mut told), Event::Given(..)));
        desktop.signal("Activated", SESSION_PATH, "push-to-talk");
        assert!(matches!(next(&mut told), Event::Down(Binding::PushToTalk)));
        // The one without shortcuts may go.
        other.close().unwrap();
        desktop.signal("Activated", SESSION_PATH, "toggle-mute");
        assert!(matches!(next(&mut told), Event::Down(Binding::ToggleMute)));
        own.close().unwrap();
        assert!(matches!(next(&mut told), Event::Asked));
        assert!(matches!(next(&mut told), Event::Given(..)));
        drop(guard);
        thread.join().unwrap();
    }

    #[test]
    fn a_desktop_without_the_portal_or_a_no_is_told() {
        let bus = Bus::start();
        // Nobody there.
        let (mut told, _guard, thread) = start(&bus);
        assert!(matches!(next(&mut told), Event::Asked));
        assert!(matches!(next(&mut told), Event::Refused));
        thread.join().unwrap();
        // The user closes the question.
        let _desktop = desktop(&bus, false);
        let (mut told, _guard, thread) = start(&bus);
        assert!(matches!(next(&mut told), Event::Asked));
        assert!(matches!(next(&mut told), Event::Unanswered));
        thread.join().unwrap();
    }

    /// For trying it with a real portal: prints what the portal of the
    /// session's bus says until its input ends. Never in the user's session.
    #[test]
    #[ignore = "needs a session of its own with a portal"]
    fn a_real_portal() {
        let (events, mut told) = mpsc::unbounded();
        let line = Arc::new(Mutex::new(Line::default()));
        let guard = Guard(line.clone());
        let connect = || connection::Builder::session()?.method_timeout(PATIENCE).build();
        let mut settings = VoiceSettings {
            transmission: Transmission::PushToTalk,
            push_to_talk_key: Some("Ctrl+V".to_owned()),
            toggle_mute_key: Some("F9".to_owned()),
            ..VoiceSettings::default()
        };
        if let Ok(key) = std::env::var("OPENBNET_TALK_KEY") {
            settings.push_to_talk_key = Some(key);
        }
        let wanted = wanted(&settings);
        let thread = std::thread::spawn(move || listen(connect, &line, &wanted, &events));
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            drop(guard);
        });
        while let Some(event) = iced::futures::executor::block_on(told.next()) {
            println!("{event:?}");
            if let Event::Given(_, Some(desk)) = &event {
                desk.open();
            }
        }
        thread.join().unwrap();
    }
}
