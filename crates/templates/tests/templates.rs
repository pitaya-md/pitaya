#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::fs;

use jiff::{Timestamp, Zoned, tz::TimeZone};
use pretty_assertions::assert_eq;
use properties::{PropertyTypes, VaultSchema};
use serde_json::{Value, json};
use tempfile::TempDir;
use templates::{
    Audience, Bundle, BundleError, DailyNotes, Library, NewTemplate, NoteRequest, Origin, Remote,
    Share, ShareKey, SharedTemplate, TemplateError, unknown_values,
};
use vault::{Vault, VaultPath};

struct Setup {
    folder: TempDir,
    vault: Vault,
    library: Library,
}

impl Setup {
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let (vault, _) = Vault::open(folder.path()).unwrap();
        let library = Library::new(vault.clone());
        Self {
            folder,
            vault,
            library,
        }
    }

    fn file(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join(path)).unwrap()
    }
}

fn at(text: &str) -> Zoned {
    let time: Timestamp = text.parse().unwrap();
    time.to_zoned(TimeZone::UTC)
}

fn now() -> Zoned {
    at("2026-10-05T09:07:03Z")
}

fn meeting() -> NewTemplate {
    NewTemplate {
        name: " Meeting ".to_owned(),
        body: "---\nstatus: open\n---\n# {{ note.title }}\n".to_owned(),
        target_folder_pattern: "Meetings".to_owned(),
        ..NewTemplate::default()
    }
}

fn titled(title: &str) -> NoteRequest {
    NoteRequest {
        title: Some(title.to_owned()),
        ..NoteRequest::default()
    }
}

#[test]
fn a_list_that_cannot_be_read_is_never_replaced() {
    for broken in ["{ not json", r#"{"version":2,"templates":[]}"#] {
        let setup = Setup::new(&[(".pitaya/templates/manifest.json", broken)]);
        assert!(setup.library.templates().is_err());
        assert!(setup.library.create(meeting(), &now()).is_err());
        assert_eq!(setup.file(".pitaya/templates/manifest.json"), broken);
    }
}

#[test]
fn fields_of_a_newer_app_stay_in_the_list() {
    let manifest = r#"{"version":1,"future":true,"templates":[]}"#;
    let setup = Setup::new(&[(".pitaya/templates/manifest.json", manifest)]);
    setup.library.create(meeting(), &now()).unwrap();
    assert!(
        setup
            .file(".pitaya/templates/manifest.json")
            .contains("\"future\": true")
    );
}

#[test]
fn a_note_gets_a_free_name_and_the_time_of_its_creation() {
    let schema = r#"{"version":1,"properties":[{"id":"6f1c2f0e-52b5-4b51-9b0a-0d2d5a3a7c11","key":"made","name":"Made","type":"created_time","createdAt":"2026-10-01T00:00:00.000Z"}]}"#;
    let schema = VaultSchema::parse(schema, &PropertyTypes::default()).unwrap();
    let setup = Setup::new(&[("Meetings/big-plan.md", "taken")]);
    let template = setup.library.create(meeting(), &now()).unwrap();
    let path = setup
        .library
        .create_note(&template, &titled("Big plan"), &schema, &now())
        .unwrap();
    assert_eq!(path.as_str(), "Meetings/big-plan 2.md");
    assert_eq!(
        setup.file(path.as_str()),
        "---\nstatus: open\nmade: 2026-10-05T09:07:03.000Z\n---\n# Big plan\n"
    );
    assert_eq!(setup.file("Meetings/big-plan.md"), "taken");
    let used = setup.library.template(&template.id).unwrap().last_used_at;
    assert_eq!(used.as_deref(), Some("2026-10-05T09:07:03.000Z"));
}

#[test]
fn a_value_that_does_not_exist_stays_in_the_text() {
    let setup = Setup::new(&[]);
    let new = NewTemplate {
        body: "---\ndate: {{ date }}\n---\n# {{ date }}\n{{ mood | default(\"-\") }}\n".to_owned(),
        file_name_pattern: Some("{{ time }}".to_owned()),
        ..meeting()
    };
    let sources = [new.body.as_str(), "{{ time }}"];
    assert_eq!(unknown_values(sources, None), ["date", "time"]);
    let template = setup.library.create(new, &now()).unwrap();
    let schema = VaultSchema::default();
    let path = setup
        .library
        .create_note(&template, &titled("Plan"), &schema, &now())
        .unwrap();
    assert_eq!(path.as_str(), "Meetings/plan.md");
    assert_eq!(
        setup.file(path.as_str()),
        "---\ndate: \n---\n# {{ date }}\n-\n"
    );
}

