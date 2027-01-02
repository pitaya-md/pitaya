use std::{collections::HashMap, ops::Range};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::ReadError;

/// A text in the file, without its escapes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    /// Where its JSON string is, with the quotes.
    pub range: Range<usize>,
}

/// A node with the places of its texts, so that one of them can change and the rest of the file
/// stays as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    /// The whole object.
    pub range: Range<usize>,
    pub says: Says,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Says {
    Text(Written),
    File {
        path: Written,
        /// With its `#`.
        subpath: Option<Written>,
    },
    Link(Written),
    Group {
        label: Option<Written>,
        /// The path of a picture.
        background: Option<Written>,
    },
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct File<'a> {
    #[serde(borrow)]
    nodes: Vec<&'a RawValue>,
}

impl Written {
    fn read(source: &str, value: &RawValue) -> Option<Self> {
        Some(Self {
            text: serde_json::from_str(value.get()).ok()?,
            range: range_in(source, value),
        })
    }

    /// The JSON string for another text in its place.
    pub fn with(&self, text: &str) -> String {
        serde_json::Value::from(text).to_string()
    }
}

/// Every node of a canvas that says something, in the order of the file.
pub fn cards(source: &str) -> Result<Vec<Card>, ReadError> {
    if source.trim().is_empty() {
        return Ok(Vec::new());
    }
    let file: File<'_> = serde_json::from_str(source)?;
    let cards = file.nodes.into_iter();
    Ok(cards.filter_map(|node| read_card(source, node)).collect())
}

fn read_card(source: &str, node: &RawValue) -> Option<Card> {
    let fields: HashMap<String, &RawValue> = serde_json::from_str(node.get()).ok()?;
    let read = |key: &str| Written::read(source, fields.get(key)?);
    let says = match read("type")?.text.as_str() {
        "text" => Says::Text(read("text")?),
        "file" => Says::File {
            path: read("file")?,
            subpath: read("subpath"),
        },
        "link" => Says::Link(read("url")?),
        "group" => Says::Group {
            label: read("label"),
            background: read("background"),
        },
        _ => return None,
    };
    Some(Card {
        id: read("id")?.text,
        range: range_in(source, node),
        says,
    })
}

/// A raw value is a part of the text that it was read from.
pub(crate) fn range_in(source: &str, value: &RawValue) -> Range<usize> {
    let text = value.get();
    let start = text.as_ptr().addr() - source.as_ptr().addr();
    start..start + text.len()
}
