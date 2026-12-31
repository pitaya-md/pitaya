#![allow(clippy::unwrap_used)]

use agent_tools::{Toolbox, join};
use memory::{
    AgentId, Grant,
    store::{connect, turn_on},
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use vault::Vault;

fn exchange(lines: &[Value]) -> Vec<Value> {
    let folder = tempfile::tempdir().unwrap();
    let (app, _) = Vault::open(folder.path()).unwrap();
    turn_on(&app).unwrap();
    let agent = AgentId::parse("codex").unwrap();
    connect(&app, &agent, &Grant::default()).unwrap();
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let mut output = Vec::new();
    let tools = Toolbox::new(join(folder.path(), &agent).unwrap(), agent);
    mcp_server::serve(input.as_bytes(), &mut output, tools).unwrap();
    let output = String::from_utf8(output).unwrap();
    output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn request(id: u32, method: &str, mut params: Value, version: Option<&str>) -> Value {
    if let Some(version) = version {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientInfo": { "name": "new-agent", "version": "1" },
            "io.modelcontextprotocol/clientCapabilities": {},
        });
    }
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

fn remember(title: &str) -> Value {
    let memory = json!({ "kind": "fact", "title": title, "text": "Line one.\nLine two." });
    json!({ "name": "remember", "arguments": memory })
}

#[test]
fn speaks_the_stateless_revision() {
    let now = Some("2026-07-28");
    let answers = exchange(&[
        request(1, "server/discover", json!({}), now),
        request(2, "tools/list", json!({}), now),
        request(3, "tools/call", remember("Zebras are striped"), now),
        request(
            4,
            "tools/call",
            json!({ "name": "recall", "arguments": { "query": "zebras" } }),
            now,
        ),
        request(
            5,
            "tools/call",
            json!({ "name": "recall", "arguments": { "quary": "" } }),
            now,
        ),
        request(6, "tools/call", json!({ "name": "delete" }), now),
        request(7, "tools/list", json!({}), Some("1900-01-01")),
        request(8, "tools/list", json!({}), None),
    ]);
    assert_eq!(answers.len(), 8);
    assert_eq!(
        answers[0]["result"]["supportedVersions"],
        json!(["2026-07-28"])
    );
    assert!(
        answers[..5]
            .iter()
            .all(|answer| answer["result"]["resultType"] == "complete")
    );
    assert!(
        answers[..2]
            .iter()
            .all(|answer| answer["result"]["ttlMs"].is_number())
    );
    let recalled = answers[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(recalled.contains("by codex"), "{recalled}");
    assert_eq!(answers[4]["result"]["isError"], true);
    assert_eq!(answers[5]["error"]["code"], -32602);
    assert_eq!(answers[6]["error"]["code"], -32022);
    assert_eq!(
        answers[6]["error"]["data"]["supported"],
        json!(["2026-07-28"])
    );
    assert_eq!(answers[7]["error"]["code"], -32602);
}

#[test]
fn speaks_the_revisions_with_a_handshake() {
    let client = json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": { "name": "old-agent", "version": "1" }
    });
    let answers = exchange(&[
        request(1, "initialize", client, None),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        request(2, "tools/list", json!({}), None),
        request(3, "tools/call", remember("Zebras are striped"), None),
        request(4, "tools/call", json!({ "name": "recall" }), None),
        request(5, "resources/list", json!({}), None),
    ]);
    let ids: Vec<_> = answers.iter().map(|answer| answer["id"].clone()).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(answers[0]["result"]["protocolVersion"], "2025-06-18");
    let tools = answers[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|tool| &tool["name"]).collect();
    assert_eq!(names, ["recall", "read", "remember", "revise", "retire"]);
    let recalled = answers[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(recalled.contains("by codex"), "{recalled}");
    assert_eq!(answers[4]["error"]["code"], -32601);
}