#[test]
fn an_insertion_starts_a_line_and_adds_only_missing_properties() {
    let setup = Setup::new(&[]);
    let new = NewTemplate {
        body: "---\nstatus: open\nowner: Ada\n---\n\n## {{ note.title }}\n".to_owned(),
        ..meeting()
    };
    let template = setup.library.create(new, &now()).unwrap();
    let insertion = setup.library.insertion(&template, "Plan", &now()).unwrap();

    let note = "---\nstatus: done\n---\nfirst line\nrest\n";
    let middle = note.find(" line").unwrap();
    let patched = insertion.patch(note, middle).unwrap().apply(note);
    assert_eq!(
        patched,
        "---\nstatus: done\nowner: Ada\n---\nfirst\n## Plan\n line\nrest\n"
    );
    let patched = insertion.patch(note, 0).unwrap().apply(note);
    assert_eq!(
        patched,
        "---\nstatus: done\nowner: Ada\n---\n## Plan\nfirst line\nrest\n"
    );
    let patched = insertion.patch("", 0).unwrap().apply("");
    assert_eq!(patched, "---\nstatus: open\nowner: Ada\n---\n## Plan\n");
}

#[test]
fn the_daily_note_is_made_once() {
    let setup = Setup::new(&[]);
    let settings = DailyNotes {
        folder: "/Journal/".to_owned(),
        format: "yyyy/MM-dd".to_owned(),
        ..DailyNotes::default()
    };
    let schema = VaultSchema::default();
    let made = setup
        .library
        .daily_note(&settings, &schema, &now())
        .unwrap();
    assert!(made.is_new);
    assert_eq!(made.path.as_str(), "Journal/2026/10-05.md");
    let read = setup.vault.read(&made.path).unwrap();
    setup.vault.edit(&made.path, read.revision, "mine").unwrap();
    let found = setup
        .library
        .daily_note(&settings, &schema, &now())
        .unwrap();
    assert!(!found.is_new);
    assert_eq!(setup.file("Journal/2026/10-05.md"), "mine");
}

#[test]
fn a_daily_note_stays_in_the_vault() {
    let setup = Setup::new(&[]);
    let settings = DailyNotes {
        folder: "../..".to_owned(),
        ..DailyNotes::default()
    };
    let schema = VaultSchema::default();
    let result = setup.library.daily_note(&settings, &schema, &now());
    assert!(matches!(result, Err(TemplateError::Path(_))));
    assert!(
        !setup
            .vault
            .snapshot()
            .contains(&VaultPath::parse("Daily").unwrap())
    );
}

#[test]
fn a_template_without_its_text_is_not_shared_as_an_empty_one() {
    let setup = Setup::new(&[]);
    let template = setup.library.create(meeting(), &now()).unwrap();
    let Bundle::Note(shared) = setup.library.bundle(&template.id).unwrap() else {
        panic!("not a note");
    };
    assert_eq!(shared.body, meeting().body);
    fs::remove_file(
        setup
            .folder
            .path()
            .join(".pitaya/templates")
            .join(&template.body_path),
    )
    .unwrap();
    assert!(setup.library.bundle(&template.id).is_err());
}

#[test]
fn shares_keep_what_other_versions_wrote_and_end_only_once() {
    let file = ".pitaya/templates/shares.json";
    let stored = r#"{
        "note:a": {"shareId": "1", "audience": "team", "groupId": "g", "link": null, "extra": 1},
        "note:b": {"shareId": "2", "audience": "planet"}
    }"#;
    let setup = Setup::new(&[(file, stored)]);
    let library = &setup.library;
    let note = ShareKey::Note("a".to_owned());
    let mut share = Share {
        share_id: "1".to_owned(),
        audience: Audience::Team,
        group_id: Some("g".to_owned()),
        link: None,
    };
    assert_eq!(library.share(&note).unwrap(), Some(share.clone()));
    assert_eq!(library.shares().unwrap().len(), 1);

    share.share_id = "3".to_owned();
    library.remember_share(&note, &share).unwrap();
    library.forget_share(&note, "1").unwrap();
    assert_eq!(library.share(&note).unwrap(), Some(share));

    library.forget_share(&note, "3").unwrap();
    let database = ShareKey::Database(VaultPath::parse("Work/Tasks").unwrap());
    let link = Share {
        share_id: "4".to_owned(),
        audience: Audience::Link,
        group_id: None,
        link: Some("https://example.com/t/4".to_owned()),
    };
    library.remember_share(&database, &link).unwrap();
    let written: serde_json::Value = serde_json::from_str(&setup.file(file)).unwrap();
    assert_eq!(
        written,
        serde_json::json!({
            "note:b": {"shareId": "2", "audience": "planet"},
            "database:Work/Tasks": {
                "shareId": "4",
                "audience": "link",
                "groupId": null,
                "link": "https://example.com/t/4",
            },
        })
    );
}

