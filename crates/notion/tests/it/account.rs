//! A Notion account in memory. The objects have the shape of the examples in the reference of its API.

use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::Cursor,
    sync::Arc,
    time::{Duration, SystemTime},
};

use import::Import;
use jiff::{Timestamp, tz::TimeZone};
use notion::{Account, Finding, import_account};
use notion_client::{Answer, Choice, Client, Id, Imports, Pace, Request, Root, Web};
use pretty_assertions::assert_eq;
use properties::{PropertyTypes, VaultSchema};
use secrets::MemorySecrets;
use serde_json::{Value, json};

use super::{Target, with_factory};

const HOME: u32 = 1;
const PLAN: u32 = 2;
const TASKS: u32 = 3;
const SOURCE: u32 = 4;
const SHOWN: u32 = 5;
const ADA: u32 = 90;
const GONE: u32 = 99;

fn id(number: u32) -> String {
    format!("59833787-2cf9-4fdf-8782-{number:012x}")
}

fn plain_id(number: u32) -> String {
    id(number).replace('-', "")
}

#[derive(Default)]
struct Notion {
    answers: HashMap<String, Value>,
    files: HashMap<String, Vec<u8>>,
}

impl Notion {
    fn answer(&mut self, path: &str, answer: Value) {
        // Requests have ids without dashes.
        self.answers.insert(path.replace('-', ""), answer);
    }

    fn list(&mut self, path: &str, items: &[Value]) {
        let list =
            json!({"object": "list", "results": items, "has_more": false, "next_cursor": null});
        self.answer(path, list);
    }

    fn blocks(&mut self, of: u32, blocks: &[Value]) {
        self.list(&format!("blocks/{}/children", id(of)), blocks);
    }

    fn page(&mut self, page: Value, blocks: &[Value]) {
        let of = page["id"].as_str().unwrap().to_owned();
        self.answer(&format!("pages/{of}"), page);
        self.list(&format!("blocks/{of}/children"), blocks);
    }

    /// A database with its source, its rows and its views.
    fn database(&mut self, number: u32, source: Option<Value>, rows: &[Value], views: &[Value]) {
        let sources: Vec<_> = source
            .iter()
            .map(|source| json!({"id": source["id"]}))
            .collect();
        let database = json!({
            "object": "database", "id": id(number), "in_trash": false, "data_sources": sources,
            "title": rich("Tasks"), "description": rich("What to do"), "icon": {"type": "emoji", "emoji": "✅"},
            "cover": null, "parent": {"type": "page_id", "page_id": id(HOME)},
        });
        self.answer(&format!("databases/{}", id(number)), database);
        if let Some(source) = source {
            let path = format!("data_sources/{}", source["id"].as_str().unwrap());
            self.list(&format!("{path}/query"), rows);
            self.answer(&path, source);
        }
        for row in rows {
            let of = row["id"].as_str().unwrap();
            self.list(&format!("blocks/{of}/children"), &[]);
        }
        let short: Vec<_> = views.iter().map(|view| json!({"id": view["id"]})).collect();
        self.list(&format!("views?database_id={}", id(number)), &short);
        for view in views {
            self.answer(
                &format!("views/{}", view["id"].as_str().unwrap()),
                view.clone(),
            );
        }
    }

    fn import(self, excluded: &[u32], target: &Target) -> (Account, Import) {
        let folder = tempfile::tempdir().unwrap();
        let imports = Imports::new(
            folder.path().join("imports"),
            Arc::new(MemorySecrets::default()),
        );
        let pace = Pace {
            between: Duration::ZERO,
            second: Duration::from_millis(1),
        };
        let client = Client::new(Arc::new(self), "ntn_test", pace);
        let choice = Choice {
            roots: vec![Root::Page(Id::parse(&id(HOME)).unwrap())],
            excluded: excluded
                .iter()
                .filter_map(|page| Id::parse(&id(*page)))
                .collect::<BTreeSet<_>>(),
        };
        let progress = notion_client::Progress::default();
        let download = imports.begin(&client, choice, &progress).unwrap();
        let (summary, stopped) = download.run(&client, &progress);
        let time_zone = TimeZone::get("America/Sao_Paulo").unwrap();
        assert_eq!(summary.problems, []);
        let account = Account::read(download, &summary, stopped, time_zone).unwrap();
        let types = PropertyTypes::default();
        let (fitted, _) = with_factory(|factory| {
            import::fit(
                &account.tables(),
                &mut VaultSchema::default(),
                &types,
                factory,
            )
        })
        .unwrap();
        let import = import_account(&account, &fitted, &target.as_target());
        (account, import.unwrap())
    }
}

