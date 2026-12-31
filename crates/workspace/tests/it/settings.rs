//! Every setting that has a control: a change in the window reaches the app and the file, and a
//! change of the file reaches the app.

use std::time::Duration;

use gpui::{TestAppContext, VisualTestContext};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use settings_ui::Hotkeys;
use ui::ThemeContext;
use workspace::{TextRow, VaultSearch, actions::IncreaseFontSize};

use crate::support::{TestWindow, labels, press, tab_to, write_in};

const SETTINGS: &str = ".pitaya/app.json";

fn stored(window: &TestWindow) -> Value {
    serde_json::from_str(&window.on_disk(SETTINGS).unwrap()).unwrap()
}

fn is_dark(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.theme().is_dark())
}

/// Whether assistive technology sees this label in the window, such as on a row of the file tree.
fn shows(window: &TestWindow, label: &str, cx: &mut TestAppContext) -> bool {
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    visual.simulate_accessibility_activation();
    labels(&mut visual).iter().any(|shown| shown == label)
}

fn found(window: &TestWindow, query: &str, cx: &mut TestAppContext) -> Vec<String> {
    let search = window.update(cx, |workspace, window, cx| {
        workspace.show_panel(VaultSearch::ID, window, cx);
        workspace.panel::<VaultSearch>().unwrap()
    });
    search.update(cx, |search, cx| {
        search.set_query("", cx);
        search.set_query(query, cx);
    });
    cx.run_until_parked();
    let mut found: Vec<_> = search.read_with(cx, |search, _| {
        let matches = search.matches().iter();
        let notes = matches.filter_map(|row| match row {
            TextRow::Note { note, .. } => Some(note.path.to_string()),
            _ => None,
        });
        notes.collect()
    });
    found.sort_unstable();
    found
}

fn count_in_switcher(window: &TestWindow, cx: &mut TestAppContext) -> usize {
    let switcher = window.update(cx, |workspace, window, cx| {
        workspace.open_quick_switcher(window, cx)
    });
    let count = switcher.read_with(cx, |switcher, _| switcher.matches().len());
    window.keys("escape", cx);
    count
}

#[gpui::test]
fn excluded_and_hidden_files_stay_out_of_the_tree_and_the_search(cx: &mut TestAppContext) {
    let notes = [
        ("a.md", "word"),
        ("drafts/b.md", "word"),
        (".secret.md", "word"),
        (".git/c.md", "word"),
    ];
    let window = TestWindow::new(&notes, cx);
    assert!(shows(&window, "drafts", cx) && !shows(&window, ".secret", cx));
    assert_eq!(found(&window, "word", cx), ["a.md", "drafts/b.md"]);
    assert_eq!(count_in_switcher(&window, cx), 2);

    let settings = window.settings("General", cx);
    write_in(settings, "Excluded files", "a.*, *.tmp, drafts");
    assert_eq!(
        stored(&window),
        json!({"files": {"excludePatterns": ["a.*", "*.tmp", "drafts"]}})
    );
    assert_eq!(count_in_switcher(&window, cx), 0);
    let settings = window.settings("General", cx);
    tab_to(settings, "Show hidden files");
    press(settings, "space");
    // A change right after another one waits a moment for more.
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    assert_eq!(stored(&window)["files"]["hideHiddenFiles"], false);
    window.update(cx, |workspace, window, cx| {
        workspace.show_panel("files", window, cx);
    });
    assert!(!shows(&window, "drafts", cx) && shows(&window, ".secret", cx));
    assert!(!shows(&window, ".git", cx) && !shows(&window, ".pitaya", cx));
    assert_eq!(found(&window, "word", cx), [".secret.md"]);
    assert_eq!(count_in_switcher(&window, cx), 1);

    let by_hand = r#"{"files": {"excludePatterns": ["a.*"]}}"#;
    window.write_outside(SETTINGS, by_hand, cx);
    assert_eq!(found(&window, "word", cx), ["drafts/b.md"]);
}

#[gpui::test]
fn shortcuts_follow_the_file_of_the_vault(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[], cx);
    window.keys("secondary-n", cx);
    assert_eq!(window.tabs(cx), [["Untitled.md*"]]);
    let hotkeys = r#"{"file.new": {"keys": "mod+j", "enabled": true}}"#;
    window.write_outside(".pitaya/hotkeys.json", hotkeys, cx);
    window.keys("secondary-n", cx);
    assert_eq!(window.tabs(cx)[0].len(), 1, "secondary-n does nothing now");
    window.keys("secondary-j", cx);
    assert_eq!(window.tabs(cx)[0].len(), 2);
    let has = |id: &str, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let mut commands = Hotkeys::commands(cx).iter();
            commands.any(|command| *command.hotkey().id == *id)
        })
    };
    assert!(has("app.settings", cx));
    assert!(!has("edit.undo", cx), "undo keeps its keys");
}

#[gpui::test]
fn a_broken_file_changes_nothing_and_says_so(cx: &mut TestAppContext) {
    let dark = r#"{"appearance": {"colorscheme": "dark"}}"#;
    let window = TestWindow::new(&[(SETTINGS, dark), ("a.md", "")], cx);
    window.open_note("a.md", cx);
    window.write_outside(SETTINGS, "{", cx);
    assert!(is_dark(cx));
    assert!(shows(&window, "The settings are not in use", cx));
    window.act(IncreaseFontSize, cx);
    assert_eq!(window.on_disk(SETTINGS).unwrap(), "{");
}
