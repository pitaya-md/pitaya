use std::{
    cell::RefCell,
    env, fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use editor::ChangeSet;
use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use properties::{NoteStamps, PropertyTypes, VaultSchema};
use rand::{Rng, rngs::StdRng};
use vault::VaultEvent;
use workspace::{Flushed, HeldError, LONGEST_SAVE_DELAY, OpenVaultEvent, Problem, SAVE_DELAY};

use crate::support::{TestVault, TestWindow, replace_text, text, vault_path};

fn problem(document: &gpui::Entity<workspace::Document>, cx: &TestAppContext) -> Option<Problem> {
    document.read_with(cx, |document, _| document.problem().cloned())
}

#[gpui::test]
fn text_is_saved_shortly_after_typing_stops(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "old")], cx);
    let note = vault.open("note.md", cx);
    replace_text(&note, "new", cx);
    cx.run_until_parked();
    assert_eq!(vault.on_disk("note.md").unwrap(), "old");
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(vault.on_disk("note.md").unwrap(), "new");
    assert!(!note.read_with(cx, |note, cx| note.is_unsaved(cx)));
}

#[gpui::test]
fn typing_without_a_pause_is_saved_too(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "")], cx);
    let note = vault.open("note.md", cx);
    let steps = LONGEST_SAVE_DELAY.as_millis() / 100 + 1;
    for step in 0..steps {
        replace_text(&note, &format!("step {step}"), cx);
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    assert_ne!(vault.on_disk("note.md").unwrap(), "");
}

#[gpui::test]
fn a_note_is_opened_once_and_survives_its_views(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "old")], cx);
    let first = vault.open("note.md", cx);
    assert_eq!(first, vault.open("note.md", cx));
    replace_text(&first, "written before the tab went away", cx);
    drop(first);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(
        vault.on_disk("note.md").unwrap(),
        "written before the tab went away"
    );
}

#[gpui::test]
fn an_outside_change_reloads_a_clean_note_as_one_undo_step(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "one\r\ntwo\r\nthree\r\n")], cx);
    let note = vault.open("note.md", cx);
    vault.write("note.md", "zero\none\r\ntwo!\nthree\n");
    vault.rescan(cx);
    assert_eq!(text(&note, cx), "zero\none\r\ntwo!\nthree\n");
    assert!(!note.read_with(cx, |note, cx| note.is_unsaved(cx)));

    let buffer = note.read_with(cx, |note, _| note.buffer().clone());
    buffer.update(cx, |buffer, cx| buffer.undo(cx));
    assert_eq!(text(&note, cx), "one\r\ntwo\r\nthree\r\n");
}

#[gpui::test]
fn text_that_another_program_replaced_stays_as_a_version(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "mine\n")], cx);
    let note = vault.open("note.md", cx);
    vault.write("note.md", "theirs\n");
    vault.rescan(cx);
    assert_eq!(text(&note, cx), "theirs\n");

    let files = vault.vault.read_with(cx, |vault, _| vault.vault().clone());
    let path = vault_path("note.md");
    let versions = files.versions(&path).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(
        files.read_version(&path, &versions[0].id).unwrap(),
        "mine\n"
    );
}

#[gpui::test]
fn an_outside_change_never_overwrites_unsaved_text(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "old")], cx);
    let note = vault.open("note.md", cx);
    replace_text(&note, "mine", cx);
    vault.write("note.md", "theirs");
    vault.rescan(cx);
    cx.executor().advance_clock(LONGEST_SAVE_DELAY);
    cx.run_until_parked();

    assert!(matches!(problem(&note, cx), Some(Problem::Changed(_))));
    assert_eq!(text(&note, cx), "mine");
    assert_eq!(vault.on_disk("note.md").unwrap(), "theirs");
    assert_eq!(vault.recovered(cx), ["mine"]);
}

