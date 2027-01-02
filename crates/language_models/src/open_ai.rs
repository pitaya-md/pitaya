use language::tr;
use std::{io::Read, sync::Arc, time::Duration};

use language_model::{
    Answer, Call, Content, Event, Item, Model, ModelError, Original, Output, Provider, Request,
    Usage,
};
use secrets::Secret;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    Credential, CredentialError,
    events::ServerEvents,
    web::{Reply, Web},
};

const ID: &str = "openai";
const COMPANY: &str = "OpenAI";
const ADDRESS: &str = "https://api.openai.com/v1";
/// Requests that use the plan of a person have to put their tools in a group.
const TOOLS: &str = "pitaya";
/// A model can think for minutes without a word.
const LONGEST_THOUGHT: Duration = Duration::from_secs(300);
/// The status of an answer that failed after it began.
const STREAMED: u16 = 200;
const LONGEST_REPLY: u64 = 4 * 1024 * 1024;
/// A key can use many models that do not hold a conversation, and dated copies of those that do.
const OTHER_MODELS: [&str; 10] = [
    "audio",
    "chat",
    "codex",
    "cyber",
    "image",
    "instruct",
    "realtime",
    "search",
    "transcribe",
    "tts",
];

/// The Responses API of OpenAI, with a key or with the plan of a person.
pub struct OpenAi {
    web: Web,
    credential: Arc<dyn Credential>,
}

impl OpenAi {
    pub fn new(credential: Arc<dyn Credential>) -> Self {
        Self::at(ADDRESS, credential)
    }

    /// Another server that speaks the same, for tests.
    pub fn at(address: &str, credential: Arc<dyn Credential>) -> Self {
        Self {
            web: Web::new(address, LONGEST_THOUGHT),
            credential,
        }
    }

    /// Asks with another token once, when the first was not accepted.
    fn send(
        &self,
        ask: impl Fn(&Secret) -> Result<Reply, ureq::Error>,
    ) -> Result<Reply, ModelError> {
        let token = self.credential.token().map_err(credential_error)?;
        let mut reply = ask(&token).map_err(unreachable)?;
        if reply.status == 401 {
            let token = self.credential.renew(&token).map_err(credential_error)?;
            reply = ask(&token).map_err(unreachable)?;
        }
        match reply.status {
            200 => Ok(reply),
            status => Err(refusal(status, reply)),
        }
    }
}

impl Provider for OpenAi {
    fn id(&self) -> &'static str {
        ID
    }

    fn company(&self) -> &'static str {
        COMPANY
    }

    fn models(&self) -> Result<Vec<Model>, ModelError> {
        let reply = self.send(|token| self.web.get("/models", token))?;
        let mut list: ModelList = read(reply)?;
        let named = list.models.into_iter();
        let named = named.filter(|model| model.visibility.as_deref() == Some("list"));
        let mut models: Vec<_> = named
            .map(|model| Model {
                id: model.slug,
                name: model.display_name,
            })
            .collect();
        list.data.retain(|model| holds_conversations(&model.id));
        list.data
            .sort_by_key(|model| std::cmp::Reverse(model.created));
        models.extend(list.data.into_iter().map(|model| Model {
            name: model.id.clone(),
            id: model.id,
        }));
        Ok(models)
    }

    fn ask(&self, request: &Request) -> Result<Answer, ModelError> {
        let body = body(request);
        let reply = self.send(|token| self.web.post("/responses", token, &body))?;
        Ok(Box::new(Stream {
            events: ServerEvents::new(reply.body),
            is_over: false,
        }))
    }
}

/// With the plan of a person, OpenAI refuses fields that it does not support there, so there is
/// nothing here that is not needed.
fn body(request: &Request) -> Value {
    let mut body = json!({
        "model": request.model,
        "instructions": request.instructions,
        "input": request.items.iter().filter_map(input).collect::<Vec<_>>(),
        "store": false,
        "stream": true,
        "prompt_cache_key": request.conversation,
    });
    if !request.tools.is_empty() {
        let tools = request.tools.iter().map(|tool| {
            json!({
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.schema,
                "strict": false,
            })
        });
        body["tools"] = json!([{
            "type": "namespace",
            "name": TOOLS,
            "description": "The notes of the person.",
            "tools": tools.collect::<Vec<_>>(),
        }]);
    }
    body
}

fn input(item: &Item) -> Option<Value> {
    let output = match item {
        Item::Person(text) => return Some(json!({ "role": "user", "content": text })),
        Item::Result { call, text, .. } => {
            return Some(
                json!({ "type": "function_call_output", "call_id": call, "output": text }),
            );
        }
        Item::Model(output) => output,
    };
    let original = output.original.as_ref();
    if let Some(original) = original.filter(|original| original.provider == ID) {
        // OpenAI looks for a thought without its content among the answers that it stored, and it
        // stores none of ours.
        let is_lost = original.value["type"] == "reasoning"
            && !original.value["encrypted_content"].is_string();
        return (!is_lost).then(|| original.value.clone());
    }
    match &output.content {
        Content::Text(text) => Some(json!({ "role": "assistant", "content": text })),
        Content::Call(call) => Some(json!({
            "type": "function_call",
            "namespace": TOOLS,
            "name": call.tool,
            "call_id": call.id,
            "arguments": call.arguments.to_string(),
        })),
        Content::Thought => None,
    }
}

fn holds_conversations(model: &str) -> bool {
    let mut parts = model.split('-');
    let is_dated = |part: &str| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_digit());
    parts.next() == Some("gpt")
        && parts.all(|part| !OTHER_MODELS.contains(&part) && !is_dated(part))
}

