// SPDX-License-Identifier: GPL-3.0-or-later
//! Whispers: the one-to-one chats between friends, as the official client
//! has them, over `WhisperService` (v2) of the login server.
//!
//! The server keeps each conversation: its messages, when the account last
//! read it, and when it last cleared it. It tells every device of the
//! account what happens to them through `WhisperListener` calls.
//!
//! How to drive it:
//!
//! - Once the session is open ([`crate::session::open_session`]) and the
//!   server said it was created ([`is_session_created`]), [`subscribe`]:
//!   it answers with every conversation, and from then on the server calls.
//!   Before that the server refuses it.
//! - Pass every [`ServerCall`] to [`event`], and what it gives to
//!   [`Whispers::apply`] (or use it directly).
//! - Opening a conversation: [`history`] for its latest messages, again
//!   with the page's [`History::continuation`] for older ones; then
//!   [`mark_read`] if [`Conversation::unread`].
//! - While the user types: [`set_typing`] with `true`, and `false` when
//!   the field is emptied or left; sending ends it too.
//! - Sending: [`send`]. The server answers with the message as kept; it
//!   did not also call the sending connection with it.
//!
//! Times are the server's: microseconds since 1970.

use std::collections::BTreeMap;

use crate::Error;
use crate::proto::{self, Writer};
use crate::rpc::{Rpc, ServerCall};

/// `bnet.protocol.whisper.v2.client.WhisperService`.
pub const SERVICE: u32 = proto::service("bnet.protocol.whisper.v2.client.WhisperService");
/// Asks to be told of whispers; answers with every conversation.
pub const SUBSCRIBE: u32 = 1;
pub const UNSUBSCRIBE: u32 = 2;
pub const GET_WHISPER_HISTORY: u32 = 3;
pub const SEND_WHISPER: u32 = 4;
/// Marks a conversation read up to now.
pub const ADVANCE_VIEW_TIME: u32 = 5;
/// Clears a conversation: its messages up to now are no longer shown.
pub const ADVANCE_CLEAR_TIME: u32 = 6;
pub const SET_TYPING_INDICATOR: u32 = 7;

/// `bnet.protocol.whisper.v2.client.WhisperListener`: the server's calls.
pub const LISTENER: u32 = proto::service("bnet.protocol.whisper.v2.client.WhisperListener");
/// A message, to or from the account.
pub const ON_WHISPER: u32 = 1;
/// A message the account sent, from this or another device.
pub const ON_WHISPER_ECHO: u32 = 2;
/// A message changed.
pub const ON_WHISPER_UPDATED: u32 = 3;
/// A conversation was read, on this or another device.
pub const ON_ADVANCE_VIEW_TIME: u32 = 4;
/// A conversation was cleared.
pub const ON_ADVANCE_CLEAR_TIME: u32 = 5;
pub const ON_TYPING_INDICATOR: u32 = 6;

/// `bnet.protocol.session.v2.client.SessionListener`, and its call saying
/// the session asked for is created.
pub const SESSION_LISTENER: u32 =
    proto::service("bnet.protocol.session.v2.client.SessionListener");
pub const ON_SESSION_CREATED: u32 = 1;

/// `TypingIndicator`: 0 is typing, 1 stopped.
const TYPING_START: u64 = 0;
const TYPING_STOP: u64 = 1;
/// `EventOrder`: 0 newest first, which the server uses when none is given.
const NEWEST_FIRST: u64 = 0;

/// How many messages [`history`] asks for when given 0.
pub const DEFAULT_PAGE: u32 = 50;

/// Whether `call` says the session is created, after which [`subscribe`]
/// is allowed.
pub fn is_session_created(call: &ServerCall) -> bool {
    (call.service, call.method) == (SESSION_LISTENER, ON_SESSION_CREATED)
}

/// What names a message: `epoch` is when the server took it, in
/// microseconds since 1970; `position` tells apart those taken at once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MessageId {
    pub epoch: u64,
    pub position: u64,
}

impl MessageId {
    fn read(message: &[u8]) -> MessageId {
        MessageId {
            epoch: proto::number(message, 1).unwrap_or(0),
            position: proto::number(message, 2).unwrap_or(0),
        }
    }
}

