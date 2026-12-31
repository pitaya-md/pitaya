use memory::recall::{Budget, Request, Statuses};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{kind, kind_names};
use crate::{Call, Effect, ToolError, tool::Tool};

const USUAL_TOKENS: usize = 1_000;
const MOST_TOKENS: usize = 8_000;

pub(crate) struct Recall;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    #[serde(default)]
    query: String,
    project: Option<String>,
    #[serde(default)]
    kinds: Vec<String>,
    #[serde(default)]
    include_superseded: bool,
    max_tokens: Option<usize>,
}

impl Tool for Recall {
    type Input = Input;

    const NAME: &'static str = "recall";
    const TITLE: &'static str = "Recall from memory";
    const DESCRIPTION: &'static str = "Finds short passages in memories and in the notes the user \
        shared, best first, each with its path. Without a query it gives the briefing for a new \
        session: preferences, active decisions, then the rest.";
    const EFFECT: Effect = Effect::Reads;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Key words with synonyms, in the user's language and in English."
                },
                "project": {
                    "type": "string",
                    "description": "Leaves out the memories of other projects."
                },
                "kinds": {
                    "type": "array",
                    "items": { "type": "string", "enum": kind_names() },
                    "description": "Only memories of these kinds, and no plain notes."
                },
                "include_superseded": {
                    "type": "boolean",
                    "description": "Also memories that are no longer true."
                },
                "max_tokens": {
                    "type": "integer",
                    "minimum": Budget::MIN.tokens(),
                    "maximum": MOST_TOKENS,
                    "default": USUAL_TOKENS
                }
            },
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let tokens = input.max_tokens.unwrap_or(USUAL_TOKENS).min(MOST_TOKENS);
        let budget = Budget::new(tokens).unwrap_or(Budget::MIN);
        let recall = &mut call.toolbox.recall;
        let is_briefing =
            input.query.trim().is_empty() && input.kinds.is_empty() && !input.include_superseded;
        let answer = if is_briefing {
            recall.briefing(&call.access, input.project.as_deref(), budget)?
        } else {
            let request = Request {
                project: input.project,
                kinds: input
                    .kinds
                    .iter()
                    .map(|name| kind(name))
                    .collect::<Result<_, _>>()?,
                statuses: if input.include_superseded {
                    Statuses::Any
                } else {
                    Statuses::Active
                },
                ..Request::new(input.query, budget)
            };
            recall.recall(&call.access, &request)?
        };
        call.shows(&answer.passages);
        Ok(answer.text)
    }
}
