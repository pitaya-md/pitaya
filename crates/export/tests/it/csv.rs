use std::sync::Arc;

use export::{csv, view_rows};
use jiff::tz::TimeZone;
use markdown::Date;
use pretty_assertions::assert_eq;
use properties::{
    Authors, Collation, Person, PropertyTypes, VaultSchema,
    database::{Database, DatabaseNote, Environment, Row},
};

fn line(cells: &[&str]) -> String {
    let row = cells.iter().map(|cell| (*cell).to_owned()).collect();
    csv(&[row]).trim_start_matches('\u{feff}').to_owned()
}

#[test]
fn cells_keep_separators_quotes_and_line_breaks() {
    assert_eq!(
        line(&["a", "b, c", "say \"d\"", "e\nf", ""]),
        "a,\"b, c\",\"say \"\"d\"\"\",\"e\nf\",\r\n"
    );
}

#[test]
fn no_cell_runs_as_a_formula_and_numbers_stay() {
    assert_eq!(
        line(&["=1+1", "+cmd|x", "-2+3", "@SUM(A1)", " =1", "\t=1"]),
        "'=1+1,'+cmd|x,'-2+3,'@SUM(A1),' =1,\"'\t=1\"\r\n"
    );
    let numbers = line(&["-12.5", "+3", "-1.5e3", "-1", "a-b"]);
    assert_eq!(numbers, "-12.5,+3,-1.5e3,-1,a-b\r\n");
    assert_eq!(line(&["-1,5"]), "\"-1,5\"\r\n");
}

const SCHEMA: &str = r#"{
    "version": 1,
    "properties": [{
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
    }]
}"#;

const SETTINGS: &str = "---
database:
  views:
    - {id: a, type: table, columns: [points, status, created_by], sort: [{key: points, dir: asc}], filters: [{key: points, op: lt, value: 5}]}
---
";

#[test]
fn a_view_gives_its_columns_and_rows_as_people_read_them() {
    let types = PropertyTypes::default();
    let environment = Environment {
        schema: Arc::new(VaultSchema::parse(SCHEMA, &types).unwrap()),
        types: Arc::new(types),
        collation: Arc::new(Collation::new("en").unwrap()),
        current_user: None,
        today: Date::parse("2026-10-11").unwrap(),
        time_zone: TimeZone::UTC,
    };
    let row = |name: &str, properties: &str| {
        let source = format!("---\n{properties}\n---\n");
        Row::read(format!("Work/{name}.md").into(), &source, 0, 0)
    };
    let options = "[00000000-0000-4000-8000-0000000000a2, 00000000-0000-4000-8000-0000000000a1]";
    let rows = [
        row("One", "points: 3\ncreated_by: ana"),
        row("Two", &format!("points: -2\nstatus: {options}")),
        row("Hidden", "points: 9"),
    ];
    let settings = DatabaseNote::read(SETTINGS).unwrap();
    let database = Database::new(settings.config, rows, environment);
    let evaluation = database.evaluate("a", "").unwrap();
    let ana = Person {
        id: "ana".to_owned(),
        label: "Ana".to_owned(),
        email: None,
        avatar_url: None,
    };
    let authors = Authors {
        members: vec![ana],
        ..Authors::default()
    };
    let rows = view_rows(&database, &evaluation, &authors);
    assert_eq!(rows[0][..3], ["Name", "Points", "Status"]);
    assert_eq!(rows[1][..3], ["Two", "-2", "Done, To do"]);
    assert_eq!(rows[2][..3], ["One", "3", ""]);
    assert_eq!(rows.len(), 3);
}
