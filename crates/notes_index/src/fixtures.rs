//! Compares the crate with what the TypeScript apps do, as `fixtures/notes_index` records it.
//!
//! Each difference is listed here with the reason. A new one makes the test fail.

use std::{collections::BTreeMap, time::UNIX_EPOCH};

use markdown::{Date, RepeatUnit};
use pretty_assertions::assert_eq;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use vault::VaultPath;

use crate::{
    Bookmarks, INBOX, LinkSyntax, Note, NoteTask, Snapshot, TagNode, Task,
    extract::read_note,
    snapshot::{ReadNote, Stamp},
};

macro_rules! cases {
    ($name:literal) => {
        cases(include_str!(concat!(
            "../../../fixtures/notes_index/",
            $name,
            ".json"
        )))
    };
}

fn cases(json: &str) -> Vec<(Json, Json)> {
    #[derive(Deserialize)]
    struct Case {
        input: Json,
        expected: Json,
    }
    let cases: Vec<Case> = serde_json::from_str(json).expect("a fixture file");
    assert!(!cases.is_empty());
    cases
        .into_iter()
        .map(|case| (case.input, case.expected))
        .collect()
}

fn path(text: &str) -> VaultPath {
    VaultPath::parse(text).expect("a path")
}

fn texts(json: &Json) -> Vec<&str> {
    let items = json.as_array().expect("a list").iter();
    items.map(|item| item.as_str().expect("a text")).collect()
}

fn snapshot(notes: &Json) -> Snapshot {
    let notes: BTreeMap<String, String> = Deserialize::deserialize(notes).expect("notes");
    let mut snapshot = Snapshot::new().expect("a collation");
    for (file, source) in notes {
        let note = read_note(&source).expect("a short note");
        if file == INBOX {
            snapshot.inbox = Some((path(&file), note).into());
            continue;
        }
        let id = snapshot.add_file(&path(&file));
        let read = ReadNote {
            note: note.into(),
            stamp: Stamp {
                size: 0,
                modified: UNIX_EPOCH,
            },
        };
        snapshot.set_note(id, Some(read));
    }
    snapshot
}

#[test]
fn links_lead_to_the_same_notes() {
    for (input, expected) in cases!("resolve") {
        let mut snapshot = Snapshot::new().expect("a collation");
        for file in texts(&input["files"]) {
            snapshot.add_file(&path(file));
        }
        let from = path("From.md");
        for (target, expected) in texts(&input["targets"])
            .into_iter()
            .zip(expected.as_array().unwrap())
        {
            let found = snapshot.follow_wiki_link(target, &from);
            let found = found.map(VaultPath::as_str);
            let expected = match target {
                // The TypeScript apps show attachments, but do not count links to them.
                "only.pdf" | "folder/only.pdf" => Some("folder/only.pdf"),
                _ => expected.as_str(),
            };
            assert_eq!(found, expected, "{target:?}");
        }
    }
}

fn day(date: Date) -> Json {
    json!(date.to_string())
}

fn task(task: &Task<'_>) -> Json {
    let schedule = &task.schedule;
    let reminder = schedule.reminder.map(|reminder| {
        let mut fields = json!({ "time": reminder.time.to_string() });
        if let Some(date) = reminder.date {
            fields["date"] = day(date);
        }
        fields
    });
    let repeat = schedule.repeat.map(|repeat| {
        let unit = match repeat.unit {
            RepeatUnit::Day => "day",
            RepeatUnit::Week => "week",
            RepeatUnit::Month => "month",
            RepeatUnit::Year => "year",
        };
        let mut fields = json!({
            "unit": unit,
            "interval": repeat.interval,
        });
        if repeat.when_done {
            fields["whenDone"] = json!(true);
        }
        if let Some(day) = repeat.day_of_month {
            fields["dayOfMonth"] = json!(day);
        }
        fields
    });
    json!({
        "title": task.title,
        "done": task.is_done,
        "due": schedule.due.map(day),
        "time": schedule.time.map(|time| time.to_string()),
        "reminder": reminder,
        "repeat": repeat,
        "doneDate": schedule.done.map(day),
        "line": task.line,
        "raw": task.source,
    })
}

