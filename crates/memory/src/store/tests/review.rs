use pretty_assertions::assert_eq;

use super::*;

impl Fixture {
    fn waiting(&self) -> Vec<(String, Vec<Action>)> {
        self.store
            .unreviewed()
            .unwrap()
            .into_iter()
            .map(|memory| {
                let actions = memory.changes.iter().map(|change| change.action).collect();
                (memory.path.name().to_owned(), actions)
            })
            .collect()
    }

    fn accept(&self, path: &VaultPath) {
        let text = self.text(path);
        self.store
            .accept(path, Revision::of(text.as_bytes()))
            .unwrap();
    }
}

#[test]
fn a_person_accepts_only_what_they_saw() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "one");
    fixture.update(written.memory, "one", "two").unwrap();
    let before = fixture.text(&written.path);
    for refused in [
        fixture.store.accept(&written.path, written.revision),
        fixture
            .store
            .accept_with_edits(&written.path, written.revision, "mine"),
    ] {
        assert!(matches!(
            refused,
            Err(StoreError::Vault(vault::Error::Conflict { .. }))
        ));
    }
    assert_eq!(fixture.text(&written.path), before);
}

#[test]
fn undo_restores_the_exact_text_from_before() {
    let fixture = Fixture::new();
    let id = MemoryId::generate();
    let original =
        format!("\u{feff}---\r\nid:   {id}\r\nmemory: fact\r\n---\r\nText\r\nmixed\nends");
    let note = fixture.write("Memory/note.md", &original);
    let update = fixture.update(id, "Text", "Other").unwrap();
    let retire = fixture.store.retire(&fixture.access, id).unwrap();

    let undone = fixture.store.undo(update.change).unwrap();
    assert!(matches!(undone, Undone::Changed(_)));
    for change in [retire.change, update.change, update.change] {
        assert_eq!(fixture.store.undo(change).unwrap(), Undone::Restored);
    }
    assert_eq!(fixture.text(&note), original);
    assert_eq!(fixture.waiting(), []);
    let undo = fixture
        .changes()
        .into_iter()
        .rfind(|change| change["action"] == "undo")
        .unwrap();
    assert_eq!(undo["undoes"], update.change.to_string());
    assert_eq!(undo.get("agent"), None);
    let id = ChangeId::parse(undo["id"].as_str().unwrap()).unwrap();
    assert!(matches!(
        fixture.store.undo(id),
        Err(StoreError::IsAnUndo(_))
    ));
}

#[test]
fn undo_keeps_what_the_person_wrote_since() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "one");
    let update = fixture.update(written.memory, "one", "two").unwrap();
    let created = String::from_utf8(
        fixture.changes()[0]["notes"][0]["after"]
            .as_str()
            .unwrap()
            .into(),
    )
    .unwrap();
    let mine = fixture.text(&written.path) + "Mine\n";
    fs::write(fixture.folder.path().join(written.path.as_str()), &mine).unwrap();
    let before = fixture.files();

    assert_eq!(
        fixture.store.undo(update.change).unwrap(),
        Undone::Changed(vec![Divergence {
            path: written.path.clone(),
            current: Some(mine),
            wanted: Some(created),
        }])
    );
    let undone = fixture.store.undo(written.change).unwrap();
    assert!(matches!(undone, Undone::Changed(_)));
    assert_eq!(fixture.files(), before);
}

#[test]
fn a_change_can_be_undone_after_the_person_accepted_it() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "one");
    fixture.accept(&written.path);
    let accepted = fixture.text(&written.path);
    let update = fixture.update(written.memory, "one", "two").unwrap();
    fixture.accept(&written.path);
    let state = |id| {
        let mut history = fixture.store.history(9).unwrap().into_iter();
        history.find(|past| past.change.id == id).unwrap().state
    };
    assert_eq!(state(update.change), PastState::CanBeUndone);
    assert_eq!(state(written.change), PastState::ChangedSince);
    assert_eq!(fixture.store.undo(update.change).unwrap(), Undone::Restored);
    assert_eq!(fixture.text(&written.path), accepted);
    assert_eq!(fixture.waiting(), []);
    assert_eq!(state(written.change), PastState::CanBeUndone);
}

