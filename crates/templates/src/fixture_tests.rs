//! Compares the crate with what the TypeScript apps did, as `fixtures/templates` recorded it.
//!
//! Each difference is listed here with the reason. A new one makes the test fail.

use std::fs;

use indexmap::IndexMap;
use jiff::{Timestamp, Zoned, tz::TimeZone};
use pretty_assertions::assert_eq;
use properties::VaultSchema;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use tempfile::TempDir;
use vault::Vault;

use crate::{
    Bundle, Context, CustomValue, DailyNotes, Library, NotePreview, NoteRequest, Segment, Template,
    Transform, ValueSource, definition::Manifest, file_name_parts, file_name_pattern, format_date,
    group_templates, is_custom_value_name, library::outline_of, render, split_segments,
    value_groups, value_label,
};

macro_rules! cases {
    ($name:literal) => {
        cases(include_str!(concat!(
            "../../../fixtures/templates/",
            $name,
            ".json"
        )))
    };
}

const NOW: &str = "2026-10-05T09:07:03.000Z";

fn cases<Input: for<'de> Deserialize<'de>>(json: &str) -> Vec<(Input, Json)> {
    #[derive(Deserialize)]
    struct Case<Input> {
        input: Input,
        expected: Json,
    }
    let cases: Vec<Case<Input>> = serde_json::from_str(json).expect("a fixture file");
    assert!(!cases.is_empty());
    cases
        .into_iter()
        .map(|case| (case.input, case.expected))
        .collect()
}

type CustomValues = Option<IndexMap<String, String>>;

fn time(text: &str) -> Zoned {
    let time: Timestamp = text.parse().expect("a time");
    time.to_zoned(TimeZone::UTC)
}

fn context<'a>(now: &'a Zoned, custom: &'a CustomValues) -> Context<'a> {
    Context {
        now,
        vault_name: "My vault",
        vault_path: "/home/My vault",
        template_name: "Meeting note",
        note_title: "Ação plan  a,b",
        note_file_name: "acao.md",
        note_folder: "Work",
        custom: custom.as_ref(),
    }
}

fn attempt<T, E>(result: Result<T, E>, value: impl FnOnce(T) -> Json) -> Json {
    match result {
        Ok(result) => json!({ "value": value(result) }),
        Err(_) => json!({ "refused": true }),
    }
}

fn library() -> (TempDir, Library) {
    let folder = tempfile::tempdir().expect("a folder");
    let root = folder.path().join("My vault");
    fs::create_dir(&root).expect("a vault");
    let (vault, _) = Vault::open(&root).expect("an open vault");
    (folder, Library::new(vault))
}

#[test]
fn renders() {
    #[derive(Deserialize)]
    struct Input {
        source: String,
        custom: CustomValues,
    }
    for (input, expected) in cases!("renders") {
        let Input { source, custom } = input;
        let now = time(NOW);
        let text = render(&source, &context(&now, &custom));
        assert_eq!(attempt(text, Json::from), expected, "{source}");
    }
}

#[test]
fn dates() {
    #[derive(Deserialize)]
    struct Input {
        now: String,
        pattern: String,
    }
    for (Input { now, pattern }, expected) in cases!("dates") {
        assert_eq!(format_date(&time(&now).datetime(), &pattern), expected);
    }
}

#[test]
fn menus() {
    #[derive(Deserialize)]
    struct Input {
        custom: CustomValues,
        labels: Vec<String>,
        names: Vec<String>,
    }
    for (input, expected) in cases!("menus") {
        let Input {
            custom,
            labels,
            names,
        } = input;
        let now = time(NOW);
        let groups = value_groups(&context(&now, &custom))
            .into_iter()
            .map(|group| {
                let options = group.options.into_iter().map(|option| {
                    json!({
                        "expression": option.expression,
                        "label": option.label,
                        "example": option.example,
                    })
                });
                json!({ "label": group.label.as_str(), "options": options.collect::<Vec<_>>() })
            });
        let labels = labels.iter().map(|text| value_label(text));
        let names = names.iter().map(|name| is_custom_value_name(name));
        let menu = json!({
            "groups": groups.collect::<Vec<_>>(),
            "labels": labels.collect::<Vec<_>>(),
            "names": names.collect::<Vec<_>>(),
        });
        assert_eq!(menu, expected);
    }
}

fn form(value: &CustomValue) -> Json {
    let (source, format, transform) = match &value.source {
        ValueSource::Date { format } => ("date", format.as_str(), Transform::None),
        ValueSource::Time { format } => ("time", format.as_str(), Transform::None),
        ValueSource::NoteTitle(transform) => ("note.title", "", *transform),
        ValueSource::NoteFolder(transform) => ("note.folder", "", *transform),
        ValueSource::VaultName(transform) => ("vault.name", "", *transform),
    };
    let transform = match transform {
        Transform::None => "none",
        Transform::Lower => "lower",
        Transform::Upper => "upper",
        Transform::Title => "title",
        Transform::Slug => "slug",
    };
    json!({
        "spec": {
            "source": source,
            "format": format,
            "transform": transform,
            "fallback": value.fallback,
        },
        "expression": value.expression(),
    })
}

