// SPDX-License-Identifier: GPL-3.0-or-later
//! Status: whether friends are online, away, busy or offline, what they
//! play, and the status the account shows them.
//!
//! The login server keeps it as fields of accounts and of game accounts,
//! each known by a key: a program (`BN` for Battle.net's own), a group (1
//! for an account's fields, 2 for a game account's) and a field number.
//! The client subscribes to the accounts of its friends; the server answers
//! with their fields, then tells of every change, through
//! [`LISTENER`]. A friend is online while the server lists game accounts
//! of theirs as online: the launcher (`App`), the mobile app (`BSAp`) or a
//! game. Their fields say whether each one is away; the client subscribes
//! to those too, as they come online.
//!
//! The service is the first version of Blizzard's presence service, which
//! answers a client signed in as the launcher. The second version, the one
//! the official client uses, wants a session. It has more: among it what a
//! game account does, in finished words ("Main Menu"), which the first has
//! only as a key to a text. So the second is followed too, for those words
//! alone: see [`subscribe_texts`]. What each field means was read from what
//! the server sends: see the constants in [`key`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::Error;
use crate::proto::{self, EntityId, Writer};
use crate::rpc::{Rpc, ServerCall};

/// `bnet.protocol.presence.PresenceService`.
pub const SERVICE: u32 = proto::service("bnet.protocol.presence.PresenceService");
/// `bnet.protocol.presence.v1.PresenceListener`: where the server sends
/// fields.
pub const LISTENER: u32 = proto::service("bnet.protocol.presence.v1.PresenceListener");

/// Methods of [`SERVICE`].
pub mod method {
    pub const UPDATE: u32 = 3;
    pub const QUERY: u32 = 4;
    pub const BATCH_SUBSCRIBE: u32 = 8;
    pub const BATCH_UNSUBSCRIBE: u32 = 9;
}

/// Methods of [`LISTENER`].
pub mod listener {
    /// The fields of what was just subscribed to, all of them.
    pub const ON_SUBSCRIBE: u32 = 1;
    /// Fields that changed.
    pub const ON_STATE_CHANGED: u32 = 2;
}

/// The keys of the fields used here, as read from what the server sends.
pub mod key {
    /// The program of Battle.net's own fields: `BN`.
    pub const BATTLE_NET: u32 = 0x424e;
    /// The group of an account's fields.
    pub const ACCOUNT: u32 = 1;
    /// The group of a game account's fields.
    pub const GAME_ACCOUNT: u32 = 2;

    /// An account's game accounts that are online, one field each (told
    /// apart by their unique id): the game account's entity id.
    pub const ONLINE_GAME_ACCOUNT: u32 = 3;
    /// When the account was last online, in microseconds.
    pub const LAST_ONLINE: u32 = 6;
    /// Whether the account is set away, and since when, in microseconds.
    pub const AWAY: u32 = 7;
    pub const AWAY_SINCE: u32 = 8;
    /// Whether the account is set busy.
    pub const BUSY: u32 = 11;
    /// Whether the account appears offline; only its own client sees it.
    pub const APPEAR_OFFLINE: u32 = 12;
    /// The account's avatar: its number in the public avatar manifest.
    /// Seen on the live server: every account that has field 13 holds an
    /// avatar's number there. `OPENBNET_PRESENCE_FIELDS` still lists the
    /// candidates, should it ever change.
    pub const AVATAR: Option<u32> = Some(13);

    /// Whether a game account is online.
    pub const GAME_ONLINE: u32 = 1;
    /// A game account's program, as text: `WoW`, `App`, `BSAp`.
    pub const GAME_PROGRAM: u32 = 3;
    /// What a game account is doing, as a key to a text of its program.
    pub const GAME_RICH_PRESENCE: u32 = 8;
    /// Whether a game account is away (idle), and since when.
    pub const GAME_AWAY: u32 = 10;
    pub const GAME_AWAY_SINCE: u32 = 11;
    /// What a game account is doing, in finished words, in the second
    /// version of the service only. Seen on the live server: a text of as
    /// many letters as the official client shows for that friend, and of
    /// six with one space for a launcher, "In App".
    pub const GAME_DOING: u32 = 22;
}

/// The kind of entity of the first number of an account's entity id, and
/// of a game account's.
const ACCOUNT_KIND: u64 = 0x01;
const GAME_ACCOUNT_KIND: u64 = 0x02;

/// The programs that are not games.
pub const LAUNCHER: u32 = fourcc(b"App");
pub const MOBILE_APP: u32 = fourcc(b"BSAp");
/// The launcher's file of texts for what it does, and the one text in it:
/// "In App". Seen on the live server: the official client's game accounts
/// name it, and say those words.
const LAUNCHER_STREAM: u32 = fourcc(b"rprs");
const IN_APP: u64 = 0;

/// The numbers of the avatars in the public manifest when this was written:
/// a field whose numbers all lie in here is likely the avatar.
pub const AVATAR_NUMBERS: std::ops::RangeInclusive<u64> = 1..=662;
/// The avatar that stands for none chosen.
pub const DEFAULT_AVATAR: u64 = 1;

/// How many entities one subscription asks for.
const BATCH: usize = 100;
/// Which of the client's objects the server's calls are for. The client
/// has one.
const OBJECT_ID: u64 = 1;

const fn fourcc(code: &[u8]) -> u32 {
    let mut value = 0u32;
    let mut index = 0;
    while index < code.len() {
        value = value << 8 | code[index] as u32;
        index += 1;
    }
    value
}

/// A program number as its code, such as `WoW`.
pub fn program_code(program: u32) -> String {
    let bytes = program.to_be_bytes();
    bytes.iter().filter(|byte| **byte != 0).map(|byte| *byte as char).collect()
}

/// A friend's status, as the official client shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Online,
    /// Since this moment, in seconds since the Unix epoch.
    Away(Option<u64>),
    Busy,
    /// Last seen at this moment.
    Offline(Option<u64>),
}

/// The status the account shows its friends, chosen in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnStatus {
    Online,
    Away,
    Busy,
    AppearOffline,
}

/// What a game account is doing: a text of its program, which the program's
/// own data says: see [`crate::resources`]. Not read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RichPresence {
    pub program: u32,
    pub stream: u32,
    pub id: u32,
}

/// A game a friend plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    /// The program, such as `WoW`: see [`program_code`], and
    /// `openbnet_account::title_for_title_id` for its name.
    pub program: u32,
    pub rich_presence: Option<RichPresence>,
    /// What they do in it, in the server's finished words, where the second
    /// version of the service told them: see [`subscribe_texts`].
    pub doing: Option<String>,
}

/// A friend's presence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendPresence {
    pub status: Status,
    /// The games they play; neither the launcher nor the mobile app.
    pub games: Vec<Game>,
    /// Online on the mobile app only: "Mobile" in the official client.
    pub mobile: bool,
}

impl FriendPresence {
    const OFFLINE: FriendPresence =
        FriendPresence { status: Status::Offline(None), games: Vec::new(), mobile: false };
}

/// An account's fields.
#[derive(Debug, Default, Clone)]
struct AccountFields {
    /// By the unique id of their field.
    online: BTreeMap<u64, EntityId>,
    last_online: Option<u64>,
    away: bool,
    away_since: Option<u64>,
    busy: bool,
    /// The fields not known here that hold a whole number, by field number:
    /// among them is the avatar.
    numbers: BTreeMap<u32, u64>,
    /// How each of those holds it: by field, the field of the value it is
    /// in, [`SIGNED`] or [`UNSIGNED`].
    kinds: BTreeMap<u32, u32>,
}

/// The fields of a value that hold a whole number: signed and unsigned.
pub const SIGNED: u32 = 3;
pub const UNSIGNED: u32 = 9;