#[gpui::test]
fn changes_of_other_lines_are_merged_as_one_undo_step(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("note.md", "one\n\ntwo\n\nthree\n")], cx);
    window.open_note("note.md", cx);
    window.keys("down down end", cx);
    window.typed(" mine", cx);
    window.write_outside("note.md", "zero\n\none\n\ntwo\n\nthree theirs\n", cx);
    let note = window.document(cx);
    let merged = "zero\n\none\n\ntwo mine\n\nthree theirs\n";
    assert_eq!(text(&note, cx), merged);
    assert!(problem(&note, cx).is_none());
    assert_eq!(window.on_disk("note.md").as_deref(), Some(merged));
    window.typed("!", cx);
    let typed = "zero\n\none\n\ntwo mine!\n\nthree theirs\n";
    assert_eq!(text(&note, cx), typed, "the caret stays");

    window.keys("secondary-z", cx);
    assert_eq!(text(&note, cx), merged);
    window.keys("secondary-z", cx);
    assert_eq!(text(&note, cx), "one\n\ntwo mine\n\nthree\n");
    window.keys("secondary-z", cx);
    assert_eq!(text(&note, cx), "one\n\ntwo\n\nthree\n");
}

#[gpui::test]
fn what_is_typed_while_a_changed_file_is_read_is_merged(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[], cx);
    for ticks in 0..20 {
        let name = format!("{ticks}.md");
        vault.write(&name, "one\n\ntwo\n");
        vault.rescan(cx);
        let note = vault.open(&name, cx);
        vault.write(&name, "one\n\ntwo theirs\n");
        let files = vault.vault.read_with(cx, |vault, _| vault.vault().clone());
        files.rescan().unwrap();
        for _ in 0..ticks {
            cx.executor().tick();
        }
        let end = text(&note, cx);
        replace_text(&note, &end.replace("one", "one mine"), cx);
        cx.run_until_parked();
        cx.executor().advance_clock(SAVE_DELAY);
        cx.run_until_parked();
        assert!(problem(&note, cx).is_none(), "after {ticks} ticks");
        assert_eq!(vault.on_disk(&name).unwrap(), "one mine\n\ntwo theirs\n");
    }
}

#[gpui::test]
fn a_conflict_ends_when_both_texts_can_be_merged_again(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "one\n\ntwo\n")], cx);
    let note = vault.open("note.md", cx);
    replace_text(&note, "one mine\n\ntwo\n", cx);
    vault.write("note.md", "one theirs\n\ntwo\n");
    vault.rescan(cx);
    assert!(matches!(problem(&note, cx), Some(Problem::Changed(_))));
    replace_text(&note, "one mine\n\ntwo mine\n", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert!(matches!(problem(&note, cx), Some(Problem::Changed(_))));
    assert_eq!(vault.recovered(cx), ["one mine\n\ntwo mine\n"]);

    replace_text(&note, "one\n\ntwo mine\n", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert!(problem(&note, cx).is_none());
    let merged = "one theirs\n\ntwo mine\n";
    assert_eq!(vault.on_disk("note.md").unwrap(), merged);
    assert!(vault.recovered(cx).is_empty());
}

#[gpui::test]
fn only_notes_are_merged(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("board.json", "{\n\"a\": 1,\n\"b\": 2\n}\n")], cx);
    let board = vault.open("board.json", cx);
    replace_text(&board, "{\n\"b\": 2\n}\n", cx);
    let theirs = "{\n\"a\": 1\n}\n";
    vault.write("board.json", theirs);
    vault.rescan(cx);
    assert!(matches!(problem(&board, cx), Some(Problem::Changed(_))));
    assert_eq!(vault.on_disk("board.json").as_deref(), Some(theirs));
}

