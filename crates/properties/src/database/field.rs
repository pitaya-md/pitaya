use markdown::Value;

use super::{Database, EDITED_KEY, Row, TITLE_KEY};
use crate::{BaseType, ResolvedProperty};

/// What a filter or a sort reads from a row.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Field {
    Title,
    Edited,
    Property {
        key: String,
        /// Absent for a key that starts with `$` and has no meaning here.
        property: Option<ResolvedProperty>,
        base: BaseType,
    },
}

impl Field {
    pub(super) fn new(key: &str, database: &Database) -> Self {
        match key {
            TITLE_KEY => Self::Title,
            EDITED_KEY => Self::Edited,
            key => {
                let property = database.property(key);
                Self::Property {
                    key: key.to_owned(),
                    base: property.map_or(BaseType::Text, |property| {
                        property.base(&database.environment().types)
                    }),
                    property: property.cloned(),
                }
            }
        }
    }

    pub(super) fn base(&self) -> BaseType {
        match self {
            Self::Title => BaseType::Text,
            Self::Edited => BaseType::Number,
            Self::Property { base, .. } => *base,
        }
    }

    /// Runs `read` with the value of the row.
    pub(super) fn with<T>(&self, row: &Row, read: impl FnOnce(Option<&Value>) -> T) -> T {
        match self {
            Self::Title => read(Some(&Value::String(row.title.clone()))),
            Self::Edited => read(Some(&Value::Integer(row.modified))),
            Self::Property { key, .. } => read(row.properties.get(key)),
        }
    }
}
