use crate::window::PreviewTest;
use editor::{Bias, Selection, actions::PasteAsPlainText};
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext};
use markdown::{BlockKind, Document};
use pretty_assertions::assert_eq;
use std::{cell::RefCell, rc::Rc};

const NOTE: &str =
    "before\n\n| a | [[b|c]] |\n|:--|-|\n| d\\|e |  |\n|crooked\n| 1 | 2 | 3 |\n\nafter";

fn cells(source: &str) -> Vec<Vec<String>> {
    let document = Document::parse(source).unwrap();
    let mut cells = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            if let BlockKind::Table(table) = &block.kind {
                for row in std::iter::once(&table.header).chain(&table.rows) {
                    let row = row.cells.iter();
                    let text = row.map(|cell| source[section.resolve(cell.span)].trim().to_owned());
                    cells.push(text.collect());
                }
            }
        }
    }
    cells
}

#[gpui::test]
fn what_is_typed_stays_in_its_cell(cx: &mut TestAppContext) {
    for (before, typed, after) in [
        ("| a‸ | b |\n|-|-|", "|", "| a\\| | b |\n|-|-|"),
        ("| a |‸ |\n|-|-|", "x", "| a | x|\n|-|-|"),
        ("|a‸|b|\n|-|-|", "\\", "|a\\ |b|\n|-|-|"),
        ("| a‸ | b |\n|-|-|", "[[b|c]]", "| a[[b|c]] | b |\n|-|-|"),
        ("| a | b |\n‸", "| --- | :-: |", "| a | b |\n| --- | :-: |"),
        (
            "| a | b |\n‸\n\nend",
            "|:-:|:-:|",
            "| a | b |\n|:-:|:-:|\n\nend",
        ),
        ("‹a | b‸\n--|--", "x", "x |  |\n--|--"),
        ("| a |\n|-|\n‸", "x", "| a |\n|-|\n\nx"),
        (
            "| a | b |\n|-|-|\n‸",
            "| x y | z |",
            "| a | b |\n|-|-|\n| x y | z |",
        ),
        ("a | b\n--|--\nc |‸", " d e", "a | b\n--|--\nc | d e"),
        ("| a | b |\n|-|-|\n|c|‸", "d", "| a | b |\n|-|-|\n|c|d"),
    ] {
        let test = PreviewTest::new(before, cx);
        let (untouched, _) = crate::support::parse_selection(before);
        test.cx.simulate_input(typed);
        assert_eq!(test.text(), after, "{typed} in {before}");
        while test.read(|editor| editor.snapshot().to_string()) != untouched {
            let text = test.text();
            test.cx.simulate_keystrokes("cmd-z");
            assert!(test.text() != text, "undo stopped at {text}");
        }
    }
}