#[gpui::test]
fn text_that_wrote_over_the_file_is_not_merged_from_an_old_one(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "one\ntwo\n")], cx);
    let note = vault.open("note.md", cx);
    replace_text(&note, "mine\ntwo\n", cx);
    vault.write("note.md", "theirs\ntwo\n");
    vault.rescan(cx);
    assert!(matches!(problem(&note, cx), Some(Problem::Changed(_))));
    note.update(cx, |note, cx| note.keep_text(cx));
    cx.run_until_parked();
    assert_eq!(vault.on_disk("note.md").unwrap(), "mine\ntwo\n");
    replace_text(&note, "mine again\ntwo\n", cx);
    vault.write("note.md", "mine\ntwo theirs\n");
    vault.rescan(cx);
    assert_eq!(text(&note, cx), "mine again\ntwo theirs\n");
    assert_eq!(vault.on_disk("note.md").unwrap(), text(&note, cx));
}

#[gpui::test(iterations = 60)]
fn a_merge_loses_no_word_of_either_side(cx: &mut TestAppContext, mut random: StdRng) {
    let lines = random.random_range(0..8);
    let mut shared: Vec<String> = (0..lines).map(|line| format!("shared{line}")).collect();
    let join = |lines: &[String], random: &mut StdRng| {
        let end = if random.random() { "\n" } else { "" };
        lines.join("\n") + end
    };
    let ancestor = join(&shared, &mut random);
    let vault = TestVault::new(&[("note.md", &ancestor)], cx);
    let note = vault.open("note.md", cx);
    for round in 0..3 {
        let mut words = Vec::new();
        let mut change = |side: &str, random: &mut StdRng| {
            let mut lines = shared.clone();
            for index in 0..random.random_range(1..4) {
                let word = format!("{side}{round}x{index}");
                let place = random.random_range(0..=lines.len());
                match lines.get_mut(place).filter(|_| random.random()) {
                    Some(line) => *line += &format!(" {word}"),
                    None => lines.insert(place, word.clone()),
                }
                words.push(word);
            }
            join(&lines, random)
        };
        let (mine, theirs) = (change("mine", &mut random), change("theirs", &mut random));
        replace_text(&note, &mine, cx);
        if random.random() {
            cx.run_until_parked();
        }
        vault.write("note.md", &theirs);
        vault.rescan(cx);
        cx.executor().advance_clock(LONGEST_SAVE_DELAY);
        cx.run_until_parked();

        let (shown, stored) = (text(&note, cx), vault.on_disk("note.md").unwrap());
        let is_merged = problem(&note, cx).is_none();
        if is_merged {
            assert_eq!(shown, stored);
        } else {
            assert_eq!((&shown, &stored), (&mine, &theirs));
        }
        for word in words {
            let is_kept = shown.contains(&word) || (!is_merged && stored.contains(&word));
            assert!(
                is_kept,
                "{word} of {ancestor:?}, {mine:?}, {theirs:?} is not in {shown:?}"
            );
        }
        if !is_merged {
            note.update(cx, |note, cx| note.use_file(cx));
            cx.run_until_parked();
        }
        shared = text(&note, cx).lines().map(str::to_owned).collect();
    }
}

#[gpui::test]
fn the_user_can_keep_either_version_or_both(cx: &mut TestAppContext) {
    for choice in ["mine", "theirs", "both"] {
        let vault = TestVault::new(&[("note.md", "old")], cx);
        let note = vault.open("note.md", cx);
        replace_text(&note, "mine", cx);
        vault.write("note.md", "theirs");
        vault.rescan(cx);
        note.update(cx, |note, cx| match choice {
            "mine" => note.keep_text(cx),
            "theirs" => note.use_file(cx),
            _ => note.keep_both(cx),
        });
        cx.run_until_parked();

        let kept = if choice == "mine" { "mine" } else { "theirs" };
        assert_eq!(text(&note, cx), kept, "{choice}");
        assert_eq!(vault.on_disk("note.md").as_deref(), Some(kept), "{choice}");
        let copy = (choice == "both").then_some("mine");
        assert_eq!(vault.on_disk("note 2.md").as_deref(), copy, "{choice}");
        assert!(problem(&note, cx).is_none(), "{choice}");
        assert_eq!(vault.recovered(cx), [""; 0], "{choice}");
    }
}

