use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{
    CommandLine, FileEdit, Places, Plan, Server, SetupError,
    file::read,
    json::{self, Changed},
    toml,
};

/// An agent that Pitaya knows how to set up.
#[derive(Debug)]
pub struct Agent {
    /// Goes into the command that starts Pitaya, and selects what the agent may do.
    pub id: &'static str,
    pub name: &'static str,
    /// Who gets what the agent reads, where that is always the same.
    pub company: Option<&'static str>,
    setup: Setup,
}

/// How a server gets into the agent.
#[derive(Debug)]
enum Setup {
    /// It writes its settings while it runs, so only its own command can change them safely.
    ClaudeCode,
    Codex,
    Json {
        file: fn(&Places) -> PathBuf,
        /// The key that holds the servers.
        key: &'static str,
    },
    ByHand,
}

pub const AGENTS: &[Agent] = &[
    Agent {
        id: "claude-code",
        name: "Claude Code",
        company: Some("Anthropic"),
        setup: Setup::ClaudeCode,
    },
    Agent {
        id: "codex",
        name: "Codex",
        company: Some("OpenAI"),
        setup: Setup::Codex,
    },
    Agent {
        id: "cursor",
        name: "Cursor",
        company: None,
        setup: Setup::Json {
            file: |places| places.home.join(".cursor/mcp.json"),
            key: "mcpServers",
        },
    },
    Agent {
        id: "vs-code",
        name: "VS Code with Copilot",
        company: None,
        setup: Setup::Json {
            file: |places| places.settings.join("Code/User/mcp.json"),
            key: "servers",
        },
    },
    Agent {
        id: "claude-desktop",
        name: "Claude Desktop",
        company: Some("Anthropic"),
        setup: Setup::Json {
            file: |places| places.settings.join("Claude/claude_desktop_config.json"),
            key: "mcpServers",
        },
    },
    Agent {
        id: "other",
        name: "Another Agent",
        company: None,
        setup: Setup::ByHand,
    },
];

impl Agent {
    /// Whether the agent is on this computer, as far as its files tell.
    pub fn is_here(&self, places: &Places) -> bool {
        match &self.setup {
            Setup::ClaudeCode => places.program("claude").is_some(),
            Setup::Codex => places.codex.is_dir(),
            Setup::Json { file, .. } => file(places).parent().is_some_and(Path::is_dir),
            Setup::ByHand => false,
        }
    }

    /// What it takes for the agent to start this server. An agent that is not here gets no files.
    pub fn add(&self, server: &Server, places: &Places) -> Result<Plan, SetupError> {
        if !self.is_here(places) {
            return Err(SetupError::ByHand);
        }
        match &self.setup {
            Setup::ClaudeCode => {
                let command = claude(places)?;
                let present = claude_server(places, &server.name)?;
                if present
                    .as_ref()
                    .is_some_and(|present| server.is_in(present))
                {
                    return Ok(Plan::Nothing);
                }
                let removal = present.map(|_| command(removal(&server.name)));
                let mut words = ["mcp", "add", "--scope", "user", &server.name, "--"]
                    .map(str::to_owned)
                    .to_vec();
                words.push(server.command.clone());
                words.extend(server.arguments.iter().cloned());
                Ok(Plan::Run(
                    removal.into_iter().chain([command(words)]).collect(),
                ))
            }
            Setup::Codex => {
                let path = places.codex.join("config.toml");
                edit(
                    path,
                    |text| toml::has(text, server),
                    |text| toml::add(text, server),
                )
            }
            Setup::Json { file, key } => edit(
                file(places),
                |text| json::has(text, key, &server.name).is_some_and(|value| server.is_in(&value)),
                |text| json::add(text, key, server),
            ),
            Setup::ByHand => Err(SetupError::ByHand),
        }
    }

    /// What it takes to forget the server with this name. Nothing else in the settings changes.
    pub fn remove(&self, server: &str, places: &Places) -> Result<Plan, SetupError> {
        match &self.setup {
            Setup::ClaudeCode => match claude_server(places, server)? {
                Some(_) => Ok(Plan::Run(vec![claude(places)?(removal(server))])),
                None => Ok(Plan::Nothing),
            },
            Setup::Codex => {
                let path = places.codex.join("config.toml");
                edit(
                    path,
                    |text| !text.contains(server),
                    |text| toml::remove(text, server),
                )
            }
            Setup::Json { file, key } => edit(
                file(places),
                |text| !text.contains(server),
                |text| json::remove(text, key, server),
            ),
            Setup::ByHand => Err(SetupError::ByHand),
        }
    }

    /// What a person does in place of [`add`](Self::add): the command for a terminal, and the lines
    /// for the settings of the agent. There is no command when a path cannot be in one.
    pub fn by_hand(&self, server: &Server) -> (Option<String>, String) {
        match &self.setup {
            Setup::ClaudeCode => (
                server.command_line("claude mcp add --scope user"),
                server.json("mcpServers"),
            ),
            Setup::Codex => (
                server.command_line("codex mcp add"),
                toml::add("", server).map_or_else(String::new, |added| added.added),
            ),
            Setup::Json { key, .. } => (None, server.json(key)),
            Setup::ByHand => (None, server.json("mcpServers")),
        }
    }
}

fn edit(
    path: PathBuf,
    is_done: impl Fn(&str) -> bool,
    change: impl Fn(&str) -> Option<Changed>,
) -> Result<Plan, SetupError> {
    let before = read(&path)?;
    let text = before.as_deref().unwrap_or_default();
    if is_done(text) {
        return Ok(Plan::Nothing);
    }
    let Some(changed) = change(text) else {
        return Err(SetupError::Unreadable(path));
    };
    Ok(Plan::Edit(FileEdit {
        path,
        removed: changed.removed,
        added: changed.added,
        after: changed.after,
        before,
    }))
}

fn removal(server: &str) -> Vec<String> {
    ["mcp", "remove", "--scope", "user", server]
        .map(str::to_owned)
        .to_vec()
}

fn claude(places: &Places) -> Result<impl Fn(Vec<String>) -> CommandLine, SetupError> {
    let program = places.program("claude").ok_or(SetupError::ByHand)?;
    let path = places.path();
    Ok(move |arguments| CommandLine {
        name: "claude",
        program: program.clone(),
        arguments,
        path: path.clone(),
    })
}

fn claude_server(places: &Places, server: &str) -> Result<Option<Value>, SetupError> {
    let text = read(&places.claude_code)?.unwrap_or_default();
    if text.trim().is_empty() {
        return Ok(None);
    }
    if serde_json::from_str::<serde_json::Map<String, Value>>(&text).is_err() {
        return Err(SetupError::Unreadable(places.claude_code.clone()));
    }
    Ok(json::has(&text, "mcpServers", server))
}