#[test]
fn notes_have_the_same_links_tags_and_tasks() {
    for (input, mut expected) in cases!("notes") {
        for link in expected["links"].as_array_mut().unwrap() {
            // In a table, the TypeScript apps keep the backslash of `[[Plan\|x]]` and then find no
            // note.
            let target = link["target"].as_str().unwrap().trim_end_matches('\\');
            link["target"] = json!(target);
        }
        let source = input["content"].as_str().unwrap();
        let note = read_note(source).unwrap();
        // The other links are new: the TypeScript apps only know wikilinks in the body.
        let links = note.links().filter(|link| {
            link.syntax == LinkSyntax::Wiki && link.property.is_none() && !link.target.is_empty()
        });
        let links = links.map(|link| {
            json!({
                "target": link.target,
                "alias": link.alias,
                "line": link.line,
                "context": link.passage,
            })
        });
        let found = json!({
            "links": links.collect::<Json>(),
            "tags": note.tags().collect::<Vec<_>>(),
            "tasks": note.tasks().map(|found| task(&found)).collect::<Json>(),
        });
        assert_eq!(found, expected, "{source}");
    }
}

#[test]
fn outlines_are_the_same() {
    for (input, expected) in cases!("outlines") {
        let note = read_note(input["body"].as_str().unwrap()).unwrap();
        let headings: Json = note
            .headings()
            .map(|heading| {
                json!({ "level": heading.level, "text": heading.text, "line": heading.line })
            })
            .collect();
        let lines = input["lines"].as_array().unwrap().iter();
        let active: Json = lines
            .map(|line| {
                let active = note.heading_at(line.as_u64().unwrap() as usize);
                let place =
                    active.and_then(|active| note.headings().position(|heading| heading == active));
                json!(place.map_or(-1, |place| place as i64))
            })
            .collect();
        assert_eq!(json!({ "headings": headings, "active": active }), expected);
    }
}

#[test]
fn backlinks_are_the_same() {
    for (input, expected) in cases!("backlinks") {
        let snapshot = snapshot(&input["notes"]);
        let found = texts(&input["targets"]).into_iter().map(|target| {
            let backlinks = snapshot.backlinks(&path(target)).into_iter();
            let backlinks = backlinks.map(|backlinks| {
                let lines: Vec<_> = backlinks.links.iter().map(|link| link.line).collect();
                json!({ "source": backlinks.source, "lines": lines })
            });
            backlinks.collect::<Json>()
        });
        assert_eq!(found.collect::<Json>(), expected);
    }
}

#[test]
fn tags_make_the_same_tree() {
    fn node(tag: &TagNode) -> Json {
        json!({
            "tag": tag.tag,
            "name": tag.name(),
            "count": tag.count,
            "children": tag.children.iter().map(node).collect::<Json>(),
        })
    }
    for (input, expected) in cases!("tags") {
        let snapshot = snapshot(&input["notes"]);
        let found: Json = snapshot.tag_tree().roots.iter().map(node).collect();
        assert_eq!(found, expected);
    }
}

#[test]
fn tasks_make_the_same_groups() {
    for (input, expected) in cases!("tasks") {
        let snapshot = snapshot(&input["notes"]);
        let today = Date::parse(input["today"].as_str().unwrap()).unwrap();
        let groups = snapshot.group_tasks(today);
        let places = |tasks: &[NoteTask<'_>]| -> Json {
            let places = tasks.iter();
            places
                .map(|found| json!(format!("{}:{}", found.path, found.task.line)))
                .collect()
        };
        let found = json!({
            "overdue": places(&groups.overdue),
            "today": places(&groups.today),
            "completedToday": places(&groups.completed_today),
            "upcoming": places(&groups.upcoming),
            "inbox": places(&groups.undated),
        });
        assert_eq!(found, expected);
    }
}

#[test]
fn tasks_are_found_again_in_the_same_line() {
    for (input, expected) in cases!("locate") {
        let note = read_note(input["content"].as_str().unwrap()).unwrap();
        let raw = input["raw"].as_str().unwrap();
        let earlier: Note = read_note(raw).unwrap();
        let earlier = Task {
            line: input["line"].as_u64().unwrap() as usize,
            ..earlier.tasks().next().unwrap()
        };
        let found = note.find_task(&earlier);
        let line = found.map_or(-1, |task| task.line as i64);
        assert_eq!(json!(line), expected, "{raw}");
    }
}

#[test]
fn bookmarks_are_read_the_same() {
    for (input, expected) in cases!("bookmarks") {
        let bookmarks = Bookmarks::from_json(&input["document"], 1000);
        let written = json!(bookmarks);
        assert_eq!(written["items"], expected);
        assert_eq!(written["version"], 1);
    }
}
