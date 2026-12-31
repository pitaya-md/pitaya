use pretty_assertions::assert_eq;
use proptest::prelude::*;
use vault::Error;

use super::*;

const NOTE: &str = "\u{feff}# Mine\r\n\r\nOne line\r\n";

fn suggest(fixture: &Fixture, note: &VaultPath, old: &str, new: &str) -> Result<SuggestionId> {
    fixture
        .store
        .suggest(&fixture.access, note, &[edit(old, new)], None)
}

fn suggest_note(fixture: &Fixture, note: &VaultPath, text: &str) -> Result<SuggestionId> {
    fixture
        .store
        .suggest_note(&fixture.access, note, text, None)
}

#[test]
fn a_note_that_changed_since_is_reported_and_kept() {
    let fixture = Fixture::new();
    let note = fixture.write("Work/note.md", NOTE);
    let id = suggest(&fixture, &note, "One", "Two").unwrap();
    let mine = NOTE.replace("line", "line of mine");
    fixture.write("Work/note.md", &mine);
    let expected = Divergence {
        path: note.clone(),
        current: Some(mine.clone()),
        wanted: Some(NOTE.replace("One", "Two")),
    };
    let open = fixture.store.suggestions().unwrap();
    assert_eq!(open[0].divergence.as_ref(), Some(&expected));
    for answered in [
        fixture.store.accept_suggestion(id).unwrap(),
        fixture
            .store
            .accept_suggestion_with_edits(&open[0].suggestion, "x")
            .unwrap(),
    ] {
        assert_eq!(answered, Answered::Changed(expected.clone()));
    }
    assert_eq!(fixture.text(&note), mine);

    fs::remove_file(fixture.folder.path().join(note.as_str())).unwrap();
    let answered = fixture.store.accept_suggestion(id).unwrap();
    assert!(matches!(answered, Answered::Changed(change) if change.current.is_none()));
}

#[test]
fn what_the_person_changed_on_other_lines_stays() {
    let fixture = Fixture::new();
    let text = "One\r\n\r\nTwo\r\n\r\nThree\r\n";
    let store = &fixture.store;
    for is_shown_again in [false, true] {
        let note = fixture.write("Work/note.md", text);
        let edits = [edit("One", "Um"), edit("Three", "Tres")];
        store.suggest(&fixture.access, &note, &edits, None).unwrap();
        let mut review = review(&fixture);
        review.set_accepted(0, false);

        let mine = text.replace("Two", "Mine");
        fixture.write("Work/note.md", &mine);
        let open = store.suggestions().unwrap().remove(0);
        assert_eq!(open.divergence, None);
        if is_shown_again {
            review = review.moved_to(open.suggestion);
            assert_eq!(review.text(), mine.replace("Three", "Tres"));
        }

        let mine = mine.replace("Mine", "Mine too");
        fixture.write("Work/note.md", &mine);
        let answered = store.answer_suggestion(&review).unwrap();
        let Answered::Applied {
            change: Some(change),
            ..
        } = answered
        else {
            panic!("{answered:?}");
        };
        assert_eq!(fixture.text(&note), mine.replace("Three", "Tres"));
        assert_eq!(store.undo(change).unwrap(), Undone::Restored);
        assert_eq!(fixture.text(&note), mine);
    }
}

#[test]
fn an_answer_that_a_crash_interrupted_can_be_given_again() {
    let fixture = Fixture::new();
    let note = fixture.write("Work/note.md", NOTE);
    let id = suggest(&fixture, &note, "One", "Two").unwrap();
    fixture.write("Work/note.md", &NOTE.replace("One", "Two"));
    let answered = fixture.store.accept_suggestion(id).unwrap();
    assert!(matches!(answered, Answered::Applied { .. }));

    suggest(&fixture, &note, "Two", "Three").unwrap();
    fixture.write("Work/note.md", &NOTE.replace("One", "Three"));
    assert_eq!(fixture.store.suggestions().unwrap(), []);
}

#[test]
fn agents_suggest_only_where_they_may_read() {
    let fixture = Fixture::new();
    for raw in [
        "Diary.md",
        "Workshop/a.md",
        ".pitaya/inbox.md",
        "Work/a.txt",
    ] {
        let note = fixture.write(raw, "One");
        assert!(matches!(
            suggest(&fixture, &note, "One", "Two"),
            Err(StoreError::NoAccess(_))
        ));
        let new = path(&raw.replace("a.", "new.").replace("Diary", "New"));
        assert!(matches!(
            suggest_note(&fixture, &new, "Text"),
            Err(StoreError::NoAccess(_))
        ));
    }
    let note = fixture.write("Work/a.md", "One");
    assert!(matches!(
        suggest(&fixture, &note, "One", "password: Tr0ub4dor&3"),
        Err(StoreError::Secret(SecretKind::Password))
    ));
    assert!(matches!(
        suggest_note(&fixture, &path("Work/new.md"), "password: Tr0ub4dor&3"),
        Err(StoreError::Secret(SecretKind::Password))
    ));
    assert!(matches!(
        suggest_note(&fixture, &note, "Text"),
        Err(StoreError::Vault(Error::AlreadyExists(_)))
    ));
    assert_eq!(records(fixture.folder.path(), "suggestions").len(), 0);
}