#[test]
fn a_template_of_someone_else_never_leaves_the_vault_or_replaces_a_note() {
    let setup = Setup::new(&[("Notes/Plan.md", "mine"), (".pitaya/app.json", "{}")]);
    let outside = setup.folder.path().parent().unwrap().join("Plan.md");
    let shared = |folder: &str, file_name: &str| {
        let new = NewTemplate {
            name: "Plan".to_owned(),
            body: "theirs".to_owned(),
            target_folder_pattern: folder.to_owned(),
            file_name_pattern: Some(file_name.to_owned()),
            custom_placeholders: Some([("Up".to_owned(), "../..".to_owned())].into()),
            ask_name: Some(false),
            ..NewTemplate::default()
        };
        let remote = Remote {
            id: "1".to_owned(),
            version: 1.into(),
            shared_by: None,
            group: None,
        };
        SharedTemplate::new(remote, "2026-10-05T09:07:03Z", new)
    };
    let created = |folder: &str, file_name: &str| {
        let shared = shared(folder, file_name);
        let library = setup.library.clone().with_team([shared.clone()].into());
        let request = NoteRequest::default();
        library.create_note(shared.template(), &request, &VaultSchema::default(), &now())
    };

    let copy = created("Notes", "Plan").unwrap();
    assert_eq!(copy.as_str(), "Notes/Plan 2.md");
    assert_eq!(setup.file("Notes/Plan.md"), "mine");
    assert_eq!(setup.file("Notes/Plan 2.md"), "theirs");
    for (folder, file_name) in [
        ("..", "Plan"),
        ("../..", "Plan"),
        ("/tmp", "Plan"),
        ("C:\\Notes", "Plan"),
        ("{{ Up }}", "Plan"),
        ("Notes/../..", "Plan"),
        ("", "../Plan"),
        ("Notes", "..\\..\\Plan"),
        (".pitaya", "app.json"),
        (".pitaya/templates", "Plan"),
        (".Pitaya", "inbox"),
    ] {
        match created(folder, file_name) {
            Err(_) => {}
            Ok(path) => {
                let place = setup.folder.path().join(path.as_str());
                let place = place.canonicalize().unwrap();
                assert!(place.starts_with(setup.folder.path().canonicalize().unwrap()));
                assert!(!path.is_config(), "{folder} {file_name} made {path}");
            }
        }
    }
    assert!(!outside.exists());
    assert_eq!(setup.file("Notes/Plan.md"), "mine");
    assert_eq!(setup.file(".pitaya/app.json"), "{}");
}

#[test]
fn a_template_of_a_stranger_cannot_fill_the_vault_or_leave_it() {
    let database = |samples: Vec<Value>| {
        let preset = json!({ "name": "Books", "properties": [], "views": [], "samples": samples });
        let file = json!({ "path": "database.json", "content": preset.to_string() });
        let bundle = json!({ "format": 1, "kind": "database", "files": [file] });
        Bundle::parse_public(bundle.to_string().as_bytes())
    };
    let sample = |title: &str| json!({ "title": title, "values": {}, "body": "" });
    assert!(database(vec![sample("Dune")]).is_ok());
    let outside = database(vec![sample("../../Dune")]);
    assert!(matches!(outside, Err(BundleError::ExampleName(_))));
    let clash = {
        let property = |key: &str| json!({ "key": key, "name": "Status", "type": "text" });
        let properties = [property("one"), property("two")];
        let preset = json!({ "name": "Books", "properties": properties, "views": [] });
        let file = json!({ "path": "database.json", "content": preset.to_string() });
        let bundle = json!({ "format": 1, "kind": "database", "files": [file] });
        Bundle::parse_public(bundle.to_string().as_bytes())
    };
    assert!(
        matches!(clash, Err(BundleError::Properties(_))),
        "{clash:?}"
    );
    let many = (0..201).map(|number| sample(&number.to_string()));
    let many = database(many.collect());
    assert!(matches!(many, Err(BundleError::TooLarge)));

    let setup = Setup::new(&[("Meeting.md", "mine\n")]);
    let remote = Remote {
        id: "a-slug".to_owned(),
        version: 1.into(),
        shared_by: Some("Eve".to_owned()),
        group: None,
    };
    let new = NewTemplate {
        name: "../../Meeting".to_owned(),
        target_folder_pattern: "../..".to_owned(),
        ..meeting()
    };
    let library = &setup.library;
    let added = library
        .create_public(new, Origin::Link, remote, &now())
        .unwrap();
    assert_eq!(library.templates().unwrap(), std::slice::from_ref(&added));
    assert_eq!(library.body(&added).unwrap(), meeting().body);
    assert!(!added.body_path.contains("Meeting"));
    let made = library.preview(&added, &NoteRequest::default(), &now());
    assert!(made.is_err(), "{made:?}");
    let kept = fs::read_to_string(setup.folder.path().join("Meeting.md")).unwrap();
    assert_eq!(kept, "mine\n");
}