/// One whisper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: MessageId,
    /// The account that sent it.
    pub from: u64,
    /// The account it was sent to.
    pub to: u64,
    /// The other side of the conversation: `to` if the account sent it,
    /// else `from`.
    pub peer: u64,
    pub text: String,
    /// When the server took it, in microseconds since 1970: the id's epoch.
    pub time: u64,
    /// Whether the account sent it.
    pub own: bool,
    /// The program it was sent from: `\0App` for the Battle.net client,
    /// else a game's code.
    pub program: u32,
    /// The link previews the server attached.
    pub embeds: Vec<crate::embed::Embed>,
}

impl Message {
    /// A `Whisper`: id 1 (`MessageId`: epoch 1, position 2), sender 2,
    /// receiver 3, program 4, content 5, embeds 6. `own` says whether the
    /// account sent it, when the caller knows.
    fn read(whisper: &[u8], own: impl FnOnce(u64, u64) -> bool) -> Option<Message> {
        let from = proto::number(whisper, 2)?;
        let to = proto::number(whisper, 3)?;
        let id = MessageId::read(proto::bytes(whisper, 1).unwrap_or_default());
        let own = own(from, to);
        Some(Message {
            id,
            from,
            to,
            peer: if own { to } else { from },
            text: proto::string(whisper, 5).unwrap_or_default().to_owned(),
            time: id.epoch,
            own,
            program: proto::number(whisper, 4).unwrap_or(0) as u32,
            embeds: crate::embed::Embed::all(whisper, 6),
        })
    }
}

/// A conversation, as [`subscribe`] lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// The other account.
    pub peer: u64,
    /// The other account's BattleTag.
    pub battle_tag: String,
    /// When the account last read it, 0 if never.
    pub last_read: u64,
    /// When its last message came.
    pub last_message: u64,
}

impl Conversation {
    /// A `WhisperView`: the other account 1, a `ViewMarker` 2 (last read
    /// time 1, last message time 2), BattleTag 3.
    fn read(view: &[u8]) -> Option<Conversation> {
        let marker = proto::bytes(view, 2).unwrap_or_default();
        Some(Conversation {
            peer: proto::number(view, 1)?,
            battle_tag: proto::string(view, 3).unwrap_or_default().to_owned(),
            last_read: proto::number(marker, 1).unwrap_or(0),
            last_message: proto::number(marker, 2).unwrap_or(0),
        })
    }

    /// Whether a message came after the account last read it. The server
    /// gives no count.
    pub fn unread(&self) -> bool {
        self.last_message > self.last_read
    }
}

/// Every conversation, and asks the server to call with what happens to
/// them from now on. Refused until the session is created: see
/// [`is_session_created`].
pub fn subscribe(rpc: &mut dyn Rpc) -> Result<Vec<Conversation>, Error> {
    let answer = rpc.call(SERVICE, SUBSCRIBE, &[])?;
    Ok(proto::all_bytes(&answer, 1).into_iter().filter_map(Conversation::read).collect())
}

/// Stops the server's calls about whispers.
pub fn unsubscribe(rpc: &mut dyn Rpc) -> Result<(), Error> {
    rpc.call(SERVICE, UNSUBSCRIBE, &[]).map(|_| ())
}

/// A page of a conversation's messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// Oldest first, as shown.
    pub messages: Vec<Message>,
    /// Given back to [`history`] for the page before this one; `None` when
    /// this is the oldest.
    pub continuation: Option<u64>,
}

/// The latest `count` messages with `peer` (0 for [`DEFAULT_PAGE`]), or
/// with a page's `continuation`, the ones before it.
///
/// Seen so far: asked for 1 of a conversation of 2, the server gave both
/// and no continuation, so `count` may be a hint only, or have a floor.
/// How it pages longer conversations is not seen yet.
pub fn history(
    rpc: &mut dyn Rpc,
    peer: u64,
    count: u32,
    continuation: Option<u64>,
) -> Result<History, Error> {
    let count = if count == 0 { DEFAULT_PAGE } else { count };
    // `GetEventOptions`: max events 3, order 4.
    let options = Writer::new().number(3, count.into()).number(4, NEWEST_FIRST);
    let mut request = Writer::new().number(1, peer).message(2, options);
    if let Some(continuation) = continuation {
        request = request.number(4, continuation);
    }
    let answer = rpc.call(SERVICE, GET_WHISPER_HISTORY, &request.finish())?;
    let mut messages: Vec<Message> = proto::all_bytes(&answer, 1)
        .into_iter()
        .filter_map(|whisper| Message::read(whisper, |from, _| from != peer))
        .collect();
    messages.sort_by_key(|message| message.id);
    let continuation = proto::number(&answer, 2).filter(|&next| next != 0);
    Ok(History { messages, continuation })
}

