use agent_tools::{Definition, Effect, ToolError, Toolbox};
use serde_json::{Value, json};

use crate::message::Failure;

/// An agent that lost its access gets no tools.
pub(crate) fn list(toolbox: &Toolbox) -> Value {
    let tools: Vec<_> = match toolbox.definitions() {
        Ok(tools) => tools.map(describe).collect(),
        Err(error) => {
            log::warn!("the agent gets no tools: {error}");
            Vec::new()
        }
    };
    json!({ "tools": tools })
}

fn describe(tool: &Definition) -> Value {
    json!({
        "name": tool.name,
        "title": tool.title,
        "description": tool.description,
        "inputSchema": tool.schema(),
        "annotations": {
            "readOnlyHint": tool.effect == Effect::Reads,
            "destructiveHint": false,
            "openWorldHint": false,
        },
    })
}

/// What the agent can correct comes back as a result, because clients keep protocol errors from the
/// model.
pub(crate) fn call(toolbox: &mut Toolbox, params: &Value) -> Result<Value, Failure> {
    let name = params["name"]
        .as_str()
        .ok_or_else(|| Failure::invalid_params("the call names no tool"))?;
    let arguments = match &params["arguments"] {
        Value::Null => json!({}),
        arguments => arguments.clone(),
    };
    let (text, is_error) = match toolbox.call(name, arguments) {
        Ok(text) => (text, false),
        Err(error @ ToolError::Unknown(_)) => {
            return Err(Failure::invalid_params(error.to_string()));
        }
        Err(error) => (error.to_string(), true),
    };
    Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
}
