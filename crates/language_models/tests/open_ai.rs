//! OpenAI against a server on this computer that answers with fixed text.

#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod server;

use std::sync::Arc;

use language_model::{
    Call, Content, Event, Item, Model, ModelError, Output, Provider, Request, Tool, Usage,
};
use language_models::{ApiKey, Credential, CredentialError, OpenAi};
use pretty_assertions::assert_eq;
use secrets::Secret;
use serde_json::{Value, json};
use server::{events, server};

const KEY: &str = "sk-of-the-person";

fn request(items: Vec<Item>) -> Request {
    Request {
        model: "gpt-6.2-sol".to_owned(),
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

fn key() -> Arc<dyn Credential> {
    Arc::new(ApiKey::new(KEY).unwrap())
}

fn completed() -> Value {
    json!({ "type": "response.completed", "response": { "usage": {
        "input_tokens": 90, "output_tokens": 7, "input_tokens_details": { "cached_tokens": 64 },
    } } })
}

#[test]
fn a_conversation_goes_on_after_the_call_of_a_tool() {
    let thought = json!({ "type": "reasoning", "id": "rs_1", "encrypted_content": "zzz" });
    let lost = json!({ "type": "reasoning", "id": "rs_0", "encrypted_content": null });
    let call = json!({
        "type": "function_call", "id": "fc_1", "call_id": "call_1", "namespace": "pitaya",
        "name": "read", "arguments": "{\"path\":\"Sleep.md\"}",
    });
    let text = json!({
        "type": "message", "role": "assistant", "phase": "final_answer",
        "content": [{ "type": "output_text", "text": "You sleep well." }],
    });
    let (address, server) = server(vec![
        (
            "200 OK",
            events(&[
                json!({ "type": "response.created", "response": {} }),
                json!({ "type": "response.output_item.done", "item": lost }),
                json!({ "type": "response.output_item.done", "item": thought }),
                json!({ "type": "response.output_item.done", "item": call }),
                completed(),
            ]),
        ),
        (
            "200 OK",
            events(&[
                json!({ "type": "response.output_text.delta", "delta": "You sleep " }),
                json!({ "type": "response.output_text.delta", "delta": "well." }),
                json!({ "type": "response.output_item.done", "item": text }),
                completed(),
            ]),
        ),
    ]);
    let provider = OpenAi::at(&address, key());
    let mut items = vec![Item::Person("How do I sleep?".to_owned())];
    let first = provider.ask(&request(items.clone())).unwrap();
    for event in first {
        if let Event::Output(output) = event.unwrap() {
            items.push(Item::Model(output));
        }
    }
    let Item::Model(Output {
        content: Content::Call(asked),
        ..
    }) = &items[3]
    else {
        panic!("no call: {items:?}");
    };
    let expected = Call {
        id: "call_1".to_owned(),
        tool: "read".to_owned(),
        arguments: json!({ "path": "Sleep.md" }),
    };
    assert_eq!(asked, &expected);
    items.push(Item::Result {
        call: "call_1".to_owned(),
        text: "Eight hours.".to_owned(),
        worked: true,
    });
    let second: Vec<_> = provider
        .ask(&request(items))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(second[1], Event::Text("well.".to_owned()));
    let usage = Usage {
        input: 90,
        kept: 64,
        output: 7,
    };
    assert_eq!(second[3], Event::Finished(usage));

    let received = server.join().unwrap();
    assert_eq!(
        received[0].headers["authorization"],
        format!("Bearer {KEY}")
    );
    assert_eq!(
        received[1].body,
        json!({
            "model": "gpt-6.2-sol",
            "instructions": "You are Pip.",
            "input": [
                { "role": "user", "content": "How do I sleep?" },
                thought,
                call,
                { "type": "function_call_output", "call_id": "call_1", "output": "Eight hours." },
            ],
            "tools": [{
                "type": "namespace",
                "name": "pitaya",
                "description": "The notes of the person.",
                "tools": [{
                    "type": "function",
                    "name": "read",
                    "description": "Reads a note",
                    "parameters": { "type": "object" },
                    "strict": false,
                }],
            }],
            "store": false,
            "stream": true,
            "prompt_cache_key": "c1",
        })
    );
}

/// Has one more token than the server accepts.
struct Renewed;

impl Credential for Renewed {
    fn token(&self) -> Result<Secret, CredentialError> {
        Ok(Secret::new("old".to_owned()))
    }

    fn renew(&self, refused: &Secret) -> Result<Secret, CredentialError> {
        assert_eq!(refused.expose(), "old");
        Ok(Secret::new("new".to_owned()))
    }
}

#[test]
fn a_refusal_says_what_the_person_can_do() {
    let repeats_key = json!({ "error": { "code": "invalid_api_key", "message": KEY } }).to_string();
    let limit = json!({ "error": { "code": "subscription_sharing_usage_limit_exceeded" } });
    let text = json!({ "type": "response.output_text.delta", "delta": "You" });
    let (address, server) = server(vec![
        ("401 Unauthorized", repeats_key.clone()),
        ("401 Unauthorized", repeats_key),
        ("200 OK", events(&[completed()])),
        ("429 Too Many Requests", limit.to_string()),
        (
            "403 Forbidden",
            json!({ "detail": "Not in this region" }).to_string(),
        ),
        ("503 Service Unavailable", "<html>".to_owned()),
        ("200 OK", events(&[text])),
    ]);
    let request = request(Vec::new());
    let provider = OpenAi::at(&address, key());
    let refused = |provider: &OpenAi| provider.ask(&request).err().unwrap();
    assert_eq!(refused(&provider), ModelError::SignedOut("OpenAI"));
    assert!(
        OpenAi::at(&address, Arc::new(Renewed))
            .ask(&request)
            .is_ok()
    );
    assert_eq!(refused(&provider), ModelError::LimitReached("OpenAI"));
    assert_eq!(refused(&provider).to_string(), "OpenAI: Not in this region");
    assert!(refused(&provider).is_temporary());
    let cut: Vec<_> = provider.ask(&request).unwrap().collect();
    assert_eq!(cut[1..], [Err(ModelError::Unfinished)]);
    assert_eq!(
        server.join().unwrap()[2].headers["authorization"],
        "Bearer new"
    );
}

#[test]
fn only_models_that_hold_a_conversation_are_offered() {
    let plan = json!({ "models": [
        { "slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list" },
        { "slug": "inner", "display_name": "Inner", "visibility": "hide" },
    ] });
    let key_list = json!({ "object": "list", "data": [
        { "id": "gpt-6-luna", "created": 1 },
        { "id": "gpt-6.2-sol", "created": 2 },
        { "id": "gpt-6.2-sol-2026-10-01", "created": 3 },
        { "id": "gpt-realtime", "created": 4 },
        { "id": "text-embedding-3-small", "created": 5 },
    ] });
    let (address, server) = server(vec![
        ("200 OK", plan.to_string()),
        ("200 OK", key_list.to_string()),
    ]);
    let provider = OpenAi::at(&address, key());
    let model = |id: &str, name: &str| Model {
        id: id.to_owned(),
        name: name.to_owned(),
    };
    assert_eq!(
        provider.models().unwrap(),
        [model("gpt-6.2-sol", "GPT-6.2 Sol")]
    );
    let models = [("gpt-6.2-sol", "gpt-6.2-sol"), ("gpt-6-luna", "gpt-6-luna")];
    assert_eq!(
        provider.models().unwrap(),
        models.map(|(id, name)| model(id, name))
    );
    server.join().unwrap();
}
