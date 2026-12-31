use serde::Deserialize;
use serde_json::{Value, json};
use vault::VaultPath;

use super::{Edit, edits_schema, reason, reason_schema, text_edits};
use crate::{Call, Effect, ToolError, tool::Tool};

pub(crate) struct Suggest;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    path: VaultPath,
    edits: Vec<Edit>,
    reason: Option<String>,
}

impl Tool for Suggest {
    type Input = Input;

    const NAME: &'static str = "suggest";
    const TITLE: &'static str = "Suggest a change to a note";
    const DESCRIPTION: &'static str = "Proposes edits to a note that the user shared. The note \
        stays as it is until the user accepts.";
    const EFFECT: Effect = Effect::Suggests;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string" },
                "edits": edits_schema(),
                "reason": reason_schema()
            },
            "required": ["path", "edits"],
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let edits = text_edits(input.edits);
        let store = &call.toolbox.store;
        store.suggest(&call.access, &input.path, &edits, reason(input.reason)?)?;
        Ok(format!(
            "Suggested. {} changes only if the user accepts.",
            input.path
        ))
    }
}