impl Web for Notion {
    fn send(&self, request: &Request) -> Result<Answer, String> {
        let url = request.url();
        let answer = |status, body| {
            Ok(Answer {
                status,
                retry_after: None,
                location: None,
                body: Box::new(Cursor::new(body)),
            })
        };
        if url.host_str() != Some("api.notion.com") {
            let file = self.files.get(url.as_str()).cloned();
            return answer(
                if file.is_some() { 200 } else { 403 },
                file.unwrap_or_default(),
            );
        }
        let path = url.path().strip_prefix("/v1/").unwrap();
        let of = url.query_pairs().find(|(name, _)| name == "database_id");
        let path = of.map_or(path.to_owned(), |(_, of)| {
            format!("{path}?database_id={of}")
        });
        let (status, found) = match self.answers.get(&path.replace('-', "")) {
            Some(found) => (200, found.clone()),
            None if path == "users/me" => (
                200,
                json!({"object": "user", "id": id(900), "type": "bot", "bot": {
                    "owner": {"type": "workspace", "workspace": true},
                    "workspace_id": id(901), "workspace_name": "Ada",
                }}),
            ),
            None => (404, json!({"code": "object_not_found", "message": path})),
        };
        answer(status, serde_json::to_vec(&found).unwrap())
    }
}

fn rich(text: &str) -> Value {
    json!([{"type": "text", "text": {"content": text, "link": null}, "plain_text": text, "href": null}])
}

/// Text with a form or a link.
fn piece(text: &str, form: &str, href: Option<&str>) -> Value {
    let mut form = match form {
        "" => json!({}),
        form => json!({form: true}),
    };
    form["color"] = json!("default");
    json!({"type": "text", "text": {"content": text}, "plain_text": text, "href": href, "annotations": form})
}

fn block(number: u32, kind: &str, value: Value) -> Value {
    json!({
        "object": "block", "id": id(number), "type": kind, "has_children": false, "in_trash": false,
        kind: value,
    })
}

fn parent(number: u32, kind: &str, value: Value) -> Value {
    let mut block = block(number, kind, value);
    block["has_children"] = json!(true);
    block
}

fn page(number: u32, title: &str, parent: Value) -> Value {
    json!({
        "object": "page", "id": id(number), "in_trash": false, "parent": parent,
        "created_time": format!("2026-03-01T19:05:{:02}.000Z", number % 60),
        "last_edited_time": "2026-07-06T20:25:00.000Z", "cover": null, "icon": null,
        "properties": {"Name": {"id": "title", "type": "title", "title": rich(title)}},
    })
}

fn stored(name: &str) -> Value {
    json!({"url": format!("https://files.test/{name}?X-Amz-Signature=1")})
}

