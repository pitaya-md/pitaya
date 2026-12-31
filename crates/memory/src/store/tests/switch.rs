use pretty_assertions::assert_eq;

use super::*;

#[test]
fn a_vault_without_the_feature_stays_byte_for_byte_the_same() {
    let folder = tempfile::tempdir().unwrap();
    let (vault, _events) = Vault::open(folder.path()).unwrap();
    vault
        .create(&path("Memory/mine.md"), "my own note")
        .unwrap();
    let agent = AgentId::parse("codex").unwrap();
    let access = Access::new(agent.clone(), path("Memory"), work()).unwrap();
    let store = Store::new(vault.clone());
    let id = MemoryId::generate();
    let revision = Revision::of(b"my own note");
    let suggestion = SuggestionId::generate();

    for local_state in [None, Some("{\n  \"tagColors\": {\"a\": \"red\"}\n}")] {
        if let Some(text) = local_state {
            fs::write(folder.path().join(".pitaya/local.json"), text).unwrap();
        }
        let before = files(folder.path());
        assert!(!Settings::read(folder.path()).unwrap().is_on());
        let refused = Settings::read(folder.path()).unwrap().access(&agent);
        assert!(matches!(refused, Err(StoreError::Off)));
        let memory = new_memory("Title", "Text");
        let note = path("Memory/mine.md");
        let edits = [edit("own", "other")];
        for result in [
            store.create(&access, &memory, &[], &[]).map(drop),
            store.update(&access, id, &edits).map(drop),
            store.retire(&access, id).map(drop),
            store.suggest(&access, &note, &edits, None).map(drop),
            store.suggest_note(&access, &note, "x", None).map(drop),
            store.unreviewed().map(drop),
            store.accept(&note, revision).map(drop),
            store.accept_with_edits(&note, revision, "x").map(drop),
            store.undo(ChangeId::generate()).map(drop),
            store.suggestions().map(drop),
            store.accept_suggestion(suggestion).map(drop),
            store.reject_suggestion(suggestion),
        ] {
            assert!(matches!(result, Err(StoreError::Off)), "{result:?}");
        }
        turn_off(&vault).unwrap();
        assert_eq!(files(folder.path()), before);
    }
}

#[test]
fn turning_it_off_stops_agents_and_keeps_the_notes() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "Text");
    fixture
        .vault
        .create(&path(".pitaya/cache/memory/index.json"), "{}")
        .unwrap();
    let note = fixture.text(&written.path);

    turn_off(&fixture.vault).unwrap();

    let refused = fixture.update(written.memory, "Text", "Other");
    assert!(matches!(refused, Err(StoreError::Off)));
    assert_eq!(fixture.text(&written.path), note);
    let files = fixture.files();
    assert!(
        !files
            .keys()
            .any(|name| name.starts_with(".pitaya/cache/memory"))
    );
    assert_eq!(fixture.changes().len(), 1);

    turn_on(&fixture.vault).unwrap();
    assert_eq!(fixture.store.unreviewed().unwrap().len(), 1);
}

#[test]
fn an_agent_with_old_folders_is_refused() {
    let fixture = Fixture::new();
    connect(&fixture.vault, fixture.access.agent(), &Grant::default()).unwrap();
    let memory = new_memory("Title", "Text");
    let refused = fixture.store.create(&fixture.access, &memory, &[], &[]);
    assert!(matches!(refused, Err(StoreError::StaleAccess)));

    for folder in [VaultPath::root(), path(".pitaya/x")] {
        let grant = Grant::new(Mode::Read, Reach::These(vec![folder.clone()]));
        for refused in [
            set_memory_folder(&fixture.vault, &folder),
            connect(&fixture.vault, fixture.access.agent(), &grant),
        ] {
            assert!(matches!(refused, Err(StoreError::InvalidFolder)));
        }
    }
}

#[test]
fn a_damaged_switch_is_not_on() {
    let folder = tempfile::tempdir().unwrap();
    let (vault, _events) = Vault::open(folder.path()).unwrap();
    fs::write(
        folder.path().join(".pitaya/local.json"),
        r#"{"agentMemory": {"enabled": true, "folder": "../outside"}}"#,
    )
    .unwrap();
    let before = files(folder.path());
    assert!(Settings::read(folder.path()).is_err());
    assert!(Store::new(vault).unreviewed().is_err());
    assert_eq!(files(folder.path()), before);
}

#[test]
fn an_app_that_does_not_know_all_folders_gives_fewer() {
    let fixture = Fixture::new();
    let (vault, agent) = (&fixture.vault, fixture.access.agent());
    let state = fixture.vault.location().join(".pitaya/local.json");
    let reach = || Settings::read(vault.location()).unwrap().agents()[agent].reach();
    connect(vault, agent, &Grant::new(Mode::Read, Reach::All)).unwrap();
    assert_eq!(reach(), Reach::All);
    let mut stored: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    let grant = &mut stored["agentMemory"]["agents"][agent.as_str()];
    assert_eq!(grant["folders"], serde_json::json!([]));

    grant["folders"] = serde_json::json!(["Work"]);
    fs::write(&state, stored.to_string()).unwrap();
    assert_eq!(reach(), Reach::These(vec![path("Work")]));
    follow_folders(vault, |_| None).unwrap();
    assert_eq!(reach(), Reach::default());
}