#[gpui::test]
fn a_note_deleted_by_another_program_can_be_written_again(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "text")], cx);
    let note = vault.open("note.md", cx);
    fs::remove_file(vault.folder.path().join("note.md")).unwrap();
    vault.rescan(cx);
    assert!(matches!(problem(&note, cx), Some(Problem::Deleted)));
    note.update(cx, |note, cx| note.keep_text(cx));
    cx.run_until_parked();
    assert_eq!(vault.on_disk("note.md").unwrap(), "text");
    assert!(problem(&note, cx).is_none());
}

#[gpui::test]
fn a_failed_save_keeps_the_text_and_is_tried_again(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "old")], cx);
    let note = vault.open("note.md", cx);
    let location = vault.folder.path().join("note.md");
    fs::set_permissions(&location, fs::Permissions::from_mode(0o444)).unwrap();
    replace_text(&note, "new", cx);
    let flushed = note.update(cx, |note, cx| note.flush(cx));
    cx.run_until_parked();
    assert_eq!(
        cx.foreground_executor().block_test(flushed),
        Flushed::Drafted
    );
    assert!(matches!(problem(&note, cx), Some(Problem::Failed(_))));
    assert_eq!(vault.recovered(cx), ["new"]);

    fs::set_permissions(&location, fs::Permissions::from_mode(0o644)).unwrap();
    cx.executor().advance_clock(workspace::RETRY_DELAY);
    cx.run_until_parked();
    assert_eq!(vault.on_disk("note.md").unwrap(), "new");
    assert!(problem(&note, cx).is_none());
    assert_eq!(vault.recovered(cx), [""; 0]);
}

#[gpui::test]
fn text_that_may_no_longer_be_saved_is_kept_beside_the_note(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "of the team")], cx);
    let note = vault.open("note.md", cx);
    let allow = |is_allowed: bool, cx: &mut TestAppContext| {
        vault.vault.update(cx, |open, cx| {
            open.vault().set_permission(Some(move |_: &_| is_allowed));
            open.follow_permission(cx);
        });
        cx.run_until_parked();
    };
    replace_text(&note, "typed before the role changed", cx);
    allow(false, cx);
    assert_eq!(text(&note, cx), "of the team");
    assert_eq!(vault.on_disk("note.md").unwrap(), "of the team");
    assert_eq!(vault.recovered(cx), ["typed before the role changed"]);
    note.read_with(cx, |note, cx| {
        assert!(note.is_read_only() && note.has_set_text_aside() && !note.is_unsaved(cx));
    });

    let buffer = note.read_with(cx, |note, _| note.buffer().clone());
    buffer.update(cx, |buffer, cx| {
        assert!(buffer.edit([(0..0, "no")], cx).is_err() && buffer.undo(cx).is_none());
    });
    vault.write("note.md", "newer of the team");
    vault.rescan(cx);
    assert_eq!(text(&note, cx), "newer of the team");

    let by_sync = vault.vault.read_with(cx, |open, _| open.vault().for_sync());
    let place = vault_path("note.md");
    let revision = by_sync.read_bytes(&place).unwrap().revision;
    let trashed = by_sync.delete_version(&place, revision).unwrap();
    cx.run_until_parked();
    assert!(matches!(problem(&note, cx), Some(Problem::Deleted)));
    assert_eq!(text(&note, cx), "newer of the team");

    allow(true, cx);
    by_sync.restore(&trashed).unwrap();
    cx.run_until_parked();
    assert!(problem(&note, cx).is_none());
    replace_text(&note, "mine again", cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(vault.on_disk("note.md").unwrap(), "mine again");
    assert_eq!(vault.recovered(cx), ["typed before the role changed"]);
}