#[test]
fn pages_of_an_account_become_notes() {
    let mut notion = Notion::default();
    let mut home = page(
        HOME,
        "Home",
        json!({"type": "workspace", "workspace": true}),
    );
    home["icon"] = json!({"type": "emoji", "emoji": "🏠"});
    let address = format!("https://app.notion.com/p/Plan-{}?pvs=4", plain_id(PLAN));
    let gone = format!("/{}", plain_id(GONE));
    let text = json!([
        piece("See ", "", None),
        piece("the ", "", Some(&address)),
        piece("plan", "bold", Some(&address)),
        piece(", ", "", None),
        piece("this", "", Some(&gone)),
        piece(" and ", "", None),
        piece("a*b", "code", None),
        {"type": "equation", "equation": {"expression": "x^2"}, "plain_text": "x^2",
         "annotations": {"color": "red"}},
        {"type": "mention", "plain_text": "2026-01-02", "annotations": {"color": "default"},
         "mention": {"type": "date", "date": {"start": "2026-01-02T09:30:00.000-03:00", "end": null}}},
    ]);
    notion.page(
        home,
        &[
            block(10, "paragraph", json!({"rich_text": text, "color": "default"})),
            parent(11, "numbered_list_item", json!({"rich_text": rich("One")})),
            block(12, "numbered_list_item", json!({"rich_text": rich("Two")})),
            block(13, "to_do", json!({"rich_text": rich("Done"), "checked": true})),
            block(
                14,
                "code",
                json!({"rich_text": rich("let a = 1;"), "language": "rust", "caption": []}),
            ),
            parent(15, "table", json!({"table_width": 2, "has_column_header": true})),
            block(
                16,
                "image",
                json!({"type": "file", "file": stored("cat.png"), "caption": rich("A cat")}),
            ),
            block(
                17,
                "pdf",
                json!({"type": "file", "file": stored("lost.pdf"), "caption": [], "name": "lost.pdf"}),
            ),
            block(
                18,
                "callout",
                json!({"rich_text": rich("Careful"), "icon": {"type": "emoji", "emoji": "⚠️"}}),
            ),
            block(19, "button", json!({})),
            parent(20, "column_list", json!({})),
        ],
    );
    notion.blocks(
        11,
        &[block(
            21,
            "bulleted_list_item",
            json!({"rich_text": rich("Inside")}),
        )],
    );
    let row = |number, left: &str, right: &str| {
        block(
            number,
            "table_row",
            json!({"cells": [rich(left), rich(right)]}),
        )
    };
    notion.blocks(15, &[row(22, "A", "B"), row(23, "1|2", "3")]);
    notion.blocks(20, &[parent(24, "column", json!({}))]);
    notion.blocks(
        24,
        &[block(PLAN, "child_page", json!({"title": "Plan: now?"}))],
    );
    let parent = json!({"type": "page_id", "page_id": id(HOME)});
    notion.page(page(PLAN, "Plan: now?", parent), &[]);
    let address = "https://files.test/cat.png?X-Amz-Signature=1";
    notion.files.insert(address.to_owned(), b"cat".to_vec());

    let target = Target::new(&[]);
    let (account, import) = notion.import(&[], &target);
    assert_eq!((account.note_count(), account.attachment_count()), (2, 1));
    assert_eq!(
        (import.notes, import.attachments, import.databases),
        (2, 1, 0)
    );
    let note = format!(
        "---\nicon: 🏠\n---\n\
         See [[Plan - now|the plan]], [this](https://app.notion.com/{gone}) and `a*b`$x^2$2026-01-02 09:30\n\n\
         1. One\n   - Inside\n2. Two\n\n- [x] Done\n\n```rust\nlet a = 1;\n```\n\n\
         | A | B |\n| --- | --- |\n| 1\\|2 | 3 |\n\n![[cat.png]]\n\nA cat\n\nlost.pdf\n\n\
         > [!warning] Careful\n\n[[Plan - now|Plan: now?]]\n",
        gone = plain_id(GONE),
    );
    assert_eq!(target.read("Notion/Home.md"), note);
    assert_eq!(target.read("Notion/Home/cat.png"), "cat");
    let edited: Timestamp = "2026-07-06T20:25:00Z".parse().unwrap();
    let times = fs::metadata(target.folder.path().join("Notion/Home/Plan - now.md")).unwrap();
    assert_eq!(times.modified().unwrap(), SystemTime::from(edited));
    let findings: Vec<_> = import.findings.iter().map(|(text, ..)| text).collect();
    let expected = [
        Finding::TextColor,
        Finding::MissingFile,
        Finding::LinkToNotion,
        Finding::Block,
    ];
    let mut expected = expected.map(Finding::text);
    expected.sort_unstable();
    assert_eq!(findings, expected);
    let [lost] = &*import.left_out else {
        panic!("{:?}", import.left_out);
    };
    assert_eq!(lost.path, "lost.pdf in Home");
}

#[test]
fn a_note_that_came_first_leads_to_those_that_came_later() {
    const CHANGED: u32 = 50;
    let notion = || {
        let mut notion = Notion::default();
        let top = json!({"type": "workspace", "workspace": true});
        let inside = || json!({"type": "page_id", "page_id": id(HOME)});
        let address = format!("/{}", plain_id(PLAN));
        let link = |number| {
            let text = json!([piece("plan", "", Some(&address))]);
            block(number, "paragraph", json!({"rich_text": text}))
        };
        let child = |number, title| block(number, "child_page", json!({"title": title}));
        let blocks = [link(10), child(PLAN, "Plan"), child(CHANGED, "Changed")];
        notion.page(page(HOME, "Home", top), &blocks);
        notion.page(page(PLAN, "Plan", inside()), &[]);
        notion.page(page(CHANGED, "Changed", inside()), &[link(11)]);
        notion
    };
    let target = Target::new(&[]);
    let (_, first) = notion().import(&[PLAN], &target);
    assert_eq!(first.notes, 2);
    let lost = format!("[plan](https://app.notion.com/{})", plain_id(PLAN));
    assert!(target.read("Notion/Home.md").starts_with(&lost));
    let own = format!("{lost} and my words");
    let changed = target.folder.path().join("Notion/Home/Changed.md");
    fs::write(&changed, &own).unwrap();

    let (_, second) = notion().import(&[], &target);
    assert_eq!((second.notes, second.here), (1, 2));
    assert!(target.read("Notion/Home.md").starts_with("[[Plan|plan]]"));
    assert_eq!(target.read("Notion/Home/Changed.md"), own);
}

