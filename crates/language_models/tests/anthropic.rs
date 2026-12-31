//! Anthropic against a server on this computer that answers with fixed text.

#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod server;

use std::sync::Arc;

use language_model::{
    Call, Content, Event, Item, Model, ModelError, Output, Provider, Request, Tool, Usage,
};
use language_models::{Anthropic, ApiKey, Credential, KeptKey};
use pretty_assertions::assert_eq;
use secrets::MemorySecrets;
use serde_json::{Value, json};
use server::{events, server};

const KEY: &str = "sk-ant-of-the-person";

fn key() -> Arc<dyn Credential> {
    Arc::new(ApiKey::new(KEY).unwrap())
}

fn request(items: Vec<Item>) -> Request {
    Request {
        model: "claude-opus-5-6".to_owned(),
        instructions: "You are Pip.".to_owned(),
        items,
        tools: vec![Tool {
            name: "read".to_owned(),
            description: "Reads a note".to_owned(),
            schema: json!({ "type": "object" }),
        }],
        conversation: "c1".to_owned(),
    }
}

fn person(text: &str) -> Item {
    Item::Person(text.to_owned())
}

fn outputs(events: impl Iterator<Item = Result<Event, ModelError>>) -> Vec<Item> {
    events
        .filter_map(|event| match event.unwrap() {
            Event::Output(output) => Some(Item::Model(output)),
            _ => None,
        })
        .collect()
}

fn begun() -> Value {
    json!({ "type": "message_start", "message": { "usage": {
        "input_tokens": 10, "cache_creation_input_tokens": 20,
        "cache_read_input_tokens": 60, "output_tokens": 1,
    } } })
}

fn block(index: u8, start: &Value, deltas: &[Value]) -> Vec<Value> {
    let begin = json!({ "type": "content_block_start", "index": index, "content_block": start });
    let end = json!({ "type": "content_block_stop", "index": index });
    let deltas = deltas
        .iter()
        .map(|delta| json!({ "type": "content_block_delta", "index": index, "delta": delta }));
    [begin].into_iter().chain(deltas).chain([end]).collect()
}

fn ended(reason: &str) -> Vec<Value> {
    vec![
        json!({
            "type": "message_delta", "delta": { "stop_reason": reason },
            "usage": { "output_tokens": 7 },
        }),
        json!({ "type": "message_stop" }),
    ]
}

fn thought() -> Vec<Value> {
    let start = json!({ "type": "thinking", "thinking": "", "signature": "" });
    let signature = json!({ "type": "signature_delta", "signature": "zzz" });
    block(0, &start, &[signature])
}

fn call(index: u8, id: &str, pieces: &[&str]) -> Vec<Value> {
    let start = json!({ "type": "tool_use", "id": id, "name": "read", "input": {} });
    let pieces = pieces
        .iter()
        .map(|piece| json!({ "type": "input_json_delta", "partial_json": piece }));
    block(index, &start, &pieces.collect::<Vec<_>>())
}

fn text(index: u8, pieces: &[&str]) -> Vec<Value> {
    let pieces = pieces
        .iter()
        .map(|piece| json!({ "type": "text_delta", "text": piece }));
    let start = json!({ "type": "text", "text": "" });
    block(index, &start, &pieces.collect::<Vec<_>>())
}

fn answer(parts: Vec<Vec<Value>>) -> (&'static str, String) {
    let ping = json!({ "type": "ping" });
    let parts = [vec![begun(), ping]].into_iter().chain(parts);
    ("200 OK", events(&parts.flatten().collect::<Vec<_>>()))
}

