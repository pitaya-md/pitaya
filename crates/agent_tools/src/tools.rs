mod read;
mod recall;
mod remember;
mod retire;
mod revise;
mod suggest;
mod suggest_note;

use memory::{
    Kind,
    store::{MAX_REASON, Reason, TextEdit},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Definition, ToolError};

pub(crate) const ALL: &[Definition] = &[
    Definition::of::<recall::Recall>(),
    Definition::of::<read::Read>(),
    Definition::of::<remember::Remember>(),
    Definition::of::<revise::Revise>(),
    Definition::of::<retire::Retire>(),
    Definition::of::<suggest::Suggest>(),
    Definition::of::<suggest_note::SuggestNote>(),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    old: String,
    new: String,
}

impl From<Edit> for TextEdit {
    fn from(edit: Edit) -> Self {
        Self {
            old: edit.old,
            new: edit.new,
        }
    }
}

fn text_edits(edits: Vec<Edit>) -> Vec<TextEdit> {
    edits.into_iter().map(TextEdit::from).collect()
}

fn reason(text: Option<String>) -> Result<Option<Reason>, ToolError> {
    Ok(text.as_deref().map(Reason::parse).transpose()?)
}

fn reason_schema() -> Value {
    json!({
        "type": "string",
        "maxLength": MAX_REASON,
        "description": "One short sentence for the user on why."
    })
}

fn edits_schema() -> Value {
    json!({
        "type": "array",
        "minItems": 1,
        "description": "Applied in order. `old` is exact text that is in the note once.",
        "items": {
            "type": "object",
            "properties": { "old": { "type": "string" }, "new": { "type": "string" } },
            "required": ["old", "new"],
            "additionalProperties": false
        }
    })
}

fn kind_names() -> Vec<&'static str> {
    Kind::ALL.iter().map(|kind| kind.as_str()).collect()
}

fn kind(name: &str) -> Result<Kind, ToolError> {
    Kind::parse(name).ok_or_else(|| {
        ToolError::Arguments(format!("a kind is one of {}", kind_names().join(", ")))
    })
}
