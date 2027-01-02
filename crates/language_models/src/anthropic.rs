use language::tr;
use std::{io::Read, sync::Arc, time::Duration};

use language_model::{
    Answer, Call, Content, Event, Item, Model, ModelError, Original, Output, Provider, Request,
    Usage,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    Credential, CredentialError,
    events::ServerEvents,
    web::{Reply, Web},
};

const ID: &str = "anthropic";
const COMPANY: &str = "Anthropic";
const ADDRESS: &str = "https://api.anthropic.com/v1";
const VERSION: (&str, &str) = ("anthropic-version", "2026-10-21");
/// A model can think for minutes without a word.
const LONGEST_THOUGHT: Duration = Duration::from_secs(300);
/// Thoughts and the answer. Every model that Pitaya offers takes this much.
const MOST_TOKENS: u32 = 64_000;
const LONGEST_REPLY: u64 = 4 * 1024 * 1024;
/// Its models answer well for their price.
const BEST_LINE: &str = "opus";
/// A model does not go on from a text of its own that has no end, so the person asks for more.
const GO_ON: &str = "Go on.";

/// The Messages API of Anthropic, with a key.
pub struct Anthropic {
    web: Web,
    credential: Arc<dyn Credential>,
}

impl Anthropic {
    pub fn new(credential: Arc<dyn Credential>) -> Self {
        Self::at(ADDRESS, credential)
    }

    /// Another server that speaks the same, for tests.
    pub fn at(address: &str, credential: Arc<dyn Credential>) -> Self {
        Self {
            web: Web::new(address, LONGEST_THOUGHT).version(VERSION.0, VERSION.1),
            credential,
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ModelError> {
        let token = self.credential.token().map_err(credential_error)?;
        read(accepted(self.web.get(path, &token))?)
    }

    fn post(&self, path: &str, body: &Value) -> Result<Reply, ModelError> {
        let token = self.credential.token().map_err(credential_error)?;
        accepted(self.web.post(path, &token, body))
    }

    /// Only the words of a refusal say that a conversation is too long, and they can change.
    fn is_too_long(&self, request: &Request) -> Result<bool, ModelError> {
        let model: ModelInfo = self.get(&format!("/models/{}", request.model))?;
        let count: Count = read(self.post("/messages/count_tokens", &prompt(request))?)?;
        Ok(model
            .max_input_tokens
            .is_some_and(|most| count.input_tokens > most))
    }
}

impl Provider for Anthropic {
    fn id(&self) -> &'static str {
        ID
    }

    fn company(&self) -> &'static str {
        COMPANY
    }

    /// The newest first, as Anthropic lists them, but for the one that begins.
    fn models(&self) -> Result<Vec<Model>, ModelError> {
        let list: ModelList = self.get("/models?limit=1000&lifecycle%5B%5D=active")?;
        let mut models = list.data;
        models.retain(ModelInfo::thinks_by_itself);
        let is_best = |model: &ModelInfo| model.line.as_deref() == Some(BEST_LINE);
        if let Some(best) = models.iter().position(is_best) {
            models[..=best].rotate_right(1);
        }
        let models = models.into_iter().map(|model| Model {
            id: model.id,
            name: model.display_name,
        });
        Ok(models.collect())
    }

    fn ask(&self, request: &Request) -> Result<Answer, ModelError> {
        let mut body = prompt(request);
        body["stream"] = true.into();
        body["max_tokens"] = MOST_TOKENS.into();
        let reply = match self.post("/messages", &body) {
            Err(error @ ModelError::Refused { .. }) => {
                let is_too_long = self.is_too_long(request).unwrap_or(false);
                return Err(if is_too_long {
                    ModelError::TooLong
                } else {
                    error
                });
            }
            reply => reply?,
        };
        Ok(Box::new(Stream {
            events: ServerEvents::new(reply.body),
            block: None,
            usage: Usage::default(),
            is_over: false,
        }))
    }
}

/// What the model reads. Everything before the last message stays the same in the next request, so
/// that Anthropic can keep it, and because it refuses a thought whose past has changed.
fn prompt(request: &Request) -> Value {
    let kept = json!({ "type": "ephemeral" });
    let mut body = json!({
        "model": request.model,
        "system": [{ "type": "text", "text": request.instructions, "cache_control": kept }],
        "messages": messages(&request.items),
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": "medium" },
        "cache_control": kept,
    });
    if !request.tools.is_empty() {
        let tools = request.tools.iter().map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.schema,
            })
        });
        body["tools"] = tools.collect();
    }
    body
}