/// A game account's fields.
#[derive(Debug, Default, Clone)]
struct GameAccountFields {
    online: Option<bool>,
    program: Option<u32>,
    away: bool,
    away_since: Option<u64>,
    rich_presence: Option<RichPresence>,
    /// The fields it has set, by program, group and number, without their
    /// values: for telling which of a game's versions it is.
    shape: BTreeMap<(u32, u32, u32), FieldShape>,
}

/// One field set or cleared.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change<'a> {
    program: u32,
    group: u32,
    field: u32,
    unique: u64,
    /// The value; `None` when the field was cleared.
    value: Option<&'a [u8]>,
}

/// What the server said in one call: the fields of these entities changed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State<'a> {
    entity: EntityId,
    changes: Vec<Change<'a>>,
}

fn read_change(operation: &[u8]) -> Option<Change<'_>> {
    let field = proto::bytes(operation, 1)?;
    let key = proto::bytes(field, 1)?;
    let cleared = proto::number(operation, 2) == Some(1);
    Some(Change {
        program: proto::number(key, 1)? as u32,
        group: proto::number(key, 2)? as u32,
        field: proto::number(key, 3)? as u32,
        unique: proto::number(key, 4).unwrap_or(0),
        value: if cleared { None } else { proto::bytes(field, 2) },
    })
}

/// The states of a listener's call: `None` if it is not one.
fn read_states(call: &ServerCall) -> Option<Vec<State<'_>>> {
    // The two highest bits of a method say which way it goes.
    let method = call.method & 0x3fff_ffff;
    if call.service != LISTENER
        || !matches!(method, listener::ON_SUBSCRIBE | listener::ON_STATE_CHANGED)
    {
        return None;
    }
    let states = proto::all_bytes(&call.body, 2).into_iter().filter_map(|state| {
        let entity = EntityId::read(proto::bytes(state, 1)?)?;
        let operations = proto::all_bytes(state, 2);
        Some(State { entity, changes: operations.into_iter().filter_map(read_change).collect() })
    });
    Some(states.collect())
}

/// A value's: fields 2, 3, 5, 8, 9 and 10 of a variant.
fn boolean(value: Option<&[u8]>) -> bool {
    value.and_then(|value| proto::number(value, 2)) == Some(1)
}

fn seconds(value: Option<&[u8]>) -> Option<u64> {
    let micros = value.and_then(|value| proto::number(value, 3))?;
    (micros > 0).then_some(micros / 1_000_000)
}

fn fourcc_text(value: Option<&[u8]>) -> Option<u32> {
    let code = value.and_then(|value| proto::string(value, 8))?;
    (!code.is_empty() && code.len() <= 4).then(|| fourcc(code.as_bytes()))
}

/// A value's whole number, fields 3 (signed) and 9 (unsigned) of a
/// variant, and which of [`SIGNED`] and [`UNSIGNED`] it is.
fn number_and_kind(value: Option<&[u8]>) -> Option<(u64, u32)> {
    let value = value?;
    [SIGNED, UNSIGNED]
        .into_iter()
        .find_map(|kind| Some((proto::number(value, kind)?, kind)))
}

fn entity(value: Option<&[u8]>) -> Option<EntityId> {
    EntityId::read(value.and_then(|value| proto::bytes(value, 10))?)
}

fn rich_presence(value: Option<&[u8]>) -> Option<RichPresence> {
    let key = value.and_then(|value| proto::bytes(value, 7))?;
    Some(RichPresence {
        program: proto::number(key, 1)? as u32,
        stream: proto::number(key, 2)? as u32,
        id: proto::number(key, 3).unwrap_or(0) as u32,
    })
}

impl AccountFields {
    fn apply(&mut self, change: &Change) {
        let value = change.value;
        match change.field {
            key::ONLINE_GAME_ACCOUNT => match entity(value) {
                Some(game) => {
                    self.online.insert(change.unique, game);
                }
                None => {
                    self.online.remove(&change.unique);
                }
            },
            key::LAST_ONLINE => self.last_online = seconds(value),
            key::AWAY => self.away = boolean(value),
            key::AWAY_SINCE => self.away_since = seconds(value),
            key::BUSY => self.busy = boolean(value),
            key::APPEAR_OFFLINE => {}
            field => match number_and_kind(value) {
                Some((number, kind)) => {
                    self.numbers.insert(field, number);
                    self.kinds.insert(field, kind);
                }
                None => {
                    self.numbers.remove(&field);
                    self.kinds.remove(&field);
                }
            },
        }
    }
}

impl GameAccountFields {
    fn apply(&mut self, change: &Change) {
        let value = change.value;
        match change.field {
            key::GAME_ONLINE => self.online = value.map(|_| boolean(value)),
            key::GAME_PROGRAM => self.program = fourcc_text(value),
            key::GAME_RICH_PRESENCE => self.rich_presence = rich_presence(value),
            key::GAME_AWAY => self.away = boolean(value),
            key::GAME_AWAY_SINCE => self.away_since = seconds(value),
            _ => {}
        }
    }
}

/// What a call from the server changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Changed {
    /// The accounts whose presence may have changed: read them again with
    /// [`Presences::get`].
    pub accounts: Vec<u64>,
    /// Game accounts that came online and are not subscribed to yet: pass
    /// them to [`subscribe_game_accounts`].
    pub new_game_accounts: Vec<EntityId>,
}

/// The presence of the accounts subscribed to, as the server last told it.
#[derive(Debug, Default, Clone)]
pub struct Presences {
    accounts: HashMap<u64, AccountFields>,
    game_accounts: HashMap<EntityId, GameAccountFields>,
    subscribed_game_accounts: HashSet<EntityId>,
    game_fields: BTreeMap<(u32, u32, u32), GameField>,
    /// What game accounts do, in words, by their program and number: from
    /// the second version of the service.
    doing: HashMap<(u32, u64), String>,
}

/// How a field of game accounts is used, without what it holds: for finding
/// the one with the text of the rich presence.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GameField {
    /// How often it was set.
    pub set: usize,
    /// The fields of a variant its values used: 5 is a text, 7 a message.
    pub kinds: BTreeSet<u32>,
    /// How many of its texts have a space, as a sentence does.
    pub spaced: usize,
    /// The fields of the messages it held: a rich presence has 1, 2 and 3.
    pub inner: BTreeSet<u32>,
}

/// What a field holds, without its value: for finding the field with a
/// text, and of which kind each is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldShape {
    pub program: u32,
    pub group: u32,
    pub field: u32,
    /// The fields of the variant that are set.
    pub kinds: Vec<u32>,
    /// Of a text: how many characters it has, and how many are spaces.
    pub text: Option<(usize, usize)>,
    /// Of a message: its fields, and the size of each that is a text.
    pub inner: Vec<(u32, Option<(usize, usize)>)>,
}

/// What the second presence service has of an account or of one of its
/// game accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateShape {
    /// The game account's program; `None` for the account itself.
    pub program: Option<u32>,
    pub fields: Vec<FieldShape>,
}

fn text_size(text: &str) -> (usize, usize) {
    (text.chars().count(), text.matches(' ').count())
}

/// The fields of a message, with the size of those that read as a text.
fn inner_shape(message: &[u8]) -> Vec<(u32, Option<(usize, usize)>)> {
    let fields = proto::fields(message).unwrap_or_default();
    let text = |field: u32| proto::string(message, field).filter(|text| !text.is_empty());
    fields.iter().map(|(field, _)| (*field, text(*field).map(text_size))).collect()
}

/// The shape of a field's value of the first version of the service: a
/// variant with its text in field 5 and a message in field 7.
fn value_shape((program, group, field): (u32, u32, u32), value: &[u8]) -> FieldShape {
    let kinds = proto::fields(value).unwrap_or_default();
    FieldShape {
        program,
        group,
        field,
        kinds: kinds.iter().map(|(kind, _)| *kind).collect(),
        text: proto::string(value, 5).filter(|text| !text.is_empty()).map(text_size),
        inner: proto::bytes(value, 7).map(inner_shape).unwrap_or_default(),
    }
}

