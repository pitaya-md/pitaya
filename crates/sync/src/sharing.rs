//! Who may open which part of a shared vault, as its managers write it down. What that means for one
//! member is an [`Access`](crate::Access), which only the server works out.

use language::tr;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{AccessLevel, UserId, text::nfc, wire::Listing};

pub(crate) const COMMENTS: &str = ".pitaya/comments/";

/// Members who get access together.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub member_ids: Vec<UserId>,
}

/// The rule for one file, or for everything below a folder when `path` ends with `/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRule {
    pub path: String,
    /// Whether only the members in `entries` have access. Otherwise they get at least what they
    /// have there, and everyone else what their role gives them.
    pub restricted: bool,
    pub entries: Vec<RuleEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleEntry {
    #[serde(flatten)]
    pub principal: Principal,
    pub level: AccessLevel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "principal_type",
    content = "principal_id",
    rename_all = "lowercase"
)]
pub enum Principal {
    User(UserId),
    Group(String),
}

/// What a guest may open from the start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Grant {
    /// Like the one of a [`PathRule`].
    pub path: String,
    pub can_write: bool,
}

impl PathRule {
    /// A rule that changes nothing, which is how the server is told to forget one.
    pub fn none(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            restricted: false,
            entries: Vec::new(),
        }
    }

    pub fn is_none(&self) -> bool {
        !self.restricted && self.entries.is_empty()
    }

    /// Whether someone gets more access with this rule than with `before`.
    pub fn opens_more_than(&self, before: &Self) -> bool {
        let is_more = |entry: &RuleEntry| {
            let mut known = before.entries.iter();
            known
                .find(|known| known.principal == entry.principal)
                .is_none_or(|known| known.level < entry.level)
        };
        (before.restricted && !self.restricted) || self.entries.iter().any(is_more)
    }

    /// Gives `principal` this access here, or takes away what the rule gives it.
    pub fn set(&mut self, principal: &Principal, level: Option<AccessLevel>) {
        let known = self
            .entries
            .iter_mut()
            .find(|entry| entry.principal == *principal);
        match (known, level) {
            (Some(entry), Some(level)) => entry.level = level,
            (Some(_), None) => self.entries.retain(|entry| entry.principal != *principal),
            (None, Some(level)) => self.entries.push(RuleEntry {
                principal: principal.clone(),
                level,
            }),
            (None, None) => {}
        }
    }

    /// Like [`PathRule::set`], but who has more here keeps it.
    pub fn open_to(&mut self, principal: &Principal, level: AccessLevel) {
        let mut entries = self.entries.iter();
        let known = entries.find(|entry| entry.principal == *principal);
        let level = known.map_or(level, |known| known.level.max(level));
        self.set(principal, Some(level));
    }

    /// The same rule for the comments of these notes. The server treats them as any other file, and
    /// they quote the notes, so without it everyone in the vault can read them.
    pub fn for_comments(&self) -> Self {
        Self {
            path: comments_path(&self.path),
            ..self.clone()
        }
    }

    pub fn is_for_comments(&self) -> bool {
        self.path.starts_with(COMMENTS)
    }

    /// Whether both say the same, in any order.
    pub fn is_same(&self, other: &Self) -> bool {
        let has_all = |left: &Self, right: &Self| {
            let mut entries = left.entries.iter();
            entries.all(|entry| right.entries.contains(entry))
        };
        (&self.path, self.restricted) == (&other.path, other.restricted)
            && has_all(self, other)
            && has_all(other, self)
    }
}

impl Grant {
    pub fn for_comments(&self) -> Self {
        Self {
            path: comments_path(&self.path),
            can_write: self.can_write,
        }
    }
}

fn comments_path(path: &str) -> String {
    let end = if path.ends_with('/') { "" } else { ".json" };
    format!("{COMMENTS}{path}{end}")
}

/// The path of the notes whose comments are at `path`.
pub fn notes_path(path: &str) -> Option<&str> {
    let notes = path.strip_prefix(COMMENTS)?;
    if notes.ends_with('/') {
        Some(notes)
    } else {
        notes.strip_suffix(".json")
    }
}

/// The rules of comments whose notes have none.
fn forgotten_comment_rules(rules: &Listing<PathRule>) -> impl Iterator<Item = &PathRule> {
    let comments = rules.items.iter().filter(|rule| rule.is_for_comments());
    comments.filter(|rule| {
        let notes = notes_path(&rule.path).map(|path| rule_at(rules, path));
        notes.is_some_and(|notes| notes.is_ok_and(|notes| notes.is_none()))
    })
}

/// The restrictions of comments whose notes have none. They can still protect versions of deleted
/// comments, so only a person decides that they go.
pub fn leftover_comment_rules(rules: &Listing<PathRule>) -> Vec<PathRule> {
    let forgotten = forgotten_comment_rules(rules);
    forgotten.filter(|rule| rule.restricted).cloned().collect()
}

/// The rules to set so that the comments have the rules of their notes. Paths with a rule in doubt
/// are left out, and so are [`leftover_comment_rules`].
pub fn missing_comment_rules(rules: &Listing<PathRule>) -> Vec<PathRule> {
    let forgotten = forgotten_comment_rules(rules).filter(|rule| !rule.restricted);
    let mut missing: Vec<_> = forgotten
        .map(|rule| PathRule::none(rule.path.clone()))
        .collect();
    let notes = rules.items.iter().filter(|rule| !rule.is_for_comments());
    let expected = notes.map(PathRule::for_comments);
    missing.extend(expected.filter(|expected| {
        rule_at(rules, &expected.path).is_ok_and(|known| !known.is_same(expected))
    }));
    missing
}

/// The server has a rule for this path that cannot be told for sure.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("the server has an access rule for this path that this version cannot read"))]
pub struct UnclearRule;

/// The rule of exactly this path, or [`PathRule::none`]. Taking a rule that is only hard to find for
/// none would open what it closes.
pub fn rule_at(rules: &Listing<PathRule>, path: &str) -> Result<PathRule, UnclearRule> {
    if let Some(rule) = rules.items.iter().find(|rule| rule.path == path) {
        return Ok(rule.clone());
    }
    let is_same = |other: &str| other.is_empty() || nfc(other) == nfc(path);
    let mut unread = rules.rejected.iter().map(|rejected| rejected.key.as_str());
    let mut others = rules.items.iter().map(|rule| rule.path.as_str());
    if unread.any(is_same) || others.any(is_same) {
        return Err(UnclearRule);
    }
    Ok(PathRule::none(path))
}

/// The folder nearest to `path` that is only open to the people in its rule.
pub fn restricted_folder<'a>(rules: &'a [PathRule], path: &str) -> Option<&'a PathRule> {
    let above = rules.iter().filter(|rule| {
        rule.restricted
            && rule.path.ends_with('/')
            && rule.path != path
            && path.starts_with(&rule.path)
    });
    above.max_by_key(|rule| rule.path.len())
}
