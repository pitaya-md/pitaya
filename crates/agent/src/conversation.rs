use std::{collections::HashSet, fmt, str::FromStr};

use jiff::Timestamp;
use language_model::{Content, Item, Usage};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;
use vault::VaultPath;

/// In the place of what a tool returned, once it is gone.
pub const NOT_KEPT: &str = "This result was not kept. Call the tool again if you need it.";
pub const FAILURE_NOT_KEPT: &str = "This call did not work.";
/// About 15,000 tokens. The results are most of what a long conversation costs.
const LONGEST_RESULTS: usize = 60_000;
const LONGEST_TITLE: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThreadId(Uuid);

/// What a person and Pip said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub(crate) id: ThreadId,
    pub(crate) begun: Timestamp,
    pub(crate) changed: Timestamp,
    pub(crate) items: Vec<Item>,
    pub(crate) attached: Vec<Attached>,
    pub(crate) usage: Usage,
}

/// A note that the person handed over with a question. Pip reads it with its tools, so its text is
/// nowhere here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    /// The place among the questions, from 0.
    pub question: usize,
    pub note: VaultPath,
}

impl fmt::Display for ThreadId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for ThreadId {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<Self, uuid::Error> {
        text.parse().map(Self)
    }
}

impl Default for Conversation {
    fn default() -> Self {
        let now = Timestamp::now();
        Self {
            id: ThreadId(Uuid::new_v4()),
            begun: now,
            changed: now,
            items: Vec::new(),
            attached: Vec::new(),
            usage: Usage::default(),
        }
    }
}

impl Conversation {
    pub fn id(&self) -> ThreadId {
        self.id
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn attached(&self) -> &[Attached] {
        &self.attached
    }

    /// All the tokens so far.
    pub fn usage(&self) -> Usage {
        self.usage
    }

    /// The start of the first message.
    pub fn title(&self) -> String {
        let first = self.items.iter().find_map(|item| match item {
            Item::Person(text) => text.lines().map(str::trim).find(|line| !line.is_empty()),
            _ => None,
        });
        let line = first.unwrap_or_default();
        match line.char_indices().nth(LONGEST_TITLE) {
            Some((end, _)) => format!("{}…", line[..end].trim_end()),
            None => line.to_owned(),
        }
    }

    /// For another account or another provider, which cannot read what the one before wrote for
    /// itself.
    pub(crate) fn forget_originals(&mut self) {
        self.items.retain_mut(|item| match item {
            Item::Model(output) => {
                output.original = None;
                output.content != Content::Thought
            }
            _ => true,
        });
    }

    /// Takes out what the tools returned, in all but the last turn.
    pub(crate) fn forget_old_results(&mut self) {
        let before = self.items.clone();
        let last = self
            .items
            .iter()
            .rposition(|item| matches!(item, Item::Person(_)));
        for item in &mut self.items[..last.unwrap_or(0)] {
            forget_result(item);
        }
        // A provider can refuse a thought once what came before it is another text.
        if self.items != before {
            self.forget_originals();
        }
    }

    /// All of them at once when they are too many, because the provider keeps the start of a
    /// conversation only for as long as it does not change.
    pub(crate) fn limit_results(&mut self) {
        let length = |item: &Item| match item {
            Item::Result { text, .. } => text.len(),
            _ => 0,
        };
        if self.items.iter().map(length).sum::<usize>() > LONGEST_RESULTS {
            self.forget_old_results();
        }
    }

    /// Takes out everything that a tool took from a note, and what the model wrote into its calls,
    /// which can quote one. The person may lose or delete that note. What Pip answered stays.
    pub(crate) fn forget_notes(&mut self) {
        self.forget_originals();
        for item in &mut self.items {
            forget_result(item);
            if let Item::Model(output) = item
                && let Content::Call(call) = &mut output.content
            {
                let path = call.arguments.get("path").filter(|path| path.is_string());
                let path = path.map(|path| ("path".to_owned(), path.clone()));
                call.arguments = Value::Object(Map::from_iter(path));
            }
        }
    }

    /// For the model, which reads the attached notes with its tools.
    pub(crate) fn for_the_model(&self) -> Vec<Item> {
        let mut items = self.items.clone();
        let questions = items.iter_mut().filter_map(|item| match item {
            Item::Person(text) => Some(text),
            _ => None,
        });
        for (question, text) in questions.enumerate() {
            let attached = self.attached.iter();
            let notes: Vec<_> = attached
                .filter(|attached| attached.question == question)
                .map(|attached| format!("- {}", attached.note))
                .collect();
            if !notes.is_empty() {
                text.push_str("\n\nNotes that the user attached, to open with `read`:\n");
                text.push_str(&notes.join("\n"));
            }
        }
        items
    }

    /// Handed over with the question that comes next.
    pub(crate) fn attach(&mut self, notes: Vec<VaultPath>) {
        let is_question = |item: &&Item| matches!(item, Item::Person(_));
        let question = self.items.iter().filter(is_question).count();
        self.attached
            .extend(notes.into_iter().map(|note| Attached { question, note }));
    }

    /// Gives an answer to each call that has none, as every provider asks for.
    pub(crate) fn answer_open_calls(&mut self) {
        let answered: HashSet<&str> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Result { call, .. } => Some(call.as_str()),
                _ => None,
            })
            .collect();
        let open: Vec<String> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Model(output) => match &output.content {
                    Content::Call(call) if !answered.contains(call.id.as_str()) => {
                        Some(call.id.clone())
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        self.items.extend(open.into_iter().map(|call| Item::Result {
            call,
            text: "This did not run.".to_owned(),
            worked: false,
        }));
    }
}

fn forget_result(item: &mut Item) {
    if let Item::Result { text, worked, .. } = item {
        let note = if *worked { NOT_KEPT } else { FAILURE_NOT_KEPT };
        note.clone_into(text);
    }
}