#[test]
fn an_accepted_suggestion_is_recorded_and_can_be_undone() {
    let fixture = Fixture::new();
    for (correction, text) in [
        (None, NOTE.replace("One", "Two")),
        (
            Some("# Mine\n\nThree lines\n"),
            NOTE.replace("One line", "Three lines"),
        ),
    ] {
        let note = fixture.write("Work/note.md", NOTE);
        let id = suggest(&fixture, &note, "One", "Two").unwrap();
        let answered = match correction {
            Some(text) => {
                let shown = fixture.store.suggestions().unwrap().remove(0).suggestion;
                fixture.store.accept_suggestion_with_edits(&shown, text)
            }
            None => fixture.store.accept_suggestion(id),
        };
        let Answered::Applied { change, revision } = answered.unwrap() else {
            panic!("not applied");
        };
        let latest = fixture.store.history(1).unwrap().remove(0).change;
        assert_eq!(Some(latest.id), change);
        assert_eq!(latest.agent, Some(fixture.access.author()));
        assert_eq!(latest.action, Action::AcceptSuggestion(id));
        assert_eq!(
            latest.note,
            NoteChange {
                memory: None,
                path: note.clone(),
                before: Some(NOTE.to_owned()),
                after: Some(text.clone()),
            }
        );
        assert_eq!(revision, Revision::of(text.as_bytes()));
        assert_eq!(fixture.store.unreviewed().unwrap(), []);

        let mine = format!("{text}Mine");
        fixture.write("Work/note.md", &mine);
        let undone = fixture.store.undo(latest.id).unwrap();
        assert!(matches!(undone, Undone::Changed(_)));
        assert_eq!(fixture.text(&note), mine);

        fixture.write("Work/note.md", &text);
        fixture.vault.refresh(&path("Work")).unwrap();
        let renamed = path("Work/renamed.md");
        fixture.vault.rename(&note, &renamed).unwrap();
        assert_eq!(fixture.store.undo(latest.id).unwrap(), Undone::Restored);
        assert_eq!(fixture.text(&renamed), NOTE);
        fixture.vault.delete(&renamed).unwrap();
    }
}

fn review(fixture: &Fixture) -> SuggestionReview {
    SuggestionReview::new(fixture.store.suggestions().unwrap().remove(0).suggestion)
}

#[test]
fn only_the_hunks_that_the_person_took_reach_the_note() {
    let fixture = Fixture::new();
    let text = "\u{feff}One\r\n\r\nTwo\r\n\r\nThree";
    let note = fixture.write("Work/note.md", text);
    let edits = [
        edit("One", "Um"),
        edit("Two", "Dois"),
        edit("Three", "Tres\nQuatro"),
    ];
    let suggest = || {
        let store = &fixture.store;
        store.suggest(&fixture.access, &note, &edits, None).unwrap();
        review(&fixture)
    };

    let mut some = suggest();
    assert_eq!(some.hunks().len(), 3);
    some.set_accepted(1, false);
    let expected = some.text();
    assert!(expected.starts_with("\u{feff}Um\r\n\r\nTwo\r\n\r\nTres"));
    let answered = fixture.store.answer_suggestion(&some).unwrap();
    let Answered::Applied {
        change: Some(change),
        ..
    } = answered
    else {
        panic!("{answered:?}");
    };
    assert_eq!(fixture.text(&note), expected);
    assert_eq!(fixture.store.suggestions().unwrap(), []);
    assert_eq!(fixture.store.undo(change).unwrap(), Undone::Restored);
    assert_eq!(fixture.text(&note), text);

    let mut none = suggest();
    for hunk in 0..none.hunks().len() {
        none.set_accepted(hunk, false);
    }
    let mine = format!("{text} mine");
    fixture.write("Work/note.md", &mine);
    let answered = fixture.store.answer_suggestion(&none).unwrap();
    assert_eq!(answered, Answered::Rejected);
    assert_eq!(fixture.text(&note), mine);
    assert_eq!(fixture.store.suggestions().unwrap(), []);
}

#[test]
fn a_new_note_exists_only_after_the_person_accepts() {
    let fixture = Fixture::new();
    let note = path("Work/Ideas/new.md");
    let location = fixture.folder.path().join(note.as_str());
    let id = suggest_note(&fixture, &note, "# New\n").unwrap();
    assert!(!location.exists());
    assert_eq!(review(&fixture).hunks().len(), 1);

    fixture.write(note.as_str(), "Mine");
    let answered = fixture.store.accept_suggestion(id).unwrap();
    assert!(matches!(answered, Answered::Changed(_)));
    assert_eq!(fixture.text(&note), "Mine");
    fs::remove_file(&location).unwrap();

    let answered = fixture.store.accept_suggestion(id).unwrap();
    let Answered::Applied {
        change: Some(change),
        ..
    } = answered
    else {
        panic!("{answered:?}");
    };
    assert_eq!(fixture.text(&note), "# New\n");
    assert_eq!(fixture.store.undo(change).unwrap(), Undone::Restored);
    assert!(!location.exists());
}

proptest! {
    #[test]
    fn hunks_put_together_give_one_text_or_the_other(
        before in "([ab]?(\n|\r\n)){0,8}[ab]?",
        after in "([ab]?(\n|\r\n)){0,8}[ab]?",
    ) {
        let mut review = SuggestionReview::new(Suggestion {
            run: None,
            reason: None,
            id: SuggestionId::generate(),
            time: Timestamp::now(),
            agent: AgentName::from(&AgentId::parse("codex").unwrap()),
            path: path("Work/note.md"),
            before: Some(before.clone()),
            after: after.clone(),
        });
        prop_assert_eq!(review.text(), after);
        for hunk in 0..review.hunks().len() {
            review.set_accepted(hunk, false);
        }
        prop_assert_eq!(review.text(), before);
    }
}
