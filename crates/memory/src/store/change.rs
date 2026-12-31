use std::{fmt, time::Duration};

use jiff::{SignedDuration, Timestamp};
use merge::{Merge, merge_markdown};
use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};
use uuid::Uuid;
use vault::VaultPath;

use super::{DAYS_KEPT, MAX_REASON, Result, StoreError, text::check_secrets};
use crate::{AgentName, MemoryId};

const VERSION: u32 = 1;
/// After this a difference may be longer than needed, but it is still correct.
const DIFFERENCE_TIME: Duration = Duration::from_millis(200);

macro_rules! ids {
    ($($name:ident),+) => { $(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Uuid);

        impl $name {
            /// Ids sort by the time they were made.
            pub(super) fn generate() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn parse(text: &str) -> Option<Self> {
                let id = Uuid::try_parse(text).ok()?;
                (id.get_version_num() == 7).then_some(Self(id))
            }

            pub fn time(self) -> Option<Timestamp> {
                let (seconds, nanoseconds) = self.0.get_timestamp()?.to_unix();
                let nanoseconds = i32::try_from(nanoseconds).ok()?;
                Timestamp::new(i64::try_from(seconds).ok()?, nanoseconds).ok()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.hyphenated().fmt(formatter)
            }
        }
    )+ };
}

ids!(ChangeId, RunId, SuggestionId);

impl RunId {
    pub fn begin() -> Self {
        Self::generate()
    }
}

impl ChangeId {
    pub(super) fn is_old(self) -> bool {
        let age = self
            .time()
            .map(|time| Timestamp::now().duration_since(time));
        age.is_some_and(|age| age > SignedDuration::from_hours(24 * DAYS_KEPT))
    }

    /// A number below `count`, taken from the random part of the id.
    pub(super) fn random_index(self, count: usize) -> usize {
        let random = self.0.as_u128() % (count.max(1) as u128);
        usize::try_from(random).unwrap_or_default()
    }
}

/// One write of an agent, the undo of one, or what a person decided about two memories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub id: ChangeId,
    pub time: Timestamp,
    /// Nothing when a person did it.
    pub agent: Option<AgentName>,
    /// What the agent did in one go. Nothing for an undo, and for a change by an older version.
    pub run: Option<RunId>,
    pub action: Action,
    /// The change happened once this note is written. The others follow from it.
    pub note: NoteChange,
    /// The superseded memories, or the other one of a doubt.
    pub others: Vec<NoteChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Create,
    Update,
    Supersede,
    Retire,
    /// The person decided which of two memories is true. The other one is superseded.
    KeepOne,
    /// The person decided that two memories do not disagree.
    KeepBoth,
    /// A person accepted what the agent proposed for a note of theirs.
    AcceptSuggestion(SuggestionId),
    Undo(ChangeId),
}

/// Whole files, with their byte order mark if they have one. Nothing stands for no file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteChange {
    /// Nothing for a note that is not a memory.
    pub memory: Option<MemoryId>,
    /// Where the note was. A person may have renamed it since.
    pub path: VaultPath,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DifferenceLine {
    pub kind: DifferenceKind,
    /// With its line ending.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifferenceKind {
    Same,
    Removed,
    Added,
}

impl Change {
    pub fn notes(&self) -> impl Iterator<Item = &NoteChange> {
        std::iter::once(&self.note).chain(&self.others)
    }
}

impl NoteChange {
    pub fn difference(&self) -> Vec<DifferenceLine> {
        difference(
            self.before.as_deref().unwrap_or_default(),
            self.after.as_deref().unwrap_or_default(),
        )
    }
}

/// Every line of both texts, in order.
pub fn difference(before: &str, after: &str) -> Vec<DifferenceLine> {
    TextDiff::configure()
        .timeout(DIFFERENCE_TIME)
        .diff_lines(before, after)
        .iter_all_changes()
        .map(|line| DifferenceLine {
            kind: match line.tag() {
                ChangeTag::Equal => DifferenceKind::Same,
                ChangeTag::Delete => DifferenceKind::Removed,
                ChangeTag::Insert => DifferenceKind::Added,
            },
            text: line.value().to_owned(),
        })
        .collect()
}

#[derive(Serialize, Deserialize)]
pub(super) struct ChangeRecord {
    version: u32,
    id: String,
    time: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    undoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suggestion: Option<String>,
    notes: Vec<NoteRecord>,
}

#[derive(Serialize, Deserialize)]
struct NoteRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory: Option<String>,
    path: VaultPath,
    before: Option<String>,
    after: Option<String>,
}

const CREATE: &str = "create";
const UPDATE: &str = "update";
const SUPERSEDE: &str = "supersede";
const RETIRE: &str = "retire";
const KEEP_ONE: &str = "keep-one";
const KEEP_BOTH: &str = "keep-both";
const ACCEPT_SUGGESTION: &str = "accept-suggestion";
const UNDO: &str = "undo";