/// The shape of a field of the second version of the service: its key is
/// field 1 and its value field 2, a variant with its text in field 4 and a
/// blob, which may be a message, in field 5.
fn shape(field: &[u8]) -> Option<FieldShape> {
    let key = proto::bytes(field, 1)?;
    let value = proto::bytes(field, 2).unwrap_or_default();
    let kinds = proto::fields(value).unwrap_or_default();
    Some(FieldShape {
        program: proto::number(key, 1).unwrap_or(0) as u32,
        group: proto::number(key, 2).unwrap_or(0) as u32,
        field: proto::number(key, 3).unwrap_or(0) as u32,
        kinds: kinds.iter().map(|(kind, _)| *kind).collect(),
        text: proto::string(value, 4).map(text_size),
        inner: proto::bytes(value, 5).map(inner_shape).unwrap_or_default(),
    })
}

fn write_key((program, group, field): (u32, u32, u32)) -> Writer {
    Writer::new().number(1, program.into()).number(2, group.into()).number(3, field.into())
}

/// `bnet.protocol.presence.v2.client.PresenceService`: the second version,
/// which the official client uses.
pub const SERVICE_V2: u32 = proto::service("bnet.protocol.presence.v2.client.PresenceService");
/// `bnet.protocol.presence.v2.client.PresenceListener`: where it sends
/// fields, those of now first and then every change.
pub const LISTENER_V2: u32 = proto::service("bnet.protocol.presence.v2.client.PresenceListener");
/// Methods of [`SERVICE_V2`].
const BATCH_SUBSCRIBE_V2: u32 = 3;
const BATCH_UNSUBSCRIBE_V2: u32 = 4;
const QUERY_V2: u32 = 5;
/// The call of [`LISTENER_V2`] with fields.
const ON_STATE_UPDATED_V2: u32 = 1;
/// How many accounts one of its requests may name: its description says so.
const BATCH_V2: usize = 250;
/// Longer is no status: the official client shows one short line.
const DOING_LIMIT: usize = 160;

/// What the second version said of one game account.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Doing {
    account: u64,
    program: u32,
    game_account: u64,
    /// `None`: it no longer says.
    text: Option<String>,
}

/// A status as it is shown: on one line, without what cannot be shown, and
/// not without end. `None` for one that says nothing.
fn shown_text(text: &str) -> Option<String> {
    let plain: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(DOING_LIMIT)
        .collect();
    let plain = plain.trim();
    (!plain.is_empty()).then(|| plain.to_owned())
}

/// What a call of the second version's listener says game accounts do:
/// `None` if it is not one.
fn read_doing(call: &ServerCall) -> Option<Vec<Doing>> {
    if call.service != LISTENER_V2 || call.method & 0x3fff_ffff != ON_STATE_UPDATED_V2 {
        return None;
    }
    let mut found = Vec::new();
    for state in proto::all_bytes(&call.body, 2) {
        // A state without a game account is the account's own.
        let Some(game) = proto::bytes(state, 2) else { continue };
        let (Some(account), Some(game_account), Some(program)) =
            (proto::number(state, 1), proto::number(game, 1), proto::number(game, 2))
        else {
            continue;
        };
        for field in proto::all_bytes(state, 3) {
            let key = proto::bytes(field, 1).unwrap_or_default();
            let number = |field| proto::number(key, field).unwrap_or(0);
            let wanted = (u64::from(key::BATTLE_NET), u64::from(key::GAME_ACCOUNT));
            if (number(1), number(2)) != wanted || number(3) != u64::from(key::GAME_DOING) {
                continue;
            }
            let deleted = proto::number(field, 3) == Some(1);
            let value = proto::bytes(field, 2).unwrap_or_default();
            // The second version's variant has its text in field 4.
            let text = proto::string(value, 4).filter(|_| !deleted).and_then(shown_text);
            found.push(Doing { account, program: program as u32, game_account, text });
        }
    }
    Some(found)
}

/// Follows what the game accounts of these accounts do, in words, through
/// the second version of the service. Their fields come next, as calls
/// from the server, for [`Presences::apply`]. The server refuses it to a
/// client without a session.
pub fn subscribe_texts(rpc: &mut impl Rpc, accounts: &[u64]) -> Result<(), Error> {
    for batch in accounts.chunks(BATCH_V2) {
        let request = Writer::new().packed(1, batch.iter().copied()).finish();
        rpc.call(SERVICE_V2, BATCH_SUBSCRIBE_V2, &request)?;
    }
    Ok(())
}

/// Stops following them: a friend removed.
pub fn unsubscribe_texts(rpc: &mut impl Rpc, accounts: &[u64]) -> Result<(), Error> {
    for batch in accounts.chunks(BATCH_V2) {
        let request = Writer::new().packed(1, batch.iter().copied()).finish();
        rpc.call(SERVICE_V2, BATCH_UNSUBSCRIBE_V2, &request)?;
    }
    Ok(())
}
/// With the fields of all the account's game accounts.
const ALL_GAME_ACCOUNTS: u64 = 2;

/// Asks the second presence service for an account and its game accounts:
/// everything where `keys` is empty, else those fields. Tells the shape of
/// what it has. Reads only.
pub fn query_v2_shapes(
    rpc: &mut impl Rpc,
    account: u64,
    keys: &[(u32, u32, u32)],
) -> Result<Vec<StateShape>, Error> {
    let request = keys
        .iter()
        .fold(Writer::new().number(1, account).number(2, ALL_GAME_ACCOUNTS), |request, key| {
            request.message(3, write_key(*key))
        });
    let answer = rpc.call(SERVICE_V2, QUERY_V2, &request.finish())?;
    let states = proto::all_bytes(&answer, 1).into_iter().map(|state| {
        let game = proto::bytes(state, 2);
        let fields = proto::all_bytes(state, 3).into_iter();
        StateShape {
            program: game.and_then(|game| proto::number(game, 2)).map(|program| program as u32),
            fields: fields.filter_map(shape).collect(),
        }
    });
    Ok(states.collect())
}

impl Presences {
    pub fn new() -> Presences {
        Presences::default()
    }

    /// Takes in a call from the server: `None` if it is not about presence.
    pub fn apply(&mut self, call: &ServerCall) -> Option<Changed> {
        if let Some(states) = read_doing(call) {
            return Some(self.apply_doing(states));
        }
        let mut changed = Changed::default();
        for state in read_states(call)? {
            let kind = state.entity.high >> 56;
            let ours = |change: &&Change| change.program == key::BATTLE_NET;
            if kind == ACCOUNT_KIND {
                let account = self.accounts.entry(state.entity.low).or_default();
                let changes = state.changes.iter().filter(ours);
                changes.filter(|c| c.group == key::ACCOUNT).for_each(|c| account.apply(c));
                for game in account.online.values() {
                    if !self.subscribed_game_accounts.contains(game)
                        && !changed.new_game_accounts.contains(game)
                    {
                        changed.new_game_accounts.push(*game);
                    }
                }
                push_new(&mut changed.accounts, state.entity.low);
            } else if kind == GAME_ACCOUNT_KIND {
                for change in &state.changes {
                    let Some(value) = change.value else { continue };
                    let key = (change.program, change.group, change.field);
                    let field = self.game_fields.entry(key).or_default();
                    field.set += 1;
                    let kinds = proto::fields(value).unwrap_or_default();
                    field.kinds.extend(kinds.iter().map(|(kind, _)| *kind));
                    field.spaced +=
                        usize::from(proto::string(value, 5).is_some_and(|text| text.contains(' ')));
                    let inner = proto::bytes(value, 7).and_then(proto::fields).unwrap_or_default();
                    field.inner.extend(inner.iter().map(|(field, _)| *field));
                }
                let game = self.game_accounts.entry(state.entity).or_default();
                for change in &state.changes {
                    let key = (change.program, change.group, change.field);
                    match change.value {
                        Some(value) => {
                            game.shape.insert(key, value_shape(key, value));
                        }
                        None => {
                            game.shape.remove(&key);
                        }
                    }
                }
                let changes = state.changes.iter().filter(ours);
                changes.filter(|c| c.group == key::GAME_ACCOUNT).for_each(|c| game.apply(c));
                for (number, account) in &self.accounts {
                    if account.online.values().any(|online| *online == state.entity) {
                        push_new(&mut changed.accounts, *number);
                    }
                }
            }
        }
        Some(changed)
    }

