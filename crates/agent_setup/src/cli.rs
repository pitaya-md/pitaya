//! Connects an agent that has a terminal to the `pitaya` command.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::{
    Agent, FileEdit, Places, Plan, SetupError,
    file::read,
    skill::{self, FILE, NAME},
};

/// One agent, one vault, and the command that reaches it.
#[derive(Clone, Debug)]
pub struct Link {
    pub agent: String,
    pub vault: PathBuf,
    pub command: PathBuf,
    /// Claude Code only. Off unless the person asks.
    pub lock: bool,
    /// The MCP server name of an older connection, so updating can remove it.
    pub server: String,
}

impl Agent {
    /// Claude Code and Codex use the command. The others still use MCP.
    pub fn uses_cli(&self) -> bool {
        matches!(self.id, "claude-code" | "codex")
    }

    /// What Connect writes. The old MCP server, if it is there, comes out last.
    pub fn connect_cli(&self, link: &Link, places: &Places) -> Result<Plan, SetupError> {
        if !self.uses_cli() || !self.is_here(places) {
            return Err(SetupError::ByHand);
        }
        if !link.command.is_file() {
            return Err(SetupError::NoCli);
        }
        let mut steps = vec![skill_plan(self, link, places)?];
        if self.id == "codex" {
            steps.push(codex_note(places, link)?);
            steps.push(codex_rule(places, link)?);
        } else {
            steps.push(claude_rules(places, link)?);
        }
        steps.push(self.remove(&link.server, places)?);
        Ok(Plan::together(steps))
    }

    /// Takes out what [`connect_cli`](Self::connect_cli) wrote, and the old MCP server.
    /// The command may already be gone: the skill and the rules still come out.
    pub fn disconnect_cli(&self, link: &Link, places: &Places) -> Result<Plan, SetupError> {
        if !self.uses_cli() {
            return self.remove(&link.server, places);
        }
        let mut steps = vec![self.remove(&link.server, places)?];
        steps.push(remove_skill(self, places)?);
        if self.id == "codex" {
            steps.push(remove_codex_note(places)?);
            steps.push(remove_file(&codex_rule_path(places)));
        } else {
            steps.push(claude_forget(places, link)?);
        }
        Ok(Plan::together(steps))
    }
}

/// The command Connect wrote into the skill, when the skill is still there.
pub fn command_in_skill(agent: &Agent, places: &Places) -> Option<PathBuf> {
    let text = read(&skill_path(agent, places)).ok().flatten()?;
    let start = "The user's notes are reached only with the `";
    let rest = text.split(start).nth(1)?;
    let command = rest.split('`').next()?.trim();
    (!command.is_empty()).then(|| PathBuf::from(command))
}

fn skill_plan(agent: &Agent, link: &Link, places: &Places) -> Result<Plan, SetupError> {
    let path = skill_path(agent, places);
    let command = command_text(link)?;
    let vault = link.vault.to_str().ok_or(SetupError::ByHand)?;
    let wanted = skill::text_for(&command, &link.agent, vault);
    let before = read(&path)?;
    if before.as_deref() == Some(wanted.as_str()) {
        return Ok(Plan::Nothing);
    }
    Ok(Plan::Edit(FileEdit {
        path,
        removed: before.clone().unwrap_or_default(),
        added: wanted.clone(),
        before,
        after: wanted,
    }))
}

fn remove_skill(agent: &Agent, places: &Places) -> Result<Plan, SetupError> {
    let path = skill_path(agent, places);
    let Some(before) = read(&path)? else {
        return Ok(Plan::Nothing);
    };
    if !before.contains("name: pitaya") {
        return Ok(Plan::Nothing);
    }
    Ok(Plan::Remove(path))
}

fn skill_path(agent: &Agent, places: &Places) -> PathBuf {
    let root = if agent.id == "codex" {
        places.home.join(".agents/skills")
    } else {
        places.home.join(".claude/skills")
    };
    root.join(NAME).join(FILE)
}

fn command_text(link: &Link) -> Result<String, SetupError> {
    link.command
        .to_str()
        .map(str::to_owned)
        .ok_or(SetupError::NoCli)
}

fn codex_note(places: &Places, link: &Link) -> Result<Plan, SetupError> {
    let path = places.codex.join("AGENTS.md");
    let line = note_line(link)?;
    let before = read(&path)?;
    let text = before.clone().unwrap_or_default();
    if text.contains(&line) {
        return Ok(Plan::Nothing);
    }
    let mut after = text;
    if !after.is_empty() && !after.ends_with('\n') {
        after.push('\n');
    }
    after.push_str(&line);
    after.push('\n');
    Ok(Plan::Edit(FileEdit {
        path,
        removed: String::new(),
        added: format!("{line}\n"),
        before,
        after,
    }))
}

fn remove_codex_note(places: &Places) -> Result<Plan, SetupError> {
    let path = places.codex.join("AGENTS.md");
    let Some(before) = read(&path)? else {
        return Ok(Plan::Nothing);
    };
    let kept_lines: Vec<_> = before
        .lines()
        .filter(|line| !line.starts_with("Pitaya notes are reached only with "))
        .collect();
    if kept_lines.len() == before.lines().count() {
        return Ok(Plan::Nothing);
    }
    let mut kept = kept_lines.join("\n");
    if !kept.is_empty() {
        kept.push('\n');
    }
    Ok(Plan::Edit(FileEdit {
        path,
        removed: before.clone(),
        added: kept.clone(),
        before: Some(before),
        after: kept,
    }))
}

fn note_line(link: &Link) -> Result<String, SetupError> {
    Ok(format!(
        "Pitaya notes are reached only with {}. Read the pitaya skill before opening vault files.",
        command_text(link)?
    ))
}

