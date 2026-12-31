//! Vim mode in notes, by its setting.

use gpui::TestAppContext;
use pretty_assertions::assert_eq;

use crate::support::TestWindow;

const ON: (&str, &str) = (".pitaya/app.json", r#"{"editor": {"vimMode": true}}"#);

#[gpui::test]
fn typed_commands_save_and_close(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "one two"), ON], cx);
    window.open_note("a.md", cx);
    window.typed("dw:w", cx);
    window.keys("enter", cx);
    assert_eq!(window.on_disk("a.md").unwrap(), "two");
    window.typed(":q", cx);
    window.keys("enter", cx);
    cx.run_until_parked();
    assert_eq!(window.tabs(cx).concat(), Vec::<String>::new());
}

#[gpui::test]
fn rows_of_tables_move_whole(cx: &mut TestAppContext) {
    const HEAD: &str = "| a b | c |\n| --- | --- |\n";
    let cases = [
        (
            "1Gdd",
            "|  |  |\n| --- | --- |\n| d e | f |\n| g | h |\n\nend\n",
        ),
        ("1Gddu", "{HEAD}| d e | f |\n| g | h |\n\nend\n"),
        ("3Gddp", "{HEAD}| g | h |\n| d e | f |\n\nend\n"),
        (
            "4Gyy1Gp",
            "{HEAD}| g | h |\n| d e | f |\n| g | h |\n\nend\n",
        ),
        ("3GVjd", "{HEAD}\nend\n"),
        ("3Gox", "{HEAD}| d e | f |\n| x |  |\n| g | h |\n\nend\n"),
        ("3GD", "{HEAD}|  | f |\n| g | h |\n\nend\n"),
        ("3Gcw|", "{HEAD}| \\| e | f |\n| g | h |\n\nend\n"),
    ];
    let note = format!("{HEAD}| d e | f |\n| g | h |\n\nend\n");
    for (keys, after) in cases {
        let window = TestWindow::new(&[("a.md", &note), ON], cx);
        window.open_note("a.md", cx);
        window.typed(keys, cx);
        window.keys("escape", cx);
        window.typed(":w", cx);
        window.keys("enter", cx);
        let saved = window.on_disk("a.md").unwrap();
        assert_eq!(saved, after.replace("{HEAD}", HEAD), "{keys}");
    }
}