#[gpui::test]
fn renames_inside_and_outside_the_app_keep_unsaved_text(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("a/note.md", "old")], cx);
    let note = vault.open("a/note.md", cx);
    replace_text(&note, "typed before the rename", cx);
    let renamed = vault.vault.update(cx, |vault, cx| {
        vault.rename(vault_path("a"), vault_path("b"), cx)
    });
    replace_text(&note, "typed during the rename", cx);
    cx.run_until_parked();
    cx.foreground_executor().block_test(renamed).unwrap();
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(vault.on_disk("a/note.md"), None);
    assert_eq!(
        vault.on_disk("b/note.md").unwrap(),
        "typed during the rename"
    );

    replace_text(&note, "typed before the move", cx);
    let root = vault.folder.path();
    fs::rename(root.join("b/note.md"), root.join("moved.md")).unwrap();
    vault.rescan(cx);
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(
        note.read_with(cx, |note, _| note.path().clone()),
        vault_path("moved.md")
    );
    assert_eq!(vault.on_disk("moved.md").unwrap(), "typed before the move");
}

#[gpui::test]
fn an_action_on_held_notes_sees_their_text_and_what_it_writes_is_shown(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("a.md", "old"), ("sub/b.md", "old")], cx);
    let first = vault.open("a.md", cx);
    let second = vault.open("sub/b.md", cx);
    replace_text(&first, "typed in a", cx);
    replace_text(&second, "typed in b", cx);
    let paths = vec![vault_path("a.md"), vault_path("sub")];
    let held = vault.vault.update(cx, |open, cx| {
        open.while_held(
            paths,
            |vault| {
                for path in ["a.md", "sub/b.md"].map(vault_path) {
                    let note = vault.read(&path)?;
                    vault.edit(&path, note.revision, &format!("{}!", note.text))?;
                }
                Ok::<_, vault::Error>(())
            },
            cx,
        )
    });
    cx.run_until_parked();
    cx.foreground_executor().block_test(held).unwrap();
    cx.run_until_parked();
    assert_eq!(text(&first, cx), "typed in a!");
    assert_eq!(text(&second, cx), "typed in b!");
    assert_eq!(vault.on_disk("sub/b.md").unwrap(), "typed in b!");
    assert!(problem(&first, cx).is_none());
}

#[gpui::test]
fn an_action_on_held_notes_waits_for_a_note_that_cannot_be_saved(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("a.md", "old"), ("b.md", "old")], cx);
    let note = vault.open("b.md", cx);
    let location = vault.folder.path().join("b.md");
    fs::set_permissions(&location, fs::Permissions::from_mode(0o444)).unwrap();
    replace_text(&note, "typed", cx);
    let held = vault.vault.update(cx, |open, cx| {
        open.while_held(
            vec![vault_path("a.md"), vault_path("b.md")],
            |vault| vault.delete(&vault_path("a.md")),
            cx,
        )
    });
    cx.run_until_parked();
    let error = cx.foreground_executor().block_test(held).unwrap_err();
    fs::set_permissions(&location, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(error, HeldError::Unsaved(path) if path == vault_path("b.md")));
    assert_eq!(vault.on_disk("a.md").unwrap(), "old");
    assert_eq!(text(&note, cx), "typed");
}

#[gpui::test]
fn a_note_is_saved_again_when_nobody_waits_for_the_action_that_held_it(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("note.md", "old")], cx);
    let note = vault.open("note.md", cx);
    for steps in 0..6 {
        let held = vault.vault.update(cx, |open, cx| {
            let read = |vault: &vault::Vault| vault.read(&vault_path("note.md")).map(drop);
            open.while_held(vec![vault_path("note.md")], read, cx)
        });
        for _ in 0..steps {
            cx.executor().tick();
        }
        drop(held);
        cx.run_until_parked();
        let typed = format!("typed after {steps} steps");
        replace_text(&note, &typed, cx);
        cx.executor().advance_clock(SAVE_DELAY);
        cx.run_until_parked();
        assert_eq!(vault.on_disk("note.md").unwrap(), typed);
    }
}

