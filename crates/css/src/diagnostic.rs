use std::sync::Arc;

use cssparser::{BasicParseErrorKind, ParseError, ParseErrorKind, SourceLocation};
use thiserror::Error;

/// A position in a stylesheet. Lines and columns start at 1; columns count UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Location {
    pub sheet: Arc<str>,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Error)]
#[error("{}:{}:{}: {issue}", location.sheet, location.line, location.column)]
pub struct Diagnostic {
    pub location: Location,
    pub issue: Issue,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Error)]
#[non_exhaustive]
pub enum Issue {
    #[error("invalid syntax near `{0}`")]
    InvalidSyntax(Box<str>),
    #[error("property `{0}` is not supported")]
    UnsupportedProperty(Box<str>),
    #[error("`{property}` does not support the value `{value}`")]
    UnsupportedValue { property: Box<str>, value: Box<str> },
    #[error("invalid selector `{0}`")]
    InvalidSelector(Box<str>),
    #[error("selector `{selector}` uses `{feature}`, which is not supported")]
    UnsupportedSelector {
        selector: Box<str>,
        feature: Box<str>,
    },
    #[error("selector `{0}` is too expensive to match")]
    SelectorTooComplex(Box<str>),
    #[error("`@{0}` is not supported")]
    UnsupportedAtRule(Box<str>),
    #[error("media condition `{0}` is not supported")]
    UnsupportedMediaCondition(Box<str>),
    #[error("rules skipped because `@supports {0}` is not met")]
    UnmetSupports(Box<str>),
    #[error("blocks are nested too deeply")]
    NestedTooDeeply,
    #[error("`{property}` uses `{variable}`, which is not defined")]
    UndefinedVariable {
        property: Box<str>,
        variable: Box<str>,
    },
    #[error("variables refer to each other in a cycle: {0}")]
    VariableCycle(Box<str>),
    #[error("`{0}` expands to too much text")]
    ExpansionTooLarge(Box<str>),
}

pub(crate) type Parse<T> = Result<T, ParseError<Issue>>;

pub(crate) fn issue_from(error: ParseError<Issue>, source: &str) -> Issue {
    match error.kind {
        ParseErrorKind::Custom(issue) => issue,
        ParseErrorKind::Basic(BasicParseErrorKind::TooManyNestedBlocks) => Issue::NestedTooDeeply,
        ParseErrorKind::Basic(_) => Issue::InvalidSyntax(excerpt(source)),
    }
}

pub(crate) fn excerpt(source: &str) -> Box<str> {
    const LIMIT: usize = 160;
    let mut text = String::new();
    for word in source.split_ascii_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        for character in word.chars() {
            if text.len() >= LIMIT {
                text.push('…');
                return text.into();
            }
            text.push(character);
        }
    }
    text.into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Position {
    line: u32,
    column: u32,
}

impl Position {
    pub(crate) fn in_sheet(self, sheet: &Arc<str>) -> Location {
        Location {
            sheet: sheet.clone(),
            line: self.line,
            column: self.column,
        }
    }
}

impl From<SourceLocation> for Position {
    fn from(location: SourceLocation) -> Self {
        Self {
            line: location.line + 1,
            column: location.column,
        }
    }
}