/// The list of a plan has `models`, and the one of a key has `data`.
#[derive(Deserialize)]
struct ModelList {
    #[serde(default)]
    models: Vec<PlanModel>,
    #[serde(default)]
    data: Vec<KeyModel>,
}

#[derive(Deserialize)]
struct PlanModel {
    slug: String,
    display_name: String,
    visibility: Option<String>,
}

#[derive(Deserialize)]
struct KeyModel {
    id: String,
    #[serde(default)]
    created: u64,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum StreamEvent {
    #[serde(
        rename = "response.output_text.delta",
        alias = "response.refusal.delta"
    )]
    Text { delta: String },
    #[serde(rename = "response.output_item.done")]
    Item { item: Value },
    #[serde(rename = "response.completed")]
    Completed { response: Finished },
    #[serde(rename = "response.incomplete")]
    Incomplete,
    #[serde(rename = "response.failed")]
    Failed { response: FailedResponse },
    #[serde(rename = "error")]
    Error(Failure),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Finished {
    usage: Option<Tokens>,
}

#[derive(Deserialize)]
struct Tokens {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    input_tokens_details: InputTokens,
}

#[derive(Default, Deserialize)]
struct InputTokens {
    #[serde(default)]
    cached_tokens: u64,
}

#[derive(Deserialize)]
struct FailedResponse {
    error: Option<Failure>,
}

/// Every form of an error that OpenAI answers with.
#[derive(Default, Deserialize)]
struct Failure {
    code: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct FailureReply {
    error: Option<Failure>,
    /// Some refusals come before the request reaches the model.
    detail: Option<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OutputItem {
    Message {
        content: Vec<Part>,
    },
    FunctionCall {
        call_id: String,
        name: String,
        arguments: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Part {
    OutputText {
        text: String,
    },
    Refusal {
        refusal: String,
    },
    #[serde(other)]
    Other,
}

struct Stream {
    events: ServerEvents,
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
        let event = serde_json::from_str(&data).map_err(|_| unknown_answer())?;
        Ok(match event {
            StreamEvent::Text { delta } => Some(Event::Text(delta)),
            StreamEvent::Item { item } => Some(Event::Output(output(item)?)),
            StreamEvent::Completed { response } => {
                let usage = response.usage.map(|tokens| Usage {
                    input: tokens.input_tokens,
                    kept: tokens.input_tokens_details.cached_tokens,
                    output: tokens.output_tokens,
                });
                Some(Event::Finished(usage.unwrap_or_default()))
            }
            StreamEvent::Incomplete => return Err(ModelError::Unfinished),
            StreamEvent::Failed { response } => {
                return Err(failure(STREAMED, response.error.unwrap_or_default()));
            }
            StreamEvent::Error(error) => return Err(failure(STREAMED, error)),
            StreamEvent::Other => None,
        })
    }
}

fn output(item: Value) -> Result<Output, ModelError> {
    let content = match OutputItem::deserialize(&item).map_err(|_| unknown_answer())? {
        OutputItem::Message { content } => {
            let parts = content.into_iter().map(|part| match part {
                Part::OutputText { text } | Part::Refusal { refusal: text } => text,
                Part::Other => String::new(),
            });
            Content::Text(parts.collect())
        }
        OutputItem::FunctionCall {
            call_id,
            name,
            arguments,
        } => Content::Call(Call {
            id: call_id,
            tool: name,
            // Whoever runs the tool tells the model what is wrong with its arguments.
            arguments: serde_json::from_str(&arguments).unwrap_or(Value::String(arguments)),
        }),
        OutputItem::Other => Content::Thought,
    };
    Ok(Output {
        content,
        original: Some(Original {
            provider: ID.to_owned(),
            value: item,
        }),
    })
}

fn read<T: DeserializeOwned>(reply: Reply) -> Result<T, ModelError> {
    let mut text = Vec::new();
    let mut body = reply.body.take(LONGEST_REPLY);
    body.read_to_end(&mut text)
        .map_err(|error| unreachable(error.into()))?;
    serde_json::from_slice(&text).map_err(|_| unknown_answer())
}

fn refusal(status: u16, reply: Reply) -> ModelError {
    let reply = read(reply).unwrap_or(FailureReply {
        error: None,
        detail: None,
    });
    let detail = reply.detail.as_ref().and_then(Value::as_str);
    let error = reply.error.unwrap_or(Failure {
        code: None,
        message: detail.map(str::to_owned),
    });
    failure(status, error)
}

fn failure(status: u16, error: Failure) -> ModelError {
    let code = error.code.as_deref().unwrap_or_default();
    match (code, status) {
        ("context_length_exceeded", _) => ModelError::TooLong,
        ("subscription_sharing_usage_limit_exceeded" | "insufficient_quota", _) => {
            ModelError::LimitReached(COMPANY)
        }
        ("subscription_sharing_user_not_eligible", _) => ModelError::NotAllowed(COMPANY),
        ("rate_limit_exceeded" | "server_error" | "server_is_overloaded", _)
        | (_, 429 | 500..=504) => ModelError::Busy(COMPANY),
        // Its message can repeat a part of the key.
        (_, 401) => ModelError::SignedOut(COMPANY),
        _ => ModelError::Refused {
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
        CredentialError::Unreachable => ModelError::Unreachable {
            company: COMPANY,
            reason: tr!("the sign-in could not be renewed").into(),
        },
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