#[gpui::test]
fn keys_change_the_table_by_cells(cx: &mut TestAppContext) {
    for (before, keys, after) in [
        (
            "| a | ‸b |\n|-|-|\n| c | d |",
            "backspace",
            "| a | b |\n|-|-|\n| c | d |",
        ),
        (
            "| a | b |\n|-|-|\n| c | d‸ |",
            "delete",
            "| a | b |\n|-|-|\n| c | d |",
        ),
        ("| a\\|‸ | b |\n|-|-|", "backspace", "| a | b |\n|-|-|"),
        (
            "a | b‸\n--|--",
            "backspace left backspace x",
            "|  x|  |\n--|--",
        ),
        (
            "| ‹a | b |\n|-|-|\n| c‸ | d |",
            "delete",
            "|  | b |\n|-|-|\n|  | d |",
        ),
        (
            "| a | b |\n‸",
            "| - - | - - backspace backspace backspace backspace - | : - |",
            "| a | b |\n|--|:-|",
        ),
        ("| a‸ b |\n|-|", "backspace x", "| x b |\n|-|"),
        (
            "| a | b c‸ |\n|-|-|\n\nend",
            "cmd-a x",
            "| a | x |\n|-|-|\n\nend",
        ),
        ("| a | b c‸ |\n|-|-|\n\nend", "cmd-a cmd-a x", "x"),
        (
            "| a |\n|-|\n‹| b |\n| c |\n‸\nend",
            "backspace",
            "| a |\n|-|\n\nend",
        ),
        (
            "x‹y\n\n| a | b |\n|-|-|\n| c | d |\n\nz‸w",
            "backspace",
            "xw",
        ),
        (
            "| a‸ | b |\n|-|-|",
            "tab x tab y",
            "| a | xb |\n|-|-|\n| y |  |",
        ),
        ("| a‸ | b |\n|-|-|", "enter x", "| a | b |\n|-|-|\n| x |  |"),
        (
            "| a‸ | b |\n|-|-|",
            "shift-enter x",
            "| a<br>x | b |\n|-|-|",
        ),
        (
            "| a‸ | b |\n|-|-|",
            "right x left left y",
            "| ay | xb |\n|-|-|",
        ),
        (
            "| a‸ |\n|-|\n| c |",
            "down down x",
            "| a |\n|-|\n| c |\n\nx",
        ),
        ("| ‹a‸ | b |\n|-|-|", "cmd-b", "| **a** | b |\n|-|-|"),
        ("| a‸ | b |\n|-|-|", "cmd-alt-1", "| a | b |\n|-|-|"),
        ("| a‸ | b |\n|-|-|", "cmd-shift-l", "| a | b |\n|-|-|"),
    ] {
        let test = PreviewTest::new(before, cx);
        test.cx.simulate_keystrokes(keys);
        assert_eq!(test.text(), after, "{keys} in {before}");
    }
}

#[gpui::test]
fn a_composition_that_is_given_up_leaves_the_row(cx: &mut TestAppContext) {
    let mut test = PreviewTest::new("a | b‸\n--|--", cx);
    test.edit(|editor, cx| editor.set_selections(editor::Selection::new(0, 5), cx));
    let editor = test.editor.clone();
    for text in ["n", "に", ""] {
        test.cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
        test.cx.run_until_parked();
        assert_eq!(cells(&test.text()), [[text, ""]], "{}", test.text());
    }
}

#[gpui::test]
fn text_is_pasted_and_composed_in_the_cell(cx: &mut TestAppContext) {
    let test = PreviewTest::new("| a‸ | b |\n|-|-|", cx);
    let pasted = "one | two\nthree".to_owned();
    test.cx
        .write_to_clipboard(ClipboardItem::new_string(pasted));
    test.cx.simulate_keystrokes("cmd-v");
    assert_eq!(test.text(), "| aone \\| two three | b |\n|-|-|");

    let test = PreviewTest::new("| a‸ | b |\n|-|-|", cx);
    test.cx
        .write_to_clipboard(ClipboardItem::new_string("1\t|\n2\t3".into()));
    test.cx.dispatch_action(PasteAsPlainText);
    assert_eq!(cells(&test.text()), [["a1\t\\| 2\t3", "b"]]);

    let test = PreviewTest::new("| a | ‸ |\n|-|-|", cx);
    let editor = test.editor.clone();
    for text in ["n", "に", "に|"] {
        test.cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
        test.cx.run_until_parked();
    }
    test.cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, "日本", window, cx)
        });
    });
    test.cx.run_until_parked();
    assert_eq!(cells(&test.text()), [["a", "日本"]]);
}

/// Whatever keys come, a cell without the caret keeps its text, and the table stays one.
#[gpui::test]
fn no_key_loses_another_cell(cx: &mut TestAppContext) {
    let keys = [
        "a",
        "|",
        "\\",
        "`",
        "[",
        "space",
        "backspace",
        "delete",
        "left",
        "right",
        "up",
        "down",
        "home",
        "end",
        "alt-backspace",
        "alt-delete",
    ];
    let mut seed = 7_u64;
    for _ in 0..25 {
        let test = PreviewTest::new(&NOTE.replace("d\\|e", "d\\|e‸"), cx);
        for _ in 0..60 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let key = keys[(seed >> 33) as usize % keys.len()];
            if !test.read(|editor| editor.is_in_cell()) {
                break;
            }
            let before = test.text();
            let padded = |source: &str| {
                let mut cells = cells(source);
                cells
                    .iter_mut()
                    .for_each(|row| row.resize(4, String::new()));
                cells
            };
            let old = padded(&before);
            test.cx.simulate_keystrokes(key);
            let after = test.text();
            let new = padded(&after);
            if after == before || !test.read(|editor| editor.is_in_cell()) {
                continue;
            }
            assert_eq!(
                new.len(),
                old.len(),
                "{key} in
{before}
made
{after}"
            );
            let changed = old.iter().flatten().zip(new.iter().flatten());
            let changed = changed.filter(|(old, new)| old != new).count();
            assert!(changed <= 1, "{key} in\n{before}\nmade\n{after}");
        }
    }
}

