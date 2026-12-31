//! Compares the vault metadata with what the TypeScript apps extract from the same notes.

use markdown::{Document, RepeatUnit, Task, Value};
use pretty_assertions::assert_eq;
use serde_json::{Value as Json, json};

fn value_to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Integer(number) => json!(number),
        Value::Float(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
            json!(*number as i64)
        }
        Value::Float(number) => json!(number),
        Value::String(text) => json!(text),
        Value::List(items) => items.iter().map(value_to_json).collect(),
        Value::Map(entries) => entries
            .iter()
            .map(|(key, value)| (key.clone(), value_to_json(value)))
            .collect(),
    }
}

fn task_to_json(line: usize, raw: &str, task: &Task) -> Json {
    let fields = &task.fields;
    let text = |value: Option<String>| value.map_or(Json::Null, Json::String);
    json!({
        "line": line,
        "raw": raw,
        "status": if task.checked { "done" } else { "open" },
        "title": fields.title,
        "due": text(fields.due.map(|date| date.to_string())),
        "time": text(fields.time.map(|time| time.to_string())),
        "reminder": fields.reminder.map(|reminder| json!({
            "date": text(reminder.date.map(|date| date.to_string())),
            "time": reminder.time.to_string(),
        })),
        "repeat": fields.repeat.map(|repeat| json!({
            "unit": match repeat.unit {
                RepeatUnit::Day => "day",
                RepeatUnit::Week => "week",
                RepeatUnit::Month => "month",
                RepeatUnit::Year => "year",
            },
            "interval": repeat.interval,
            "dayOfMonth": repeat.day_of_month,
            "whenDone": repeat.when_done,
        })),
        "doneDate": text(fields.done.map(|date| date.to_string())),
    })
}

fn extract(source: &str) -> Json {
    let document = Document::parse(source).expect("source fits");
    let body = document
        .frontmatter()
        .map_or(0, |frontmatter| frontmatter.range().end);
    let properties = match document
        .frontmatter()
        .map(|frontmatter| frontmatter.properties())
    {
        None => json!({}),
        Some(Err(_)) => Json::Null,
        Some(Ok(properties)) => properties
            .iter()
            .map(|property| (property.key.clone(), value_to_json(&property.value)))
            .collect(),
    };
    json!({
        "body": &source[body..],
        "properties": properties,
        "tags": document.tag_names(source),
        "links": document.links().map(|link| json!({
            "target": &source[link.resolve(link.target)],
            "alias": link.alias.map(|alias| &source[link.resolve(alias)]),
            "line": link.line(),
        })).collect::<Vec<_>>(),
        "headings": document.headings().map(|heading| json!({
            "level": heading.level,
            "text": &source[heading.resolve(heading.text)],
            "line": heading.line(),
        })).collect::<Vec<_>>(),
        "tasks": document.tasks().map(|task| {
            task_to_json(task.line(), &source[task.resolve(task.span)], &task)
        }).collect::<Vec<_>>(),
    })
}

#[test]
fn extracts_what_the_typescript_apps_extract() {
    let fixture = include_str!("fixtures/notes.expected.json");
    let notes: Vec<Json> = serde_json::from_str(fixture).expect("valid fixture");
    for note in &notes {
        let source = note["source"].as_str().expect("a source");
        assert_eq!(extract(source), note["expected"], "for {source:?}");
    }
}

/// Each note reads differently in TypeScript, where a pattern misses syntax that the other
/// surfaces of the same app recognise.
#[test]
fn differs_from_typescript_where_its_patterns_misread_markdown() {
    let tags = |source: &str| extract(source)["tags"].clone();
    let links = |source: &str| extract(source)["links"].clone();

    assert_eq!(tags("it`s #one\n\nand it`s #two"), json!(["one", "two"]));
    assert_eq!(tags("```a`b\n#one"), json!(["one"]));
    assert_eq!(links("> ```\n> [[code]]\n> ```"), json!([]));
    assert_eq!(
        links("```code``` text\n\n[[after]]"),
        json!([{"target": "after", "alias": null, "line": 2}])
    );
    assert_eq!(
        links("| [[note\\|alias]] |\n| - |"),
        json!([{"target": "note", "alias": "alias", "line": 0}])
    );
    assert_eq!(
        extract("- a\n    - b\n\n        ```\n        - [ ] code\n        ```")["tasks"],
        json!([])
    );
    assert_eq!(extract("<div>\n# raw html\n</div>")["headings"], json!([]));
}
