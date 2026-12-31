#![allow(clippy::unwrap_used)]

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use agent_tools::{Effect, RunId, ToolError, Toolbox, join};
use memory::{
    AgentId, Grant, Mode, Reach,
    store::{Store, StoreError, connect, disconnect, turn_off, turn_on},
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{Vault, VaultPath};

struct Fixture {
    folder: TempDir,
    app: Vault,
    tools: Toolbox,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        write(
            folder.path(),
            "Work/Plan.md",
            "# Plan\n\nShip the zebra on Friday. ![[Diary]]\n",
        );
        write(
            folder.path(),
            "Diary.md",
            "# Diary\n\nA secret zebra. [[Plan]]\n",
        );
        write(
            folder.path(),
            "Workshop/Zebra.md",
            "# Zebra\n\nA secret zebra.\n",
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            folder.path().join("Diary.md"),
            folder.path().join("Work/Link.md"),
        )
        .unwrap();
        let (app, _) = Vault::open(folder.path()).unwrap();
        turn_on(&app).unwrap();
        connect(&app, &agent(), &work(Mode::Suggest)).unwrap();
        let tools = Toolbox::new(join(folder.path(), &agent()).unwrap(), agent());
        Self { folder, app, tools }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Result<String, ToolError> {
        self.tools.call(tool, arguments)
    }

    fn remember(&mut self, title: &str, text: &str) -> String {
        let memory = json!({ "kind": "decision", "title": title, "text": text });
        let stored = self.call("remember", memory).unwrap();
        stored.strip_prefix("Stored as ").unwrap().to_owned()
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join(path)).unwrap()
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let location = root.join(path);
    fs::create_dir_all(location.parent().unwrap()).unwrap();
    fs::write(location, text).unwrap();
}

fn agent() -> AgentId {
    AgentId::parse("codex").unwrap()
}

fn work(mode: Mode) -> Grant {
    Grant::new(mode, Reach::These(vec![path("Work")]))
}

fn path(raw: &str) -> VaultPath {
    VaultPath::parse(raw).unwrap()
}

#[test]
fn nothing_outside_the_shared_folders_leaks() {
    let mut fixture = Fixture::new();
    let found = fixture
        .call("recall", json!({ "query": "zebra secret diary" }))
        .unwrap();
    assert!(found.contains("Work/Plan.md"), "{found}");
    assert!(
        !found.contains("secret") && !found.contains("Workshop"),
        "{found}"
    );
    assert!(
        fixture
            .call("read", json!({ "path": "Work/Link.md" }))
            .is_err()
    );
    for outside in ["Diary.md", "Workshop/Zebra.md", ".pitaya/local.json"] {
        let missing = |text: String| text.replace(outside, "it");
        let edits = json!([{ "old": "A", "new": "B" }]);
        for (tool, extra) in [
            ("read", json!({})),
            ("revise", edits.clone()),
            ("retire", json!({})),
            ("suggest", edits),
        ] {
            let arguments = |path: &str| match &extra {
                Value::Array(_) => json!({ "path": path, "edits": extra }),
                _ => json!({ "path": path }),
            };
            let refused = fixture.call(tool, arguments(outside)).unwrap_err();
            let unknown = fixture.call(tool, arguments("None.md")).unwrap_err();
            assert_eq!(
                missing(refused.to_string()),
                unknown.to_string().replace("None.md", "it")
            );
        }
    }
    for path in ["Diary.md", "None.md"] {
        let refused = fixture
            .call("suggest_note", json!({ "path": path, "text": "A" }))
            .unwrap_err();
        assert_eq!(
            refused.to_string(),
            format!("agents have no access to {path}")
        );
    }
    let through_a_link = json!({ "path": "Work/Link.md", "edits": [{ "old": "A", "new": "B" }] });
    assert!(fixture.call("suggest", through_a_link).is_err());
    assert!(
        fixture
            .call("read", json!({ "path": "Work/../Diary.md" }))
            .is_err()
    );
}

#[test]
fn a_shared_note_only_changes_when_the_person_accepts() {
    let mut fixture = Fixture::new();
    let before = fixture.text("Work/Plan.md");
    let edits = json!([{ "old": "Friday", "new": "Monday" }]);
    let suggestion = json!({ "path": "Work/Plan.md", "edits": edits });
    assert!(fixture.call("revise", suggestion.clone()).is_err());
    let mut explained = suggestion;
    for reason in [
        "two\nlines",
        "two\u{2028}lines",
        "\u{202e}backwards",
        "\u{2066}hidden",
    ] {
        explained["reason"] = json!(reason);
        assert!(fixture.call("suggest", explained.clone()).is_err());
    }
    explained["reason"] = json!("The meeting moved.");
    fixture.call("suggest", explained).unwrap();
    assert_eq!(fixture.text("Work/Plan.md"), before);
    let store = Store::new(fixture.app.clone());
    let suggested = store.suggestions().unwrap().remove(0).suggestion;
    assert_eq!(suggested.reason.unwrap().as_str(), "The meeting moved.");

    let note = json!({ "path": "Work/New.md", "text": "New" });
    fixture.call("suggest_note", note).unwrap();
    assert!(!fixture.folder.path().join("Work/New.md").exists());
    let suggestions = store.suggestions().unwrap();
    assert_eq!(suggestions.len(), 2);
    assert!(
        suggestions
            .iter()
            .all(|open| open.suggestion.run == suggested.run)
    );
    assert!(suggested.run.is_some());
}

#[test]
fn a_similar_memory_has_to_be_answered_by_its_path() {
    let mut fixture = Fixture::new();
    let old = fixture.remember(
        "The editor uses NSTextView",
        "It is native and fast to build.",
    );
    let mut memory = json!({
        "kind": "decision",
        "title": "The editor uses GPUI",
        "text": "It is native and fast to build."
    });
    let refused = fixture.call("remember", memory.clone()).unwrap_err();
    assert!(
        matches!(&refused, ToolError::Similar(list) if list.contains(&old)),
        "{refused}"
    );
    memory["replaces"] = json!([old]);
    fixture.call("remember", memory).unwrap();
    assert!(fixture.text(&old).contains("status: superseded"));
}

#[test]
fn an_agent_that_cannot_tell_which_memory_is_true_leaves_it_to_the_person() {
    let mut fixture = Fixture::new();
    let old = fixture.remember("The release is on Friday", "Said in the plan.");
    let memory = json!({
        "kind": "fact",
        "title": "The release is on Monday",
        "text": "Said in the chat.",
        "disagrees_with": [old]
    });
    fixture.call("remember", memory).unwrap();
    assert!(fixture.text(&old).contains("status: active"));
    let found = fixture.call("recall", json!({ "query": "release" }));
    let found = found.unwrap();
    assert!(
        found.contains("Friday") && found.contains("Monday"),
        "{found}"
    );
    assert_eq!(
        found.matches("the user has not decided").count(),
        2,
        "{found}"
    );
}

#[test]
fn turning_memory_off_stops_an_agent_that_is_connected() {
    let mut fixture = Fixture::new();
    fixture.remember("Zebras are striped", "All of them.");
    turn_off(&fixture.app).unwrap();
    let refused = fixture.call("recall", json!({ "query": "zebra" }));
    assert!(matches!(refused, Err(ToolError::Store(StoreError::Off))));
    assert!(matches!(
        join(fixture.folder.path(), &agent()),
        Err(StoreError::Off)
    ));
}

#[test]
fn each_agent_has_only_what_the_person_gave_it() {
    let mut fixture = Fixture::new();
    let zebras = json!({ "query": "zebra" });
    let edits = json!([{ "old": "Friday", "new": "Monday" }]);
    let suggestion = json!({ "path": "Work/Plan.md", "edits": edits });
    let note = json!({ "path": "Work/New.md", "text": "New" });

    connect(&fixture.app, &agent(), &work(Mode::Read)).unwrap();
    let found = fixture.call("recall", zebras.clone()).unwrap();
    assert!(found.contains("Work/Plan.md"), "{found}");
    let mut offered = fixture.tools.definitions().unwrap();
    assert!(offered.all(|tool| tool.effect != Effect::Suggests));
    for (tool, arguments) in [("suggest", &suggestion), ("suggest_note", &note)] {
        let refused = fixture.call(tool, arguments.clone());
        assert!(matches!(
            refused,
            Err(ToolError::Store(StoreError::ReadOnly))
        ));
    }

    connect(&fixture.app, &agent(), &Grant::default()).unwrap();
    let found = fixture.call("recall", zebras.clone()).unwrap();
    assert!(!found.contains("Work"), "{found}");
    fixture.remember("Zebras are striped", "All of them.");

    let other = AgentId::parse("cursor").unwrap();
    let unknown = join(fixture.folder.path(), &other);
    assert!(matches!(unknown, Err(StoreError::NotConnected(_))));
    connect(&fixture.app, &other, &work(Mode::Suggest)).unwrap();
    disconnect(&fixture.app, &agent()).unwrap();
    let refused = fixture.call("recall", zebras);
    assert!(matches!(
        refused,
        Err(ToolError::Store(StoreError::NotConnected(_)))
    ));
    assert!(join(fixture.folder.path(), &other).is_ok());
}

/// The index on disk is one for all agents, so one of them reads what another left.
#[test]
fn an_agent_gets_nothing_from_the_index_of_one_with_more_folders() {
    let mut fixture = Fixture::new();
    let root = fixture.folder.path().to_owned();
    for number in 0..120 {
        let note = format!("Private/Okapi {number}.md");
        write(&root, &note, "# Okapi\n\nA hidden okapi.\n");
    }
    let wide = AgentId::parse("cursor").unwrap();
    let folders = vec![path("Work"), path("Private")];
    let mode = Mode::Read;
    connect(
        &fixture.app,
        &wide,
        &Grant::new(mode, Reach::These(folders)),
    )
    .unwrap();
    let mut wide = Toolbox::new(join(&root, &wide).unwrap(), wide);
    let okapi = json!({ "query": "okapi" });
    let found = wide.call("recall", okapi.clone()).unwrap();
    assert!(found.contains("Private/Okapi"), "{found}");
    let index = fs::read_dir(root.join(".pitaya/cache/memory")).unwrap();
    let mut names = index.map(|file| file.unwrap().file_name().into_string().unwrap());
    assert!(names.any(|name| name.starts_with("notes-")));

    fixture.tools = Toolbox::new(join(&root, &agent()).unwrap(), agent());
    for arguments in [okapi, json!({ "query": "okapi zebra" }), json!({})] {
        let found = fixture.call("recall", arguments).unwrap();
        assert!(!found.to_lowercase().contains("okapi"), "{found}");
    }
}

/// A role in a shared vault can allow some memories and not others.
#[test]
fn a_change_that_the_role_forbids_in_part_does_not_happen_at_all() {
    let mut fixture = Fixture::new();
    let old = fixture.remember("The editor uses NSTextView", "It is native.");
    let before = fixture.text(&old);
    let vault = join(fixture.folder.path(), &agent()).unwrap();
    let refused = path(&old);
    vault.set_permission(Some(move |path: &VaultPath| *path != refused));
    fixture.tools = Toolbox::new(vault, agent());
    let replacing = json!({
        "kind": "decision", "title": "GPUI draws text", "text": "Yes.", "replaces": [old]
    });
    assert!(fixture.call("remember", replacing).is_err());
    assert_eq!(fixture.text(&old), before);
    assert!(
        !fixture
            .folder
            .path()
            .join("Memory/GPUI draws text.md")
            .exists()
    );
    fixture.remember("Zebras are striped", "All of them.");
}

#[test]
fn a_schema_names_exactly_the_arguments_that_a_tool_takes() {
    let mut fixture = Fixture::new();
    for tool in fixture.tools.definitions().unwrap() {
        let schema = tool.schema();
        let known: BTreeSet<_> = schema["properties"].as_object().unwrap().keys().collect();
        let error = fixture
            .call(tool.name, json!({ "?": 0 }))
            .unwrap_err()
            .to_string();
        let (_, expected) = error.split_once("expected").unwrap();
        let expected: BTreeSet<_> = expected.split('`').skip(1).step_by(2).collect();
        assert_eq!(
            known
                .iter()
                .map(|name| name.as_str())
                .collect::<BTreeSet<_>>(),
            expected
        );
    }
}

#[test]
fn an_agent_follows_what_the_person_does_in_a_shared_folder() {
    let mut fixture = Fixture::new();
    let app = fixture.app.clone();
    let mut expect = |wanted: Option<&str>| {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let found = fixture.call("recall", json!({ "query": "okapi" })).unwrap();
            let is_right = match wanted {
                Some(path) => found.contains(path),
                None => !found.contains("Work/"),
            };
            if is_right {
                break;
            }
            assert!(Instant::now() < end, "{wanted:?} in {found}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    expect(None);
    app.create(&path("Work/New.md"), "An okapi.").unwrap();
    expect(Some("Work/New.md"));
    app.rename(&path("Work/New.md"), &path("Work/Other.md"))
        .unwrap();
    expect(Some("Work/Other.md"));
    app.delete(&path("Work/Other.md")).unwrap();
    expect(None);
}

#[test]
fn the_same_run_groups_writes_from_two_processes() {
    let fixture = Fixture::new();
    let run = RunId::begin();
    let write = |title: &str, text: &str| {
        let vault = join(fixture.folder.path(), &agent()).unwrap();
        let mut tools = Toolbox::for_run(vault, agent(), run);
        tools
            .call(
                "remember",
                json!({ "kind": "fact", "title": title, "text": text }),
            )
            .unwrap();
        assert_eq!(tools.run_id(), run);
    };
    write("Zebras are striped", "All of them.");
    write("Okapis live in forests", "In Congo.");
    let history = Store::new(fixture.app.clone()).history(10).unwrap();
    assert_eq!(history.len(), 2);
    assert!(history.iter().all(|past| past.change.run == Some(run)));
}