#[gpui::test]
fn events_of_the_vault_come_after_the_files_follow_them(cx: &mut TestAppContext) {
    let vault = TestVault::new(&[("a.md", "")], cx);
    let seen = Rc::new(RefCell::new((false, false)));
    let subscription = cx.update(|cx| {
        let seen = seen.clone();
        cx.subscribe(&vault.vault, move |vault, event, cx| {
            let OpenVaultEvent::Vault(event) = event else {
                return;
            };
            match &**event {
                VaultEvent::Changed { .. } => {
                    seen.borrow_mut().0 |= vault.read(cx).files().contains(&vault_path("b.md"));
                }
                VaultEvent::ConfigChanged(_) => seen.borrow_mut().1 = true,
                _ => {}
            }
        })
    });
    fs::write(vault.folder.path().join("b.md"), "new").unwrap();
    vault.rescan(cx);
    cx.run_until_parked();
    drop(subscription);
    assert_eq!(*seen.borrow(), (true, true));
}

/// Every word that the user or another program wrote is still in a note or in a draft at the end.
#[gpui::test(iterations = 150)]
fn no_word_is_ever_lost(cx: &mut TestAppContext, mut random: StdRng) {
    let vault = TestVault::new(&[("a/note.md", "")], cx);
    let mut note = Some(vault.open("a/note.md", cx));
    let mut words = Vec::new();
    for step in 0..60 {
        let path = vault.notes().first().cloned();
        match random.random_range(0..10) {
            0..=3 => {
                let Some(note) = &note else { continue };
                let word = format!("[typed {step}]\n");
                let buffer = note.read_with(cx, |note, _| note.buffer().clone());
                buffer.update(cx, |buffer, cx| {
                    let end = if random.random() {
                        buffer.snapshot().len()
                    } else {
                        0
                    };
                    buffer.edit([(end..end, word.as_str())], cx).unwrap();
                });
                words.push(word);
            }
            4 => {
                let Some(path) = path else { continue };
                let word = format!("[outside {step}]\n");
                let content = vault.on_disk(&path).unwrap() + &word;
                vault.write(&path, &content);
                words.push(word);
                if random.random() {
                    vault.rescan(cx);
                }
            }
            5 => {
                let Some(path) = path else { continue };
                let folder = if random.random() { "a" } else { "b" };
                let to = format!("{folder}/note {step}.md");
                if random.random() {
                    let root = vault.folder.path();
                    fs::create_dir_all(root.join(folder)).unwrap();
                    fs::rename(root.join(&path), root.join(to)).unwrap();
                    vault.rescan(cx);
                } else {
                    let rename = vault.vault.update(cx, |vault, cx| {
                        vault.rename(vault_path(&path), vault_path(&to), cx)
                    });
                    rename.detach();
                }
            }
            6 => note = None,
            7 => {
                let Some(path) = path else { continue };
                vault.rescan(cx);
                note = vault.try_open(&path, cx).ok();
            }
            8 => cx
                .executor()
                .advance_clock(Duration::from_millis(random.random_range(1..3000))),
            _ => {
                let Some(note) = &note else { continue };
                note.update(cx, |note, cx| {
                    if note.problem().is_some() {
                        match random.random_range(0..2) {
                            0 => note.keep_both(cx),
                            _ => note.save(cx),
                        }
                    }
                });
            }
        }
        if random.random() {
            cx.run_until_parked();
        }
    }
    vault.rescan(cx);
    let flushed = vault.vault.update(cx, |vault, cx| vault.flush_all(cx));
    cx.run_until_parked();
    let unsaved = cx.foreground_executor().block_test(flushed);
    assert!(
        unsaved
            .iter()
            .all(|(_, flushed)| *flushed == Flushed::Drafted)
    );

    let notes = vault.notes();
    let mut kept: Vec<String> = notes
        .iter()
        .map(|path| vault.on_disk(path).unwrap())
        .collect();
    kept.extend(vault.recovered(cx));
    for word in words {
        assert!(
            kept.iter().any(|text| text.contains(&word)),
            "{word} in {kept:?}"
        );
    }
}

