use serde::{Deserialize, Serialize};

use crate::{SyncPath, sharing::COMMENTS, text::nfc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessLevel {
    None,
    View,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Editor,
    Viewer,
    Guest,
    #[serde(other)]
    Unknown,
}

/// Applies to one file, or to everything below a folder when `path` ends with `/`. The rule and the
/// file may spell the same name with different Unicode normalization.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessRule {
    pub path: String,
    pub level: AccessLevel,
}

/// What the signed-in user may do in a vault. The deepest matching rule wins over `Limited::base`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    Full,
    Limited {
        base: AccessLevel,
        rules: Vec<AccessRule>,
    },
}

impl Role {
    /// Whether it changes who shares the vault, and always has all of it.
    pub fn is_manager(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

impl Access {
    /// What to assume while the server cannot say. It never allows a write.
    pub const READ_ONLY: Self = Self::Limited {
        base: AccessLevel::View,
        rules: Vec::new(),
    };

    /// Returns `None` for a role this version does not know.
    pub fn for_role(role: Role) -> Option<Self> {
        let base = match role {
            Role::Owner | Role::Admin => return Some(Self::Full),
            Role::Editor => AccessLevel::Edit,
            Role::Viewer => AccessLevel::View,
            Role::Guest => AccessLevel::None,
            Role::Unknown => return None,
        };
        Some(Self::Limited {
            base,
            rules: Vec::new(),
        })
    }

    /// Whether nothing in the vault is closed to the user, so that what they do not see is not there.
    pub fn sees_everything(&self) -> bool {
        match self {
            Self::Full => true,
            Self::Limited { base, rules } => {
                let mut levels = rules.iter().map(|rule| rule.level).chain([*base]);
                levels.all(|level| level != AccessLevel::None)
            }
        }
    }

    /// The comments of a note are never more open than the note, whatever the server says.
    pub fn level(&self, path: &SyncPath) -> AccessLevel {
        let level = self.level_of(path.as_str());
        let sidecar = path.as_str().strip_prefix(COMMENTS);
        match sidecar.and_then(|sidecar| sidecar.strip_suffix(".json")) {
            Some(note) => level.min(self.level_of(note)),
            None => level,
        }
    }

    fn level_of(&self, path: &str) -> AccessLevel {
        match self {
            Self::Full => AccessLevel::Edit,
            Self::Limited { base, rules } => {
                let path = nfc(path);
                rules
                    .iter()
                    .rev()
                    .map(|rule| (nfc(&rule.path), rule.level))
                    .filter(|(rule, _)| rule_matches(rule, &path))
                    .max_by_key(|(rule, _)| rule.len())
                    .map_or(*base, |(_, level)| level)
            }
        }
    }

    pub fn can_read(&self, path: &SyncPath) -> bool {
        self.level(path) >= AccessLevel::View
    }

    pub fn can_write(&self, path: &SyncPath) -> bool {
        self.level(path) >= AccessLevel::Edit
    }
}

fn rule_matches(rule: &str, path: &str) -> bool {
    if rule.ends_with('/') {
        path.starts_with(rule)
    } else {
        path == rule
    }
}