/// Sends `text` to `peer`, who must be a friend. The message as the server
/// kept it.
pub fn send(rpc: &mut dyn Rpc, peer: u64, text: &str) -> Result<Message, Error> {
    let options = Writer::new().bytes(1, text.as_bytes());
    let request = Writer::new().number(1, peer).message(2, options).finish();
    let answer = rpc.call(SERVICE, SEND_WHISPER, &request)?;
    let whisper = proto::bytes(&answer, 1).unwrap_or_default();
    Message::read(whisper, |_, _| true).ok_or_else(|| Error::Format {
        what: "SendWhisper answer",
        detail: "no whisper in it".to_owned(),
    })
}

/// Marks the conversation with `peer` read up to now, on every device.
pub fn mark_read(rpc: &mut dyn Rpc, peer: u64) -> Result<(), Error> {
    let request = Writer::new().number(1, peer).finish();
    rpc.call(SERVICE, ADVANCE_VIEW_TIME, &request).map(|_| ())
}

/// Clears the conversation with `peer`: its messages up to now are no
/// longer listed, on every device of the account. The other side keeps
/// them.
pub fn clear(rpc: &mut dyn Rpc, peer: u64) -> Result<(), Error> {
    let request = Writer::new().number(1, peer).finish();
    rpc.call(SERVICE, ADVANCE_CLEAR_TIME, &request).map(|_| ())
}

/// Tells `peer` that the user is typing to them, or stopped.
pub fn set_typing(rpc: &mut dyn Rpc, peer: u64, typing: bool) -> Result<(), Error> {
    let indicator = if typing { TYPING_START } else { TYPING_STOP };
    let request = Writer::new().number(1, peer).number(2, indicator).finish();
    rpc.call(SERVICE, SET_TYPING_INDICATOR, &request).map(|_| ())
}

/// What a call of the server says about whispers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A message in a conversation: one the other side sent, or one the
    /// account sent ([`Message::own`]), from this or another device.
    /// `battle_tag` is the other side's, when the server gives it.
    Message { message: Message, battle_tag: Option<String> },
    /// A message shown already changed.
    Updated(Message),
    /// The conversation with `peer` was read up to `time`.
    Read { peer: u64, time: u64 },
    /// The conversation with `peer` was cleared up to `time`.
    Cleared { peer: u64, time: u64 },
    /// `peer` started or stopped typing to the account.
    Typing { peer: u64, typing: bool },
}

/// What `call` says about whispers, `None` if it is about something else.
pub fn event(call: &ServerCall) -> Option<Event> {
    if call.service != LISTENER {
        return None;
    }
    let body = &call.body;
    let subscriber = proto::number(body, 1);
    let message = |own: &dyn Fn(u64, u64) -> bool| {
        Message::read(proto::bytes(body, 2)?, |from, to| own(from, to))
    };
    match call.method {
        // `WhisperNotification`: the subscriber 1, the whisper 2, the
        // other side's BattleTag 3.
        ON_WHISPER => {
            let message = message(&|from, _| Some(from) == subscriber)?;
            let battle_tag = proto::string(body, 3).filter(|tag| !tag.is_empty());
            Some(Event::Message { message, battle_tag: battle_tag.map(str::to_owned) })
        }
        // `WhisperEchoNotification`: the subscriber 1, the whisper 2.
        ON_WHISPER_ECHO => {
            Some(Event::Message { message: message(&|_, _| true)?, battle_tag: None })
        }
        ON_WHISPER_UPDATED => Some(Event::Updated(message(&|from, _| Some(from) == subscriber)?)),
        // The subscriber 1, the other account 2, the time 3.
        ON_ADVANCE_VIEW_TIME | ON_ADVANCE_CLEAR_TIME => {
            let peer = proto::number(body, 2)?;
            let time = proto::number(body, 3).unwrap_or(0);
            if call.method == ON_ADVANCE_VIEW_TIME {
                Some(Event::Read { peer, time })
            } else {
                Some(Event::Cleared { peer, time })
            }
        }
        // The subscriber 1, the other account 2, the indicator 3.
        ON_TYPING_INDICATOR => {
            let peer = proto::number(body, 2)?;
            let typing = proto::number(body, 3).unwrap_or(TYPING_START) == TYPING_START;
            Some(Event::Typing { peer, typing })
        }
        _ => None,
    }
}

