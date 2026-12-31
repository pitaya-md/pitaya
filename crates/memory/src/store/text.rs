use jiff::Timestamp;
use markdown::{Frontmatter, PropertyChange, Value, patch_frontmatter};
use vault::FileName;

use super::{MAX_CHARACTERS, MAX_TITLE, Result, StoreError, secret};
use crate::{AgentName, Kind, MemoryId, Status};

pub(super) const SUPERSEDES: &str = "supersedes";
pub(super) const DISAGREES_WITH: &str = "disagrees_with";
const BYTE_ORDER_MARK: char = '\u{feff}';
const FALLBACK_NAME: &str = "Memory";
/// File systems allow 255 bytes, and a number or a sync suffix may follow.
const MAX_NAME_BYTES: usize = 180;

/// A memory that an agent wants to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMemory {
    kind: Kind,
    title: String,
    text: String,
    project: Option<String>,
}

/// Puts `new` where `old` is. `old` must be in the note exactly once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub old: String,
    pub new: String,
}

impl NewMemory {
    /// `text` is the Markdown below the title.
    pub fn new(kind: Kind, title: &str, text: &str, project: Option<&str>) -> Result<Self> {
        let title = title.trim();
        if !(1..=MAX_TITLE).contains(&title.chars().count()) || title.contains(char::is_control) {
            return Err(StoreError::InvalidTitle);
        }
        let text = text.replace("\r\n", "\n");
        if text.trim().is_empty() {
            return Err(StoreError::NoText);
        }
        Ok(Self {
            kind,
            title: title.to_owned(),
            text: text.trim_matches('\n').trim_end().to_owned(),
            project: project
                .map(str::trim)
                .filter(|project| !project.is_empty())
                .map(str::to_owned),
        })
    }

    pub(super) fn compose(
        &self,
        id: MemoryId,
        agent: &AgentName,
        time: Timestamp,
        supersedes: Vec<String>,
        disagrees_with: Vec<String>,
    ) -> Result<String> {
        let text = |text: &str| Value::String(text.to_owned());
        let created = Timestamp::from_second(time.as_second()).unwrap_or(time);
        let mut properties = vec![
            ("id", text(&id.to_string())),
            ("memory", text(self.kind.as_str())),
            ("status", text(Status::Active.as_str())),
            ("agent", text(agent.as_str())),
            ("created", text(&created.to_string())),
            ("reviewed", Value::Bool(false)),
        ];
        if let Some(project) = &self.project {
            properties.insert(3, ("project", text(project)));
        }
        for (key, links) in [(SUPERSEDES, supersedes), (DISAGREES_WITH, disagrees_with)] {
            if !links.is_empty() {
                let links = links.into_iter().map(Value::String).collect();
                properties.push((key, Value::List(links)));
            }
        }
        let changes: Vec<_> = properties
            .into_iter()
            .map(|(key, value)| set(key, value))
            .collect();
        let body = format!("\n# {}\n\n{}\n", self.title, self.text);
        with_properties(&body, &changes)
    }

