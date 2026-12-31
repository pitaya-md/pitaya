//! Times a view of 20,000 rows with two filters, a sort and a group: all rows, and one row.
//!
//! `cargo bench -p properties`

use std::{
    collections::BTreeSet,
    hint::black_box,
    sync::Arc,
    time::{Duration, Instant},
};

use jiff::tz::TimeZone;
use markdown::Date;
use properties::{
    Collation, PropertyTypes, VaultSchema,
    database::{Database, DatabaseNote, Environment, Row},
};

const ROWS: usize = 20_000;
const FULL_RUNS: usize = 30;
const UPDATE_RUNS: usize = 2_000;
const STATUSES: usize = 5;

fn option_id(index: usize) -> String {
    format!("00000000-0000-4000-8000-0000000000a{index}")
}

fn environment() -> Environment {
    let options: Vec<_> = (0..STATUSES)
        .map(|index| {
            let id = option_id(index);
            format!(r#"{{"id": "{id}", "label": "Status {index}", "color": "blue"}}"#)
        })
        .collect();
    let property = |number: usize, key: &str, kind: &str, options: &str| {
        format!(
            r#"{{"id": "00000000-0000-4000-8000-00000000000{number}", "key": "{key}",
                "name": "{key}", "type": "{kind}", "createdAt": "2026-01-01T00:00:00Z" {options}}}"#
        )
    };
    let options = format!(r#", "options": [{}]"#, options.join(","));
    let schema = format!(
        r#"{{"version": 1, "properties": [{}, {}, {}, {}]}}"#,
        property(1, "status", "select", &options),
        property(2, "due", "date", ""),
        property(3, "points", "number", ""),
        property(4, "owner", "person", ""),
    );
    let types = PropertyTypes::default();
    Environment {
        schema: Arc::new(VaultSchema::parse(&schema, &types).expect("a schema")),
        types: Arc::new(types),
        collation: Arc::new(Collation::new("en-US").expect("a locale")),
        current_user: Some("ana".to_owned()),
        today: Date::parse("2026-10-11").expect("a day"),
        time_zone: TimeZone::UTC,
    }
}

/// About three in four rows match the filters of the view.
fn note(index: usize, points: usize) -> Row {
    let spread = index * 7_919 % ROWS;
    let source = format!(
        "---\nstatus: {}\ndue: 2026-{:02}-{:02}\npoints: {points}\nowner: {}\nteam: Team {}\n\
         tags: [work, area-{}]\n---\n# Note\n\nSome text about the launch plan of row {index}.\n",
        option_id(spread % STATUSES),
        spread % 12 + 1,
        spread / 12 % 28 + 1,
        ["ana", "bruno", "carla"][spread % 3],
        spread % 40,
        spread % 9,
    );
    let path = format!("Work/Projects/Project {spread}.md").into();
    Row::read(
        path,
        &source,
        1_790_000_000_000 + spread as i64,
        source.len() as u64,
    )
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let runs = times.len();
    let (fastest, median, slowest) = (times[0], times[runs / 2], times[runs - 1]);
    let late = times[runs * 95 / 100];
    println!(
        "{name:<34} median {median:>10.2?}  range {fastest:.2?} to {slowest:.2?}  \
         p95 {late:.2?}  n={runs}"
    );
}

fn time_view(name: &str, sort: &str, group: &str, rows: &[Row]) {
    let config = format!(
        "---\ndatabase:\n  views:\n    - id: view\n      type: board\n      group: {group}\n      \
         sort: [{{key: {sort}, dir: asc}}]\n      filters:\n        \
         - {{key: points, op: gte, value: 5}}\n        \
         - {{key: status, op: is_not, value: {}}}\n---\n",
        option_id(4)
    );
    let config = DatabaseNote::read(&config).expect("a database").config;
    let mut database = Database::new(config, rows.iter().cloned(), environment());
    let evaluate = |database: &Database| database.evaluate("view", "").expect("the view");

    let times = (0..FULL_RUNS).map(|_| {
        let started = Instant::now();
        let evaluation = evaluate(black_box(&database));
        let elapsed = started.elapsed();
        black_box(evaluation);
        elapsed
    });
    report(&format!("{name}, all rows"), times.collect());

    let mut evaluation = evaluate(&database);
    let mut lengths = BTreeSet::new();
    let times = (0..UPDATE_RUNS).map(|run| {
        let index = run * 31 % ROWS;
        let row = note(index, (index + run) % 20);
        let started = Instant::now();
        let change = database.upsert(row);
        evaluation.apply(&database, &change);
        let elapsed = started.elapsed();
        lengths.insert(evaluation.rows().len());
        elapsed
    });
    report(&format!("{name}, one row"), times.collect());
    let full = evaluate(&database);
    assert!(lengths.len() > 1, "the updates change the result");
    assert_eq!(evaluation.rows(), full.rows());
    assert_eq!(evaluation.groups(), full.groups());
    println!(
        "{name}: {} of {} rows in {} groups",
        full.rows().len(),
        database.len(),
        full.groups().len()
    );
}

fn main() {
    let rows: Vec<_> = (0..ROWS).map(|index| note(index, index % 20)).collect();
    time_view("date sort, select group", "due", "status", &rows);
    time_view("text sort, text group", "team", "team", &rows);
}