const KILLED_VAULT: &str = "PITAYA_TEST_KILLED_VAULT";
const LINES: usize = 40_000;

fn long_text(version: usize) -> String {
    format!("version {version}\n").repeat(LINES)
}

#[gpui::test]
fn saves_until_it_is_killed(cx: &mut TestAppContext) {
    let Ok(root) = env::var(KILLED_VAULT) else {
        return;
    };
    cx.executor().allow_parking();
    let vault = TestVault::at(root.into(), cx);
    let note = vault.open("note.md", cx);
    for version in 1.. {
        replace_text(&note, &long_text(version), cx);
        let flushed = note.update(cx, |note, cx| note.flush(cx));
        cx.run_until_parked();
        assert_eq!(cx.foreground_executor().block_test(flushed), Flushed::Saved);
    }
}

#[test]
fn a_kill_during_a_save_leaves_the_old_or_the_new_note() {
    let folder = tempfile::tempdir().unwrap();
    let location = folder.path().join("note.md");
    fs::write(&location, long_text(0)).unwrap();
    for round in 0..12 {
        let before = fs::metadata(&location).unwrap().modified().unwrap();
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "saving::saves_until_it_is_killed"])
            .env(KILLED_VAULT, folder.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        while fs::metadata(&location).unwrap().modified().unwrap() == before {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "nothing is saved"
            );
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(17 * round));
        child.kill().unwrap();
        child.wait().unwrap();
        let content = fs::read_to_string(&location).unwrap();
        let version = content.lines().next().unwrap();
        assert_eq!(content.lines().count(), LINES);
        assert!(content.lines().all(|line| line == version));
    }
}

#[gpui::test]
fn a_view_outside_of_the_tabs_has_the_same_text(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("Bread.md", "flour")], cx);
    window.open_note("Bread.md", cx);
    let opened = window.update(cx, |workspace, window, cx| {
        workspace.note_view(vault_path("Bread.md"), window, cx)
    });
    let view = cx.foreground_executor().block_test(opened).unwrap();
    window.typed("rye ", cx);
    let text = view.read_with(cx, |view, cx| view.editor().read(cx).snapshot().to_string());
    assert_eq!(text, "rye flour");
}

const EDITED: &str = r#"{"version":1,"properties":[{
    "id":"00000000-0000-4000-8000-000000000001","key":"edited","name":"Edited",
    "type":"last_edited_time","createdAt":"2026-01-01T00:00:00Z"
},{
    "id":"00000000-0000-4000-8000-000000000002","key":"editor","name":"Editor",
    "type":"last_edited_by","createdAt":"2026-01-01T00:00:00Z"
}]}"#;

/// The note without the time of its stamp, which has to be a new one.
fn without_time(note: &str) -> String {
    let (before, stamp) = note.split_once("edited: ").unwrap();
    let (time, after) = stamp.split_once('\n').unwrap();
    assert_ne!(time, "old");
    assert!(time.parse::<jiff::Timestamp>().is_ok(), "{time}");
    format!("{before}edited: NOW\n{after}")
}