/// The conversations and the messages loaded of each, kept up to date with
/// [`Event`]s: what a chat window shows.
#[derive(Debug, Clone, Default)]
pub struct Whispers {
    conversations: BTreeMap<u64, Conversation>,
    messages: BTreeMap<u64, Vec<Message>>,
    typing: BTreeMap<u64, bool>,
}

impl Whispers {
    /// With the conversations [`subscribe`] gave.
    pub fn new(conversations: Vec<Conversation>) -> Whispers {
        let conversations = conversations.into_iter().map(|c| (c.peer, c)).collect();
        Whispers { conversations, ..Whispers::default() }
    }

    /// Every conversation, latest message first.
    pub fn conversations(&self) -> Vec<&Conversation> {
        let mut list: Vec<&Conversation> = self.conversations.values().collect();
        list.sort_by(|a, b| b.last_message.cmp(&a.last_message).then(a.peer.cmp(&b.peer)));
        list
    }

    pub fn conversation(&self, peer: u64) -> Option<&Conversation> {
        self.conversations.get(&peer)
    }

    /// The messages loaded with `peer`, oldest first.
    pub fn messages(&self, peer: u64) -> &[Message] {
        self.messages.get(&peer).map_or(&[], Vec::as_slice)
    }

    /// Whether `peer` is typing to the account.
    pub fn typing(&self, peer: u64) -> bool {
        self.typing.get(&peer).copied().unwrap_or(false)
    }

    /// How many conversations have something unread.
    pub fn unread_count(&self) -> usize {
        self.conversations.values().filter(|c| c.unread()).count()
    }

    /// Adds messages loaded with [`history`] or sent with [`send`]; those
    /// known already are kept once.
    pub fn add(&mut self, peer: u64, messages: impl IntoIterator<Item = Message>) {
        let list = self.messages.entry(peer).or_default();
        for message in messages {
            match list.binary_search_by_key(&message.id, |known| known.id) {
                Ok(at) => list[at] = message,
                Err(at) => list.insert(at, message),
            }
        }
        if let Some(last) = list.last() {
            let (time, own) = (last.time, last.own);
            let conversation = self.conversations.entry(peer).or_insert_with(|| Conversation {
                peer,
                battle_tag: String::new(),
                last_read: 0,
                last_message: 0,
            });
            if time > conversation.last_message {
                conversation.last_message = time;
                if own {
                    conversation.last_read = conversation.last_read.max(time);
                }
            }
        }
    }