/// The two sides take turns, and one message has all that a side says in its turn.
fn messages(items: &[Item]) -> Vec<Value> {
    let mut turns: Vec<(&str, Vec<Value>)> = Vec::new();
    let mut add = |role, block| match turns.last_mut() {
        Some((last, blocks)) if *last == role => blocks.push(block),
        _ => turns.push((role, vec![block])),
    };
    for (place, item) in items.iter().enumerate() {
        match item {
            Item::Person(text) => add("user", text_block(text)),
            Item::Result { call, text, worked } => add(
                "user",
                json!({
                    "type": "tool_result",
                    "tool_use_id": call,
                    "content": text,
                    "is_error": !worked,
                }),
            ),
            Item::Model(output) => {
                if let Some(block) = block(output) {
                    add("assistant", block);
                }
                let goes_on = match items.get(place + 1) {
                    None => true,
                    Some(Item::Model(next)) => next.original.is_some(),
                    Some(_) => false,
                };
                // The answer after it knows this request, so it comes again in each one that follows.
                if output.original.is_none() && goes_on {
                    add("user", text_block(GO_ON));
                }
            }
        }
    }
    let turns = turns.into_iter();
    turns
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect()
}

fn block(output: &Output) -> Option<Value> {
    let original = output.original.as_ref();
    if output.content == Content::Text(String::new()) {
        return None;
    }
    if let Some(original) = original.filter(|original| original.provider == ID) {
        return Some(original.value.clone());
    }
    match &output.content {
        Content::Text(text) => Some(text_block(text)),
        Content::Call(call) => Some(json!({
            "type": "tool_use",
            "id": call.id,
            "name": call.tool,
            "input": if call.arguments.is_object() { call.arguments.clone() } else { json!({}) },
        })),
        Content::Thought => None,
    }
}

fn text_block(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<ModelInfo>,
}

#[derive(Deserialize)]
struct ModelInfo {
    id: String,
    display_name: String,
    line: Option<String>,
    max_input_tokens: Option<u64>,
    #[serde(default)]
    capabilities: Value,
}

impl ModelInfo {
    /// Older models need a number of tokens for their thoughts instead.
    fn thinks_by_itself(&self) -> bool {
        self.capabilities["thinking"]["types"]["adaptive"]["supported"] == true
            && self.capabilities["effort"]["medium"]["supported"] == true
    }
}

