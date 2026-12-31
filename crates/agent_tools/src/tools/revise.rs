use serde::Deserialize;
use serde_json::{Value, json};
use vault::VaultPath;

use super::{Edit, edits_schema, text_edits};
use crate::{Call, Effect, ToolError, tool::Tool};

pub(crate) struct Revise;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    path: VaultPath,
    edits: Vec<Edit>,
}

impl Tool for Revise {
    type Input = Input;

    const NAME: &'static str = "revise";
    const TITLE: &'static str = "Change a memory";
    const DESCRIPTION: &'static str = "Edits the text of a memory that is still about the same \
        thing. When it is no longer true, use `remember` with `replaces`.";
    const EFFECT: Effect = Effect::WritesMemory;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": { "path": { "type": "string" }, "edits": edits_schema() },
            "required": ["path", "edits"],
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let memory = call.memory_at(&input.path)?;
        let edits = text_edits(input.edits);
        let store = &call.toolbox.store;
        let written = store.update(&call.access, memory, &edits)?;
        Ok(format!("Changed {}", written.path))
    }
}
