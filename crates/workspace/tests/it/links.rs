//! Formatting commands, and links that the user opens.

use std::time::Duration;

use editor::Bias;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use markdown_ui::{LinkTarget, OpenLink, Subpath};
use pretty_assertions::assert_eq;
use workspace::actions::{GoBack, GoForward, TogglePinnedTab};

use crate::support::{TestWindow, text};

/// Says what the Live Preview says when the user opens a link in the note that shows.
fn follow(window: &TestWindow, target: LinkTarget, cx: &mut TestAppContext) {
    follow_in(window, target, true, cx);
}

fn follow_in(window: &TestWindow, target: LinkTarget, in_new_tab: bool, cx: &mut TestAppContext) {
    let preview = window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        note.read(cx).preview().unwrap().clone()
    });
    preview.update(cx, |_, cx| {
        cx.emit(OpenLink { target, in_new_tab });
    });
    cx.run_until_parked();
}

fn note(name: &str, heading: Option<&str>) -> LinkTarget {
    LinkTarget::Note {
        name: name.into(),
        subpath: heading.map(|heading| Subpath::Heading(heading.into())),
    }
}

fn address(address: &str) -> LinkTarget {
    LinkTarget::Destination(address.into())
}

fn head(window: &TestWindow, cx: &TestAppContext) -> usize {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        let editor = note.read(cx).editor().read(cx);
        editor.selections().primary().head
    })
}

const OTHER: &str = "# First\n\ntext #tag/one\n\n## Second part\n\nlast ^here\n";

fn links(cx: &mut TestAppContext) -> TestWindow {
    let files = [
        ("a.md", "text\n\n## Last\n\n[^1]: note\n"),
        ("x/Other.md", OTHER),
        ("b/Near by.md", ""),
        ("run.command", "exit 1"),
    ];
    let window = TestWindow::new(&files, cx);
    window.open_note("a.md", cx);
    window
}

#[gpui::test]
fn a_link_opens_the_note_at_its_place(cx: &mut TestAppContext) {
    let window = links(cx);
    follow(&window, note("other", Some("Second part")), cx);
    assert_eq!(window.tabs(cx), [["a.md", "x/Other.md*"]]);
    assert_eq!(Some(head(&window, cx)), OTHER.find("## Second"));

    window.typed("New line\n", cx);
    window.open_note("a.md", cx);
    follow(&window, address("x/Other.md#^here"), cx);
    let current = text(&window.document(cx), cx);
    assert_eq!(Some(head(&window, cx)), current.find("last ^here"));

    window.open_note("a.md", cx);
    follow(&window, address("b/Near%20by.md"), cx);
    assert!(window.tabs(cx)[0].contains(&"b/Near by.md*".to_owned()));
}

#[gpui::test]
fn an_address_opens_in_the_browser_and_others_only_after_a_question(cx: &mut TestAppContext) {
    let window = links(cx);
    follow(&window, address("https://example.com/a"), cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/a"));
    follow(&window, address("mailto:me@example.com"), cx);
    let mail = cx.opened_url();
    assert_eq!(mail.as_deref(), Some("mailto:me@example.com"));
    for refused in ["file:///bin/ls", "JavaScript:alert(1)"] {
        follow(&window, address(refused), cx);
        assert!(!cx.has_pending_prompt());
    }
    follow(&window, address("zotero://x"), cx);
    assert_eq!(cx.opened_url(), mail);
    cx.simulate_prompt_answer("Open");
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some("zotero://x"));
}

#[gpui::test]
fn an_address_in_disguise_does_not_open(cx: &mut TestAppContext) {
    let window = links(cx);
    for refused in [
        "file:///bin/ls",
        "FILE:///bin/ls",
        " file:///bin/ls",
        "fi\tle:///bin/ls",
        "\u{1}JavaScript:alert(1)",
        "java\nscript:alert(1)",
        "file%3A///bin/ls",
        "zotero://x",
    ] {
        follow(&window, address(refused), cx);
        assert_eq!(cx.opened_url(), None, "{refused:?}");
    }
}

#[gpui::test]
fn a_link_to_a_missing_note_offers_to_make_it(cx: &mut TestAppContext) {
    let window = links(cx);
    follow(&window, note("Missing", None), cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(window.on_disk("Missing.md"), None);
    follow(&window, note("Missing", None), cx);
    cx.simulate_prompt_answer("Create Note");
    cx.run_until_parked();
    assert_eq!(window.on_disk("Missing.md").as_deref(), Some(""));
    assert_eq!(window.tabs(cx), [["a.md", "Missing.md*"]]);
    window.open_note("a.md", cx);
    follow(&window, address("gone.pdf"), cx);
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn a_link_takes_the_place_of_its_note_and_back_returns_there(cx: &mut TestAppContext) {
    let window = links(cx);
    window.open_note("b/Near by.md", cx);
    window.open_note("a.md", cx);
    window.typed("New ", cx);
    let typed = text(&window.document(cx), cx);

    follow_in(&window, note("other", None), false, cx);
    assert_eq!(window.tabs(cx), [["x/Other.md*", "b/Near by.md"]]);
    assert_eq!(window.on_disk("a.md"), Some(typed.clone()));

    window.act(GoBack, cx);
    assert_eq!(window.tabs(cx), [["a.md*", "b/Near by.md"]]);
    assert_eq!(text(&window.document(cx), cx), typed);
    window.act(GoForward, cx);
    assert_eq!(window.tabs(cx), [["x/Other.md*", "b/Near by.md"]]);

    follow_in(&window, note("Near by", None), false, cx);
    assert_eq!(window.tabs(cx), [["x/Other.md", "b/Near by.md*"]]);

    window.act(TogglePinnedTab, cx);
    follow_in(&window, note("a", None), false, cx);
    assert_eq!(window.tabs(cx), [["x/Other.md", "b/Near by.md", "a.md*"]]);
}

#[gpui::test]
fn a_note_under_the_mouse_shows_while_the_command_key_is_held(cx: &mut TestAppContext) {
    let files = [
        ("a.md", "text\n\nto [[Other]] and [[Gone]]\n"),
        ("Other.md", OTHER),
    ];
    let window = TestWindow::new(&files, cx);
    window.open_note("a.md", cx);
    let editor = window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        note.read(cx).editor().clone()
    });
    let place_of = |word: &str, cx: &mut TestAppContext| {
        let offset = files[0].1.find(word).unwrap() + 1;
        let editor = editor.read_with(cx, |editor, _| editor.caret_bounds(offset, Bias::Right));
        editor.unwrap().center()
    };
    let (other, gone) = (place_of("Other", cx), place_of("Gone", cx));
    let wait = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    };
    let command = cx.read(Modifiers::secondary_key);
    let shell = window.shell.into();
    let point = |position, modifiers, cx: &mut TestAppContext| {
        let mut visual = VisualTestContext::from_window(shell, cx);
        visual.simulate_modifiers_change(modifiers);
        visual.simulate_mouse_move(position, None, modifiers);
        wait(cx);
    };

    point(other, Modifiers::none(), cx);
    assert!(!window.shows("note-preview", cx));
    point(gone, command, cx);
    assert!(!window.shows("note-preview", cx));
    point(other, command, cx);
    assert!(window.shows("note-preview", cx));
    window.keys("escape", cx);
    wait(cx);
    assert!(!window.shows("note-preview", cx));
}
