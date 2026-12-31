use serde::Deserialize;
use serde_json::{Value, json};
use vault::VaultPath;

use super::{reason, reason_schema};
use crate::{Call, Effect, ToolError, tool::Tool};

pub(crate) struct SuggestNote;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    path: VaultPath,
    text: String,
    reason: Option<String>,
}

impl Tool for SuggestNote {
    type Input = Input;

    const NAME: &'static str = "suggest_note";
    const TITLE: &'static str = "Suggest a new note";
    const DESCRIPTION: &'static str = "Proposes a new note in a folder that the user shared. It \
        does not exist until the user accepts.";
    const EFFECT: Effect = Effect::Suggests;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Ends in .md." },
                "text": { "type": "string" },
                "reason": reason_schema()
            },
            "required": ["path", "text"],
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let store = &call.toolbox.store;
        store.suggest_note(
            &call.access,
            &input.path,
            &input.text,
            reason(input.reason)?,
        )?;
        Ok(format!(
            "Suggested. {} is created only if the user accepts.",
            input.path
        ))
    }
}