#[test]
fn undoing_a_supersede_brings_the_old_memories_back() {
    let fixture = Fixture::new();
    let old = [fixture.create("A", "Text"), fixture.create("B", "Text")];
    let verdicts = old.each_ref().map(|old| Verdict::Superseded(old.memory));
    let texts = old.each_ref().map(|old| fixture.text(&old.path));
    let new = fixture.create_with("New", "Text", &verdicts);

    let edited = fixture.text(&old[1].path) + "Mine\n";
    let location = fixture.folder.path().join(old[1].path.as_str());
    let superseded = fixture.text(&old[1].path);
    fs::write(&location, &edited).unwrap();
    let before = fixture.files();
    let Undone::Changed(changed) = fixture.store.undo(new.change).unwrap() else {
        panic!("undone over the person's text");
    };
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].current.as_ref(), Some(&edited));
    assert_eq!(fixture.files(), before);

    fs::write(&location, superseded).unwrap();
    assert_eq!(fixture.store.undo(new.change).unwrap(), Undone::Restored);
    assert_eq!(old.each_ref().map(|old| fixture.text(&old.path)), texts);
    assert!(!fixture.vault.snapshot().contains(&new.path));
}

#[test]
fn change_files_from_elsewhere_cannot_reach_other_files() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "one");
    let mut change = fixture.changes().remove(0);
    for target in [".pitaya/local.json", "script.js", "../outside.md"] {
        let id = ChangeId::generate();
        change["id"] = id.to_string().into();
        change["notes"][0]["path"] = target.into();
        fixture.write(
            &format!(".pitaya/memory/changes/{id}.json"),
            &change.to_string(),
        );
        assert!(matches!(
            fixture.store.undo(id),
            Err(StoreError::UnknownChange(_))
        ));
    }
    let id = ChangeId::generate();
    fixture.write(&format!(".pitaya/memory/changes/{id}.json"), "{ damaged");
    assert_eq!(
        fixture.waiting(),
        [("Title.md".into(), vec![Action::Create])]
    );
    assert_eq!(fixture.store.unreviewed().unwrap()[0].path, written.path);
}

/// Moves a change file back in time.
fn make_older(fixture: &Fixture, id: ChangeId, days: u64) -> ChangeId {
    let seconds = u64::try_from(Timestamp::now().as_second()).unwrap() - days * 24 * 60 * 60;
    let time = uuid::Timestamp::from_unix(uuid::NoContext, seconds, 0);
    let older = ChangeId::parse(&uuid::Uuid::new_v7(time).to_string()).unwrap();
    let location = |id: ChangeId| {
        let file = format!(".pitaya/memory/changes/{id}.json");
        fixture.folder.path().join(file)
    };
    let record = fs::read_to_string(location(id)).unwrap();
    let record = record.replacen(&id.to_string(), &older.to_string(), 1);
    fs::write(location(older), record).unwrap();
    fs::remove_file(location(id)).unwrap();
    older
}

#[test]
fn a_change_is_removed_when_it_is_old_and_reviewed() {
    let fixture = Fixture::new();
    let [reviewed, waiting, renamed, deleted, recent] =
        ["Reviewed", "Waiting", "Renamed", "Deleted", "Recent"]
            .map(|title| fixture.create(title, "Text"));
    fixture.accept(&reviewed.path);
    fixture.accept(&recent.path);
    fixture
        .vault
        .rename(&renamed.path, &path("Memory/moved.md"))
        .unwrap();
    fixture.vault.delete(&deleted.path).unwrap();
    let old = [&reviewed, &waiting, &renamed, &deleted]
        .map(|written| make_older(&fixture, written.change, 31));
    let recent = make_older(&fixture, recent.change, 29);

    fixture.store.unreviewed().unwrap();
    assert_eq!(fixture.changes().len(), 5);
    let latest = fixture.create("Latest", "Text").change;

    let mut kept: Vec<_> = fixture
        .store
        .history(usize::MAX)
        .unwrap()
        .iter()
        .map(|past| past.change.id)
        .collect();
    kept.sort_unstable();
    let mut expected = vec![old[1], old[2], recent, latest];
    expected.sort_unstable();
    assert_eq!(kept, expected);
    assert!(matches!(
        fixture.store.undo(old[0]),
        Err(StoreError::NoLongerKept(_))
    ));
    assert!(matches!(
        fixture.store.undo(ChangeId::generate()),
        Err(StoreError::UnknownChange(_))
    ));

    fixture.accept(&waiting.path);
    fixture.accept(&path("Memory/moved.md"));
    fixture.create("Later", "Text");
    assert_eq!(fixture.changes().len(), 3);
}