#[test]
fn a_conversation_goes_on_after_the_calls_of_tools() {
    let first = answer(vec![
        thought(),
        call(1, "toolu_1", &["{\"path\":", "\"Sleep.md\"}"]),
        call(2, "toolu_2", &[]),
        ended("tool_use"),
    ]);
    let last = answer(vec![text(0, &["You sleep ", "well."]), ended("end_turn")]);
    let (address, server) = server(vec![first, last]);
    let provider = Anthropic::at(&address, key());
    let mut items = vec![person("How do I sleep?")];
    items.extend(outputs(provider.ask(&request(items.clone())).unwrap()));
    let Item::Model(Output {
        content: Content::Call(asked),
        ..
    }) = &items[2]
    else {
        panic!("no call: {items:?}");
    };
    let expected = Call {
        id: "toolu_1".to_owned(),
        tool: "read".to_owned(),
        arguments: json!({ "path": "Sleep.md" }),
    };
    assert_eq!(asked, &expected);
    let result = |call: &str, text: &str, worked| Item::Result {
        call: call.to_owned(),
        text: text.to_owned(),
        worked,
    };
    items.push(result("toolu_1", "Eight hours.", true));
    items.push(result("toolu_2", "No path.", false));
    let second = provider.ask(&request(items)).unwrap();
    let second: Vec<_> = second.map(Result::unwrap).collect();
    assert_eq!(second[1], Event::Text("well.".to_owned()));
    let usage = Usage {
        input: 90,
        kept: 60,
        output: 7,
    };
    assert_eq!(second[3], Event::Finished(usage));

    let received = server.join().unwrap();
    let headers = &received[0].headers;
    assert_eq!(headers["authorization"], format!("Bearer {KEY}"));
    assert_eq!(headers["anthropic-version"], "2026-10-21");
    let kept = json!({ "type": "ephemeral" });
    assert_eq!(
        received[1].body,
        json!({
            "model": "claude-opus-5-6",
            "max_tokens": 64_000,
            "stream": true,
            "system": [{ "type": "text", "text": "You are Pip.", "cache_control": kept }],
            "cache_control": kept,
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": "medium" },
            "tools": [{
                "name": "read",
                "description": "Reads a note",
                "input_schema": { "type": "object" },
            }],
            "messages": [
                { "role": "user", "content": [{ "type": "text", "text": "How do I sleep?" }] },
                { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "", "signature": "zzz" },
                    {
                        "type": "tool_use", "id": "toolu_1", "name": "read",
                        "input": { "path": "Sleep.md" },
                    },
                    { "type": "tool_use", "id": "toolu_2", "name": "read", "input": {} },
                ] },
                { "role": "user", "content": [
                    {
                        "type": "tool_result", "tool_use_id": "toolu_1",
                        "content": "Eight hours.", "is_error": false,
                    },
                    {
                        "type": "tool_result", "tool_use_id": "toolu_2",
                        "content": "No path.", "is_error": true,
                    },
                ] },
            ],
        })
    );
}

/// Anthropic refuses a request that ends with the model, and a thought whose past has changed.
#[test]
fn after_half_an_answer_each_request_begins_like_the_one_before() {
    let whole = || answer(vec![thought(), text(1, &["Well."]), ended("end_turn")]);
    let (address, server) = server(vec![whole(), whole()]);
    let provider = Anthropic::at(&address, key());
    let half = Output {
        content: Content::Text("You".to_owned()),
        original: None,
    };
    let mut items = vec![person("How do I sleep?"), Item::Model(half)];
    items.extend(outputs(provider.ask(&request(items.clone())).unwrap()));
    items.push(person("Why?"));
    outputs(provider.ask(&request(items)).unwrap());
    let received = server.join().unwrap();
    let messages = |place: usize| received[place].body["messages"].as_array().unwrap();
    let (before, after) = (messages(0), messages(1));
    assert_eq!(before.last().unwrap()["role"], "user");
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(after.len(), before.len() + 2);
}

