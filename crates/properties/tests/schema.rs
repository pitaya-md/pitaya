use markdown::PropertyChange;
use pretty_assertions::assert_eq;
use properties::{
    Color, NoteEvent, NoteSource, PropertyMap, PropertyType, PropertyTypes, SchemaError, Timestamp,
    Value, VaultSchema, missing_property_changes, system_changes, system_value,
};

const SCHEMA: &str = r#"{
	"version": 1,
	"properties": [
		{
			"id": "00000000-0000-4000-8000-000000000001",
			"key": "rating",
			"name": "Rating",
			"type": "stars:rating",
			"createdAt": "2026-01-01T00:00:00Z",
			"icon": "star"
		},
		{
			"id": "00000000-0000-4000-8000-000000000002",
			"key": "owner",
			"name": "Owner",
			"type": "person",
			"createdAt": "2026-01-01T00:00:00Z",
			"multiple": true
		},
		{
			"id": "00000000-0000-4000-8000-000000000003",
			"key": "created",
			"name": "Created",
			"type": "created_time",
			"createdAt": "2026-01-01T00:00:00Z"
		},
		{
			"id": "00000000-0000-4000-8000-000000000004",
			"key": "edited",
			"name": "Edited",
			"type": "last_edited_time",
			"createdAt": "2026-01-01T00:00:00Z"
		},
		{
			"id": "00000000-0000-4000-8000-000000000005",
			"key": "editor",
			"name": "Editor",
			"type": "last_edited_by",
			"createdAt": "2026-01-01T00:00:00Z"
		}
	],
	"groups": [
		"later"
	]
}"#;

fn schema() -> VaultSchema {
    VaultSchema::parse(SCHEMA, &PropertyTypes::default()).expect("a schema")
}

#[test]
fn an_option_keeps_the_color_that_the_person_chose() {
    let schema = |color: &str| {
        let option = format!(
            r#""type": "select", "options": [{{
                "id": "00000000-0000-4000-8000-000000000009", "label": "Own", "color": "{color}"
            }}]"#
        );
        let json = SCHEMA.replacen(r#""type": "person""#, &option, 1);
        VaultSchema::parse(&json, &PropertyTypes::default())
    };
    let own = schema("#0A84ff").expect("a schema");
    let options = own.get("owner").expect("a property").options();
    assert_eq!(options[0].color, Color::Custom([0x0a, 0x84, 0xff]));
    let json = own.to_json().expect("the content of the file");
    assert!(json.contains(r##""color": "#0a84ff""##));
    for unknown in ["#0a84f", "#+a84ff", "Blue", ""] {
        assert!(schema(unknown).is_err());
    }
}

fn properties(source: &str) -> PropertyMap {
    PropertyMap::read(&format!("---\n{source}\n---\n")).expect("valid frontmatter")
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn set(key: &str, value: Value) -> PropertyChange {
    PropertyChange::Set {
        key: key.to_owned(),
        value,
    }
}

#[test]
fn fields_of_a_newer_version_stay_in_the_schema() {
    assert_eq!(schema().to_json().expect("a schema can be written"), SCHEMA);
}

#[test]
fn the_key_of_a_property_never_changes() {
    let types = PropertyTypes::default();
    let mut schema = schema();
    let mut changed = schema.properties()[1].as_ref().clone();
    changed.name = properties::Label::parse("People").expect("a name");
    schema.update(changed.clone(), &types).expect("a new name");
    changed.key = changed.name.clone();
    assert!(matches!(
        schema.update(changed.clone(), &types),
        Err(SchemaError::ChangedKey(key)) if key == "owner"
    ));
    assert!(schema.remove(&changed.id).is_some());
    assert!(matches!(
        schema.update(changed, &types),
        Err(SchemaError::MissingProperty(_))
    ));
}

#[test]
fn the_app_writes_system_properties_only_where_they_belong() {
    let schema = schema();
    let now = Timestamp::parse("2026-10-11T12:00:00.000Z").expect("a time");
    let time = || string("2026-10-11T12:00:00.000Z");
    let changes = |event, source: &str| {
        system_changes(event, &schema, &properties(source), &now, Some("device:d1"))
    };
    assert_eq!(changes(NoteEvent::Created, ""), [set("created", time())]);
    assert_eq!(changes(NoteEvent::Created, "created: x"), []);
    assert_eq!(
        changes(NoteEvent::Duplicated, "created: x\nedited: x"),
        [set("created", time())]
    );
    assert_eq!(changes(NoteEvent::Saved, "created: x"), []);
    assert_eq!(
        changes(NoteEvent::Saved, "editor: a\nedited: x"),
        [set("edited", time()), set("editor", string("device:d1"))]
    );
}

#[test]
fn the_server_wins_only_when_it_has_the_last_version() {
    let kind = PropertyType::parse("created_by");
    let mut source = NoteSource {
        created_by: Some("server".to_owned()),
        ..NoteSource::default()
    };
    let note = string("note");
    let show = |source: &NoteSource, current| {
        system_value(&kind, current, source).map(|value| value.into_owned())
    };
    assert_eq!(show(&source, Some(&note)), Some(string("note")));
    assert_eq!(show(&source, None), Some(string("server")));
    source.is_authoritative = true;
    assert_eq!(show(&source, Some(&note)), Some(string("server")));
    source.created_by = None;
    assert_eq!(show(&source, Some(&note)), Some(string("note")));
}

#[test]
fn a_template_adds_only_what_is_missing() {
    let changes =
        missing_property_changes(&properties("a: 1\nb:"), &properties("a: 2\nb: 2\nc:\nd: 4"));
    assert_eq!(changes, [set("c", string("")), set("d", Value::Integer(4))]);
}
