//! Compares the crate with what the first apps, in TypeScript, did, as
//! `fixtures/properties` recorded it.
//!
//! Each difference is listed here with the reason. A new one makes the test fail.

use std::{fmt::Debug, sync::Arc};

use jiff::tz::TimeZone;
use markdown::{
    ClockTime, Date, Document, PropertyChange, Reminder, Repeat, RepeatUnit, patch_frontmatter,
    patch_task, toggle_task,
};
use pretty_assertions::assert_eq;
use properties::{
    Actor, Authors, BaseType, Collation, Color, Device, Factory, Label, NewProperty, NoteSource,
    OptionId, Person, PropertyDefinition, PropertyId, PropertyMap, PropertyType, PropertyTypes,
    ResolvedProperty, SuggestionIndex, Timestamp, Value, VaultSchema,
    database::{
        Database, DatabaseConfig, DatabaseNote, Environment, FilterOperator, GroupKey, Preset,
        PresetNote, Row, RowFace, RowId, ViewKind, database_note_path, is_database_note_path,
        is_row_path, month_grid, row_title,
    },
    hidden_properties, observe_properties, property_link, read_draft, toggle_value,
    visible_properties,
};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use uuid::Uuid;

macro_rules! cases {
    ($name:literal) => {
        cases(include_str!(concat!(
            "../../../fixtures/properties/",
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

fn text<'a>(json: &'a Json, key: &str) -> &'a str {
    json[key].as_str().unwrap_or_default()
}

fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => match number.as_f64().expect("a number") {
            number if number.fract() == 0.0 && number.abs() < 9e15 => Value::Integer(number as i64),
            number => Value::Float(number),
        },
        Json::String(text) => Value::String(text.clone()),
        Json::Array(items) => Value::List(items.iter().map(value).collect()),
        Json::Object(entries) => Value::Map(
            entries
                .iter()
                .map(|(key, item)| (key.clone(), value(item)))
                .collect(),
        ),
    }
}

fn json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(value) => json!(value),
        Value::Integer(number) => json!(number),
        Value::Float(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
            json!(*number as i64)
        }
        Value::Float(number) => json!(number),
        Value::String(text) => json!(text),
        Value::List(items) => items.iter().map(json).collect(),
        Value::Map(entries) => entries
            .iter()
            .map(|(key, value)| (key.clone(), json(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
    }
}

fn map_json(map: &PropertyMap) -> Json {
    json(&Value::Map(map.clone().into_iter().collect()))
}

fn schema(json: &Json) -> VaultSchema {
    VaultSchema::parse(&json.to_string(), &PropertyTypes::default()).expect("a valid schema")
}

fn collation() -> Collation {
    Collation::new("en-US").expect("a locale")
}

fn now() -> Timestamp {
    Timestamp::parse("2026-10-11T12:00:00.000Z").expect("a time")
}

/// The ids that the recorder uses, in the same order.
fn with_factory<T>(run: impl FnOnce(&mut Factory<'_>) -> T) -> T {
    let mut next = 0_u64;
    let mut new_id = || {
        next += 1;
        Uuid::parse_str(&format!("00000000-0000-4000-9000-{next:012}")).expect("an id")
    };
    run(&mut Factory {
        new_id: &mut new_id,
        now: now(),
    })
}

/// Fails for each case that differs and is not in `known`, and for each known one that agrees.
fn compare<T: PartialEq + Debug>(
    results: impl IntoIterator<Item = (String, T, T)>,
    known: &[(&str, T)],
) {
    let mut found = Vec::new();
    for (name, actual, expected) in results {
        if actual != expected {
            let is_known = known
                .iter()
                .any(|(known, result)| *known == name && *result == actual);
            assert!(
                is_known,
                "{name}\n  Rust: {actual:?}\n  TypeScript: {expected:?}"
            );
            found.push(name);
        }
    }
    for (name, _) in known {
        assert!(found.iter().any(|found| found == name), "{name} agrees now");
    }
}

#[test]
fn frontmatter_edits_store_the_same_values() {
    let mut same_bytes = 0;
    let mut refused_here = Vec::new();
    let mut refused_there = Vec::new();
    let cases = cases!("frontmatter");
    for (input, expected) in &cases {
        let source = text(input, "source");
        let key = text(input, "key").to_owned();
        let change = match input.get("value") {
            Some(new) => PropertyChange::Set {
                key,
                value: value(new),
            },
            None => PropertyChange::Remove { key },
        };
        let patched = patch_frontmatter(source, std::slice::from_ref(&change))
            .map(|patch| patch.apply(source));
        let Ok(patched) = patched else {
            if !expected.is_null() {
                refused_here.push(source);
            }
            continue;
        };
        let actual = PropertyMap::read(&patched).expect("the result can be read");
        if expected.is_null() {
            refused_there.push((source, patched));
            continue;
        }
        assert_eq!(
            map_json(&actual),
            expected["properties"],
            "{change:?} in {source:?} gives {patched:?}"
        );
        same_bytes += usize::from(patched == text(expected, "text"));
    }
    assert_eq!(refused_here, [""; 0]);
    let empty = "---\n---\nBody";
    assert_eq!(
        refused_there,
        vec![(empty, empty.to_owned()); 3],
        "TypeScript cannot remove a property from an empty block"
    );
    assert!(same_bytes * 3 > cases.len(), "{same_bytes} keep the bytes");
}

fn read_repeat(json: &Json) -> Repeat {
    Repeat {
        unit: match text(json, "unit") {
            "day" => RepeatUnit::Day,
            "week" => RepeatUnit::Week,
            "month" => RepeatUnit::Month,
            _ => RepeatUnit::Year,
        },
        interval: json["interval"].as_u64().expect("an interval") as u32,
        day_of_month: json["dayOfMonth"].as_u64().map(|day| day as u8),
        when_done: json["whenDone"] == true,
    }
}

fn read_time(json: &Json) -> Option<ClockTime> {
    let (hour, minute) = json.as_str()?.split_once(':')?;
    ClockTime::new(hour.parse().ok()?, minute.parse().ok()?)
}

fn patch_line(line: &str, today: Date, patch: &Json) -> String {
    if patch.is_null() {
        return match toggle_task(line, 0, today) {
            Some(toggled) => toggled.patch.apply(line),
            None => line.to_owned(),
        };
    }
    let document = Document::parse(line).expect("the line fits");
    let task = document.tasks().next();
    let mut fields = task
        .as_ref()
        .map(|task| task.fields.clone())
        .unwrap_or_default();
    let mut checked = task.is_some_and(|task| task.checked);
    let date = |json: &Json| json.as_str().and_then(Date::parse);
    for (key, new) in patch.as_object().expect("a patch") {
        match key.as_str() {
            "status" => checked = new == "done",
            "title" => fields.title = new.as_str().unwrap_or_default().to_owned(),
            "due" => fields.due = date(new),
            "time" => fields.time = read_time(new),
            "reminder" => {
                fields.reminder = read_time(&new["time"]).map(|time| Reminder {
                    date: date(&new["date"]),
                    time,
                });
            }
            "repeat" => fields.repeat = (!new.is_null()).then(|| read_repeat(new)),
            "doneDate" => fields.done = date(new),
            _ => panic!("unknown field {key}"),
        }
    }
    patch_task(line, 0, checked, &fields).map_or(line.to_owned(), |patch| patch.apply(line))
}

#[test]
fn task_edits_write_the_same_line() {
    let results = cases!("tasks").into_iter().map(|(input, expected)| {
        let line = text(&input, "line");
        let today = Date::parse(text(&input, "today")).expect("a day");
        let mut actual = patch_line(line, today, &input["patch"]);
        if line.contains("]  ") {
            assert!(actual.contains("]  "), "the blanks after the checkbox stay");
            actual = actual.replacen("]  ", "] ", 1);
        }
        (
            format!("{line} + {}", input["patch"]),
            actual,
            expected.as_str().expect("a line").to_owned(),
        )
    });
    let kept = "- [ ] ".to_owned();
    compare(
        results,
        &[
            (r#"- [ ]  + {"due":null}"#, kept.clone()),
            (r#"- [ ]  + {"reminder":null}"#, kept.clone()),
            (r#"- [ ]  + {"repeat":null}"#, kept),
        ],
    );
}

#[test]
fn values_have_the_same_rules() {
    let results = cases!("values").into_iter().map(|(input, expected)| {
        let PropertyType::BuiltIn(kind) = PropertyType::parse(text(&input, "type")) else {
            panic!("unknown type in {input}");
        };
        let is_valid = kind.validate(&value(&input["value"])).is_ok();
        (input.to_string(), json!(is_valid), expected)
    });
    compare(results, &[]);
}

#[test]
fn drafts_and_links_read_the_same() {
    let types = PropertyTypes::default();
    let results = cases!("drafts").into_iter().map(|(input, expected)| {
        let kind = PropertyType::parse(text(&input, "type"));
        let draft = text(&input, "draft");
        let mut actual = match read_draft(&kind, &types, draft) {
            Ok(None) => json!({"kind": "remove"}),
            Ok(Some(value)) => json!({"kind": "set", "value": json(&value)}),
            Err(_) => json!({"kind": "invalid"}),
        };
        let base = types.base(&kind).expect("a built-in type");
        actual["link"] = json!(property_link(base, draft));
        (input.to_string(), actual, expected)
    });
    compare(results, &[]);
}

#[test]
fn toggles_give_the_same_list() {
    let results = cases!("toggles").into_iter().map(|(input, expected)| {
        let definition: PropertyDefinition =
            serde_json::from_value(input["definition"].clone()).expect("a definition");
        let current = value(&input["current"]);
        let item = text(&input, "item");
        let toggled = toggle_value(&definition, &PropertyTypes::default(), Some(&current), item);
        (input.to_string(), json(&toggled), expected)
    });
    compare(results, &[]);
}

#[test]
fn schemas_are_accepted_and_written_the_same() {
    let results = cases!("schemas").into_iter().map(|(input, expected)| {
        let schema = VaultSchema::parse(&input["schema"].to_string(), &PropertyTypes::default());
        let written = schema
            .ok()
            .map(|schema| schema.to_json().expect("a schema can be written"));
        (input.to_string(), json!(written), expected)
    });
    compare(results, &[]);
}

#[test]
fn definitions_change_the_same_way() {
    let types = PropertyTypes::default();
    let label = |text: &str| Label::parse(text).expect("a label");
    let results = cases!("definitions").into_iter().map(|(input, expected)| {
        let schema = schema(&input["schema"]);
        let mut definition = PropertyId::parse(text(&input, "id"))
            .ok()
            .and_then(|id| schema.by_id(&id))
            .map(|definition| PropertyDefinition::clone(definition));
        let kind = PropertyType::parse(text(&input, "type"));
        let existing = definition.as_mut();
        let actual = with_factory(|factory| match (text(&input, "action"), existing) {
            ("create", None) => {
                let property = NewProperty {
                    name: label(text(&input, "name")),
                    kind,
                    key: None,
                };
                json!(PropertyDefinition::new(property, &schema, &types, factory))
            }
            ("duplicate", Some(definition)) => json!(definition.duplicate(&schema, factory)),
            ("change-type", Some(definition)) => {
                definition.change_kind(kind, &types);
                json!(definition)
            }
            ("add-option", Some(definition)) => {
                let color = Color::parse(text(&input, "color")).ok();
                let id = definition.add_option(label(text(&input, "option")), color, factory);
                json!(definition.option(id.as_str()))
            }
            ("remove-option", Some(definition)) => {
                let id = OptionId::parse(text(&input, "option")).expect("an option id");
                definition.remove_option(&id);
                json!(definition)
            }
            ("sorted-options", Some(definition)) => definition
                .sorted_options(&collation())
                .iter()
                .map(|option| json!(option.label))
                .collect(),
            _ => panic!("unknown input {input}"),
        });
        (input.to_string(), actual, expected)
    });
    compare(results, &[]);
}

#[test]
fn authors_resolve_to_the_same_people() {
    let results = cases!("actors").into_iter().map(|(input, expected)| {
        let context = &input["context"];
        let list = |key: &str| context[key].as_array().expect("a list").clone();
        let owned = |json: &Json, key: &str| text(json, key).to_owned();
        let authors = Authors {
            user: Some(owned(context, "currentUserId")),
            members: list("members")
                .iter()
                .map(|member| Person {
                    id: owned(member, "id"),
                    label: owned(member, "label"),
                    email: None,
                    avatar_url: None,
                })
                .collect(),
            device: owned(context, "currentDeviceId"),
            devices: list("devices")
                .iter()
                .map(|device| Device {
                    id: owned(device, "id"),
                    label: owned(device, "label"),
                })
                .collect(),
        };
        let actual = match authors.resolve(text(&input, "value")) {
            Actor::Person { person, is_current } => {
                json!({"kind": "person", "label": person.label, "current": is_current})
            }
            Actor::Device { label, is_current } => json!({
                "kind": "device",
                "label": label.unwrap_or(if is_current { "This device" } else { "Local device" }),
                "current": is_current,
            }),
            Actor::Unknown => json!({"kind": "unknown", "label": null, "current": false}),
        };
        (input["value"].to_string(), actual, expected)
    });
    compare(results, &[]);
}

fn describe(property: &ResolvedProperty) -> Json {
    json!({"key": property.key(), "name": property.name(), "type": property.kind().name()})
}

fn keys(properties: &[ResolvedProperty]) -> Json {
    properties
        .iter()
        .map(|property| json!(property.key()))
        .collect()
}

#[test]
fn panels_show_the_same_properties() {
    let results = cases!("panels").into_iter().map(|(input, expected)| {
        let schema = schema(&input["schema"]);
        let note = PropertyMap::read(text(&input, "source")).expect("valid frontmatter");
        let observed = observe_properties(&note, &schema);
        let defined = schema.properties().iter().cloned();
        let properties: Vec<_> = defined
            .map(ResolvedProperty::Defined)
            .chain(observed.iter().cloned())
            .collect();
        let revealed = input["revealed"].as_array().expect("a list");
        let visible = visible_properties(&properties, &note, &NoteSource::default(), |key| {
            revealed.iter().any(|revealed| revealed == key)
        });
        let actual = json!({
            "observed": observed.iter().map(describe).collect::<Vec<_>>(),
            "visible": keys(&visible),
            "hidden": keys(&hidden_properties(&properties, &visible)),
        });
        (input["source"].to_string(), actual, expected)
    });
    compare(results, &[]);
}

#[test]
fn suggestions_have_the_same_order() {
    let results = cases!("suggestions").into_iter().map(|(input, expected)| {
        let notes: Vec<_> = input["sources"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|source| {
                PropertyMap::read(source.as_str().unwrap_or_default()).expect("valid frontmatter")
            })
            .collect();
        let index = SuggestionIndex::build(&schema(&input["schema"]), &notes);
        let query = text(&input, "query");
        let actual = index
            .suggest(query, &collation())
            .into_iter()
            .map(|property| json!(property.key()))
            .collect();
        (query.to_owned(), actual, expected)
    });
    compare(results, &[]);
}

fn row(input: &Json) -> Row {
    let source = text(input, "source");
    let modified = input["mtime"].as_i64().unwrap_or_default();
    Row::read(
        text(input, "path").into(),
        source,
        modified,
        source.len() as u64,
    )
}

#[test]
fn rows_have_the_same_text() {
    let results = cases!("rows").into_iter().map(|(input, expected)| {
        let row = row(&input);
        let face = RowFace::read(&row.title, text(&input, "source"));
        let actual = json!({
            "path": &*row.path,
            "title": row.title,
            "meta": map_json(&row.properties),
            "excerpt": row.excerpt,
            "preview": face.preview,
            "cover": face.cover,
        });
        (input["source"].to_string(), actual, expected)
    });
    compare(results, &[]);
}

#[test]
fn paths_have_the_same_role() {
    let results = cases!("paths").into_iter().map(|(input, expected)| {
        let (path, folder) = (text(&input, "path"), text(&input, "folder"));
        let actual = json!({
            "title": row_title(path),
            "isFolderNote": is_database_note_path(path),
            "isRow": is_row_path(path, folder),
            "folderNote": database_note_path(folder),
        });
        (path.to_owned(), actual, expected)
    });
    compare(results, &[]);
}

#[test]
fn months_have_the_same_days() {
    let results = cases!("months").into_iter().map(|(input, expected)| {
        let number = |key: &str| input[key].as_u64().expect("a number");
        let first_weekday = if number("weekStartsOn") == 1 { 0 } else { 6 };
        let days = month_grid(number("year") as u16, number("month") as u8, first_weekday);
        let actual = days
            .into_iter()
            .map(|day| json!({"date": day.date.to_string(), "inMonth": day.in_month}))
            .collect();
        (input.to_string(), actual, expected)
    });
    compare(results, &[]);
}

#[test]
fn settings_read_and_write_the_same() {
    let results = cases!("configs").into_iter().map(|(input, expected)| {
        let actual = DatabaseNote::read(text(&input, "source")).map(|note| {
            let mut config = note.config;
            if let Some(kind) = ViewKind::ALL
                .into_iter()
                .find(|kind| kind.id() == text(&input, "add"))
            {
                config.add_view(kind);
            }
            if let [from, to] = input["rename"].as_array().map_or(&[][..], Vec::as_slice) {
                config.rename_row(
                    from.as_str().unwrap_or_default(),
                    to.as_str().unwrap_or_default(),
                );
            }
            json!({"value": json(&config.to_value()), "hasError": note.error.is_some()})
        });
        (input.to_string(), json!(actual), expected)
    });
    compare(results, &[]);
}

fn base_name(base: BaseType) -> &'static str {
    match base {
        BaseType::Text => "text",
        BaseType::Number => "number",
        BaseType::Select => "select",
        BaseType::Tags => "tags",
        BaseType::Person => "person",
        BaseType::Date => "date",
        BaseType::Checkbox => "checkbox",
        BaseType::Url => "url",
        BaseType::Email => "email",
        BaseType::Phone => "phone",
    }
}

fn group_json(database: &Database, view: &str, key: &GroupKey, rows: Json) -> Json {
    let (id, fallback) = match key {
        GroupKey::All => ("all".to_owned(), ""),
        GroupKey::NoValue => ("$none".to_owned(), "No value"),
        GroupKey::Checked(true) => ("true".to_owned(), "true"),
        GroupKey::Checked(false) => ("false".to_owned(), "false"),
        GroupKey::Option(option) => (option.id.to_string(), ""),
        GroupKey::Value { key, .. } => (key.clone(), ""),
    };
    let view = database.config().view(view).expect("the view");
    json!({
        "key": id,
        "label": key.label().unwrap_or(fallback.to_owned()),
        "rows": rows,
        "preset": map_json(&database.new_row_properties(view, Some(key), None)),
    })
}

fn query_database(input: &Json) -> Json {
    let context = &input["context"];
    let environment = Environment {
        schema: Arc::new(schema(&input["schema"])),
        types: Arc::default(),
        collation: Arc::new(collation()),
        current_user: context["currentUserId"].as_str().map(str::to_owned),
        today: Date::parse(text(context, "today")).expect("a day"),
        time_zone: match text(input, "timeZone") {
            "America/Sao_Paulo" => TimeZone::fixed(jiff::tz::offset(-3)),
            _ => TimeZone::fixed(jiff::tz::offset(9)),
        },
    };
    let types = environment.types.clone();
    let config = DatabaseNote::read(text(input, "config")).expect("a database");
    let rows = input["rows"].as_array().expect("rows").iter().map(row);
    let database = Database::new(config.config, rows, environment);
    let titles = |rows: &[RowId]| -> Json {
        rows.iter()
            .map(|id| json!(database.row(*id).expect("the row").title))
            .collect()
    };
    let views = database.config().views.iter().map(|view| {
        let result = database.evaluate(&view.id, "").expect("the view");
        let groups = result
            .groups()
            .iter()
            .map(|group| group_json(&database, &view.id, &group.key, titles(&group.rows)));
        let days: serde_json::Map<_, _> = result
            .days()
            .iter()
            .map(|(day, rows)| (day.to_string(), titles(rows)))
            .collect();
        json!({
            "rows": titles(result.rows()),
            "groups": groups.collect::<Vec<_>>(),
            "days": days,
            "undated": titles(result.undated()),
            "columns": database
                .columns(view)
                .iter()
                .map(|property| property.key())
                .collect::<Vec<_>>(),
            "accent": database.accent(view).map(ResolvedProperty::key),
            "choosesGroup": database.group_key(view) != view.group.as_deref(),
            "choosesDate": view.kind == ViewKind::Calendar
                && database.date_key(view) != view.date.as_deref(),
        })
    });
    let first = database.config().views.iter().next().expect("a view");
    let searches = input["searches"].as_array().expect("searches").iter();
    json!({
        "properties": database
            .properties()
            .iter()
            .map(|property| {
                let base = property.base(&types);
                let mut description = describe(property);
                description["base"] = json!(base_name(base));
                description["operators"] = FilterOperator::for_base(base)
                    .iter()
                    .map(|operator| json!(operator.id()))
                    .collect();
                description["readOnly"] = json!(database.is_read_only(property.key()));
                description
            })
            .collect::<Vec<_>>(),
        "views": views.collect::<Vec<_>>(),
        "searches": searches
            .map(|search| {
                let search = search.as_str().unwrap_or_default();
                titles(database.evaluate(&first.id, search).expect("the view").rows())
            })
            .collect::<Vec<_>>(),
    })
}

/// TypeScript shows a card twice in a group when its list has the same option twice.
fn without_repeats(mut view: Json) -> Json {
    for group in view["groups"].as_array_mut().expect("groups") {
        group["rows"]
            .as_array_mut()
            .expect("rows")
            .dedup_by(|left, right| left == right);
    }
    view
}

#[test]
fn views_have_the_same_rows_and_groups() {
    for (input, expected) in cases!("queries") {
        let actual = query_database(&input);
        assert_eq!(actual["properties"], expected["properties"]);
        assert_eq!(actual["searches"], expected["searches"]);
        let views = |json: &Json| json["views"].as_array().expect("views").clone();
        for (index, (actual, expected)) in views(&actual).iter().zip(&views(&expected)).enumerate()
        {
            let mut expected = without_repeats(expected.clone());
            for group in expected["groups"].as_array_mut().expect("groups") {
                // TypeScript stores the token when it is inside of a list.
                if group["preset"]["owner"] == json!(["$me", "u2"]) {
                    group["preset"]["owner"] = json!(["u1", "u2"]);
                }
            }
            // In TypeScript the page chose the property that a view does not have.
            let is_recorded = |part: &str| match part {
                "groups" => actual["choosesGroup"] == false,
                "days" | "undated" => actual["choosesDate"] == false,
                _ => true,
            };
            let parts = ["rows", "groups", "days", "undated", "columns", "accent"];
            for part in parts.into_iter().filter(|part| is_recorded(part)) {
                assert_eq!(actual[part], expected[part], "{part} of view {index}");
            }
        }
    }
}

fn notes_json(notes: &[PresetNote]) -> Json {
    notes
        .iter()
        .map(|note| {
            json!({
                "title": note.title,
                "meta": map_json(&note.properties),
                "body": note.body,
            })
        })
        .collect()
}

/// Leaves out empty text, which only one side writes.
fn preset_json(preset: &Preset) -> Json {
    serde_json::from_str(&preset.to_json().expect("a preset can be written")).expect("JSON")
}

#[test]
fn presets_build_the_same_database() {
    let built_in = Preset::built_in().expect("the built-in presets");
    assert_eq!(built_in.len(), 5);
    let results = cases!("presets").into_iter().map(|(input, expected)| {
        let schema = schema(&input["schema"]);
        let preset = match input.get("json") {
            Some(json) => Preset::parse(&json.to_string()).ok(),
            None => built_in
                .iter()
                .find(|preset| preset.id == text(&input, "id"))
                .cloned(),
        };
        let actual = preset.map(|preset| {
            let built = with_factory(|factory| {
                preset
                    .build(&schema, &PropertyTypes::default(), factory)
                    .expect("the schema stays valid")
            });
            let config: &DatabaseConfig = &built.config;
            let exported =
                Preset::from_database("Copy", "A copy", config, &built.schema, &built.samples);
            let schema: Json =
                serde_json::from_str(&built.schema.to_json().expect("a schema")).expect("JSON");
            json!({
                "preset": preset_json(&preset),
                "schema": schema,
                "changesSchema": built.changes_schema,
                "config": json(&config.to_value()),
                "samples": notes_json(&built.samples),
                "exported": preset_json(&exported),
            })
        });
        (input.to_string(), json!(actual), expected)
    });
    compare(results, &[]);
}