    /// Takes in what the server said. The conversation it changed, if any.
    pub fn apply(&mut self, event: Event) -> Option<u64> {
        match event {
            Event::Message { message, battle_tag } => {
                let peer = message.peer;
                if !message.own {
                    self.typing.remove(&peer);
                }
                self.add(peer, [message]);
                if let (Some(tag), Some(conversation)) =
                    (battle_tag, self.conversations.get_mut(&peer))
                {
                    conversation.battle_tag = tag;
                }
                Some(peer)
            }
            Event::Updated(message) => {
                let peer = message.peer;
                let known = self.messages.get_mut(&peer)?;
                let at = known.iter().position(|old| old.id == message.id)?;
                known[at] = message;
                Some(peer)
            }
            Event::Read { peer, time } => {
                let conversation = self.conversations.get_mut(&peer)?;
                conversation.last_read = conversation.last_read.max(time);
                Some(peer)
            }
            Event::Cleared { peer, time } => {
                if let Some(list) = self.messages.get_mut(&peer) {
                    list.retain(|message| message.time > time);
                }
                Some(peer)
            }
            Event::Typing { peer, typing } => {
                self.typing.insert(peer, typing);
                Some(peer)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    const ME: u64 = 9;
    const PAL: u64 = 40;
    const APP: u64 = 0x0041_7070;

    fn whisper(from: u64, to: u64, epoch: u64, text: &str) -> Writer {
        let id = Writer::new().number(1, epoch).number(2, epoch * 3);
        Writer::new()
            .message(1, id)
            .number(2, from)
            .number(3, to)
            .number(4, APP)
            .bytes(5, text.as_bytes())
    }

    fn call(method: u32, body: Writer) -> ServerCall {
        ServerCall { service: LISTENER, method, body: body.finish() }
    }

    fn view(peer: u64, tag: &str, read: u64, last: u64) -> Writer {
        let marker = Writer::new().number(1, read).number(2, last);
        Writer::new().number(1, peer).message(2, marker).bytes(3, tag.as_bytes())
    }

    #[test]
    fn services_have_the_numbers_of_their_names() {
        let name = "bnet.protocol.whisper.v2.client.WhisperListener";
        assert_eq!(LISTENER, proto::service(name));
        assert_eq!(SESSION_LISTENER, 0xbca7_2135);
        assert_eq!(crate::notifications::WHISPER_SERVICE, SERVICE);
    }

    #[test]
    fn subscribing_lists_conversations_and_which_are_unread() {
        let answer = Writer::new()
            .message(1, view(PAL, "Chatty#3333", 0, 2_000))
            .message(1, view(41, "Quiet#4444", 5_000, 4_000));
        let mut server = FakeServer::answering([answer.finish()]);
        let found = subscribe(&mut server).unwrap();
        assert_eq!(server.asked, [(SERVICE, SUBSCRIBE, Vec::new())]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].battle_tag, "Chatty#3333");
        assert!(found[0].unread());
        assert!(!found[1].unread());
        let whispers = Whispers::new(found);
        assert_eq!(whispers.unread_count(), 1);
        assert_eq!(whispers.conversations()[0].peer, 41, "latest message first");
    }

    #[test]
    fn history_is_asked_newest_first_and_given_oldest_first() {
        let answer = Writer::new()
            .message(1, whisper(PAL, ME, 300, "third"))
            .message(1, whisper(ME, PAL, 200, "second"))
            .message(1, whisper(PAL, ME, 100, "first"))
            .number(2, 77);
        let mut server = FakeServer::answering([answer.finish(), Vec::new()]);
        let page = history(&mut server, PAL, 3, None).unwrap();
        let texts: Vec<&str> = page.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["first", "second", "third"]);
        assert!(page.messages[1].own);
        assert_eq!(page.messages[1].peer, PAL);
        assert!(!page.messages[0].own);
        assert_eq!(page.messages[0].time, 100);
        assert_eq!(page.messages[0].program, APP as u32);
        assert_eq!(page.continuation, Some(77));

        let older = history(&mut server, PAL, 0, Some(77)).unwrap();
        assert_eq!(older, History::default());
        let (_, method, body) = &server.asked[1];
        assert_eq!(*method, GET_WHISPER_HISTORY);
        assert_eq!(proto::number(body, 1), Some(PAL));
        assert_eq!(proto::number(body, 4), Some(77));
        let options = proto::bytes(body, 2).unwrap();
        assert_eq!(proto::number(options, 3), Some(u64::from(DEFAULT_PAGE)));
        assert_eq!(proto::number(options, 4), Some(NEWEST_FIRST));
    }

    #[test]
    fn sending_gives_the_message_as_kept() {
        let answer = Writer::new().message(1, whisper(ME, PAL, 500, "hello"));
        let mut server = FakeServer::answering([answer.finish()]);
        let sent = send(&mut server, PAL, "hello").unwrap();
        assert!(sent.own);
        assert_eq!((sent.from, sent.to, sent.peer), (ME, PAL, PAL));
        let (_, method, body) = &server.asked[0];
        assert_eq!(*method, SEND_WHISPER);
        assert_eq!(proto::number(body, 1), Some(PAL));
        assert_eq!(proto::string(proto::bytes(body, 2).unwrap(), 1), Some("hello"));

        let mut empty = FakeServer::answering([Vec::new()]);
        assert!(send(&mut empty, PAL, "hello").is_err());
    }

    #[test]
    fn reading_clearing_and_typing_ask_the_server() {
        let mut server = FakeServer::default();
        mark_read(&mut server, PAL).unwrap();
        clear(&mut server, PAL).unwrap();
        set_typing(&mut server, PAL, true).unwrap();
        set_typing(&mut server, PAL, false).unwrap();
        let one = Writer::new().number(1, PAL).finish();
        let typing = |on| Writer::new().number(1, PAL).number(2, on).finish();
        assert_eq!(
            server.asked,
            [
                (SERVICE, ADVANCE_VIEW_TIME, one.clone()),
                (SERVICE, ADVANCE_CLEAR_TIME, one),
                (SERVICE, SET_TYPING_INDICATOR, typing(TYPING_START)),
                (SERVICE, SET_TYPING_INDICATOR, typing(TYPING_STOP)),
            ]
        );
    }

    #[test]
    fn whispers_from_the_other_side_and_echoes_of_own_ones_are_messages() {
        let body = Writer::new()
            .number(1, ME)
            .message(2, whisper(PAL, ME, 100, "hi"))
            .bytes(3, b"Chatty#3333");
        let Some(Event::Message { message, battle_tag }) = event(&call(ON_WHISPER, body)) else {
            panic!("not a message");
        };
        assert!(!message.own);
        assert_eq!(message.peer, PAL);
        assert_eq!(battle_tag.as_deref(), Some("Chatty#3333"));

        let body = Writer::new().number(1, ME).message(2, whisper(ME, PAL, 200, "hey"));
        let Some(Event::Message { message, .. }) = event(&call(ON_WHISPER, body)) else {
            panic!("not a message");
        };
        assert!(message.own);
        assert_eq!(message.peer, PAL);

        let body = Writer::new().number(1, ME).message(2, whisper(ME, PAL, 300, "yo"));
        let Some(Event::Message { message, .. }) = event(&call(ON_WHISPER_ECHO, body)) else {
            panic!("not a message");
        };
        assert!(message.own);
        assert!(message.embeds.is_empty());

        // A GIF: its link, and the preview the server attached.
        let url = "https://media.example/gif.webp";
        let gif = whisper(PAL, ME, 400, url)
            .message(6, crate::embed::tests::giphy(url, "https://media.example/s.gif", 200, 100));
        let body = Writer::new().number(1, ME).message(2, gif);
        let Some(Event::Message { message, .. }) = event(&call(ON_WHISPER, body)) else {
            panic!("not a message");
        };
        assert_eq!(message.embeds.len(), 1);
        assert_eq!(message.embeds[0].provider, "GIPHY");
        assert_eq!(message.embeds[0].original_url, url);
    }

    #[test]
    fn reads_clears_and_typing_come_as_events() {
        let marker = |time| Writer::new().number(1, ME).number(2, PAL).number(3, time);
        assert_eq!(
            event(&call(ON_ADVANCE_VIEW_TIME, marker(50))),
            Some(Event::Read { peer: PAL, time: 50 })
        );
        assert_eq!(
            event(&call(ON_ADVANCE_CLEAR_TIME, marker(60))),
            Some(Event::Cleared { peer: PAL, time: 60 })
        );
        let typing = |on| Writer::new().number(1, ME).number(2, PAL).number(3, on);
        assert_eq!(
            event(&call(ON_TYPING_INDICATOR, typing(TYPING_START))),
            Some(Event::Typing { peer: PAL, typing: true })
        );
        assert_eq!(
            event(&call(ON_TYPING_INDICATOR, typing(TYPING_STOP))),
            Some(Event::Typing { peer: PAL, typing: false })
        );
        let other = ServerCall { service: SERVICE, method: ON_WHISPER, body: Vec::new() };
        assert_eq!(event(&other), None);
        assert_eq!(event(&call(99, Writer::new())), None);
    }

    #[test]
    fn whispers_keep_each_message_once_and_follow_reads_and_clears() {
        let mut whispers = Whispers::new(vec![Conversation {
            peer: PAL,
            battle_tag: "Chatty#3333".into(),
            last_read: 0,
            last_message: 100,
        }]);
        let sent = Message::read(&whisper(ME, PAL, 200, "hey").finish(), |_, _| true).unwrap();
        whispers.add(PAL, [sent.clone()]);
        let echo = Event::Message { message: sent, battle_tag: None };
        assert_eq!(whispers.apply(echo), Some(PAL));
        assert_eq!(whispers.messages(PAL).len(), 1, "the echo of a message sent");
        assert!(!whispers.conversation(PAL).unwrap().unread(), "sending reads it");

        whispers.apply(Event::Typing { peer: PAL, typing: true });
        assert!(whispers.typing(PAL));
        let body = Writer::new().number(1, ME).message(2, whisper(PAL, ME, 300, "hi"));
        whispers.apply(event(&call(ON_WHISPER, body)).unwrap());
        assert!(!whispers.typing(PAL), "a message ends typing");
        assert_eq!(whispers.unread_count(), 1);
        assert_eq!(whispers.messages(PAL)[1].text, "hi");

        whispers.apply(Event::Read { peer: PAL, time: 300 });
        assert_eq!(whispers.unread_count(), 0);
        whispers.apply(Event::Cleared { peer: PAL, time: 250 });
        assert_eq!(whispers.messages(PAL).len(), 1);
    }

    #[test]
    fn the_session_listener_says_when_whispers_may_be_subscribed() {
        let created = ServerCall { service: SESSION_LISTENER, method: 1, body: Vec::new() };
        assert!(is_session_created(&created));
        assert!(!is_session_created(&call(ON_SESSION_CREATED, Writer::new())));
    }
}
