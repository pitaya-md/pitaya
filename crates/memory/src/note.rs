use language::tr;
use std::{fmt, sync::Arc};

use jiff::Timestamp;
use markdown::{Document, Frontmatter, Value};
use uuid::Uuid;

use crate::AgentId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MemoryId(Uuid);

impl MemoryId {
    /// Ids sort by the time they were made.
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }

    pub fn parse(text: &str) -> Option<Self> {
        Uuid::try_parse(text).ok().map(Self)
    }
}

impl fmt::Display for MemoryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(formatter)
    }
}

macro_rules! names {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            pub fn parse(text: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|name| name.as_str() == text)
            }
        }
    };
}

names!(Kind {
    Decision = "decision",
    Preference = "preference",
    Fact = "fact",
    Procedure = "procedure",
});

names!(Status {
    Active = "active",
    Superseded = "superseded",
});

/// The name an agent gives itself. It is shown to people and is not proof of who wrote.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentName(Arc<str>);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", tr!("an agent name has 1 to {MAX_AGENT_NAME} visible characters"))]
pub struct InvalidAgentName;

const MAX_AGENT_NAME: usize = 64;

impl AgentName {
    pub fn parse(text: &str) -> Result<Self, InvalidAgentName> {
        let name = text.trim();
        let length = name.chars().count();
        if (1..=MAX_AGENT_NAME).contains(&length) && !name.chars().any(char::is_control) {
            Ok(Self(name.into()))
        } else {
            Err(InvalidAgentName)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&AgentId> for AgentName {
    fn from(id: &AgentId) -> Self {
        Self(id.as_str().into())
    }
}

/// The properties of a memory, read from its note. The text stays in the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryNote {
    pub id: MemoryId,
    pub kind: Kind,
    pub status: Status,
    /// The first heading, or nothing when the note has none.
    pub title: Option<String>,
    pub project: Option<String>,
    pub agent: Option<AgentName>,
    pub created: Option<Timestamp>,
    pub is_reviewed: bool,
    /// Links as written, such as `[[Old decision]]`.
    pub supersedes: Vec<String>,
    /// Links to memories that say otherwise, until the person decides which one is true.
    pub disagrees_with: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotAMemory {
    #[error("{}", tr!("the note cannot be parsed"))]
    Unreadable,
    #[error("{}", tr!("the note has no valid `{name}` property", name = .0))]
    Property(&'static str),
}

impl MemoryNote {
    pub fn read(source: &str) -> Result<Self, NotAMemory> {
        let document = Document::parse(source).map_err(|_| NotAMemory::Unreadable)?;
        let frontmatter = document.frontmatter().ok_or(NotAMemory::Property("id"))?;
        if frontmatter.properties().is_err() {
            return Err(NotAMemory::Unreadable);
        }
        let status = match text(frontmatter, "status") {
            Some(status) => Status::parse(status).ok_or(NotAMemory::Property("status"))?,
            None => Status::Active,
        };
        Ok(Self {
            id: text(frontmatter, "id")
                .and_then(MemoryId::parse)
                .ok_or(NotAMemory::Property("id"))?,
            kind: text(frontmatter, "memory")
                .and_then(Kind::parse)
                .ok_or(NotAMemory::Property("memory"))?,
            status,
            title: document
                .headings()
                .next()
                .map(|heading| source[heading.resolve(heading.text)].to_owned()),
            project: text(frontmatter, "project").map(str::to_owned),
            agent: text(frontmatter, "agent").and_then(|name| AgentName::parse(name).ok()),
            created: text(frontmatter, "created").and_then(|time| time.parse().ok()),
            is_reviewed: frontmatter.get("reviewed") != Some(&Value::Bool(false)),
            supersedes: frontmatter.string_list("supersedes"),
            disagrees_with: frontmatter.string_list("disagrees_with"),
        })
    }
}

fn text<'a>(frontmatter: &'a Frontmatter, key: &str) -> Option<&'a str> {
    match frontmatter.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const ID: &str = "0198f1c2-7d0a-7c3e-9b1d-3f4f5a6b7c8d";

    #[test]
    fn reads_the_documented_format() {
        let source = format!(
            "---\nid: {ID}\nmemory: decision\nstatus: superseded\nproject: pitaya\n\
             agent: claude-code\ncreated: 2026-12-24T16:30:00Z\nreviewed: false\n\
             supersedes:\n  - \"[[Old]]\"\nmine: kept\n---\n\n# The editor uses GPUI\n\nText\n"
        );
        let note = MemoryNote::read(&source).unwrap();
        assert_eq!(note.id.to_string(), ID);
        assert_eq!(
            (note.kind, note.status),
            (Kind::Decision, Status::Superseded)
        );
        assert_eq!(note.title.as_deref(), Some("The editor uses GPUI"));
        assert_eq!(note.project.as_deref(), Some("pitaya"));
        assert_eq!(note.agent, AgentName::parse("claude-code").ok());
        assert_eq!(note.created, "2026-12-24T16:30:00Z".parse().ok());
        assert_eq!(note.supersedes, ["[[Old]]"]);
        assert!(!note.is_reviewed);
    }

    #[test]
    fn other_notes_are_not_memories() {
        for (source, property) in [
            ("# Diary\n".to_owned(), "id"),
            ("---\nid: 7\nmemory: fact\n---\n".to_owned(), "id"),
            (format!("---\nid: {ID}\n---\n"), "memory"),
            (
                format!("---\nid: {ID}\nmemory: fact\nstatus: gone\n---\n"),
                "status",
            ),
        ] {
            assert_eq!(
                MemoryNote::read(&source),
                Err(NotAMemory::Property(property))
            );
        }
    }
}
