use std::sync::Arc;

use jiff::tz::TimeZone;
use markdown::{Date, patch_frontmatter};
use pretty_assertions::assert_eq;
use properties::{
    Collation, PropertyTypes, Value, VaultSchema,
    database::{
        ConfigError, Database, DatabaseConfig, DatabaseNote, Environment, Evaluation, Group,
        GroupKey, Row, ViewKind,
    },
};
use proptest::prelude::*;

const SCHEMA: &str = r#"{
    "version": 1,
    "properties": [
        {
            "id": "00000000-0000-4000-8000-000000000001",
            "key": "status",
            "name": "Status",
            "type": "select",
            "createdAt": "2026-01-01T00:00:00Z",
            "options": [
                {"id": "00000000-0000-4000-8000-0000000000a1", "label": "To do", "color": "gray"},
                {"id": "00000000-0000-4000-8000-0000000000a2", "label": "Done", "color": "green"}
            ],
            "multiple": true
        }
    ]
}"#;

const TODO: &str = "00000000-0000-4000-8000-0000000000a1";
const DONE: &str = "00000000-0000-4000-8000-0000000000a2";

fn environment() -> Environment {
    let types = PropertyTypes::default();
    Environment {
        schema: Arc::new(VaultSchema::parse(SCHEMA, &types).expect("a schema")),
        types: Arc::new(types),
        collation: Arc::new(Collation::new("en").expect("a locale")),
        current_user: Some("ana".to_owned()),
        today: Date::parse("2026-10-11").expect("a day"),
        time_zone: TimeZone::UTC,
    }
}

fn config(views: &[&str]) -> DatabaseConfig {
    let views: String = views.iter().map(|view| format!("    - {view}\n")).collect();
    let note = format!("---\ndatabase:\n  views:\n{views}---\n");
    DatabaseNote::read(&note).expect("a database").config
}

fn row(name: &str, properties: &str) -> Row {
    let source = format!("---\n{properties}\n---\n");
    Row::read(format!("Work/{name}.md").into(), &source, 0, 0)
}

#[test]
fn a_moved_row_only_changes_the_value_of_its_group() {
    let rows = [row("One", &format!("status: [{TODO}, other]\nteam: Red"))];
    let config = config(&["{id: a, type: board, group: status}"]);
    let database = Database::new(config, rows, environment());
    let row = database.id("Work/One.md").expect("the row");
    let moved = |key: &str, from: &str, to: Option<&str>| {
        let group = |value: &str| GroupKey::Value {
            key: value.to_lowercase(),
            value: Value::String(value.to_owned()),
        };
        let to = to.map_or(GroupKey::NoValue, group);
        let property = database.property(key).expect("the property");
        database.moved_value(row, property, Some(&group(from)), &to)
    };
    let list = |items: &[&str]| {
        let items = items.iter().map(|item| Value::String((*item).to_owned()));
        Some(Value::List(items.collect()))
    };
    assert_eq!(moved("status", TODO, Some(DONE)), list(&["other", DONE]));
    assert_eq!(moved("status", TODO, Some("other")), list(&["other"]));
    assert_eq!(moved("status", TODO, None), list(&["other"]));
    assert_eq!(
        moved("team", "Red", Some("Blue")),
        Some(Value::String("Blue".to_owned()))
    );
    assert_eq!(moved("team", "Red", None), None);
}

#[test]
fn a_move_keeps_the_place_of_the_rows_that_a_filter_hides() {
    let view = "{id: v, type: board, group: status, order: [D, Hidden, A, B, C], \
                filters: [{key: points, op: gte, value: 2}]}";
    let points = |name| row(name, "points: 2");
    let rows = [
        points("A"),
        points("B"),
        points("C"),
        points("D"),
        row("Hidden", "points: 1"),
    ];
    let database = Database::new(config(&[view]), rows, environment());
    let shown = database.evaluate("v", "").expect("the view");
    assert_eq!(shown.rows().len(), 4);
    let order = database.moved_order(shown.view(), "Work/C.md", "Work/A.md", false);
    let order = order.expect("both rows are there");
    assert_eq!(order, ["D", "Hidden", "C", "A", "B"]);
}

