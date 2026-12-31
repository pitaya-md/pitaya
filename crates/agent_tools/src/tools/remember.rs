use memory::{
    recall::{Answer, Draft},
    store::{NewMemory, StoreError, Verdict},
};
use serde::Deserialize;
use serde_json::{Value, json};
use vault::VaultPath;

use super::{kind, kind_names};
use crate::{Call, Effect, ToolError, tool::Tool};

pub(crate) struct Remember;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    kind: String,
    title: String,
    text: String,
    project: Option<String>,
    #[serde(default)]
    replaces: Vec<VaultPath>,
    #[serde(default)]
    different_from: Vec<VaultPath>,
    #[serde(default)]
    disagrees_with: Vec<VaultPath>,
}

impl Tool for Remember {
    type Input = Input;

    const NAME: &'static str = "remember";
    const TITLE: &'static str = "Store a memory";
    const DESCRIPTION: &'static str = "Stores one new memory, which the user reviews later. When \
        similar memories exist it stores nothing and lists them for you to decide.";
    const EFFECT: Effect = Effect::WritesMemory;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": kind_names() },
                "title": {
                    "type": "string",
                    "description": "One line that says the memory itself, such as `The editor uses GPUI`."
                },
                "text": { "type": "string", "description": "Short Markdown: the reason, the limits." },
                "project": {
                    "type": "string",
                    "description": "Leave it out for what applies everywhere."
                },
                "replaces": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Paths of memories that this one makes untrue."
                },
                "different_from": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Paths of similar memories that stay true."
                },
                "disagrees_with": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Paths of memories that cannot be true together with this one, \
                        when you cannot tell which one is. The user decides."
                }
            },
            "required": ["kind", "title", "text"],
            "additionalProperties": false
        })
    }

    fn run(call: &mut Call<'_>, input: Input) -> Result<String, ToolError> {
        let project = input.project.as_deref();
        let memory = NewMemory::new(kind(&input.kind)?, &input.title, &input.text, project)?;
        let replaced = call.memories_at(&input.replaces)?;
        let different = call.memories_at(&input.different_from)?;
        let disputed = call.memories_at(&input.disagrees_with)?;
        let verdicts: Vec<Verdict> = (replaced.into_iter().map(Verdict::Superseded))
            .chain(different.into_iter().map(Verdict::Different))
            .chain(disputed.into_iter().map(Verdict::Disagrees))
            .collect();
        let draft = Draft {
            title: &input.title,
            text: &input.text,
            project,
        };
        let similar = call.toolbox.recall.similar(&call.access, &draft)?;
        let ids: Vec<_> = similar.iter().map(|similar| similar.memory.id).collect();
        let store = &call.toolbox.store;
        match store.create(&call.access, &memory, &ids, &verdicts) {
            Ok(written) => Ok(format!("Stored as {}", written.path)),
            Err(StoreError::Unanswered(unanswered)) => {
                let passages = similar
                    .into_iter()
                    .filter(|similar| unanswered.contains(&similar.memory.id))
                    .map(|similar| similar.passage);
                let answer = Answer::of(passages.collect());
                call.shows(&answer.passages);
                Err(ToolError::Similar(format!("\n\n{}", answer.text)))
            }
            Err(error) => Err(error.into()),
        }
    }
}
