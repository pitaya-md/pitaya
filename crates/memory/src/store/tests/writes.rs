use pretty_assertions::assert_eq;

use super::*;

#[test]
fn a_created_memory_has_the_documented_format() {
    let fixture = Fixture::new();
    assert!(!fixture.folder.path().join("Memory").exists());
    let written = fixture.create("The editor uses GPUI", "Both were tried.\r\n\r\n- one\n");

    assert_eq!(written.path, path("Memory/The editor uses GPUI.md"));
    let text = fixture.text(&written.path);
    let created = fixture.memory(&written.path).created.unwrap();
    let id = written.memory;
    assert_eq!(
        text,
        format!(
            "---\nid: {id}\nmemory: decision\nstatus: active\nproject: pitaya\n\
             agent: claude-code\ncreated: {created}\nreviewed: false\n---\n\n\
             # The editor uses GPUI\n\nBoth were tried.\n\n- one\n"
        )
    );
    assert_eq!(written.revision, Revision::of(text.as_bytes()));

    let changes = fixture.changes();
    let time = changes[0]["time"].clone();
    assert_eq!(
        changes,
        [serde_json::json!({
            "version": 1,
            "id": written.change.to_string(),
            "time": time,
            "agent": "claude-code",
            "action": "create",
            "notes": [{
                "memory": id.to_string(),
                "path": "Memory/The editor uses GPUI.md",
                "before": null,
                "after": text,
            }],
        })]
    );
}

#[test]
fn file_names_are_portable_and_never_taken() {
    let fixture = Fixture::new();
    for (title, name) in [
        ("Use: a/b [c] #1?", "Use a b c 1.md"),
        ("use a b c 1", "use a b c 1 2.md"),
        (".hidden", "hidden.md"),
        ("???", "Memory.md"),
        ("CON", "Memory 2.md"),
    ] {
        let written = fixture.create(title, "Text");
        assert_eq!(written.path.name(), name);
        assert_eq!(fixture.memory(&written.path).title.as_deref(), Some(title));
    }
    let long = "word ".repeat(23);
    assert!(fixture.create(&long, "Text").path.name().len() < 200);
    let unicode = "é".repeat(MAX_TITLE);
    fixture.create(&unicode, "Text");
}

#[test]
fn superseding_marks_the_old_memories_and_links_the_new_one() {
    let fixture = Fixture::new();
    let old = fixture.create("Old", "Text");
    let twin = fixture.create("Twin", "Text");
    fixture.write("Elsewhere/twin.md", "a note of the person");
    fixture.vault.rescan().unwrap();
    let mine = "# comment\nmine: [a,  b]";
    let edited = fixture
        .text(&old.path)
        .replacen("---\n", &format!("---\n{mine}\n"), 1)
        + "My own line.\n";
    fs::write(fixture.folder.path().join(old.path.as_str()), &edited).unwrap();

    let new = fixture.create_with(
        "New",
        "Text",
        &[
            Verdict::Superseded(old.memory),
            Verdict::Superseded(twin.memory),
        ],
    );

    let note = fixture.memory(&new.path);
    assert_eq!(note.supersedes, ["[[Old]]", "[[Memory/Twin]]"]);
    assert_eq!(note.status, Status::Active);
    assert_eq!(
        fixture.text(&old.path),
        edited.replace("status: active", "status: superseded")
    );
    assert_eq!(fixture.memory(&twin.path).status, Status::Superseded);
    assert_eq!(fixture.changes().len(), 3);

    let again = fixture.store.create(
        &fixture.access,
        &new_memory("Newer", "Text"),
        &[],
        &[Verdict::Superseded(old.memory)],
    );
    assert!(matches!(again, Err(StoreError::NotActive(_))));
}

#[test]
fn an_update_keeps_what_it_does_not_name() {
    let fixture = Fixture::new();
    let id = MemoryId::generate();
    for (mark, ending) in [("", "\n"), ("\u{feff}", "\r\n")] {
        let lines = |text: &str| format!("{mark}{}", text.replace('\n', ending));
        let note = fixture.write(
            "Memory/note.md",
            &lines(&format!(
                "---\nmine: 'x' # why\nid: {id}\nmemory: fact\n---\n# Title\n\nFirst\nline\n\nMine\n"
            )),
        );
        let access = access_of(&fixture.vault, "other");
        let edits = [edit("First\nline", "Second\nline"), edit("Second", "2nd")];
        fixture.store.update(&access, id, &edits).unwrap();
        assert_eq!(
            fixture.text(&note),
            lines(&format!(
                "---\nmine: 'x' # why\nid: {id}\nmemory: fact\nagent: other\nreviewed: false\n\
                 ---\n# Title\n\n2nd\nline\n\nMine\n"
            ))
        );
    }
}

#[test]
fn an_update_that_does_not_fit_the_note_writes_nothing() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "one two one");
    let before = fixture.files();
    let update = |old, new| fixture.update(written.memory, old, new);
    assert!(matches!(
        update("three", "x"),
        Err(StoreError::PassageNotFound)
    ));
    assert!(matches!(update("", "x"), Err(StoreError::PassageNotFound)));
    assert!(matches!(
        update("one", "x"),
        Err(StoreError::PassageRepeated)
    ));
    assert!(matches!(
        update("two", "two"),
        Err(StoreError::NothingChanged)
    ));
    assert!(matches!(
        update("reviewed: false", "reviewed: true"),
        Err(StoreError::PassageNotFound)
    ));
    assert_eq!(fixture.files(), before);
}

#[test]
fn notes_that_are_not_one_memory_are_never_changed() {
    let fixture = Fixture::new();
    let id = MemoryId::generate();
    fixture.write(
        "Memory/broken.md",
        &format!("---\nid: {id}\nmemory: fact\nx: [\n---\nText\n"),
    );
    fixture.write(
        "Outside.md",
        &format!("---\nid: {id}\nmemory: fact\n---\nText\n"),
    );
    let before = fixture.files();
    assert!(matches!(
        fixture.update(id, "Text", "x"),
        Err(StoreError::UnknownMemory(_))
    ));
    for name in ["Memory/a.md", "Memory/sub/b.md"] {
        fixture.write(name, &format!("---\nid: {id}\nmemory: fact\n---\nText\n"));
    }
    assert!(matches!(
        fixture.update(id, "Text", "x"),
        Err(StoreError::RepeatedMemory(_))
    ));
    let after = fixture.files();
    assert!(before.iter().all(|(name, bytes)| after[name] == *bytes));
}

#[test]
fn a_secret_is_refused_without_a_trace() {
    let fixture = Fixture::new();
    let written = fixture.create("Title", "Text");
    let secret = "Tr0ub4dor&3xyz";
    let text = format!("The password: {secret}");
    let before = fixture.files();

    let created = fixture
        .store
        .create(&fixture.access, &new_memory("Database", &text), &[], &[]);
    for error in [
        created.unwrap_err(),
        fixture.update(written.memory, "Text", &text).unwrap_err(),
    ] {
        assert!(matches!(error, StoreError::Secret(SecretKind::Password)));
        assert!(!format!("{error} {error:?}").contains(secret));
    }
    assert_eq!(fixture.files(), before);

    let person = fixture.text(&written.path) + &text;
    fs::write(fixture.folder.path().join(written.path.as_str()), person).unwrap();
    fixture.update(written.memory, "Text", "Other").unwrap();
}
