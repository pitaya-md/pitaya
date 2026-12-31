use serde::Deserialize;
use serde_json::{Value, json};
use vault::VaultPath;

use crate::{Call, Effect, ToolError, tool::Tool};

pub(crate) struct Retire;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    path: VaultPath,
}

impl Tool for Retire {
    type Input = Input;

    const NAME: &'static str = "retire";
    const TITLE: &'static str = "Retire a memory";
    const DESCRIPTION: &'static str = "Marks a memory as no longer true when nothing takes its \
        place. The note stays.";
    const EFFECT: Effect = Effect::WritesMemory;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": { "path": { "type": "string" } },
            "required": ["path"],
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let memory = call.memory_at(&input.path)?;
        let store = &call.toolbox.store;
        let written = store.retire(&call.access, memory)?;
        Ok(format!("Retired {}", written.path))
    }
}
