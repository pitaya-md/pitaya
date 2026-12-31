use gpui::TestAppContext;
use test_window::TestWindow;

use crate::support::{click, drawn, init, published, start, wait_until};

const QUERY: &str = "# Books\n\n```dataview\nTABLE rating FROM #book\n```\n\nAfter\n";

const FILES: &[(&str, &str)] = &[
    ("Books.md", QUERY),
    ("Dune.md", "---\ntags: book\nrating: 5\n---\n# Dune\n"),
    ("Emma.md", "---\ntags: book\nrating: 3\n---\n# Emma\n"),
];

#[gpui::test]
#[ignore = "needs the plugins in tools/obsidian-corpus/cache"]
fn a_table_shows_follows_its_query_and_opens_notes(cx: &mut TestAppContext) {
    let window = TestWindow::new(FILES, init, cx);
    window.open_note("Books.md", cx);
    start(&window, published("dataview"), cx);
    wait_until(
        "the table lists both books",
        cx,
        |cx| matches!(&*drawn(&window, cx), [table] if table.contains("Dune") && table.contains("Emma")),
    );

    let document = window.document(cx);
    let buffer = document.read_with(cx, |document, _| document.buffer().clone());
    let end = QUERY.find("\n```\n\nAfter").unwrap();
    buffer.update(cx, |buffer, cx| {
        buffer.edit([(end..end, " WHERE rating > 4")], cx).unwrap();
    });
    wait_until(
        "the changed query leaves out Emma",
        cx,
        |cx| matches!(&*drawn(&window, cx), [table] if table.contains("Dune") && !table.contains("Emma")),
    );

    click("a", "Dune", &window, cx);
    wait_until("the link opens its note", cx, |cx| {
        let document = window.document(cx);
        document.read_with(cx, |document, _| document.path().as_str() == "Dune.md")
    });
}