fn source() -> Value {
    let option =
        |name: &str, color: &str| json!({"id": format!("o-{name}"), "name": name, "color": color});
    json!({
        "object": "data_source", "id": id(SOURCE), "title": rich("Tasks"), "description": rich("What to do"),
        "parent": {"type": "database_id", "database_id": id(TASKS)},
        "properties": {
            "Name": {"id": "title", "type": "title", "title": {}},
            "Status": {"id": "st%3A", "type": "status", "status": {
                "options": [option("Idea", "gray"), option("Doing", "blue"), option("Done", "green")],
                "groups": [
                    {"id": "g1", "name": "To-do", "option_ids": ["o-Idea"]},
                    {"id": "g2", "name": "In progress", "option_ids": ["o-Doing"]},
                    {"id": "g3", "name": "Complete", "option_ids": ["o-Done"]},
                ],
            }},
            "Cost": {"id": "cost", "type": "number", "number": {"format": "dollar"}},
            "Due": {"id": "due", "type": "date", "date": {}},
            "Who": {"id": "who", "type": "people", "people": {}},
            "After": {"id": "next", "type": "relation", "relation": {"data_source_id": id(SOURCE)}},
            "Total": {"id": "sum", "type": "formula", "formula": {"expression": "prop(\"Cost\") * 2"}},
            "All": {"id": "all", "type": "rollup", "rollup": {
                "function": "sum", "relation_property_name": "After", "rollup_property_name": "Cost",
            }},
            "Made": {"id": "made", "type": "created_time", "created_time": {}},
            "Go": {"id": "go", "type": "button", "button": {}},
            " ": {"id": "none", "type": "checkbox", "checkbox": {}},
        },
    })
}

fn row(number: u32, title: &str, status: &str) -> Value {
    let mut row = page(
        number,
        title,
        json!({"type": "data_source_id", "data_source_id": id(SOURCE)}),
    );
    let properties = json!({
        "Name": row["properties"]["Name"],
        "Status": {"id": "st%3A", "type": "status", "status": {"name": status, "color": "gray"}},
        "Cost": {"id": "cost", "type": "number", "number": 12.5},
        "Due": {"id": "due", "type": "date", "date": {
            "start": "2026-09-15T09:00:00.000-03:00", "end": "2026-09-16T10:00:00.000-03:00",
        }},
        "Who": {"id": "who", "type": "people", "people": [{"object": "user", "id": id(ADA)}]},
        "After": {"id": "next", "type": "relation", "relation": [{"id": id(101)}, {"id": id(GONE)}], "has_more": false},
        "Total": {"id": "sum", "type": "formula", "formula": {"type": "number", "number": 25}},
        "All": {"id": "all", "type": "rollup", "rollup": {"type": "unsupported", "unsupported": {}, "function": "sum"}},
        // In São Paulo it is still the day before.
        "Made": {"id": "made", "type": "created_time", "created_time": "2026-03-02T01:05:00.000Z"},
    });
    row["properties"] = properties;
    row
}