    /// Takes in what the second version of the service told of game
    /// accounts: what each does, in words, or that it no longer says.
    fn apply_doing(&mut self, states: Vec<Doing>) -> Changed {
        let mut changed = Changed::default();
        for state in states {
            let key = (state.program, state.game_account);
            let was = match &state.text {
                Some(text) => self.doing.insert(key, text.clone()),
                None => self.doing.remove(&key),
            };
            if was != state.text {
                push_new(&mut changed.accounts, state.account);
            }
        }
        changed
    }

    /// How many of the game accounts that say what they do in words are
    /// ones of a friend in a game: those show.
    pub fn doing_shown(&self) -> usize {
        let playing = self.playing();
        let shown = |(program, number): &(u32, u64)| {
            playing.iter().any(|(_, game, of)| of == program && game.low == *number)
        };
        self.doing.keys().filter(|key| shown(key)).count()
    }

    /// How many game accounts say what they do in words, and how long each
    /// text is, with its spaces: for seeing that they come. Not what they
    /// say, nor whose they are.
    pub fn doing_shapes(&self) -> Vec<(u32, usize, usize)> {
        let mut shapes: Vec<(u32, usize, usize)> = self
            .doing
            .iter()
            .map(|((program, _), text)| {
                let (length, spaces) = text_size(text);
                (*program, length, spaces)
            })
            .collect();
        shapes.sort_unstable();
        shapes
    }

    /// How the fields of game accounts are used, by program, group and
    /// number.
    pub fn game_fields(&self) -> &BTreeMap<(u32, u32, u32), GameField> {
        &self.game_fields
    }

    /// The files that hold the texts of the rich presences of games: each
    /// program and stream once. Those of the launcher and of the mobile app
    /// are not shown, so they are left out.
    pub fn rich_presence_streams(&self) -> BTreeSet<(u32, u32)> {
        let texts = self.rich_presences().into_keys();
        texts.map(|text| (text.program, text.stream)).collect()
    }

    /// The rich presences of games in use, and by how many game accounts
    /// each.
    pub fn rich_presences(&self) -> BTreeMap<RichPresence, usize> {
        let mut used = BTreeMap::new();
        let texts = self.game_accounts.values().filter_map(|fields| fields.rich_presence);
        for text in texts.filter(|text| ![LAUNCHER, MOBILE_APP].contains(&text.program)) {
            *used.entry(text).or_default() += 1;
        }
        used
    }

    /// The game accounts that are in a game now: the account, the game
    /// account and its program. For asking the server about them.
    pub fn playing(&self) -> Vec<(u64, EntityId, u32)> {
        let mut playing = Vec::new();
        for (account, fields) in &self.accounts {
            for game in fields.online.values() {
                let known = self.game_accounts.get(game);
                if known.and_then(|known| known.online) == Some(false) {
                    continue;
                }
                let program =
                    known.and_then(|known| known.program).unwrap_or(game.high as u32);
                if ![LAUNCHER, MOBILE_APP].contains(&program) {
                    playing.push((*account, *game, program));
                }
            }
        }
        playing.sort_unstable_by_key(|(account, game, _)| (*account, game.high, game.low));
        playing
    }

    /// The shapes of the game accounts of friends in a game, in the order of
    /// [`Presences::playing`]: their program, and the fields each has set,
    /// without what they hold. For telling the versions of a game apart,
    /// such as those of World of Warcraft, which all are `WoW`.
    pub fn playing_shapes(&self) -> Vec<StateShape> {
        let shape = |(_, game, program): (u64, EntityId, u32)| StateShape {
            program: Some(program),
            fields: self
                .game_accounts
                .get(&game)
                .map(|known| known.shape.values().cloned().collect())
                .unwrap_or_default(),
        };
        self.playing().into_iter().map(shape).collect()
    }

    /// The launcher that `account` is signed in to on a computer, if any:
    /// where a call reaches them.
    pub fn launcher_of(&self, account: u64) -> Option<EntityId> {
        let online = self.accounts.get(&account)?.online.values();
        online.copied().find(|game| {
            let known = self.game_accounts.get(game);
            let program = known.and_then(|known| known.program).unwrap_or(game.high as u32);
            program == LAUNCHER && known.and_then(|known| known.online) != Some(false)
        })
    }

    /// Notes that these game accounts were subscribed to.
    pub fn mark_subscribed(&mut self, games: &[EntityId]) {
        self.subscribed_game_accounts.extend(games);
    }

    /// Forgets everything: for when the connection is made anew, before
    /// subscribing again.
    pub fn clear(&mut self) {
        *self = Presences::default();
    }

    /// The presence of `account`, `None` before the server told any.
    pub fn get(&self, account: u64) -> Option<FriendPresence> {
        let fields = self.accounts.get(&account)?;
        let online: Vec<(EntityId, Option<&GameAccountFields>)> = fields
            .online
            .values()
            .map(|game| (*game, self.game_accounts.get(game)))
            .filter(|(_, fields)| fields.and_then(|fields| fields.online) != Some(false))
            .collect();
        if online.is_empty() {
            return Some(FriendPresence {
                status: Status::Offline(fields.last_online),
                ..FriendPresence::OFFLINE
            });
        }
        let program = |(game, fields): &(EntityId, Option<&GameAccountFields>)| {
            // The game account's entity id carries its program too.
            fields.and_then(|fields| fields.program).unwrap_or(game.high as u32)
        };
        let games = online
            .iter()
            .filter(|entry| ![LAUNCHER, MOBILE_APP].contains(&program(entry)))
            .map(|entry| Game {
                program: program(entry),
                rich_presence: entry.1.and_then(|fields| fields.rich_presence),
                doing: self.doing.get(&(program(entry), entry.0.low)).cloned(),
            })
            .collect();
        let mobile = online.iter().all(|entry| program(entry) == MOBILE_APP);
        let known: Vec<&GameAccountFields> = online.iter().filter_map(|entry| entry.1).collect();
        let idle = !known.is_empty()
            && known.len() == online.len()
            && known.iter().all(|fields| fields.away);
        let status = if fields.busy {
            Status::Busy
        } else if fields.away {
            Status::Away(fields.away_since)
        } else if idle {
            Status::Away(known.iter().filter_map(|fields| fields.away_since).max())
        } else {
            Status::Online
        };
        Some(FriendPresence { status, games, mobile })
    }
}

/// How an account field not known here is used: for finding the avatar's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldCount {
    pub field: u32,
    /// How many accounts have it with a whole number.
    pub accounts: usize,
    /// How many of those numbers lie in [`AVATAR_NUMBERS`].
    pub avatar_like: usize,
}

impl Presences {
    /// The account fields not known here that hold whole numbers, by field.
    pub fn field_counts(&self) -> Vec<FieldCount> {
        let mut counts: BTreeMap<u32, FieldCount> = BTreeMap::new();
        for fields in self.accounts.values() {
            for (field, number) in &fields.numbers {
                let count = counts.entry(*field).or_insert(FieldCount {
                    field: *field,
                    accounts: 0,
                    avatar_like: 0,
                });
                count.accounts += 1;
                count.avatar_like += usize::from(AVATAR_NUMBERS.contains(number));
            }
        }
        counts.into_values().collect()
    }

