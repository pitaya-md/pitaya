use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{Value, json};
use sync::{UserId, collab::Peer};
use yrs::{
    ID, IndexScope, StickyIndex,
    encoding::{
        read::{Cursor, Read},
        write::Write,
    },
};

use crate::{MalformedUpdate, SharedNote, shared_note::hash};

const RENEW_AFTER: Duration = Duration::from_secs(15);
const FORGET_AFTER: Duration = Duration::from_secs(30);

const COLORS: [Color; 10] = [
    Color(0xe5_48_4d),
    Color(0xf7_6b_15),
    Color(0xd6_a0_00),
    Color(0x30_a4_6c),
    Color(0x12_a5_94),
    Color(0x00_90_ff),
    Color(0x3e_63_dd),
    Color(0x8e_4e_c6),
    Color(0xd6_40_9f),
    Color(0x7c_8a_2f),
];

/// The colour of a person, as `0xrrggbb`. Every app gives the same person the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    fn of(id: &str) -> Self {
        COLORS[hash(id.encode_utf16()) as usize % COLORS.len()]
    }
}

/// Where the cursor of a person is. Both ends are places in the text of the note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

/// Someone else who has the note open. The server says who it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub peer: Peer,
    pub color: Color,
    pub selection: Option<Selection>,
}

/// The person at this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Me {
    pub id: UserId,
    pub name: String,
    pub avatar_url: Option<String>,
    /// Whether this computer keeps the file of the note in sync, and so can do it for the others.
    pub syncs_files: bool,
}

#[derive(Clone, PartialEq, Deserialize)]
pub(crate) struct Marks {
    anchor: StickyIndex,
    head: StickyIndex,
}

impl Marks {
    pub(crate) fn new(note: &SharedNote, selection: Selection) -> Option<Self> {
        Some(Self {
            anchor: note.mark(selection.anchor)?,
            head: note.mark(selection.head)?,
        })
    }