#[test]
fn custom_values() {
    #[derive(Deserialize)]
    struct Input {
        expression: String,
    }
    for (Input { expression }, expected) in cases!("customValues") {
        let value = CustomValue::parse(&expression);
        let form = value.as_ref().map_or(Json::Null, form);
        assert_eq!(form, expected, "{expression}");
    }
}

#[derive(Deserialize)]
struct Source {
    source: String,
}

#[test]
fn segments() {
    for (Source { source }, expected) in cases!("segments") {
        let segments = split_segments(&source)
            .into_iter()
            .map(|segment| match segment {
                Segment::Text(text) => json!({ "kind": "text", "value": text }),
                Segment::Value(expression) => json!({ "kind": "value", "value": expression }),
            });
        let parts = file_name_parts(&source);
        let pattern = parts
            .as_ref()
            .map(|parts| file_name_pattern(parts.iter().map(String::as_str)));
        let result = json!({
            "segments": segments.collect::<Vec<_>>(),
            "fileNameParts": parts,
            "fileNamePattern": pattern,
        });
        assert_eq!(result, expected, "{source}");
    }
}

#[test]
fn manifests() {
    #[derive(Deserialize)]
    struct Input {
        document: Json,
    }
    for (Input { document }, expected) in cases!("manifests") {
        let manifest = serde_json::from_value::<Manifest>(document.clone());
        let result = attempt(manifest, |manifest| json!(manifest));
        assert_eq!(result, expected, "{document}");
    }
}

#[test]
fn groups() {
    #[derive(Deserialize)]
    struct Input {
        query: String,
        recent: bool,
        team: bool,
        templates: Vec<Template>,
    }
    for (input, expected) in cases!("groups") {
        let Input {
            query,
            recent,
            team,
            templates,
        } = input;
        let groups = group_templates(&templates, &query, recent, team);
        let groups = groups.into_iter().map(|group| {
            let ids = group.templates.iter().map(|template| &template.id);
            json!({
                "id": format!("{:?}", group.kind).to_lowercase(),
                "label": group.label.as_str(),
                "templates": ids.collect::<Vec<_>>(),
            })
        });
        assert_eq!(Json::from_iter(groups), expected, "{query}");
    }
}

#[test]
fn outlines() {
    for (Source { source }, expected) in cases!("outlines") {
        assert_eq!(outline_of(&source).expect("an outline"), expected);
    }
}

#[test]
fn previews() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Request {
        note_title: Option<String>,
        target_folder: Option<String>,
        file_name: Option<String>,
    }
    #[derive(Deserialize)]
    struct Input {
        template: Json,
        request: Request,
    }
    let (_folder, library) = library();
    for (Input { template, request }, expected) in cases!("previews") {
        let mut fields = json!({
            "id": "t",
            "bodyPath": "t.md",
            "createdAt": NOW,
            "updatedAt": NOW,
        });
        for (key, value) in template.as_object().expect("a template") {
            fields[key] = value.clone();
        }
        let body = fields["body"].as_str().expect("a text").to_owned();
        let template: Template = serde_json::from_value(fields).expect("a template");
        let request = NoteRequest {
            title: request.note_title,
            folder: request.target_folder,
            file_name: request.file_name,
        };
        let preview = library.preview_body(&template, &body, &request, &time(NOW));
        let result = attempt(preview, |NotePreview { path, content }| {
            json!({
                "targetFolder": path.parent().expect("a folder").as_str(),
                "fileName": path.name(),
                "content": content,
            })
        });
        assert_eq!(result, expected, "{template:?}");
    }
}

#[test]
fn daily_notes() {
    #[derive(Deserialize)]
    struct Input {
        now: String,
        title: String,
    }
    for (Input { now, title }, expected) in cases!("dailyNotes") {
        let (_folder, library) = library();
        let settings = DailyNotes::default();
        let note = library
            .daily_note(&settings, &VaultSchema::default(), &time(&now))
            .expect("a note");
        assert_eq!(note.path.as_str(), format!("Daily/{title}.md"));
        let content = library.vault().read(&note.path).expect("a note");
        assert_eq!(content.text.to_string(), expected);
    }
}

#[test]
fn note_bundles() {
    #[derive(Deserialize)]
    struct Input {
        bundle: Json,
    }
    for (Input { bundle }, expected) in cases!("noteBundles") {
        let read = Bundle::parse(bundle.to_string().as_bytes()).ok();
        let result = read.map(|read| {
            let written = read.to_json().expect("a bundle");
            let Bundle::Note(template) = read else {
                panic!("not a note: {bundle}");
            };
            json!({
                "fields": {
                    "name": template.name,
                    "description": template.description,
                    "targetFolderPattern": template.target_folder_pattern,
                    "fileNamePattern": template.file_name_pattern,
                    "askName": template.ask_name,
                    "customPlaceholders": template.custom_placeholders,
                },
                "body": template.body,
                "written": serde_json::from_slice::<Json>(&written).expect("JSON"),
            })
        });
        assert_eq!(result.unwrap_or_default(), expected, "{bundle}");
    }
}