#[test]
fn a_refusal_says_what_the_person_can_do() {
    let error = |kind: &str, message: &str| {
        json!({ "type": "error", "error": { "type": kind, "message": message } }).to_string()
    };
    let limit = json!({ "error": {
        "type": "rate_limit_error",
        "details": { "error_code": "enforced_spend_limit_reached" },
    } });
    let invalid = || {
        (
            "400 Bad Request",
            error("invalid_request_error", "No credit"),
        )
    };
    let window = || {
        let model = json!({
            "id": "claude-opus-5-6", "display_name": "Claude Opus 5.6", "max_input_tokens": 100,
        });
        ("200 OK", model.to_string())
    };
    let count = |tokens: u64| ("200 OK", json!({ "input_tokens": tokens }).to_string());
    let overloaded = json!({ "type": "error", "error": { "type": "overloaded_error" } });
    let (address, server) = server(vec![
        ("401 Unauthorized", error("authentication_error", KEY)),
        ("429 Too Many Requests", limit.to_string()),
        ("529 Overloaded", "<html>".to_owned()),
        invalid(),
        window(),
        count(50),
        invalid(),
        window(),
        count(101),
        answer(vec![text(0, &["You"]), ended("refusal")]),
        answer(vec![text(0, &["You"]), ended("max_tokens")]),
        answer(vec![
            call(0, "toolu_1", &["{\"path\":"]),
            ended("max_tokens"),
        ]),
        answer(vec![vec![overloaded]]),
        answer(vec![text(0, &["You"])]),
    ]);
    let provider = Anthropic::at(&address, key());
    let request = request(vec![person("How do I sleep?")]);
    let refused = || provider.ask(&request).err().unwrap();
    assert_eq!(refused(), ModelError::KeyRefused("Anthropic"));
    assert_eq!(refused(), ModelError::LimitReached("Anthropic"));
    assert!(refused().is_temporary());
    assert_eq!(refused().to_string(), "Anthropic: No credit");
    assert_eq!(refused(), ModelError::TooLong);
    let last = || provider.ask(&request).unwrap().last().unwrap().err();
    assert_eq!(last(), Some(ModelError::Declined("Anthropic")));
    assert_eq!(last(), Some(ModelError::Unfinished));
    assert_eq!(last(), Some(ModelError::Unfinished));
    assert_eq!(last(), Some(ModelError::Busy("Anthropic")));
    assert_eq!(last(), Some(ModelError::Unfinished));
    server.join().unwrap();
}

#[test]
fn a_key_is_kept_once_anthropic_accepts_it() {
    let model = |id: &str, line: &str, adaptive: bool| {
        json!({
            "id": id, "display_name": id.to_uppercase(), "line": line,
            "capabilities": {
                "thinking": { "types": { "adaptive": { "supported": adaptive } } },
                "effort": { "medium": { "supported": true } },
            },
        })
    };
    let list = json!({ "data": [
        model("fable", "fable", true),
        model("haiku", "haiku", true),
        model("new-opus", "opus", true),
        model("opus", "opus", true),
        model("old", "haiku", false),
    ] });
    let (address, server) = server(vec![
        ("401 Unauthorized", String::new()),
        ("200 OK", list.to_string()),
    ]);
    let secrets = Arc::new(MemorySecrets::default());
    let key = Arc::new(KeptKey::of_anthropic(secrets.clone()));
    let provider = Anthropic::at(&address, key.clone());
    let begin = || key.begin(ApiKey::new(KEY).unwrap(), || provider.models());
    let at_next_start = || KeptKey::of_anthropic(secrets.clone()).is_there().unwrap();
    assert_eq!(begin(), Err(ModelError::KeyRefused("Anthropic")));
    assert!(!key.is_there().unwrap() && !at_next_start());
    let models = ["new-opus", "fable", "haiku", "opus"].map(|id| Model {
        id: id.to_owned(),
        name: id.to_uppercase(),
    });
    assert_eq!(begin().unwrap(), models);
    assert!(key.is_there().unwrap() && at_next_start());
    key.remove().unwrap();
    assert_eq!(provider.models(), Err(ModelError::SignedOut("Anthropic")));
    assert!(!at_next_start());
    server.join().unwrap();
}
