use serde::Deserialize;
use serde_json::{Value, json};
use vault::VaultPath;

use crate::{Call, Effect, ToolError, tool::Tool};

const USUAL_TOKENS: usize = 4_000;
const MOST_TOKENS: usize = 20_000;

pub(crate) struct Read;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    path: VaultPath,
    heading: Option<String>,
    max_tokens: Option<usize>,
}

impl Tool for Read {
    type Input = Input;

    const NAME: &'static str = "read";
    const TITLE: &'static str = "Read a section";
    const DESCRIPTION: &'static str = "Gives the exact text of one section of a memory or shared \
        note. Use it when a passage from `recall` is not enough, or before an edit.";
    const EFFECT: Effect = Effect::Reads;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "As `recall` gives it, without the line." },
                "heading": {
                    "type": "string",
                    "description": "Such as `Storage` or `Design > Storage`. Without it, the text \
                        before the first heading, or the whole note when it starts with a heading."
                },
                "max_tokens": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MOST_TOKENS,
                    "default": USUAL_TOKENS
                }
            },
            "required": ["path"],
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let most = input.max_tokens.unwrap_or(USUAL_TOKENS).min(MOST_TOKENS);
        let heading = input.heading.as_deref();
        let recall = &mut call.toolbox.recall;
        let answer = recall.read_section(&call.access, &input.path, heading)?;
        if answer.tokens > most {
            return Err(ToolError::TooLong {
                tokens: answer.tokens,
            });
        }
        call.shows(&answer.passages);
        Ok(answer.text)
    }
}