    /// The field that holds the avatar: [`key::AVATAR`] once it is known.
    /// Until then a guess, made only when exactly one field has numbers
    /// that all look like avatars, for two accounts or more.
    pub fn avatar_field(&self) -> Option<u32> {
        key::AVATAR.or_else(|| self.guessed_avatar_field())
    }

    fn guessed_avatar_field(&self) -> Option<u32> {
        let mut likely = self
            .field_counts()
            .into_iter()
            .filter(|count| count.accounts >= 2 && count.avatar_like == count.accounts);
        match (likely.next(), likely.next()) {
            (Some(count), None) => Some(count.field),
            _ => None,
        }
    }

    /// The avatar of each account that has chosen one, by account.
    pub fn avatars(&self) -> BTreeMap<u64, u32> {
        self.avatar_field().map(|field| self.avatars_in(field)).unwrap_or_default()
    }

    fn avatars_in(&self, field: u32) -> BTreeMap<u64, u32> {
        self.accounts
            .iter()
            .filter_map(|(account, fields)| Some((*account, avatar_number(fields, field)?)))
            .collect()
    }

    /// How the server holds avatars' numbers: [`SIGNED`] or [`UNSIGNED`],
    /// as most accounts it told of have theirs. `None` until one has.
    pub fn avatar_kind(&self) -> Option<u32> {
        let field = self.avatar_field()?;
        let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
        for fields in self.accounts.values() {
            if let Some(kind) = fields.kinds.get(&field) {
                *counts.entry(*kind).or_default() += 1;
            }
        }
        counts.into_iter().max_by_key(|(_, count)| *count).map(|(kind, _)| kind)
    }

    /// The avatar of `account`: `None` if it has none, or the default one.
    pub fn avatar(&self, account: u64) -> Option<u32> {
        avatar_number(self.accounts.get(&account)?, self.avatar_field()?)
    }
}

fn avatar_number(fields: &AccountFields, field: u32) -> Option<u32> {
    let number = *fields.numbers.get(&field)?;
    if number == DEFAULT_AVATAR {
        return None;
    }
    u32::try_from(number).ok().filter(|number| *number > 0)
}

fn push_new(list: &mut Vec<u64>, value: u64) {
    if !list.contains(&value) {
        list.push(value);
    }
}

/// Subscribes to these entities. Returns those the server refused.
fn batch_subscribe(rpc: &mut impl Rpc, entities: &[EntityId]) -> Result<Vec<EntityId>, Error> {
    let mut refused = Vec::new();
    for batch in entities.chunks(BATCH) {
        let request = batch
            .iter()
            .fold(Writer::new(), |request, entity| request.message(2, entity.write()))
            .number(5, OBJECT_ID)
            .finish();
        let answer = rpc.call(SERVICE, method::BATCH_SUBSCRIBE, &request)?;
        let failed = proto::all_bytes(&answer, 1).into_iter();
        refused.extend(failed.filter_map(|result| EntityId::read(proto::bytes(result, 1)?)));
    }
    Ok(refused)
}

/// Follows the presence of these accounts. Their fields come next, as
/// calls from the server, for [`Presences::apply`]. Returns the accounts the
/// server refused.
pub fn subscribe(rpc: &mut impl Rpc, accounts: &[u64]) -> Result<Vec<u64>, Error> {
    let entities: Vec<EntityId> = accounts.iter().copied().map(EntityId::account).collect();
    let refused = batch_subscribe(rpc, &entities)?;
    Ok(refused.into_iter().map(|entity| entity.low).collect())
}

/// Follows these game accounts too: whether they are away, what they play.
/// Marks them subscribed in `presences`; returns those the server refused.
pub fn subscribe_game_accounts(
    rpc: &mut impl Rpc,
    presences: &mut Presences,
    games: &[EntityId],
) -> Result<Vec<EntityId>, Error> {
    let refused = batch_subscribe(rpc, games)?;
    presences.mark_subscribed(games);
    Ok(refused)
}

/// Stops following these accounts: a friend removed.
pub fn unsubscribe(rpc: &mut impl Rpc, accounts: &[u64]) -> Result<(), Error> {
    for batch in accounts.chunks(BATCH) {
        let request = batch
            .iter()
            .fold(Writer::new(), |request, account| {
                request.message(2, EntityId::account(*account).write())
            })
            .number(3, OBJECT_ID)
            .finish();
        rpc.call(SERVICE, method::BATCH_UNSUBSCRIBE, &request)?;
    }
    Ok(())
}

/// A field of the account's, set to `value`.
fn set(field: u32, value: Writer) -> Writer {
    let key = Writer::new()
        .number(1, key::BATTLE_NET.into())
        .number(2, key::ACCOUNT.into())
        .number(3, field.into());
    let field = Writer::new().message(1, key).message(2, value);
    Writer::new().message(1, field).number(2, 0)
}

fn boolean_value(value: bool) -> Writer {
    Writer::new().number(2, value.into())
}

/// Says of the client's own game account, `game`, that it is in the
/// launcher: "In App", as the official client's says of itself. A game says
/// what its player does by itself, through its own game account.
pub fn publish_in_app(rpc: &mut impl Rpc, game: EntityId) -> Result<(), Error> {
    let text = Writer::new().fixed32(1, LAUNCHER).fixed32(2, LAUNCHER_STREAM).number(3, IN_APP);
    let key = write_key((key::BATTLE_NET, key::GAME_ACCOUNT, key::GAME_RICH_PRESENCE));
    let field = Writer::new().message(1, key).message(2, Writer::new().message(7, text));
    let request = Writer::new()
        .message(1, game.write())
        .message(2, Writer::new().message(1, field).number(2, 0));
    rpc.call(SERVICE, method::UPDATE, &request.finish())?;
    Ok(())
}

/// Sets the status the account shows its friends; `now` is in seconds since
/// the Unix epoch, for when it went away. Untested against the real server.
pub fn publish(rpc: &mut impl Rpc, own: u64, status: OwnStatus, now: u64) -> Result<(), Error> {
    let away = status == OwnStatus::Away;
    let mut request = Writer::new()
        .message(1, EntityId::account(own).write())
        .message(2, set(key::AWAY, boolean_value(away)))
        .message(2, set(key::BUSY, boolean_value(status == OwnStatus::Busy)))
        .message(2, set(key::APPEAR_OFFLINE, boolean_value(status == OwnStatus::AppearOffline)));
    if away {
        let since = Writer::new().number(3, now.saturating_mul(1_000_000));
        request = request.message(2, set(key::AWAY_SINCE, since));
    }
    rpc.call(SERVICE, method::UPDATE, &request.finish())?;
    Ok(())
}

