use serde_json::{Value, json};

use crate::{
    Answer,
    state::{Event, File, Vault},
};

impl Vault {
    /// Like the real server, but a version that is missing is always one that nobody knows.
    pub fn agent_changes(&self, agent: &str) -> Answer {
        let changes: Vec<_> = self
            .files
            .iter()
            .filter(|(path, file)| {
                !path.split('/').any(|part| part.starts_with('.')) && !file.is_moved
            })
            .filter_map(|(path, file)| {
                change(
                    path,
                    file,
                    self.last_event(path),
                    self.moved_from(path, agent),
                    agent,
                )
            })
            .collect();
        Answer::json(&json!({ "changes": changes, "next_cursor": null }))
    }

    fn last_event(&self, path: &str) -> Option<&Event> {
        self.events.iter().rev().find(|event| event.path == path)
    }

    /// Where the note was before the agent moved it, as long as nobody else did meanwhile.
    fn moved_from<'a>(&'a self, path: &'a str, agent: &str) -> Option<&'a str> {
        let mut place = path;
        for event in self.events.iter().rev() {
            let old = event.old_path.as_deref();
            match old {
                Some(old) if event.path == place && event.device == agent => place = old,
                Some(old) if event.path == place || old == place => break,
                _ => {}
            }
        }
        (place != path).then_some(place)
    }
}

fn change(
    path: &str,
    file: &File,
    last: Option<&Event>,
    moved_from: Option<&str>,
    agent: &str,
) -> Option<Value> {
    let last = last.filter(|event| event.device == agent);
    let is_deleted = last.is_some_and(|event| event.kind == "file_deleted");
    let mut runs: Vec<Value> = Vec::new();
    let mut previous: Option<(u64, bool)> = None;
    for version in &file.versions {
        let is_agent = version.device == agent;
        let follows = previous.is_some_and(|(number, _)| number + 1 == version.number);
        if is_agent {
            match (runs.last_mut(), previous) {
                (Some(run), Some((_, true))) if follows => {
                    run["last_version"] = json!(version.number);
                }
                (_, before) => {
                    let start = match before {
                        None if version.number == 1 => "created",
                        Some(_) if follows => "changed",
                        _ => "unknown",
                    };
                    let before = before.filter(|_| follows).map(|(number, _)| number);
                    runs.push(json!({
                        "start": start,
                        "before_version": before,
                        "first_version": version.number,
                        "last_version": version.number,
                    }));
                }
            }
        }
        previous = Some((version.number, is_agent));
    }
    runs.reverse();
    (!runs.is_empty() || is_deleted || moved_from.is_some()).then(|| {
        json!({
            "path": path,
            "version": file.version,
            "deleted": file.deleted,
            "deleted_by_agent": file.deleted && is_deleted,
            "moved_from": moved_from,
            "changed_at": null,
            "runs": runs,
        })
    })
}