    pub(super) fn file_name(&self) -> Result<FileName, vault::NameError> {
        let mut name = String::new();
        for word in self
            .title
            .split(|c: char| c.is_whitespace() || r#"<>:"/\|?*#^[]"#.contains(c))
            .filter(|word| !word.is_empty())
        {
            if name.len() + word.len() >= MAX_NAME_BYTES {
                break;
            }
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
        }
        let name = name.trim_start_matches('.').trim_end_matches(['.', ' ']);
        FileName::parse(&format!("{name}.md"))
            .ok()
            .filter(|_| !name.is_empty())
            .map_or_else(|| FileName::parse(&format!("{FALLBACK_NAME}.md")), Ok)
    }
}

pub(super) fn set(key: &str, value: Value) -> PropertyChange {
    PropertyChange::Set {
        key: key.to_owned(),
        value,
    }
}

pub(super) fn set_status(status: Status) -> PropertyChange {
    set("status", Value::String(status.as_str().to_owned()))
}

pub(super) fn set_unreviewed() -> PropertyChange {
    set("reviewed", Value::Bool(false))
}

pub(super) fn set_reviewed() -> PropertyChange {
    PropertyChange::Remove {
        key: "reviewed".to_owned(),
    }
}

/// Without the property when there are no links.
pub(super) fn set_links(key: &str, links: Vec<String>) -> PropertyChange {
    match links.is_empty() {
        true => PropertyChange::Remove {
            key: key.to_owned(),
        },
        false => set(
            key,
            Value::List(links.into_iter().map(Value::String).collect()),
        ),
    }
}

/// The text of a file, without the byte order mark that belongs to its encoding.
pub(super) fn text_of(file: &str) -> &str {
    file.strip_prefix(BYTE_ORDER_MARK).unwrap_or(file)
}

pub(super) fn with_properties(file: &str, changes: &[PropertyChange]) -> Result<String> {
    let text = text_of(file);
    let mark = &file[..file.len() - text.len()];
    Ok(format!(
        "{mark}{}",
        patch_frontmatter(text, changes)?.apply(text)
    ))
}

/// Gives `current` the review state, the status and the links to other memories that a change from `before` to `after` made.
pub(super) fn carry_state(before: &str, after: &str, current: &str) -> Result<String> {
    let changes: Vec<_> = ["status", "reviewed", SUPERSEDES, DISAGREES_WITH]
        .into_iter()
        .filter_map(|key| {
            let value = property(after, key);
            (property(before, key) != value).then(|| match value {
                Some(value) => set(key, value),
                None => PropertyChange::Remove {
                    key: key.to_owned(),
                },
            })
        })
        .collect();
    with_properties(current, &changes)
}

fn property(file: &str, key: &str) -> Option<Value> {
    Frontmatter::read(text_of(file))?.get(key).cloned()
}

/// Changes the text below the properties, which agents never write themselves.
pub(super) fn with_edits(file: &str, edits: &[TextEdit]) -> Result<String> {
    let text = text_of(file);
    let start = Frontmatter::read(text).map_or(0, |frontmatter| frontmatter.range().end);
    let (head, body) = file.split_at(file.len() - text.len() + start);
    Ok(format!("{head}{}", replace_passages(body, edits)?))
}

/// Makes the edits one after the other. Each passage has to be in the text exactly once, and the
/// lines keep the endings that they have there.
pub fn replace_passages(text: &str, edits: &[TextEdit]) -> Result<String> {
    let mut body = text.to_owned();
    for edit in edits {
        if edit.old.is_empty() {
            return Err(StoreError::PassageNotFound);
        }
        let lines = edit.old.replace("\r\n", "\n");
        let has_plain_lines = lines.contains('\n') && body.contains(&lines);
        let ending = if has_plain_lines || !body.contains("\r\n") {
            "\n"
        } else {
            "\r\n"
        };
        let old = lines.replace('\n', ending);
        let new = edit.new.replace("\r\n", "\n").replace('\n', ending);
        let mut places = body.match_indices(&old).map(|(at, _)| at);
        let at = places.next().ok_or(StoreError::PassageNotFound)?;
        if places.next().is_some() {
            return Err(StoreError::PassageRepeated);
        }
        body.replace_range(at..at + old.len(), &new);
    }
    Ok(body)
}

/// Refuses a secret that the note did not have.
pub(super) fn check_secrets(before: &str, after: &str) -> Result<()> {
    match secret::added(before, after) {
        Some(kind) => Err(StoreError::Secret(kind)),
        None => Ok(()),
    }
}

/// Accepts a memory over the limit only when the person made it that long.
pub(super) fn check_length(before: &str, after: &str) -> Result<()> {
    let length = after.chars().count();
    if length > MAX_CHARACTERS && length > before.chars().count() {
        return Err(StoreError::TooLong);
    }
    Ok(())
}