/// Shows friends avatar `avatar` as the account's, written in its field as
/// the server holds avatars: `kind`, from [`Presences::avatar_kind`]. The
/// default avatar is [`DEFAULT_AVATAR`].
pub fn publish_avatar(rpc: &mut impl Rpc, own: u64, avatar: u32, kind: u32) -> Result<(), Error> {
    let Some(field) = key::AVATAR else {
        return Err(Error::LoginServer("the avatar's field is not known".to_owned()));
    };
    if ![SIGNED, UNSIGNED].contains(&kind) {
        return Err(Error::LoginServer("the avatar's number is of no known kind".to_owned()));
    }
    let value = Writer::new().number(kind, avatar.into());
    let request = Writer::new()
        .message(1, EntityId::account(own).write())
        .message(2, set(field, value));
    rpc.call(SERVICE, method::UPDATE, &request.finish())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    const FRIEND: u64 = 4242;

    fn game_account(program: &[u8], number: u64) -> EntityId {
        EntityId { high: GAME_ACCOUNT_KIND << 56 | u64::from(fourcc(program)), low: number }
    }

    /// A field operation: `value` set, or the field cleared if `None`.
    fn operation(group: u32, field: u32, unique: u64, value: Option<Writer>) -> Writer {
        let key = Writer::new()
            .number(1, key::BATTLE_NET.into())
            .number(2, group.into())
            .number(3, field.into())
            .number(4, unique);
        let mut written = Writer::new().message(1, key);
        if let Some(value) = &value {
            written = written.message(2, value.clone());
        }
        Writer::new().message(1, written).number(2, if value.is_some() { 0 } else { 1 })
    }

    fn state(entity: EntityId, operations: Vec<Writer>) -> Writer {
        let state = Writer::new().message(1, entity.write());
        operations.into_iter().fold(state, |state, operation| state.message(2, operation))
    }

    fn call(method: u32, states: Vec<Writer>) -> ServerCall {
        let body = states.into_iter().fold(Writer::new(), |body, state| body.message(2, state));
        ServerCall { service: LISTENER, method, body: body.finish() }
    }

    fn time(seconds: u64) -> Writer {
        Writer::new().number(3, seconds * 1_000_000)
    }

    fn online(unique: u64, game: EntityId) -> Writer {
        let value = Writer::new().message(10, game.write());
        operation(1, key::ONLINE_GAME_ACCOUNT, unique, Some(value))
    }

    /// A field of the game's own, `WoW`.
    fn game_operation(group: u32, field: u32, value: Writer) -> Writer {
        let key = Writer::new()
            .number(1, fourcc(b"WoW").into())
            .number(2, group.into())
            .number(3, field.into())
            .number(4, 0);
        let written = Writer::new().message(1, key).message(2, value);
        Writer::new().message(1, written).number(2, 0)
    }

    fn friend(operations: Vec<Writer>) -> ServerCall {
        call(listener::ON_SUBSCRIBE, vec![state(EntityId::account(FRIEND), operations)])
    }

    #[test]
    fn a_friend_without_game_accounts_online_is_offline_since_last_seen() {
        let mut presences = Presences::new();
        let changed = presences.apply(&friend(vec![
            operation(1, key::LAST_ONLINE, 0, Some(time(1_700_000_000))),
            operation(1, key::AWAY, 0, Some(boolean_value(true))),
        ]));
        assert_eq!(changed.unwrap().accounts, vec![FRIEND]);
        let presence = presences.get(FRIEND).unwrap();
        assert_eq!(presence.status, Status::Offline(Some(1_700_000_000)));
        assert!(presence.games.is_empty() && !presence.mobile);
        assert_eq!(presences.get(FRIEND + 1), None);
    }

    #[test]
    fn a_friend_in_a_game_is_online_and_plays_it() {
        let mut presences = Presences::new();
        let wow = game_account(b"WoW", 7);
        let launcher = game_account(b"App", 8);
        let changed = presences.apply(&friend(vec![online(1, wow), online(2, launcher)])).unwrap();
        assert_eq!(changed.new_game_accounts, vec![wow, launcher]);
        let presence = presences.get(FRIEND).unwrap();
        assert_eq!(presence.status, Status::Online);
        assert_eq!(presence.games.iter().map(|g| program_code(g.program)).collect::<Vec<_>>(), [
            "WoW"
        ]);

        presences.mark_subscribed(&[wow, launcher]);
        let rich = Writer::new().fixed32(1, fourcc(b"WoW")).fixed32(2, 5).number(3, 12);
        let changed = presences
            .apply(&call(listener::ON_SUBSCRIBE, vec![state(wow, vec![
                operation(2, key::GAME_PROGRAM, 0, Some(Writer::new().bytes(8, b"WoW"))),
                operation(2, key::GAME_RICH_PRESENCE, 0, Some(Writer::new().message(7, rich))),
                operation(2, key::GAME_AWAY, 0, Some(boolean_value(false))),
            ])]))
            .unwrap();
        assert_eq!(changed, Changed { accounts: vec![FRIEND], new_game_accounts: vec![] });
        let game = presences.get(FRIEND).unwrap().games[0].clone();
        let expected = RichPresence { program: fourcc(b"WoW"), stream: 5, id: 12 };
        assert_eq!(game.rich_presence, Some(expected));
    }

    #[test]
    fn the_rich_presences_of_games_are_counted_and_those_of_the_launcher_left_out() {
        let mut presences = Presences::new();
        let (wow, launcher) = (game_account(b"WoW", 7), game_account(b"App", 8));
        presences.apply(&friend(vec![online(1, wow), online(2, launcher)]));
        let rich = |program: &[u8], stream, id| {
            let key = Writer::new().fixed32(1, fourcc(program)).fixed32(2, stream).number(3, id);
            operation(2, key::GAME_RICH_PRESENCE, 0, Some(Writer::new().message(7, key)))
        };
        presences.apply(&call(listener::ON_SUBSCRIBE, vec![
            state(wow, vec![rich(b"WoW", 5, 12)]),
            state(launcher, vec![rich(b"App", 9, 0)]),
        ]));
        let expected = RichPresence { program: fourcc(b"WoW"), stream: 5, id: 12 };
        assert_eq!(presences.rich_presences(), BTreeMap::from([(expected, 1)]));
        assert_eq!(presences.rich_presence_streams(), BTreeSet::from([(fourcc(b"WoW"), 5)]));
        assert_eq!(presences.playing(), vec![(FRIEND, wow, fourcc(b"WoW"))]);
        // What the messages held shows in how the field is used.
        let used = &presences.game_fields()[&(key::BATTLE_NET, 2, key::GAME_RICH_PRESENCE)];
        assert_eq!(used.inner, BTreeSet::from([1, 2, 3]));
    }

    #[test]
    fn the_second_service_is_asked_for_an_account_with_all_its_game_accounts() {
        assert_eq!(SERVICE_V2, proto::service("bnet.protocol.presence.v2.client.PresenceService"));
        let field = |title: u32, number: u32, value: Writer| {
            Writer::new().message(1, write_key((title, 2, number))).message(2, value)
        };
        let game = Writer::new().number(1, 7).number(2, fourcc(b"WoW").into());
        let of_game = Writer::new()
            .number(1, FRIEND)
            .message(2, game)
            .message(3, field(key::BATTLE_NET, 28, Writer::new().number(6, 4)))
            .message(3, field(key::BATTLE_NET, 30, Writer::new().bytes(4, b"A place - Realm")));
        let of_account = Writer::new().number(1, FRIEND);
        let answer = Writer::new().message(1, of_account).message(1, of_game);
        let mut server = FakeServer::answering([answer.finish()]);
        let states = query_v2_shapes(&mut server, FRIEND, &[]).unwrap();
        assert_eq!((states[0].program, states[0].fields.len()), (None, 0));
        assert_eq!(states[1].program, Some(fourcc(b"WoW")));
        assert_eq!((states[1].fields[0].field, states[1].fields[0].kinds.as_slice()), (28, [6].as_slice()));
        assert_eq!(states[1].fields[1].text, Some((15, 3)));
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SERVICE_V2, 5));
        assert_eq!(*body, Writer::new().number(1, FRIEND).number(2, 2).finish());
    }

    /// A call of the second version's listener: what a game account does.
    fn doing(account: u64, game: EntityId, field: u32, value: Option<&str>) -> ServerCall {
        let key = write_key((key::BATTLE_NET, key::GAME_ACCOUNT, field));
        let mut written = Writer::new().message(1, key);
        written = match value {
            Some(text) => written.message(2, Writer::new().bytes(4, text.as_bytes())),
            None => written.number(3, 1),
        };
        let handle = Writer::new().number(1, game.low).number(2, game.high & 0xffff_ffff);
        let state = Writer::new().number(1, account).message(2, handle).message(3, written);
        let body = Writer::new().number(1, 9).message(2, state);
        ServerCall { service: LISTENER_V2, method: ON_STATE_UPDATED_V2, body: body.finish() }
    }

    #[test]
    fn what_a_friend_does_in_a_game_comes_in_words_from_the_second_service() {
        let mut presences = Presences::new();
        let (wow, launcher) = (game_account(b"WoW", 7), game_account(b"App", 8));
        presences.apply(&friend(vec![online(1, wow), online(2, launcher)]));
        assert_eq!(presences.get(FRIEND).unwrap().games[0].doing, None);

        let changed = presences.apply(&doing(FRIEND, wow, key::GAME_DOING, Some("A Place - Realm")));
        assert_eq!(changed.unwrap().accounts, vec![FRIEND]);
        // The launcher's words are kept and not shown: it is no game.
        presences.apply(&doing(FRIEND, launcher, key::GAME_DOING, Some("In App")));
        let games = presences.get(FRIEND).unwrap().games;
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].doing.as_deref(), Some("A Place - Realm"));
        assert_eq!(presences.doing_shapes(), vec![(fourcc(b"App"), 6, 1), (fourcc(b"WoW"), 15, 3)]);
        assert_eq!(presences.doing_shown(), 1);

        // The same again changes nothing; another field is not the words.
        let same = presences.apply(&doing(FRIEND, wow, key::GAME_DOING, Some("A Place - Realm")));
        assert_eq!(same.unwrap().accounts, Vec::<u64>::new());
        let other = presences.apply(&doing(FRIEND, wow, 21, Some("WoW")));
        assert_eq!(other.unwrap().accounts, Vec::<u64>::new());
        assert_eq!(presences.get(FRIEND).unwrap().games[0].doing.as_deref(), Some("A Place - Realm"));

        // On one line, and gone when the server takes it away.
        presences.apply(&doing(FRIEND, wow, key::GAME_DOING, Some(" Two\nLines\t ")));
        assert_eq!(presences.get(FRIEND).unwrap().games[0].doing.as_deref(), Some("Two Lines"));
        let gone = presences.apply(&doing(FRIEND, wow, key::GAME_DOING, None));
        assert_eq!(gone.unwrap().accounts, vec![FRIEND]);
        assert_eq!(presences.get(FRIEND).unwrap().games[0].doing, None);
        // Words that say nothing are none.
        presences.apply(&doing(FRIEND, wow, key::GAME_DOING, Some("  ")));
        assert_eq!(presences.get(FRIEND).unwrap().games[0].doing, None);
        // Another call of that listener is taken in and changes nothing.
        let failure = ServerCall { service: LISTENER_V2, method: 2, body: Vec::new() };
        assert_eq!(presences.apply(&failure), None);
    }

    #[test]
    fn the_launcher_says_of_its_own_game_account_that_it_is_in_the_app() {
        let own = game_account(b"App", 9);
        let mut server = FakeServer::answering([]);
        publish_in_app(&mut server, own).unwrap();
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SERVICE, method::UPDATE));
        // What it wrote reads back as a game account's rich presence: the
        // launcher's one text.
        assert_eq!(EntityId::read(proto::bytes(body, 1).unwrap()), Some(own));
        let call = ServerCall {
            service: LISTENER,
            method: listener::ON_STATE_CHANGED,
            // A request to set fields is laid out as a state is.
            body: Writer::new().bytes(2, body).finish(),
        };
        let mut presences = Presences::new();
        presences.apply(&call);
        let told = presences.game_accounts[&own].rich_presence;
        let expected = RichPresence { program: fourcc(b"App"), stream: 0x7270_7273, id: 0 };
        assert_eq!(told, Some(expected));
    }

    #[test]
    fn the_second_service_is_asked_for_accounts_packed_and_in_batches() {
        assert_eq!(LISTENER_V2, proto::service("bnet.protocol.presence.v2.client.PresenceListener"));
        let mut server = FakeServer::answering([]);
        let accounts: Vec<u64> = (1..=251).collect();
        subscribe_texts(&mut server, &accounts).unwrap();
        unsubscribe_texts(&mut server, &[300, 5]).unwrap();
        subscribe_texts(&mut server, &[]).unwrap();
        let methods: Vec<(u32, u32)> = server.asked.iter().map(|call| (call.0, call.1)).collect();
        assert_eq!(methods, [(SERVICE_V2, 3), (SERVICE_V2, 3), (SERVICE_V2, 4)]);
        // One field with every number in it: 300 takes two bytes.
        assert_eq!(server.asked[1].2, [0x0a, 2, 0xfb, 0x01]);
        assert_eq!(server.asked[2].2, [0x0a, 3, 0xac, 0x02, 5]);
        assert_eq!(server.asked[0].2.len(), 2 + 1 + 127 + 2 * 123);
    }

    #[test]
    fn a_friend_whose_game_accounts_are_all_idle_is_away() {
        let mut presences = Presences::new();
        let launcher = game_account(b"App", 8);
        presences.apply(&friend(vec![online(1, launcher)]));
        presences.apply(&call(listener::ON_STATE_CHANGED, vec![state(launcher, vec![
            operation(2, key::GAME_AWAY, 0, Some(boolean_value(true))),
            operation(2, key::GAME_AWAY_SINCE, 0, Some(time(1_800_000_000))),
        ])]));
        let presence = presences.get(FRIEND).unwrap();
        assert_eq!(presence.status, Status::Away(Some(1_800_000_000)));
        assert!(presence.games.is_empty() && !presence.mobile);
    }

    #[test]
    fn a_friend_set_busy_is_busy_and_one_on_the_phone_is_mobile() {
        let mut presences = Presences::new();
        presences.apply(&friend(vec![
            online(1, game_account(b"BSAp", 9)),
            operation(1, key::BUSY, 0, Some(boolean_value(true))),
        ]));
        let presence = presences.get(FRIEND).unwrap();
        assert_eq!(presence.status, Status::Busy);
        assert!(presence.mobile);
    }

    #[test]
    fn the_fields_a_friends_game_set_are_told_without_their_values() {
        let mut presences = Presences::new();
        let wow = game_account(b"WoW", 7);
        presences.apply(&friend(vec![online(1, wow)]));
        presences.mark_subscribed(&[wow]);
        let text = Writer::new().bytes(5, b"Example Text");
        presences.apply(&call(listener::ON_SUBSCRIBE, vec![state(wow, vec![
            operation(2, key::GAME_PROGRAM, 0, Some(Writer::new().bytes(8, b"WoW"))),
            game_operation(4, 9, text),
            operation(2, 30, 0, Some(Writer::new().number(3, 77))),
        ])]));
        let shapes = presences.playing_shapes();
        assert_eq!(shapes.len(), 1);
        assert_eq!(shapes[0].program, Some(fourcc(b"WoW")));
        let keys: Vec<_> =
            shapes[0].fields.iter().map(|f| (program_code(f.program), f.group, f.field)).collect();
        assert!(keys.contains(&("WoW".to_owned(), 4, 9)), "{keys:?}");
        assert!(keys.contains(&("BN".to_owned(), 2, 30)), "{keys:?}");
        let told = shapes[0].fields.iter().find(|f| f.group == 4).unwrap();
        assert_eq!(told.text, Some((12, 1)));
        assert!(!format!("{shapes:?}").contains("Example"));
    }

    #[test]
    fn a_game_account_cleared_is_no_longer_online() {
        let mut presences = Presences::new();
        presences.apply(&friend(vec![online(1, game_account(b"Pro", 3))]));
        assert_eq!(presences.get(FRIEND).unwrap().status, Status::Online);
        presences.apply(&call(listener::ON_STATE_CHANGED, vec![state(
            EntityId::account(FRIEND),
            vec![operation(1, key::ONLINE_GAME_ACCOUNT, 1, None)],
        )]));
        assert_eq!(presences.get(FRIEND).unwrap().status, Status::Offline(None));
    }

    #[test]
    fn other_calls_are_not_presence() {
        let mut presences = Presences::new();
        let other = ServerCall { service: SERVICE, method: 1, body: Vec::new() };
        assert_eq!(presences.apply(&other), None);
        let unknown = ServerCall { service: LISTENER, method: 9, body: Vec::new() };
        assert_eq!(presences.apply(&unknown), None);
        let flagged = call(listener::ON_STATE_CHANGED | 0x4000_0000, vec![]);
        assert_eq!(presences.apply(&flagged), Some(Changed::default()));
    }

    #[test]
    fn subscribing_asks_in_batches_and_returns_who_was_refused() {
        let refused = Writer::new().message(
            1,
            Writer::new().message(1, EntityId::account(150).write()).number(2, 4),
        );
        let mut server = FakeServer::answering([Vec::new(), refused.finish()]);
        let accounts: Vec<u64> = (1..=150).collect();
        assert_eq!(subscribe(&mut server, &accounts).unwrap(), vec![150]);
        assert_eq!(server.asked.len(), 2);
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SERVICE, method::BATCH_SUBSCRIBE));
        assert_eq!(proto::all_bytes(body, 2).len(), 100);
        assert_eq!(EntityId::read(proto::all_bytes(body, 2)[0]), Some(EntityId::account(1)));
        assert_eq!(proto::number(body, 5), Some(OBJECT_ID));

        let mut presences = Presences::new();
        let game = game_account(b"WoW", 1);
        subscribe_game_accounts(&mut server, &mut presences, &[game]).unwrap();
        let changed = presences.apply(&friend(vec![online(1, game)])).unwrap();
        assert!(changed.new_game_accounts.is_empty());

        unsubscribe(&mut server, &[5]).unwrap();
        let (_, method, body) = server.asked.last().unwrap();
        assert_eq!(*method, method::BATCH_UNSUBSCRIBE);
        assert_eq!(EntityId::read(proto::bytes(body, 2).unwrap()), Some(EntityId::account(5)));
    }

    /// The fields an update sets, by number: their bool or int value.
    fn published(body: &[u8]) -> BTreeMap<u32, u64> {
        assert_eq!(EntityId::read(proto::bytes(body, 1).unwrap()), Some(EntityId::account(77)));
        let operations = proto::all_bytes(body, 2);
        let changes = operations.into_iter().map(|operation| read_change(operation).unwrap());
        changes
            .map(|change| {
                assert_eq!((change.program, change.group), (key::BATTLE_NET, key::ACCOUNT));
                let value = change.value.unwrap();
                let number = proto::number(value, 2).or(proto::number(value, 3)).unwrap();
                (change.field, number)
            })
            .collect()
    }

    #[test]
    fn publishing_sets_the_fields_of_the_own_status() {
        let mut server = FakeServer::default();
        publish(&mut server, 77, OwnStatus::Away, 1_900_000_000).unwrap();
        publish(&mut server, 77, OwnStatus::Busy, 0).unwrap();
        publish(&mut server, 77, OwnStatus::AppearOffline, 0).unwrap();
        publish(&mut server, 77, OwnStatus::Online, 0).unwrap();
        assert!(server.asked.iter().all(|(s, m, _)| (*s, *m) == (SERVICE, method::UPDATE)));
        let away = BTreeMap::from([(7, 1), (8, 1_900_000_000_000_000), (11, 0), (12, 0)]);
        assert_eq!(published(&server.asked[0].2), away);
        assert_eq!(published(&server.asked[1].2), BTreeMap::from([(7, 0), (11, 1), (12, 0)]));
        assert_eq!(published(&server.asked[2].2), BTreeMap::from([(7, 0), (11, 0), (12, 1)]));
        assert_eq!(published(&server.asked[3].2), BTreeMap::from([(7, 0), (11, 0), (12, 0)]));
    }

    fn number(value: u64) -> Option<Writer> {
        Some(Writer::new().number(3, value))
    }

    #[test]
    fn the_avatar_is_written_as_the_server_holds_avatars() {
        let mut presences = Presences::new();
        assert_eq!(presences.avatar_kind(), None);
        let unsigned = |value: u64| Some(Writer::new().number(UNSIGNED, value));
        presences.apply(&account(1, vec![operation(1, 13, 0, unsigned(40))]));
        presences.apply(&account(2, vec![operation(1, 13, 0, unsigned(1))]));
        presences.apply(&account(3, vec![operation(1, 13, 0, number(7))]));
        assert_eq!(presences.avatar_kind(), Some(UNSIGNED));
        assert_eq!(presences.avatar(1), Some(40));

        let mut server = FakeServer::default();
        publish_avatar(&mut server, 77, 312, UNSIGNED).unwrap();
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SERVICE, method::UPDATE));
        assert_eq!(EntityId::read(proto::bytes(body, 1).unwrap()), Some(EntityId::account(77)));
        let operations = proto::all_bytes(body, 2);
        assert_eq!(operations.len(), 1);
        let change = read_change(operations[0]).unwrap();
        assert_eq!((change.program, change.group, change.field), (key::BATTLE_NET, 1, 13));
        assert_eq!(proto::number(change.value.unwrap(), UNSIGNED), Some(312));
        assert_eq!(proto::number(change.value.unwrap(), SIGNED), None);
        // Nothing goes out in a form the server was not seen to use.
        assert!(publish_avatar(&mut server, 77, 312, 5).is_err());
        assert_eq!(server.asked.len(), 1);
    }

    fn account(account: u64, operations: Vec<Writer>) -> ServerCall {
        call(listener::ON_SUBSCRIBE, vec![state(EntityId::account(account), operations)])
    }

    #[test]
    fn unknown_whole_number_fields_are_kept_and_counted() {
        let mut presences = Presences::new();
        presences.apply(&account(1, vec![
            operation(1, 20, 0, number(42)),
            operation(1, 21, 0, number(5_000)),
            // A yes or no is no whole number; known fields are not kept.
            operation(1, 22, 0, Some(boolean_value(true))),
            operation(1, key::LAST_ONLINE, 0, Some(time(9))),
        ]));
        presences.apply(&account(2, vec![
            operation(1, 20, 0, Some(Writer::new().number(9, 7))),
            operation(1, 21, 0, number(3)),
        ]));
        assert_eq!(presences.field_counts(), vec![
            FieldCount { field: 20, accounts: 2, avatar_like: 2 },
            FieldCount { field: 21, accounts: 2, avatar_like: 1 },
        ]);
        presences.apply(&account(2, vec![operation(1, 21, 0, None)]));
        assert_eq!(presences.field_counts()[1].accounts, 1);
    }

    #[test]
    fn the_avatar_field_is_guessed_only_when_one_field_fits() {
        let mut presences = Presences::new();
        presences.apply(&account(1, vec![operation(1, 20, 0, number(42))]));
        // One account is not enough to go by.
        assert_eq!(presences.guessed_avatar_field(), None);
        presences.apply(&account(2, vec![
            operation(1, 20, 0, number(1)),
            operation(1, 21, 0, number(9_999)),
        ]));
        presences.apply(&account(3, vec![operation(1, 21, 0, number(12))]));
        assert_eq!(presences.guessed_avatar_field(), Some(20));
        // The default avatar counts as none.
        assert_eq!(presences.avatars_in(20), BTreeMap::from([(1, 42)]));
        if key::AVATAR.is_none() {
            assert_eq!(presences.avatar(1), Some(42));
            assert_eq!(presences.avatar(2), None);
        }

        // Two fields that both fit: no guess.
        presences.apply(&account(3, vec![operation(1, 21, 0, number(13))]));
        presences.apply(&account(2, vec![operation(1, 21, 0, number(14))]));
        presences.apply(&account(1, vec![operation(1, 21, 0, number(15))]));
        assert_eq!(presences.guessed_avatar_field(), None);
    }

    #[test]
    fn services_have_the_numbers_the_server_uses() {
        assert_eq!(SERVICE, 0xfa07_96ff);
        assert_eq!(LISTENER, 0x890a_b85f);
        assert_eq!(program_code(MOBILE_APP), "BSAp");
    }
}
