//! The Model Context Protocol for agents of other programs. It has no rule of its own: what an agent
//! may do is up to `agent_tools`.
//!
//! It speaks the stateless revision of July 2026 and the older ones that start with `initialize`, one
//! JSON message a line. A request is answered before the next is read.

mod message;
mod tools;

use std::io::{self, BufRead, Write};

use agent_tools::{INSTRUCTIONS, Toolbox};
use serde_json::{Value, json};

use message::{Failure, Incoming, Request, response};

/// Every request says its version and client itself.
const STATELESS: &str = "2026-07-28";
/// The client says them once, with `initialize`. Newest first.
const WITH_HANDSHAKE: &[&str] = &["2025-11-25", "2025-06-18"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";
/// The person can change at any time which tools an agent has.
const FRESH_FOR_MS: u64 = 300_000;

/// Answers until the input ends.
pub fn serve(input: impl BufRead, mut output: impl Write, toolbox: Toolbox) -> io::Result<()> {
    let mut server = Server {
        toolbox,
        is_initialized: false,
    };
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = server.answer(&line) {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
    Ok(())
}

struct Server {
    toolbox: Toolbox,
    is_initialized: bool,
}

impl Server {
    fn answer(&mut self, line: &str) -> Option<Value> {
        let (id, result) = match message::read(line) {
            Ok(Incoming::Request(request)) => {
                let result = self.handle(&request);
                (request.id, result)
            }
            Ok(Incoming::Other) => return None,
            Err(failure) => (Value::Null, Err(failure)),
        };
        Some(response(id, result))
    }

    fn handle(&mut self, request: &Request) -> Result<Value, Failure> {
        let meta = &request.params["_meta"];
        match meta.get(VERSION_KEY) {
            Some(Value::String(version)) if version == STATELESS => {
                if !meta[CAPABILITIES_KEY].is_object() {
                    let missing = format!("_meta has no {CAPABILITIES_KEY}");
                    return Err(Failure::invalid_params(missing));
                }
                let mut result = self.handle_stateless(request)?;
                result["resultType"] = json!("complete");
                result["_meta"] = json!({ SERVER_KEY: server_info() });
                Ok(result)
            }
            Some(version) => Err(Failure::unsupported_version(version, STATELESS)),
            None => self.handle_after_handshake(request),
        }
    }

    fn handle_stateless(&mut self, request: &Request) -> Result<Value, Failure> {
        let mut result = match &*request.method {
            "server/discover" => json!({
                "supportedVersions": [STATELESS],
                "capabilities": { "tools": {} },
                "instructions": INSTRUCTIONS,
            }),
            "tools/list" => tools::list(&self.toolbox),
            "tools/call" => return tools::call(&mut self.toolbox, &request.params),
            method => return Err(Failure::unknown_method(method)),
        };
        result["ttlMs"] = json!(FRESH_FOR_MS);
        result["cacheScope"] = json!("private");
        Ok(result)
    }

    fn handle_after_handshake(&mut self, request: &Request) -> Result<Value, Failure> {
        match (&*request.method, self.is_initialized) {
            ("initialize", _) => {
                let wanted = request.params["protocolVersion"].as_str();
                let version = WITH_HANDSHAKE.iter().find(|known| wanted == Some(known));
                self.is_initialized = true;
                Ok(json!({
                    "protocolVersion": version.unwrap_or(&WITH_HANDSHAKE[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                }))
            }
            ("ping", _) => Ok(json!({})),
            (_, false) => Err(Failure::invalid_params(format!(
                "_meta has no {VERSION_KEY}, and there was no initialize"
            ))),
            ("tools/list", true) => Ok(tools::list(&self.toolbox)),
            ("tools/call", true) => tools::call(&mut self.toolbox, &request.params),
            (method, true) => Err(Failure::unknown_method(method)),
        }
    }
}

fn server_info() -> Value {
    json!({ "name": "pitaya", "title": "Pitaya", "version": env!("CARGO_PKG_VERSION") })
}
