#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use gpui::{App, TestAppContext};
use note_sidebar::{Backlinks, LinkRow};
use pretty_assertions::assert_eq;
use test_window::TestWindow;
use workspace::actions::ShowPanel;

fn init(cx: &mut App) {
    live_index::init(cx);
    note_sidebar::init(cx).unwrap();
}

fn open_panel(window: &TestWindow, id: &str, cx: &mut TestAppContext) {
    window.act(ShowPanel(id.into()), cx);
}

/// Each row in a line: `# title count`, `note: passage` or `+ note to create`.
fn backlinks(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let panel = workspace.panel::<Backlinks>().unwrap().read(cx);
        let rows = panel.rows(cx).iter().map(|row| match row {
            LinkRow::Title { title, count } => match count {
                Some(count) => format!("# {title} {count}"),
                None => format!("# {title}"),
            },
            LinkRow::Mention {
                note,
                passage,
                marks,
                ..
            } => {
                let mut passage = passage.to_string();
                for mark in marks.iter().rev() {
                    passage.insert(mark.end, '>');
                    passage.insert(mark.start, '<');
                }
                format!("{note}: {passage}")
            }
            LinkRow::Missing { note } => format!("+ {note}"),
        });
        rows.collect()
    })
}

const NOTES: &[(&str, &str)] = &[
    ("Plan.md", "Ask [[Ada]], or [[ada]] and [Bo](people/Bo.md)."),
    (
        "Home.md",
        "First\n\nSee [[Plan|the plan]] and [[Plan]].\n\n[[Plan#Goals]]",
    ),
    ("Log.md", "The plan changed."),
];

#[gpui::test]
fn backlinks_show_passages_and_links_to_missing_notes(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    open_panel(&window, Backlinks::ID, cx);
    assert_eq!(backlinks(&window, cx), [""; 0]);
    window.open_note("Plan.md", cx);
    let expected = [
        "# Linked mentions 2",
        "Home.md: See <the plan> and Plan.",
        "Home.md: <Plan>#Goals",
        "# Links to missing notes 2",
        "+ Ada.md",
        "+ people/Bo.md",
    ];
    assert_eq!(backlinks(&window, cx), expected);

    window.write_outside("Log.md", "[[plan]]", cx);
    assert_eq!(backlinks(&window, cx)[0], "# Linked mentions 3");
    window.open_note("Log.md", cx);
    assert_eq!(backlinks(&window, cx), [""; 0]);
}
