use std::{
    cmp::Ordering,
    collections::BTreeMap,
    sync::atomic::{AtomicU32, Ordering as Memory},
};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::Anchor;

pub(crate) const VERSION: u32 = 1;

/// Who writes comments in a vault that no other person shares.
pub const LOCAL_AUTHOR: &str = "local";

/// The threads of one note. Reading leaves out threads and messages that are not valid. They stay in
/// the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comments {
    #[serde(default = "version")]
    pub(crate) version: u32,
    #[serde(default, deserialize_with = "valid_threads")]
    pub threads: BTreeMap<String, Thread>,
}

/// Times are in milliseconds since 1970.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    #[serde(default)]
    pub id: String,
    pub anchor: Anchor,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub resolved_at: Option<i64>,
    #[serde(default)]
    pub resolved_by: Option<String>,
    #[serde(default, deserialize_with = "valid_messages")]
    messages: BTreeMap<String, Message>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[serde(default)]
    pub id: String,
    /// A user id of the server, or [`LOCAL_AUTHOR`].
    pub author_id: String,
    /// Empty once the message is deleted.
    #[serde(default)]
    pub body: String,
    /// The user ids of the members that the message mentions.
    #[serde(default)]
    pub mentions: Vec<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub edited_at: Option<i64>,
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

/// A message that someone wants to hear of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct News<'a> {
    pub thread: &'a str,
    pub message: &'a Message,
    /// Otherwise it is an answer.
    pub is_mention: bool,
}

impl Default for Comments {
    fn default() -> Self {
        Self {
            version: VERSION,
            threads: BTreeMap::new(),
        }
    }
}

fn version() -> u32 {
    VERSION
}

fn valid_threads<'de, D: Deserializer<'de>>(
    source: D,
) -> Result<BTreeMap<String, Thread>, D::Error> {
    valid(source, |id, thread: &mut Thread| {
        id.clone_into(&mut thread.id);
        !thread.messages.is_empty() && !thread.anchor.quote.is_empty()
    })
}

fn valid_messages<'de, D: Deserializer<'de>>(
    source: D,
) -> Result<BTreeMap<String, Message>, D::Error> {
    valid(source, |id, message: &mut Message| {
        id.clone_into(&mut message.id);
        !message.author_id.is_empty()
    })
}

fn valid<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    source: D,
    is_valid: impl Fn(&str, &mut T) -> bool,
) -> Result<BTreeMap<String, T>, D::Error> {
    let entries = Map::<String, Value>::deserialize(source)?;
    let entries = entries.into_iter().filter_map(|(id, value)| {
        let mut entry = serde_json::from_value(value).ok()?;
        is_valid(&id, &mut entry).then_some((id, entry))
    });
    Ok(entries.collect())
}

impl Message {
    pub fn new(author: &str, body: &str, mentions: Vec<String>, now: i64) -> Self {
        Self {
            id: new_id(now),
            author_id: author.to_owned(),
            body: body.trim().to_owned(),
            mentions,
            created_at: now,
            edited_at: None,
            deleted_at: None,
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }
}

impl Thread {
    pub fn is_resolved(&self) -> bool {
        self.resolved_at.is_some()
    }

    /// The messages, the oldest first.
    pub fn messages(&self) -> Vec<&Message> {
        let mut messages: Vec<_> = self.messages.values().collect();
        messages.sort_by_key(|message| message.created_at);
        messages
    }

    pub fn message(&self, id: &str) -> Option<&Message> {
        self.messages.get(id)
    }

    /// The order in a note: by place, then the threads whose text is gone. Of two at one place, the
    /// older one is first.
    pub fn order(
        &self,
        place: Option<usize>,
        other: &Self,
        other_place: Option<usize>,
    ) -> Ordering {
        let key = |place: Option<usize>| (place.is_none(), place);
        let by_place = key(place).cmp(&key(other_place));
        by_place.then_with(|| (self.created_at, &self.id).cmp(&(other.created_at, &other.id)))
    }