impl From<&Change> for ChangeRecord {
    fn from(change: &Change) -> Self {
        let (action, suggestion, undoes) = match change.action {
            Action::Create => (CREATE, None, None),
            Action::Update => (UPDATE, None, None),
            Action::Supersede => (SUPERSEDE, None, None),
            Action::Retire => (RETIRE, None, None),
            Action::KeepOne => (KEEP_ONE, None, None),
            Action::KeepBoth => (KEEP_BOTH, None, None),
            Action::AcceptSuggestion(id) => (ACCEPT_SUGGESTION, Some(id), None),
            Action::Undo(id) => (UNDO, None, Some(id)),
        };
        Self {
            version: VERSION,
            id: change.id.to_string(),
            time: change.time,
            agent: change.agent.as_ref().map(|name| name.as_str().to_owned()),
            run: change.run.map(|id| id.to_string()),
            action: action.to_owned(),
            undoes: undoes.map(|id| id.to_string()),
            suggestion: suggestion.map(|id| id.to_string()),
            notes: change
                .notes()
                .map(|note| NoteRecord {
                    memory: note.memory.map(|id| id.to_string()),
                    path: note.path.clone(),
                    before: note.before.clone(),
                    after: note.after.clone(),
                })
                .collect(),
        }
    }
}

impl ChangeRecord {
    /// Returns nothing for a change of a newer version or one that points outside the notes, which
    /// a shared vault may hold.
    pub(super) fn into_change(self) -> Option<Change> {
        let action = match self.action.as_str() {
            CREATE => Action::Create,
            UPDATE => Action::Update,
            SUPERSEDE => Action::Supersede,
            RETIRE => Action::Retire,
            KEEP_ONE => Action::KeepOne,
            KEEP_BOTH => Action::KeepBoth,
            ACCEPT_SUGGESTION => Action::AcceptSuggestion(SuggestionId::parse(&self.suggestion?)?),
            UNDO => Action::Undo(ChangeId::parse(&self.undoes?)?),
            _ => return None,
        };
        let agent = match self.agent {
            Some(name) => Some(AgentName::parse(&name).ok()?),
            None => None,
        };
        let mut notes = self
            .notes
            .into_iter()
            .map(NoteRecord::into_note)
            .collect::<Option<Vec<_>>>()?
            .into_iter();
        (self.version == VERSION).then_some(())?;
        Some(Change {
            id: ChangeId::parse(&self.id)?,
            time: self.time,
            agent,
            run: self.run.as_deref().and_then(RunId::parse),
            action,
            note: notes.next()?,
            others: notes.collect(),
        })
    }
}

impl NoteRecord {
    fn into_note(self) -> Option<NoteChange> {
        let memory = match self.memory {
            Some(id) => Some(MemoryId::parse(&id)?),
            None => None,
        };
        is_note(&self.path).then_some(NoteChange {
            memory,
            path: self.path,
            before: self.before,
            after: self.after,
        })
    }
}

/// One line that an agent gives with a suggestion. It is plain text, and nothing vouches for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason(String);

impl Reason {
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let is_line = !text.is_empty() && !text.chars().any(is_deceptive);
        if !is_line || text.chars().count() > MAX_REASON {
            return Err(StoreError::InvalidReason);
        }
        check_secrets("", text)?;
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Ends the line, or makes the text read in another order than it is written.
fn is_deceptive(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

/// Text that an agent proposes for a note of the person, or a note that it proposes to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub id: SuggestionId,
    pub time: Timestamp,
    pub agent: AgentName,
    pub run: Option<RunId>,
    /// Why, in the words of the agent.
    pub reason: Option<Reason>,
    pub path: VaultPath,
    /// The whole file that the agent saw. Nothing for a new note.
    pub before: Option<String>,
    pub after: String,
}

impl Suggestion {
    pub fn difference(&self) -> Vec<DifferenceLine> {
        difference(self.before.as_deref().unwrap_or_default(), &self.after)
    }

    /// The same change to the text that the note has now. Nothing when the person changed the same
    /// lines, or when the note appeared or is gone since.
    pub(super) fn over(&self, current: Option<&str>) -> Option<Self> {
        if current == self.before.as_deref() {
            return Some(self.clone());
        }
        let current = current?;
        let after = merged(self.before.as_deref()?, current, &self.after)?;
        Some(Self {
            before: Some(current.to_owned()),
            after,
            ..self.clone()
        })
    }
}

/// `current` with what changed between `before` and `after`. Nothing when both changed one line.
pub(super) fn merged(before: &str, current: &str, after: &str) -> Option<String> {
    match merge_markdown(before.as_bytes(), current.as_bytes(), after.as_bytes()) {
        Merge::Clean(text) => String::from_utf8(text.into_owned()).ok(),
        Merge::Conflict(_) => None,
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct SuggestionRecord {
    version: u32,
    id: String,
    time: Timestamp,
    agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    path: VaultPath,
    before: Option<String>,
    after: String,
}

impl From<&Suggestion> for SuggestionRecord {
    fn from(suggestion: &Suggestion) -> Self {
        Self {
            version: VERSION,
            id: suggestion.id.to_string(),
            time: suggestion.time,
            agent: suggestion.agent.as_str().to_owned(),
            run: suggestion.run.map(|id| id.to_string()),
            reason: suggestion
                .reason
                .as_ref()
                .map(|reason| reason.as_str().to_owned()),
            path: suggestion.path.clone(),
            before: suggestion.before.clone(),
            after: suggestion.after.clone(),
        }
    }
}

impl SuggestionRecord {
    pub(super) fn into_suggestion(self) -> Option<Suggestion> {
        (self.version == VERSION && is_note(&self.path)).then_some(Suggestion {
            id: SuggestionId::parse(&self.id)?,
            time: self.time,
            agent: AgentName::parse(&self.agent).ok()?,
            run: self.run.as_deref().and_then(RunId::parse),
            reason: self.reason.and_then(|reason| Reason::parse(&reason).ok()),
            path: self.path,
            before: self.before,
            after: self.after,
        })
    }
}

fn is_note(path: &VaultPath) -> bool {
    path.is_markdown() && !path.is_config()
}