#[derive(Deserialize)]
struct Count {
    input_tokens: u64,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum StreamEvent {
    MessageStart {
        message: Begun,
    },
    ContentBlockStart {
        content_block: Value,
    },
    ContentBlockDelta {
        delta: Delta,
    },
    ContentBlockStop,
    MessageDelta {
        delta: End,
        #[serde(default)]
        usage: Tokens,
    },
    MessageStop,
    Error {
        error: Failure,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Begun {
    #[serde(default)]
    usage: Tokens,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Delta {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "input_json_delta")]
    Arguments { partial_json: String },
    #[serde(rename = "thinking_delta")]
    Thinking { thinking: String },
    #[serde(rename = "signature_delta")]
    Signature { signature: String },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct End {
    stop_reason: Option<String>,
}

/// The counts of the whole answer so far.
#[derive(Default, Deserialize)]
struct Tokens {
    input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[derive(Default, Deserialize)]
struct Failure {
    #[serde(default, rename = "type")]
    kind: String,
    message: Option<String>,
    #[serde(default)]
    details: Value,
}

#[derive(Default, Deserialize)]
struct FailureReply {
    #[serde(default)]
    error: Failure,
}

/// A part of the answer while it grows. A call comes as pieces of JSON.
struct Block {
    value: Value,
    arguments: String,
}

struct Stream {
    events: ServerEvents,
    block: Option<Block>,
    usage: Usage,
    is_over: bool,
}

impl Iterator for Stream {
    type Item = Result<Event, ModelError>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.is_over {
            let step = self.step();
            self.is_over = matches!(step, Err(_) | Ok(Some(Event::Finished(_))));
            if let Some(step) = step.transpose() {
                return Some(step);
            }
        }
        None
    }
}

impl Stream {
    /// Nothing when the next event is not for us.
    fn step(&mut self) -> Result<Option<Event>, ModelError> {
        let data = self
            .events
            .next()
            .map_err(|error| unreachable(error.into()))?;
        let data = data.ok_or(ModelError::Unfinished)?;
        match serde_json::from_str(&data).map_err(|_| unknown_answer())? {
            StreamEvent::MessageStart { message } => self.count(&message.usage),
            StreamEvent::ContentBlockStart { content_block } => {
                self.block = Some(Block {
                    value: content_block,
                    arguments: String::new(),
                });
            }
            StreamEvent::ContentBlockDelta { delta } => {
                let block = self.block.as_mut().ok_or_else(unknown_answer)?;
                return Ok(block.grow(delta).map(Event::Text));
            }
            StreamEvent::ContentBlockStop => {
                let block = self.block.take().ok_or_else(unknown_answer)?;
                return Ok(Some(Event::Output(block.finish()?)));
            }
            StreamEvent::MessageDelta { delta, usage } => {
                self.count(&usage);
                match delta.stop_reason.as_deref() {
                    Some("end_turn" | "tool_use" | "stop_sequence") | None => {}
                    Some("refusal") => return Err(ModelError::Declined(COMPANY)),
                    Some("model_context_window_exceeded") => return Err(ModelError::TooLong),
                    Some(_) => return Err(ModelError::Unfinished),
                }
            }
            StreamEvent::MessageStop => return Ok(Some(Event::Finished(self.usage))),
            StreamEvent::Error { error } => return Err(failure(None, error)),
            StreamEvent::Other => {}
        }
        Ok(None)
    }

    fn count(&mut self, tokens: &Tokens) {
        if let Some(new) = tokens.input_tokens {
            let kept = tokens.cache_read_input_tokens.unwrap_or(0);
            self.usage.input = new + kept + tokens.cache_creation_input_tokens.unwrap_or(0);
            self.usage.kept = kept;
        }
        self.usage.output = tokens.output_tokens.unwrap_or(self.usage.output);
    }
}

impl Block {
    /// Gives the text that the person can see now.
    fn grow(&mut self, delta: Delta) -> Option<String> {
        let (field, more) = match delta {
            Delta::Text { text } => {
                append(&mut self.value["text"], &text);
                return Some(text);
            }
            Delta::Arguments { partial_json } => {
                self.arguments.push_str(&partial_json);
                return None;
            }
            Delta::Thinking { thinking } => ("thinking", thinking),
            Delta::Signature { signature } => ("signature", signature),
            Delta::Other => return None,
        };
        append(&mut self.value[field], &more);
        None
    }

    fn finish(mut self) -> Result<Output, ModelError> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let content = match self.value["type"].as_str() {
            Some("text") => Content::Text(text(&self.value["text"]).ok_or_else(unknown_answer)?),
            Some("tool_use") => {
                if !self.arguments.is_empty() {
                    // The answer can reach its longest length in the middle of a call.
                    self.value["input"] = serde_json::from_str(&self.arguments)
                        .map_err(|_| ModelError::Unfinished)?;
                }
                Content::Call(Call {
                    id: text(&self.value["id"]).ok_or_else(unknown_answer)?,
                    tool: text(&self.value["name"]).ok_or_else(unknown_answer)?,
                    arguments: self.value["input"].clone(),
                })
            }
            _ => Content::Thought,
        };
        Ok(Output {
            content,
            original: Some(Original {
                provider: ID.to_owned(),
                value: self.value,
            }),
        })
    }
}

fn append(value: &mut Value, more: &str) {
    match value {
        Value::String(text) => text.push_str(more),
        _ => *value = more.into(),
    }
}

fn read<T: DeserializeOwned>(reply: Reply) -> Result<T, ModelError> {
    let mut text = Vec::new();
    let mut body = reply.body.take(LONGEST_REPLY);
    body.read_to_end(&mut text)
        .map_err(|error| unreachable(error.into()))?;
    serde_json::from_slice(&text).map_err(|_| unknown_answer())
}

fn accepted(reply: Result<Reply, ureq::Error>) -> Result<Reply, ModelError> {
    let reply = reply.map_err(unreachable)?;
    match reply.status {
        200 => Ok(reply),
        status => {
            let reply: FailureReply = read(reply).unwrap_or_default();
            Err(failure(Some(status), reply.error))
        }
    }
}

/// An answer that failed after it began has no status.
fn failure(status: Option<u16>, error: Failure) -> ModelError {
    if error.details["error_code"] == "enforced_spend_limit_reached" {
        return ModelError::LimitReached(COMPANY);
    }
    match (error.kind.as_str(), status.unwrap_or_default()) {
        // Its message can repeat a part of the key.
        ("authentication_error", _) | (_, 401) => ModelError::KeyRefused(COMPANY),
        ("billing_error", _) | (_, 402) => ModelError::LimitReached(COMPANY),
        ("request_too_large", _) | (_, 413) => ModelError::TooLong,
        ("rate_limit_error" | "api_error" | "timeout_error" | "overloaded_error", _)
        | (_, 429 | 500..) => ModelError::Busy(COMPANY),
        (_, status) => ModelError::Refused {
            company: COMPANY,
            reason: error
                .message
                .unwrap_or_else(|| tr!("it answered with the status {status}")),
        },
    }
}

fn credential_error(error: CredentialError) -> ModelError {
    match error {
        CredentialError::SignedOut => ModelError::SignedOut(COMPANY),
        CredentialError::Unreadable => ModelError::AccountUnreadable,
        CredentialError::Unreachable => unreachable(ureq::Error::ConnectionFailed),
    }
}

fn unreachable(error: ureq::Error) -> ModelError {
    ModelError::Unreachable {
        company: COMPANY,
        reason: error.to_string(),
    }
}

fn unknown_answer() -> ModelError {
    ModelError::Refused {
        company: COMPANY,
        reason: tr!("its answer has a form that this version of Pitaya does not know").into(),
    }
}