#[gpui::test]
fn a_table_that_is_only_visited_stays_as_it_is(cx: &mut TestAppContext) {
    let test = PreviewTest::new(&NOTE.replacen("before", "‸before", 1), cx);
    for _ in 0..40 {
        test.cx.simulate_keystrokes("right");
    }
    test.cx.simulate_keystrokes("up up up down down down cmd-a");
    assert_eq!(test.text(), NOTE);

    let changed = NOTE.replace("| 1 | 2", "| 1 | 2 | new");
    let at = NOTE.find(" | 3").unwrap();
    let buffer = test.read(|editor| editor.buffer().clone());
    test.cx.update(|_, cx| {
        buffer
            .update(cx, |buffer, cx| buffer.edit([(at..at, " | new")], cx))
            .unwrap();
    });
    test.cx.run_until_parked();
    assert_eq!(test.text(), changed);
}

#[gpui::test]
fn a_selection_over_cells_is_a_block(cx: &mut TestAppContext) {
    let table = "| a | b‹ | x |\n|-|-|-|\n| c | d\\|e | y |\n| f‸ | g | z |";
    for (keys, copied, after) in [
        (
            "cmd-c",
            "a\tb\nc\td|e\nf\tg",
            "| a | b | x |\n|-|-|-|\n| c | d\\|e | y |\n| f | g | z |",
        ),
        ("cmd-x", "a\tb\nc\td|e\nf\tg", "| x |\n|-|\n| y |\n| z |"),
        ("n", "", "| n |  | x |\n|-|-|-|\n|  |  | y |\n|  |  | z |"),
        (
            "cmd-c delete cmd-v",
            "a\tb\nc\td|e\nf\tg",
            "| a | b | x |\n|-|-|-|\n| c | d\\|e | y |\n| f | g | z |",
        ),
    ] {
        let mut test = PreviewTest::new(table, cx);
        test.cx
            .write_to_clipboard(ClipboardItem::new_string(String::new()));
        if keys.ends_with("cmd-v") {
            test.cx.simulate_keystrokes("cmd-c delete");
            test.edit(|editor, cx| editor.set_selections(editor::Selection::caret(2), cx));
            test.cx.simulate_keystrokes("cmd-v");
        } else {
            test.cx.simulate_keystrokes(keys);
        }
        let clipboard = test.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(clipboard.unwrap_or_default(), copied, "{keys}");
        assert_eq!(
            cells(&test.text()),
            cells(after),
            "{keys} made {}",
            test.text()
        );
        assert!(test.text().starts_with('|'));
    }
}

#[gpui::test]
fn cutting_takes_what_it_copies(cx: &mut TestAppContext) {
    for (note, is_source, copied, after) in [
        (
            "a | b\n--|--\nc | ‹d\ne | f‸",
            false,
            "d\nf",
            "a | b\n--|--\nc |  |\ne |  |",
        ),
        (
            "a | b\n--|--\n‹c | d\n‸e | f",
            false,
            "c\ne",
            "a | b\n--|--\n|  | d\n|  | f",
        ),
        (
            "| a |\n|-|\n‹| c |\n‸| d |",
            false,
            "| c |\n",
            "| a |\n|-|\n| d |",
        ),
        (
            "| a | ‹b |\n|-|-|\n| c‸ | d |",
            true,
            "b |\n|-|-|\n| c",
            "| a |  | d |",
        ),
    ] {
        let mut test = PreviewTest::new(note, cx);
        test.edit(|editor, cx| editor.set_source(is_source, cx));
        test.cx.simulate_keystrokes("cmd-x");
        let clipboard = test.cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(clipboard.as_deref(), Some(copied), "{note}");
        assert_eq!(test.text(), after, "{note}");
    }
}