#[test]
fn undoing_a_run_leaves_other_runs_and_what_the_person_wrote() {
    let mut fixture = Fixture::new();
    let shared = fixture.create("Shared", "one");
    let run = RunId::begin();
    fixture.store = Store::for_run(fixture.vault.clone(), run);
    let first = fixture.update(shared.memory, "one", "two").unwrap();
    let second = fixture.update(shared.memory, "two", "three").unwrap();
    let [mine, gone] = ["Mine", "Gone"].map(|title| fixture.create(title, "one"));
    let older = fixture.update(mine.memory, "one", "two").unwrap();
    let newer = fixture.update(mine.memory, "two", "three").unwrap();
    let note = fixture.write("Work/note.md", "One\n");
    let edits = [edit("One", "Two")];
    let suggestion = fixture
        .store
        .suggest(&fixture.access, &note, &edits, None)
        .unwrap();

    fixture.store = Store::for_run(fixture.vault.clone(), RunId::begin());
    let other = fixture.create("Other", "one");
    let Answered::Applied { change, .. } = fixture.store.accept_suggestion(suggestion).unwrap()
    else {
        panic!("not applied");
    };
    let accepted = change.unwrap();
    let edited = fixture.text(&mine.path) + "Mine\n";
    fixture.write(mine.path.as_str(), &edited);

    let undone = fixture.store.undo_run(run).unwrap();
    let expected = [accepted, gone.change, second.change, first.change];
    assert_eq!(undone.changes, expected);
    assert_eq!(undone.kept, [mine.path.clone()].into());
    assert_eq!(fixture.text(&note), "One\n");
    assert_eq!(fixture.text(&mine.path), edited);
    assert!(fixture.text(&shared.path).contains("one"));
    assert!(!fixture.vault.snapshot().contains(&gone.path));

    let states: BTreeMap<_, _> = fixture
        .store
        .history(usize::MAX)
        .unwrap()
        .into_iter()
        .map(|past| (past.change.id, past.state))
        .collect();
    assert_eq!(states.len(), 9);
    for id in expected {
        assert!(matches!(states[&id], PastState::Undone { .. }));
    }
    for id in [mine.change, older.change, newer.change] {
        assert_eq!(states[&id], PastState::ChangedSince);
    }
    for id in [shared.change, other.change] {
        assert_eq!(states[&id], PastState::CanBeUndone);
    }

    let again = fixture.store.undo_run(run).unwrap();
    assert_eq!(again.changes, []);
    assert_eq!(again.kept, [mine.path].into());
}

#[test]
fn records_with_fields_of_a_later_version_still_work() {
    let fixture = Fixture::new();
    let note = fixture.write("Work/note.md", "One\n");
    let edits = [edit("One", "Two")];
    let suggestion = fixture
        .store
        .suggest(&fixture.access, &note, &edits, None)
        .unwrap();
    let add_field = |kind: &str, id: String| {
        let file = format!(".pitaya/memory/{kind}/{id}.json");
        let location = fixture.folder.path().join(file);
        let mut record: serde_json::Value =
            serde_json::from_slice(&fs::read(&location).unwrap()).unwrap();
        record["later"] = "field".into();
        record["run"] = "not a run".into();
        fs::write(location, record.to_string()).unwrap();
    };
    add_field("suggestions", suggestion.to_string());
    let Answered::Applied { change, .. } = fixture.store.accept_suggestion(suggestion).unwrap()
    else {
        panic!("not applied");
    };
    let change = change.unwrap();
    add_field("changes", change.to_string());
    assert_eq!(fixture.store.undo(change).unwrap(), Undone::Restored);
    assert_eq!(fixture.text(&note), "One\n");
}