    fn selection(&self, note: &SharedNote) -> Option<Selection> {
        Some(Selection {
            anchor: note.place(&self.anchor)?,
            head: note.place(&self.head)?,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    #[serde(default)]
    can_write: bool,
    #[serde(default)]
    file_sync: bool,
    #[serde(default)]
    cursor: Value,
}

struct Other {
    /// The connection that the server says it came from.
    session: String,
    clock: u32,
    seen: Instant,
    syncs_files: bool,
    marks: Option<Marks>,
}

/// Who is in the note, in the format of the awareness protocol of Yjs.
pub(crate) struct Presence {
    client: u64,
    clock: u32,
    renewed: Instant,
    others: HashMap<u64, Other>,
}

impl Presence {
    pub(crate) fn new(client: u64, now: Instant) -> Self {
        Self {
            client,
            clock: 0,
            renewed: now,
            others: HashMap::new(),
        }
    }

    /// Makes what is said next newer than what was said before.
    pub(crate) fn renew(&mut self, now: Instant) {
        // The number comes from others too. After the last one, this computer needs another name.
        self.clock = self.clock.checked_add(1).unwrap_or_else(|| {
            self.client = u64::from(rand::random::<u32>());
            1
        });
        self.renewed = now;
    }

    pub(crate) fn renew_at(&self) -> Instant {
        self.renewed + RENEW_AFTER
    }

    pub(crate) fn encode_own(
        &self,
        me: &Me,
        session: Option<&str>,
        can_write: bool,
        keeps_file: bool,
        marks: Option<&Marks>,
    ) -> Vec<u8> {
        let Color(color) = Color::of(me.id.as_str());
        let state = json!({
            "user": {
                "id": me.id.as_str(),
                "name": me.name,
                "avatarUrl": me.avatar_url,
                "color": format!("#{color:06x}"),
                "colorLight": format!("#{color:06x}33"),
            },
            "session": session,
            "canWrite": can_write,
            "fileSync": keeps_file,
            "cursor": marks.map(|marks| json!({
                "anchor": place_of_yjs(&marks.anchor),
                "head": place_of_yjs(&marks.head),
            })),
        });
        self.encode(&state.to_string())
    }

    pub(crate) fn encode_leaving(&self) -> Vec<u8> {
        self.encode("null")
    }

    fn encode(&self, state: &str) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(state.len() + 16);
        bytes.write_var(1_u32);
        bytes.write_var(self.client);
        bytes.write_var(self.clock);
        bytes.write_string(state);
        bytes
    }

    /// Returns whether the others think that this person left, so they have to hear otherwise.
    pub(crate) fn receive(
        &mut self,
        session: &str,
        payload: &[u8],
        now: Instant,
    ) -> Result<bool, MalformedUpdate> {
        let mut is_declared_gone = false;
        let mut cursor = Cursor::new(payload);
        let count: u32 = cursor.read_var().map_err(malformed)?;
        for _ in 0..count {
            let client: u64 = cursor.read_var().map_err(malformed)?;
            let clock: u32 = cursor.read_var().map_err(malformed)?;
            let state = cursor.read_string().map_err(malformed)?;
            let state: Option<State> = serde_json::from_str(state).map_err(malformed)?;
            if client == self.client {
                if state.is_none() && clock >= self.clock {
                    self.clock = clock;
                    is_declared_gone = true;
                }
                continue;
            }
            let known = self.others.get(&client).map(|other| other.clock);
            match state {
                None if known.is_some_and(|known| known <= clock) => {
                    self.others.remove(&client);
                }
                Some(state) if known.is_none_or(|known| known < clock) => {
                    let other = Other {
                        session: session.to_owned(),
                        clock,
                        seen: now,
                        syncs_files: state.can_write && state.file_sync,
                        marks: serde_json::from_value(state.cursor).ok(),
                    };
                    self.others.insert(client, other);
                }
                _ => {}
            }
        }
        Ok(is_declared_gone)
    }

    pub(crate) fn forget_session(&mut self, session: &str) {
        self.others.retain(|_, other| other.session != session);
    }

    pub(crate) fn forget_all(&mut self) {
        self.others.clear();
    }

    pub(crate) fn forget_silent(&mut self, now: Instant) {
        self.others
            .retain(|_, other| now < other.seen + FORGET_AFTER);
    }

    pub(crate) fn forget_at(&self) -> Option<Instant> {
        let seen = self.others.values().map(|other| other.seen).min()?;
        Some(seen + FORGET_AFTER)
    }

    pub(crate) fn knows(&self, session: &str) -> bool {
        self.others.values().any(|other| other.session == session)
    }

    /// Whether someone else can be the one that keeps the file.
    pub(crate) fn has_file_keeper(&self) -> bool {
        self.others.values().any(|other| other.syncs_files)
    }

    /// Whether this computer is the one that keeps the file, and answers those who join. All agree
    /// on the lowest client number.
    pub(crate) fn is_elected(&self, can_keep_file: bool, asking: Option<&str>) -> bool {
        let mut others = self.others.iter();
        can_keep_file
            && !others.any(|(client, other)| {
                *client < self.client
                    && other.syncs_files
                    && asking.is_none_or(|asking| other.session != asking)
            })
    }

    pub(crate) fn people(&self, peers: &[Peer], note: &SharedNote) -> Vec<Person> {
        let person = |peer: &Peer| {
            let mut others = self.others.values();
            let other = others.find(|other| other.session == peer.client_id)?;
            let id = peer.user_id.as_ref().map(UserId::as_str);
            Some(Person {
                peer: peer.clone(),
                color: Color::of(id.unwrap_or(&peer.client_id)),
                selection: other.marks.as_ref().and_then(|marks| marks.selection(note)),
            })
        };
        peers.iter().filter_map(person).collect()
    }
}

/// The other apps fail on a place that leaves out what it does not have.
fn place_of_yjs(mark: &StickyIndex) -> Value {
    let id = |id: &ID| json!({ "client": id.client.get(), "clock": id.clock });
    let (kind, name, item) = match mark.scope() {
        IndexScope::Relative(item) => (None, None, Some(id(item))),
        IndexScope::Nested(kind) => (Some(id(kind)), None, None),
        IndexScope::Root(name) => (None, Some(name.as_ref()), None),
    };
    json!({ "type": kind, "tname": name, "item": item, "assoc": mark.assoc as i8 })
}

fn malformed(error: impl std::fmt::Display) -> MalformedUpdate {
    MalformedUpdate(error.to_string())
}