#[gpui::test]
fn backspace_deletes_only_what_is_selected_whole(cx: &mut TestAppContext) {
    for (note, after) in [
        (
            "| ‹a | b‸ |\n|:-|-|\n| c | d |\n| e | f |",
            "| c | d |\n|:-|-|\n| e | f |",
        ),
        (
            "| ‹a | b |\n|:-|-|\n| c | d‸ |\n| e | f |\n| g | h |",
            "| e | f |\n|:-|-|\n| g | h |",
        ),
        (
            "| a | b |\n|-|-|\n| ‹c | d |\n| e | f‸ |\n| g | h |",
            "| a | b |\n|-|-|\n| g | h |",
        ),
        ("| ‹a | b |\n|-|-|\n| c‸ | d |", "| b |\n|-|\n| d |"),
        ("x\n\n| ‹a | b |\n|-|-|\n| c | d‸ |\n\ny", "x\n\n\n\ny"),
        (
            "| a | b |\n|-|-|\n| ‹c | d |\n| e‸ | f |",
            "| a | b |\n|-|-|\n|  | d |\n|  | f |",
        ),
        (
            "| a | b |\n|-|-|\n| ‹c‸ | d |",
            "| a | b |\n|-|-|\n|  | d |",
        ),
    ] {
        for keys in ["backspace", "cmd-x"] {
            let test = PreviewTest::new(note, cx);
            let before = test.text();
            test.cx.simulate_keystrokes(keys);
            assert_eq!(test.text(), after, "{keys} in {note}");
            test.cx.simulate_keystrokes("cmd-z");
            assert_eq!(test.text(), before, "{keys} in {note}");
        }
    }
}

#[gpui::test]
fn a_large_table_settles_without_moving_the_text(cx: &mut TestAppContext) {
    // The estimate takes accents for letters without a width, and this font gives them one.
    let widest = format!("| a{} | end |\n", "\u{301}".repeat(24));
    let row = "| short | a cell with a few more words than there is space for |\n";
    let head = format!("{}| a | b |\n|-|-|\n", "above\n\n".repeat(60));
    let shown = head.len() + row.len() * 200 + row.find("short").unwrap();
    let small = format!("| a | b |\n|-|-|\n{row}{widest}");
    let large = format!("{head}{}{widest}{}", row.repeat(300), row.repeat(100));

    let left_of_second = |test: &PreviewTest, row_start: usize| {
        test.position(row_start + row.find("a cell").unwrap()).x
    };
    let expected = {
        let test = PreviewTest::new(&small, cx);
        left_of_second(&test, small.find(row).unwrap())
    };

    let test = PreviewTest::new(&large, cx);
    let frames = Rc::new(RefCell::new(Vec::new()));
    let seen = frames.clone();
    test.cx.update(|_, cx| {
        cx.observe(&test.editor, move |editor, cx| {
            let editor = editor.read(cx);
            let top = editor.visible_range().unwrap().start;
            let second = top + row.find("a cell").unwrap();
            let place = editor.caret_bounds(second, Bias::Right).unwrap();
            seen.borrow_mut().push((top, place.origin));
        })
        .detach();
    });
    test.editor.update(test.cx, |editor, cx| {
        editor.set_selections(Selection::caret(shown), cx);
        editor.scroll_to_offset(shown, cx);
    });
    test.cx.run_until_parked();

    let frames = frames.borrow();
    let frames = &frames[frames
        .iter()
        .position(|(top, _)| *top > head.len())
        .unwrap()..];
    let (top, first) = frames[0];
    assert!(first.x < expected);
    assert_eq!(left_of_second(&test, top), expected);
    assert!(
        frames
            .iter()
            .all(|frame| (frame.0, frame.1.y) == (top, first.y))
    );
    let caret = test.read(|editor| editor.selections().primary().head);
    assert_eq!(caret, shown);
}