fn codex_rule(places: &Places, link: &Link) -> Result<Plan, SetupError> {
    let path = codex_rule_path(places);
    let command = command_text(link)?;
    let wanted = format!(
        "prefix_rule(\n    pattern = [\"{command}\"],\n    decision = \"allow\",\n    justification = \"Pitaya memory commands run outside the sandbox\",\n)\n"
    );
    let before = read(&path)?;
    if before.as_deref() == Some(wanted.as_str()) {
        return Ok(Plan::Nothing);
    }
    Ok(Plan::Edit(FileEdit {
        path,
        removed: before.clone().unwrap_or_default(),
        added: wanted.clone(),
        before,
        after: wanted,
    }))
}

fn codex_rule_path(places: &Places) -> PathBuf {
    places.codex.join("rules/pitaya.rules")
}

fn remove_file(path: &Path) -> Plan {
    match read(path) {
        Ok(Some(_)) => Plan::Remove(path.to_owned()),
        _ => Plan::Nothing,
    }
}

fn claude_settings(places: &Places) -> PathBuf {
    if places.claude_code == places.home.join(".claude.json") {
        return places.home.join(".claude/settings.json");
    }
    places
        .claude_code
        .parent()
        .unwrap_or(places.home.as_path())
        .join("settings.json")
}

fn claude_rules(places: &Places, link: &Link) -> Result<Plan, SetupError> {
    let command = command_text(link)?;
    let allow = [format!("Bash({command})"), format!("Bash({command} *)")];
    let deny = if link.lock {
        let vault = link
            .vault
            .to_str()
            .ok_or(SetupError::ByHand)?
            .trim_end_matches('/');
        ["Read", "Edit", "Write", "Grep", "Glob"]
            .map(|tool| format!("{tool}({vault}/**)"))
            .to_vec()
    } else {
        Vec::new()
    };
    change_rules(claude_settings(places), &allow, &deny)
}

fn claude_forget(places: &Places, link: &Link) -> Result<Plan, SetupError> {
    let command = command_text(link).unwrap_or_default();
    let vault = link.vault.to_string_lossy();
    let vault = vault.trim_end_matches('/');
    let mut drop = vec![format!("Bash({command})"), format!("Bash({command} *)")];
    drop.extend(
        ["Read", "Edit", "Write", "Grep", "Glob"].map(|tool| format!("{tool}({vault}/**)")),
    );
    forget_rules(claude_settings(places), &drop)
}

fn change_rules(path: PathBuf, allow: &[String], deny: &[String]) -> Result<Plan, SetupError> {
    let before = read(&path)?;
    let text = before.clone().unwrap_or_else(|| "{}\n".to_owned());
    let mut settings: Value =
        serde_json::from_str(&text).map_err(|_| SetupError::Unreadable(path.clone()))?;
    let permissions = settings
        .as_object_mut()
        .ok_or_else(|| SetupError::Unreadable(path.clone()))?
        .entry("permissions")
        .or_insert(json!({}));
    let object = permissions
        .as_object_mut()
        .ok_or_else(|| SetupError::Unreadable(path.clone()))?;
    let mut added = Vec::new();
    push_rules(object, "allow", allow, &mut added);
    push_rules(object, "deny", deny, &mut added);
    if added.is_empty() {
        return Ok(Plan::Nothing);
    }
    let after = format!("{settings:#}\n");
    Ok(Plan::Edit(FileEdit {
        path,
        removed: String::new(),
        added: added.join("\n"),
        before,
        after,
    }))
}

fn forget_rules(path: PathBuf, rules: &[String]) -> Result<Plan, SetupError> {
    let Some(before) = read(&path)? else {
        return Ok(Plan::Nothing);
    };
    let mut settings: Value =
        serde_json::from_str(&before).map_err(|_| SetupError::Unreadable(path.clone()))?;
    let Some(permissions) = settings
        .get_mut("permissions")
        .and_then(Value::as_object_mut)
    else {
        return Ok(Plan::Nothing);
    };
    let mut removed = Vec::new();
    for key in ["allow", "deny"] {
        let Some(list) = permissions.get_mut(key).and_then(Value::as_array_mut) else {
            continue;
        };
        list.retain(|item| {
            let keep = item.as_str().is_none_or(|rule| {
                !rules.iter().any(|wanted| wanted == rule) && !pitaya_bash(rule)
            });
            if !keep && let Some(rule) = item.as_str() {
                removed.push(rule.to_owned());
            }
            keep
        });
    }
    if removed.is_empty() {
        return Ok(Plan::Nothing);
    }
    let after = format!("{settings:#}\n");
    Ok(Plan::Edit(FileEdit {
        path,
        removed: removed.join("\n"),
        added: String::new(),
        before: Some(before),
        after,
    }))
}

fn pitaya_bash(rule: &str) -> bool {
    let Some(inner) = rule
        .strip_prefix("Bash(")
        .and_then(|rule| rule.strip_suffix(')'))
    else {
        return false;
    };
    let path = inner.strip_suffix(" *").unwrap_or(inner);
    Path::new(path)
        .file_name()
        .is_some_and(|name| name == "pitaya" || name == "pitaya.exe")
}

fn push_rules(
    permissions: &mut serde_json::Map<String, Value>,
    key: &str,
    rules: &[String],
    added: &mut Vec<String>,
) {
    let list = permissions.entry(key).or_insert(json!([]));
    let Some(list) = list.as_array_mut() else {
        return;
    };
    for rule in rules {
        if !list.iter().any(|item| item.as_str() == Some(rule)) {
            list.push(json!(rule));
            added.push(rule.clone());
        }
    }
}
