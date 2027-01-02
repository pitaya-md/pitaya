//! Text of files that are in no vault.

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use gpui::{Entity, TestAppContext};
use pretty_assertions::assert_eq;
use tempfile::TempDir;
use workspace::{Document, Flushed, OutsideDocument, Problem, RETRY_DELAY, SAVE_DELAY};

use crate::support::{TestWindow, replace_text, text};

const NOTE: &str = "---\nupdated: 2020-01-01\n---\none\n\ntwo\n\nthree\n";

fn open(window: &TestWindow, path: &Path, cx: &mut TestAppContext) -> OutsideDocument {
    let path = path.to_owned();
    let opening = window
        .vault(cx)
        .update(cx, |vault, cx| vault.open_outside(path, cx));
    cx.run_until_parked();
    cx.foreground_executor().block_test(opening).ok().unwrap()
}

fn note(content: &str) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("note.md");
    fs::write(&path, content).unwrap();
    (folder, path)
}

fn names(folder: &TempDir) -> Vec<String> {
    let entries = fs::read_dir(folder.path()).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    names
}

/// The watcher of the system has a clock of its own.
fn wait(cx: &mut TestAppContext, is_done: impl Fn(&TestAppContext) -> bool) {
    for _ in 0..500 {
        cx.executor().advance_clock(SAVE_DELAY);
        cx.run_until_parked();
        if is_done(cx) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("it did not happen");
}

fn is_changed(document: &Entity<Document>, cx: &TestAppContext) -> bool {
    document.read_with(cx, |document, _| {
        matches!(document.problem(), Some(Problem::Changed(_)))
    })
}

#[gpui::test]
fn typing_is_saved_into_the_file_and_nothing_else_is(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("note.md", "of the vault")], cx);
    let (folder, path) = note(NOTE);
    let document = open(&window, &path, cx).document;
    assert_eq!(document, open(&window, &path, cx).document);

    let typed = NOTE.replace("one", "one!");
    replace_text(&document, &typed, cx);
    let vault = window.vault(cx);
    vault.read_with(cx, |vault, cx| {
        assert_eq!(vault.unsaved_documents(cx).count(), 0);
    });
    cx.executor().advance_clock(SAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(fs::read_to_string(&path).unwrap(), typed);
    assert_eq!(names(&folder), ["note.md"]);
    let of_vault = window.folder.path().join("note.md");
    assert_eq!(fs::read_to_string(of_vault).unwrap(), "of the vault");
}

#[gpui::test]
fn changes_of_another_program_are_merged_or_asked_about(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], cx);
    let (folder, path) = note(NOTE);
    let document = open(&window, &path, cx).document;

    replace_text(&document, &NOTE.replace("one", "mine"), cx);
    fs::write(&path, NOTE.replace("three", "theirs")).unwrap();
    let merged = NOTE.replace("one", "mine").replace("three", "theirs");
    wait(cx, |cx| text(&document, cx) == merged);
    wait(cx, |_| fs::read_to_string(&path).unwrap() == merged);

    replace_text(&document, "mine\n", cx);
    fs::write(&path, "theirs\n").unwrap();
    wait(cx, |cx| is_changed(&document, cx));
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
    document.update(cx, |document, cx| document.keep_both(cx));
    wait(cx, |cx| text(&document, cx) == "theirs\n");
    assert_eq!(names(&folder), ["note 2.md", "note.md"]);
    let copy = folder.path().join("note 2.md");
    assert_eq!(fs::read_to_string(copy).unwrap(), "mine\n");
}

#[gpui::test]
fn a_text_that_could_not_be_saved_comes_back(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], cx);
    let (folder, path) = note("one\n");
    let document = open(&window, &path, cx).document;
    fs::remove_file(&path).unwrap();
    replace_text(&document, "mine\n", cx);
    let flushed = document.update(cx, |document, cx| document.flush(cx));
    cx.executor().advance_clock(RETRY_DELAY);
    cx.run_until_parked();
    assert_eq!(cx.foreground_executor().block_test(flushed), Flushed::Held);
    assert!(!path.exists());

    let vault = window.vault(cx);
    vault.update(cx, |vault, _| vault.leave_to_draft(&document));
    drop(document);
    cx.run_until_parked();
    fs::write(&path, "theirs\n").unwrap();
    let opened = open(&window, &path, cx);
    assert_eq!(text(&opened.document, cx), "theirs\n");
    assert_eq!(opened.copies.len(), 1);
    let copy = folder.path().join("note 2.md");
    assert_eq!(fs::read_to_string(copy).unwrap(), "mine\n");
}