#[test]
fn settings_of_a_newer_version_stay_in_the_note() {
    let source = "---\ndatabase:\n  version: 1\n  theme: dark\n  views:\n    \
        - {id: line, type: timeline, zoom: 2}\n    \
        - {id: t, type: table, density: high, filters: [{key: a, op: near, value: 1}, {key: a, op: is, value: 1, note: x}]}\n    \
        - {id: t, type: board}\n  templates:\n    - {id: only-an-id}\n---\nBody\n";
    let mut note = DatabaseNote::read(source).expect("a database");
    assert_eq!(note.error, None);
    assert_eq!(note.config.views.len(), 1);
    let id = note.config.add_view(ViewKind::Table);
    note.config.view_mut(&id).expect("the new view").name = "New".to_owned();
    let patch = patch_frontmatter(source, &[note.change().expect("the version is known")]);
    let patched = patch.expect("a patch").apply(source);
    for kept in [
        "theme: dark",
        "type: timeline",
        "zoom: 2",
        "density: high",
        "op: near",
        "note: x",
        "type: board",
        "id: only-an-id",
        "name: New",
    ] {
        assert!(patched.contains(kept), "{kept} is missing in {patched}");
    }
    assert_eq!(DatabaseNote::read(&patched), Some(note));
}

#[test]
fn settings_that_would_be_damaged_are_not_written() {
    let error = |source: &str| {
        let note = DatabaseNote::read(source).expect("a database");
        note.change().err()
    };
    assert_eq!(
        error("---\ndatabase: {version: 2, views: []}\n---\n"),
        Some(ConfigError::UnknownVersion("2".to_owned()))
    );
    assert_eq!(
        error("---\ndatabase: [\n---\n"),
        Some(ConfigError::Unreadable)
    );
    assert_eq!(error("---\ndatabase:\n---\n"), None);
    assert_eq!(error("---\ndatabase: yes\n---\n"), None);
}

const VALUES: &[(&str, &[&str])] = &[
    ("status", &[TODO, DONE, "gone", "''", "null"]),
    (
        "status",
        &[
            "[00000000-0000-4000-8000-0000000000a2, 00000000-0000-4000-8000-0000000000a1]",
            "[]",
        ],
    ),
    ("points", &["1", "2.5", "10", "-3", "many", "null", "'2'"]),
    (
        "team",
        &[
            "Red",
            "red",
            "Blue 9",
            "Blue 10",
            "[Red, blue 9]",
            "''",
            "{a: 1}",
            "true",
        ],
    ),
    (
        "due",
        &[
            "2026-10-11",
            "2026-10-12",
            "2026-10-11T23:00:00Z",
            "soon",
            "null",
        ],
    ),
    ("done", &["true", "false", "'true'", "null", "1"]),
    ("extra", &["1", "x", "2026-10-11", "null", "[]"]),
];

fn any_properties() -> impl Strategy<Value = String> {
    let property = prop::sample::select(VALUES).prop_flat_map(|(key, values)| {
        prop::sample::select(values).prop_map(move |value| (key, value))
    });
    prop::collection::vec(property, 0..6).prop_map(|properties| {
        let properties: std::collections::BTreeMap<_, _> = properties.into_iter().collect();
        properties
            .into_iter()
            .rev()
            .map(|(key, value)| format!("{key}: {value}\n"))
            .collect()
    })
}

#[derive(Clone, Debug)]
enum Step {
    Upsert(u8, String, i64),
    Remove(u8),
    NextDay,
}

fn any_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => (0_u8..12, any_properties(), 0_i64..3)
            .prop_map(|(name, properties, modified)| Step::Upsert(name, properties, modified)),
        3 => (0_u8..12).prop_map(Step::Remove),
        1 => Just(Step::NextDay),
    ]
}

const VIEWS: &[&str] = &[
    "{id: v0, type: table}",
    "{id: v1, type: board, group: status, sort: [{key: points, dir: desc}]}",
    "{id: v2, type: board, group: team, sort: [{key: team, dir: asc}, {key: $edited, dir: desc}]}",
    "{id: v3, type: board, group: extra, sort: [{key: extra, dir: desc}]}",
    "{id: v4, type: calendar, date: due, sort: [{key: status, dir: asc}]}",
    "{id: v5, type: board, group: done, filters: [{key: points, op: gte, value: 2}]}",
    "{id: v6, type: table, group: points, order: [N7, N1, N3], filters: [{key: team, op: contains, value: red}]}",
    "{id: v7, type: table, filters: [{key: due, op: is, value: $today}, {key: extra, op: is_not, value: 1}]}",
    "{id: v8, type: calendar, date: extra, filters: [{key: status, op: is_not_empty}]}",
];

