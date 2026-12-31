use std::time::SystemTime;

use agent_setup::AGENTS;
use history_ui::{day_name, local};
use jiff::{Timestamp, Zoned};
use markdown::Frontmatter;
use memory::{AgentName, Kind, MemoryNote};
use vault::VaultPath;

pub(super) fn name(path: &VaultPath) -> &str {
    path.split_extension().0
}

pub(super) fn title(memory: &MemoryNote, path: &VaultPath) -> String {
    let title = memory.title.as_deref().map(str::trim);
    let title = title.filter(|title| !title.is_empty());
    title.unwrap_or_else(|| name(path)).to_owned()
}

/// What people call an agent. The name that an unknown one gave itself is shown as it is.
pub(super) fn agent_name(agent: Option<&AgentName>) -> String {
    let Some(agent) = agent.map(AgentName::as_str) else {
        return "An agent".to_owned();
    };
    if agent == "pip" {
        return "Pip".to_owned();
    }
    let known = AGENTS.iter().find(|known| known.id == agent);
    known.map_or(agent, |known| known.name).to_owned()
}

/// Who made a change. The person who uses this computer is the only one besides the agents.
pub(super) fn author(agent: Option<&AgentName>) -> String {
    agent.map_or_else(|| "You".to_owned(), |agent| agent_name(Some(agent)))
}

pub(super) fn when(time: Timestamp) -> String {
    let time = local(SystemTime::from(time));
    let day = day_name(time.date(), Zoned::now().date());
    format!("{day}, {}", time.strftime("%H:%M"))
}

pub(super) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Decision => "Decision",
        Kind::Preference => "Preference",
        Kind::Fact => "Fact",
        Kind::Procedure => "Steps",
    }
}

/// Goes on a sentence such as "Codex wrote".
pub(super) fn a_kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Decision => "a decision",
        Kind::Preference => "a preference",
        Kind::Fact => "a fact",
        Kind::Procedure => "steps",
    }
}

/// The properties of a note, and its text.
pub(super) fn split(note: &str) -> (&str, &str) {
    let note = note.trim_start_matches('\u{feff}');
    let end = Frontmatter::read(note).map_or(0, |properties| properties.range().end);
    let text = note[end..].trim_start_matches(['\r', '\n']);
    note.split_at(note.len() - text.len())
}

/// The text of a note without the heading that says what the page has as its title.
pub(super) fn body<'a>(note: &'a str, title: &str) -> &'a str {
    let text = split(note).1;
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let heading = first.trim_end().strip_prefix("# ").map(str::trim);
    match heading == Some(title) {
        true => rest.trim_start_matches(['\r', '\n']),
        false => text,
    }
}

pub(super) fn first_line(text: &str) -> &str {
    let mut lines = text.lines().map(str::trim);
    lines.find(|line| !line.is_empty()).unwrap_or_default()
}

/// The name of the note that a link such as `[[Folder/Note#Part|words]]` leads to.
pub(super) fn linked_name(link: &str) -> &str {
    let target = link.trim_matches(['[', ']']);
    let target = target.split(['|', '#']).next().unwrap_or_default();
    target.rsplit('/').next().unwrap_or_default().trim()
}

/// Names in quotes, as in a sentence.
pub(super) fn quoted<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> String {
    const MOST: usize = 5;
    let names = names.into_iter().map(|name| format!("“{}”", name.as_ref()));
    let mut names: Vec<_> = names.collect();
    if names.len() > MOST {
        let others = names.len() - (MOST - 1);
        names.truncate(MOST - 1);
        names.push(format!("{others} more"));
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

pub(super) fn changes(count: usize) -> String {
    match count {
        1 => "1 change".to_owned(),
        count => format!("{count} changes"),
    }
}