#[test]
fn a_database_of_an_account_keeps_its_views_and_says_what_changed() {
    let mut notion = Notion::default();
    let home = page(
        HOME,
        "Home",
        json!({"type": "workspace", "workspace": true}),
    );
    notion.page(
        home,
        &[
            block(TASKS, "child_database", json!({"title": "Tasks"})),
            block(SHOWN, "child_database", json!({"title": "Mine"})),
        ],
    );
    let ada = json!({"object": "user", "id": id(ADA), "type": "person", "name": "Ada"});
    notion.list("users", &[ada]);
    let view = |number: u32, kind: &str, name: &str, more: Value| {
        let mut view = json!({
            "object": "view", "id": id(number), "data_source_id": id(SOURCE), "name": name, "type": kind,
            "filter": null, "sorts": null, "configuration": null,
        });
        view.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        view
    };
    let board = view(
        30,
        "board",
        "Open",
        json!({
            "filter": {"and": [
                {"or": [
                    {"property": "Status", "status": {"equals": "Idea"}},
                    {"property": "st:", "status": {"group_equals": "In progress"}},
                ]},
                {"property": "Cost", "number": {"greater_than": 10}},
                {"property": "due", "date": {"on_or_before": "today"}},
                {"property": "Who", "people": {"contains": id(ADA)}},
                {"property": "Who", "people": {"does_not_contain": "me"}},
                {"or": [
                    {"property": "Cost", "number": {"less_than": 50}},
                    {"property": "due", "date": {"next_week": {}}},
                ]},
            ]},
            "quick_filters": {"Name": {"rich_text": {"contains": "a"}}, "Status": {}},
            "sorts": [
                {"property": "Due", "direction": "descending"},
                {"timestamp": "last_edited_time", "direction": "ascending"},
            ],
            "configuration": {
                "type": "board",
                "group_by": {"type": "status", "property_id": "st%3A", "group_by": "group", "sort": {"type": "manual"}},
                "properties": [
                    {"property_id": "title", "visible": true},
                    {"property_id": "due", "visible": true},
                    {"property_id": "cost", "visible": false},
                    {"property_id": "st%3A", "visible": true},
                ],
            },
        }),
    );
    let chart = view(31, "chart", "Costs", json!({}));
    let linked = view(
        32,
        "timeline",
        "Plan",
        json!({"configuration": {"type": "timeline", "date_property_id": "due"}}),
    );
    let rows = [row(100, "First", "Idea"), row(101, "Second", "Done")];
    notion.database(TASKS, Some(source()), &rows, &[board, chart]);
    notion.database(SHOWN, None, &[], &[linked]);

    let target = Target::new(&[]);
    let (_, import) = notion.import(&[], &target);
    let [lost] = &*import.left_out else {
        panic!("{:?}", import.left_out);
    };
    assert_eq!(lost.path, "The property “” of Tasks");
    assert_eq!((import.notes, import.databases), (4, 1));
    assert_eq!(
        target.read("Notion/Home.md"),
        "[[Tasks]]\n\n[[Tasks|Mine]]\n"
    );
    let note = target.read("Notion/Home/Tasks/Tasks.md");
    assert_eq!(
        note,
        "\
---
icon: ✅
database:
  version: 1
  views:
    - id: board
      type: board
      name: Open
      group: status
      columns:
        - due
        - due-notion
        - status
      filters:
        - key: status
          op: is
          value:
            - 00000000-0000-0000-0000-000000000002
            - 00000000-0000-0000-0000-000000000003
        - key: cost
          op: gt
          value: 10
        - key: due
          op: lte
          value: $today
        - key: who
          op: is
          value: Ada
        - key: $title
          op: contains
          value: a
      sort:
        - key: due
          dir: desc
        - key: $edited
          dir: asc
    - id: calendar
      type: calendar
      name: Plan (Home)
      date: due
      order:
        - First
        - Second
---
What to do
"
    );
    let related = format!("https://app.notion.com/p/{}", plain_id(GONE));
    let row = format!(
        "\
---
status: 00000000-0000-0000-0000-000000000002
cost: 12.5
due: 2026-09-15
due-notion: 2026-09-15 09:00 → 2026-09-16 10:00
who:
  - Ada
After:
  - \"[[Second]]\"
  - {related}
total: \"25\"
made: 2026-03-01
made-notion: 2026-03-01 22:05
---
"
    );
    assert_eq!(target.read("Notion/Home/Tasks/First.md"), row);
    let report = target.read("Notion/Notion import.md");
    for part in [
        "| Open | Board | Board | Grouped by every option of Status. Without the filter: Who does \
         not contain me. Without the filter: (Cost less than 50 or Due next week) |\n",
        "| Costs | Chart | Left out | This app has no such view |\n",
        "| Plan (Home) | Timeline | Calendar | A calendar instead of a timeline |\n",
        "Formula of Total:\n\n```\nprop(\"Cost\") * 2\n```\n",
        "Rollup of All: sum of Cost through After\n",
        "Its buttons stayed in Notion.\n",
    ] {
        assert!(report.contains(part), "{part}\n{report}");
    }
}

#[test]
fn a_page_of_an_account_can_start_with_a_divider() {
    let mut notion = Notion::default();
    notion.page(
        page(
            HOME,
            "Home",
            json!({"type": "workspace", "workspace": true}),
        ),
        &[
            block(10, "divider", json!({})),
            block(11, "paragraph", json!({"rich_text": rich("mine: 1")})),
            block(12, "divider", json!({})),
        ],
    );
    let target = Target::new(&[]);
    notion.import(&[], &target);
    assert_eq!(target.read("Notion/Home.md"), "***\n\nmine: 1\n\n---\n");
}