fn assert_same(database: &Database, evaluations: &[Evaluation]) -> Result<(), TestCaseError> {
    for evaluation in evaluations {
        let view = evaluation.view();
        let full = database.evaluate(&view.id, "").expect("the view");
        prop_assert_eq!(evaluation.rows(), full.rows(), "rows of {}", &view.id);
        prop_assert_eq!(evaluation.groups(), full.groups(), "groups of {}", &view.id);
        prop_assert_eq!(evaluation.days(), full.days(), "days of {}", &view.id);
        prop_assert_eq!(evaluation.undated(), full.undated());
    }
    Ok(())
}

/// The rows of each group by title, which does not depend on where a database keeps them.
fn by_title(database: &Database, groups: &[Group]) -> Vec<(GroupKey, Vec<String>)> {
    groups
        .iter()
        .map(|group| {
            let rows = group.rows.iter();
            let titles = rows.map(|id| database.row(*id).expect("the row").title.clone());
            (group.key.clone(), titles.collect())
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 32,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn an_incremental_update_equals_a_full_evaluation(
        steps in prop::collection::vec(any_step(), 1..30),
        batch in 1_usize..4,
    ) {
        let config = config(VIEWS);
        let mut database = Database::new(config.clone(), [], environment());
        let evaluate = |database: &Database| -> Vec<Evaluation> {
            config
                .views
                .iter()
                .map(|view| database.evaluate(&view.id, "").expect("the view"))
                .collect()
        };
        let mut evaluations = evaluate(&database);
        for steps in steps.chunks(batch) {
            let mut changes = Vec::new();
            for step in steps {
                match step {
                    Step::Upsert(name, properties, modified) => {
                        let mut row = row(&format!("N{name}"), properties);
                        row.modified = *modified;
                        changes.push(database.upsert(row));
                    }
                    Step::Remove(name) => {
                        changes.extend(database.remove(&format!("Work/N{name}.md")));
                    }
                    Step::NextDay => {
                        let mut environment = database.environment().clone();
                        environment.today = environment.today.add_days(1).expect("a day");
                        database.set_environment(environment);
                        changes.clear();
                        evaluations = evaluate(&database);
                    }
                }
            }
            for change in &changes {
                for evaluation in &mut evaluations {
                    evaluation.apply(&database, change);
                }
            }
            assert_same(&database, &evaluations)?;
        }

        let rows: Vec<_> = database.rows().map(|(_, row)| row.clone()).collect();
        let fresh = Database::new(config.clone(), rows, database.environment().clone());
        prop_assert_eq!(database.properties(), fresh.properties());
        for evaluation in &evaluations {
            let fresh_evaluation = fresh.evaluate(&evaluation.view().id, "").expect("the view");
            prop_assert_eq!(
                by_title(&database, evaluation.groups()),
                by_title(&fresh, fresh_evaluation.groups())
            );
        }
    }

    #[test]
    fn hostile_notes_never_panic(
        yaml in "([a-z$!&*:?|>'\"{}\\[\\],# \\-\\n\\t0-9.é🎉]{0,60}\n?){0,3}",
        body in "[a-z!\\[\\]()<>|#`~ *\\-0-9.\\nñ🎉]{0,80}",
    ) {
        for yaml in [yaml.clone(), format!("database: {yaml}"), format!("database:\n  views: [{yaml}]")] {
            let source = format!("---\n{yaml}\n---\n{body}");
            let hostile = Row::read("A/B.md".into(), &source, 0, 0);
            if let Some(note) = DatabaseNote::read(&source) {
                let database = Database::new(note.config.clone(), [hostile], environment());
                for view in note.config.views.iter() {
                    prop_assert!(database.evaluate(&view.id, "a").is_some());
                }
                if let Ok(change) = note.change()
                    && let Ok(patch) = patch_frontmatter(&source, &[change])
                {
                    let read = DatabaseNote::read(&patch.apply(&source)).map(|note| note.config);
                    prop_assert_eq!(read, Some(note.config));
                }
            }
        }
    }
}
