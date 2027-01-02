use language::tr;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The id of a page, a block or a database. It is safe in an address and as the name of a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Id(String);

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("this is not an id of Notion"))]
pub struct InvalidId;

impl Id {
    /// Takes an id with or without dashes.
    pub fn parse(text: &str) -> Option<Self> {
        let id: String = text.chars().filter(|character| *character != '-').collect();
        let is_id = id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        is_id.then(|| Self(id.to_ascii_lowercase()))
    }

    /// The id of an object that Notion sent.
    pub(crate) fn of(object: &Value) -> Option<Self> {
        Self::parse(object["id"].as_str()?)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for Id {
    type Error = InvalidId;

    fn try_from(text: String) -> Result<Self, InvalidId> {
        Self::parse(&text).ok_or(InvalidId)
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0
    }
}