    /// The message, if `author` may change it.
    fn own(&mut self, message: &str, author: &str) -> Option<&mut Message> {
        let message = self.messages.get_mut(message)?;
        (message.author_id == author && !message.is_deleted()).then_some(message)
    }
}

impl Comments {
    /// Starts a thread and returns its id.
    pub fn add_thread(&mut self, anchor: Anchor, message: Message) -> String {
        let id = new_id(message.created_at);
        let thread = Thread {
            id: id.clone(),
            anchor,
            created_at: message.created_at,
            created_by: message.author_id.clone(),
            resolved_at: None,
            resolved_by: None,
            messages: BTreeMap::from([(message.id.clone(), message)]),
        };
        self.threads.insert(id.clone(), thread);
        id
    }

    /// Answers in a thread, which opens it again. `false` when the thread is gone.
    pub fn reply(&mut self, thread: &str, message: Message) -> bool {
        let Some(thread) = self.threads.get_mut(thread) else {
            return false;
        };
        thread.resolved_at = None;
        thread.resolved_by = None;
        thread.messages.insert(message.id.clone(), message);
        true
    }

    pub fn resolve(&mut self, thread: &str, author: &str, now: i64) {
        if let Some(thread) = self.threads.get_mut(thread) {
            thread.resolved_at = Some(now);
            thread.resolved_by = Some(author.to_owned());
        }
    }

    pub fn reopen(&mut self, thread: &str) {
        if let Some(thread) = self.threads.get_mut(thread) {
            thread.resolved_at = None;
            thread.resolved_by = None;
        }
    }

    /// Changes a message of `author`. `false` when there is none.
    pub fn edit(
        &mut self,
        thread: &str,
        message: &str,
        author: &str,
        body: &str,
        mentions: Vec<String>,
        now: i64,
    ) -> bool {
        let thread = self.threads.get_mut(thread);
        let Some(message) = thread.and_then(|thread| thread.own(message, author)) else {
            return false;
        };
        body.trim().clone_into(&mut message.body);
        message.mentions = mentions;
        message.edited_at = Some(now);
        true
    }

    /// The messages of others that `user` wants to hear of: those that mention them, and answers in a
    /// thread where they wrote.
    pub fn news_for<'a>(&'a self, user: &'a str) -> impl Iterator<Item = News<'a>> {
        self.threads.values().flat_map(move |thread| {
            let messages = thread.messages();
            let is_part = thread.created_by == user
                || messages.iter().any(|message| message.author_id == user);
            messages.into_iter().filter_map(move |message| {
                let is_mention = message.mentions.iter().any(|id| id == user);
                let is_news =
                    !message.is_deleted() && message.author_id != user && (is_mention || is_part);
                is_news.then_some(News {
                    thread: &thread.id,
                    message,
                    is_mention,
                })
            })
        })
    }

    /// Takes the text out of a message of `author`. The thread goes away with its last text.
    pub fn delete(&mut self, thread: &str, message: &str, author: &str, now: i64) {
        let id = thread;
        let Some(thread) = self.threads.get_mut(id) else {
            return;
        };
        let Some(message) = thread.own(message, author) else {
            return;
        };
        message.body.clear();
        message.mentions.clear();
        message.deleted_at = Some(now);
        if thread.messages.values().all(Message::is_deleted) {
            self.threads.remove(id);
        }
    }
}

/// Like the ids of the TypeScript apps, so that ids of one device sort by time.
fn new_id(now: i64) -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let count = COUNTER.fetch_add(1, Memory::Relaxed) % 36_u32.pow(4);
    let random = rand::random_range(0..36_u64.pow(6));
    let now = base36(now.unsigned_abs());
    let count = base36(count.into());
    format!("{now}{count:0>4}{:0>6}", base36(random))
}

fn base36(mut number: u64) -> String {
    let mut digits = Vec::new();
    loop {
        digits.extend(char::from_digit((number % 36) as u32, 36));
        number /= 36;
        if number == 0 {
            return digits.into_iter().rev().collect();
        }
    }
}