#[gpui::test]
fn only_an_edit_of_the_user_says_who_edited_a_note_and_when(cx: &mut TestAppContext) {
    let old = "---\nedited: old\neditor: 'them'\n---\none\ntwo\nthree\n";
    let vault = TestVault::new(&[("note.md", old), ("plain.md", "one")], cx);
    let schema = VaultSchema::parse(EDITED, &PropertyTypes::default()).unwrap();
    vault.vault.update(cx, |vault, _| {
        vault.set_stamps(NoteStamps {
            schema: schema.into(),
            author: Some("me".to_owned()),
        });
    });
    let save = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(LONGEST_SAVE_DELAY);
        cx.run_until_parked();
    };

    let note = vault.open("note.md", cx);
    let outside = old.replace("one", "one, from elsewhere");
    vault.write("note.md", &outside);
    vault.rescan(cx);
    save(cx);
    assert_eq!(vault.on_disk("note.md").unwrap(), outside);

    let insert = |note: &gpui::Entity<workspace::Document>, cx: &mut TestAppContext| {
        let buffer = note.read_with(cx, |note, _| note.buffer().clone());
        buffer.update(cx, |buffer, cx| {
            let end = buffer.snapshot().len();
            buffer.edit([(end..end, "mine\n")], cx).unwrap();
        });
        buffer
    };
    let buffer = insert(&note, cx);
    save(cx);
    let saved = vault.on_disk("note.md").unwrap();
    let stamped = outside
        .replace("edited: old", "edited: NOW")
        .replace("'them'", "'me'");
    assert_eq!(without_time(&saved), format!("{stamped}mine\n"));
    assert_eq!(text(&note, cx), saved);

    buffer.update(cx, |buffer, cx| buffer.undo(cx));
    assert_eq!(text(&note, cx), outside);
    save(cx);
    assert_eq!(without_time(&vault.on_disk("note.md").unwrap()), stamped);
    assert!(buffer.update(cx, |buffer, cx| buffer.redo(cx)).is_some());
    assert_eq!(text(&note, cx), saved);
    save(cx);

    let theirs = vault.on_disk("note.md").unwrap();
    let (before, _) = theirs.split_once("edited: ").unwrap();
    let (_, after) = theirs.split_once("\neditor").unwrap();
    let theirs = format!("{before}edited: 2030-01-01T00:00:00.000Z\neditor{after}");
    let theirs = theirs.replace("one, from elsewhere", "ONE");
    insert(&note, cx);
    vault.write("note.md", &theirs);
    save(cx);
    save(cx);
    assert!(problem(&note, cx).is_none());
    let merged = vault.on_disk("note.md").unwrap();
    assert!(!merged.contains("2030"), "{merged}");
    let expected = stamped.replace("one, from elsewhere", "ONE");
    assert_eq!(without_time(&merged), format!("{expected}mine\nmine\n"));

    let plain = vault.open("plain.md", cx);
    insert(&plain, cx);
    save(cx);
    assert_eq!(vault.on_disk("plain.md").unwrap(), "onemine\n");
}

#[gpui::test]
fn what_others_write_live_is_saved_without_the_name_of_the_user(cx: &mut TestAppContext) {
    let old = "---\nedited: old\neditor: 'them'\n---\none\n";
    let vault = TestVault::new(&[("note.md", old)], cx);
    let schema = VaultSchema::parse(EDITED, &PropertyTypes::default()).unwrap();
    vault.vault.update(cx, |vault, _| {
        vault.set_stamps(NoteStamps {
            schema: schema.into(),
            author: Some("me".to_owned()),
        });
    });
    let note = vault.open("note.md", cx);
    let receive = |cx: &mut TestAppContext| {
        note.update(cx, |note, cx| {
            let text = note.buffer().read(cx).snapshot();
            let changes = ChangeSet::new(&text, [(text.len()..text.len(), "theirs\n")]).unwrap();
            note.receive(changes, cx).unwrap();
        });
        cx.executor().advance_clock(LONGEST_SAVE_DELAY);
        cx.run_until_parked();
    };

    note.update(cx, |note, _| note.leave_stamps(true));
    receive(cx);
    assert_eq!(vault.on_disk("note.md").unwrap(), format!("{old}theirs\n"));

    note.update(cx, |note, _| note.leave_stamps(false));
    receive(cx);
    let stamped = old.replace("edited: old", "edited: NOW");
    let saved = vault.on_disk("note.md").unwrap();
    assert_eq!(without_time(&saved), format!("{stamped}theirs\ntheirs\n"));
}
