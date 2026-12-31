use super::{run, try_run};
use markdown_ui::commands::{
    TableCommand::{self, *},
    change_table, next_cell, next_row, paste_cells, previous_cell,
};
use pretty_assertions::assert_eq;

fn change(command: TableCommand, marked: &str) -> String {
    run(|note, at| change_table(note, at, command), marked)
}

#[test]
fn the_caret_walks_through_the_cells() {
    for (before, after) in [
        ("|a‸|b|\n|-|-|\n|c|d|", "|a|‸b|\n|-|-|\n|c|d|"),
        ("|a|b‸|\n|-|-|\n| c |d|", "|a|b|\n|-|-|\n| ‸c |d|"),
        ("|a|b|\n|-|-|\n|c‸|\n", "|a|b|\n|-|-|\n|c| ‸ |\n"),
        (
            "> | a |\r\n> | - |\r\n> | c‸ |\r\n\r\nend",
            "> | a |\r\n> | - |\r\n> | c |\r\n> | ‸ |\r\n\r\nend",
        ),
    ] {
        assert_eq!(run(next_cell, before), after);
    }
    for (before, after) in [
        ("|a|b|\n|-|-|\n|‸c|d|", "|a|‸b|\n|-|-|\n|c|d|"),
        ("|a‸|b|\n|-|-|", "|a‸|b|\n|-|-|"),
    ] {
        assert_eq!(run(previous_cell, before), after);
    }
    for (before, after) in [
        ("|a|b‸|\n|-|-|\n|c|d|", "|a|b|\n|-|-|\n|c|‸d|"),
        ("- a | b‸\n  --|--", "- a | b\n  --|--\n  |  | ‸ |"),
    ] {
        assert_eq!(run(next_row, before), after);
    }
    assert_eq!(try_run(next_cell, "a | b‸"), None);
}

#[test]
fn rows_change_without_the_rest_of_the_table() {
    let table = "| a | b |\n|:-|--|\n| c\\|d‸ | [[e|f]] |\n|crooked\nend | x | y |";
    for (command, after) in [
        (
            AddRowAbove,
            "| a | b |\n|:-|--|\n|  | ‸ |\n| c\\|d | [[e|f]] |\n|crooked\nend | x | y |",
        ),
        (
            AddRowBelow,
            "| a | b |\n|:-|--|\n| c\\|d | [[e|f]] |\n|  | ‸ |\n|crooked\nend | x | y |",
        ),
        (
            DuplicateRow,
            "| a | b |\n|:-|--|\n| c\\|d | [[e|f]] |\n| ‸c\\|d | [[e|f]] |\n|crooked\nend | x | y |",
        ),
        (
            MoveRowDown,
            "| a | b |\n|:-|--|\n|crooked\n| ‸c\\|d | [[e|f]] |\nend | x | y |",
        ),
        (
            MoveRowUp,
            "| a | b |\n|:-|--|\n| c\\|d‸ | [[e|f]] |\n|crooked\nend | x | y |",
        ),
        (DeleteRow, "| a | b |\n|:-|--|\n|‸crooked\nend | x | y |"),
        (
            ClearCell,
            "| a | b |\n|:-|--|\n| ‸ | [[e|f]] |\n|crooked\nend | x | y |",
        ),
        (Delete, "‸"),
    ] {
        let expected = after.replace("|  | ‸ |", "| ‸ |  |");
        assert_eq!(change(command, table), expected, "{command:?}");
    }
    assert_eq!(
        change(DeleteRow, "| a‸ | b |\n|--|--|\n| c |"),
        "| ‸c |  |\n|--|--|"
    );
}

#[test]
fn columns_change_in_every_row() {
    let table = "| a‸ | b |\n|:-:|--|\n| c\\|d | [[e|f]] |\n| g |";
    for (command, after) in [
        (
            AddColumnLeft,
            "| ‸ | a | b |\n| --- |:-:|--|\n|  | c\\|d | [[e|f]] |\n|  | g |",
        ),
        (
            AddColumnRight,
            "| a | ‸ | b |\n|:-:| --- |--|\n| c\\|d |  | [[e|f]] |\n| g |  |",
        ),
        (
            AddColumnAtEnd,
            "| a | b | ‸ |\n|:-:|--| --- |\n| c\\|d | [[e|f]] |  |\n| g |",
        ),
        (
            DuplicateColumn,
            "| a | ‸a | b |\n|:-:|:-:|--|\n| c\\|d | c\\|d | [[e|f]] |\n| g | g |",
        ),
        (
            MoveColumnRight,
            "| b | ‸a |\n|--|:-:|\n| [[e|f]] | c\\|d |\n|  | g |",
        ),
        (
            AlignLeft,
            "| ‸a | b |\n|---|--|\n| c\\|d | [[e|f]] |\n| g |",
        ),
        (
            AlignRight,
            "| ‸a | b |\n|---:|--|\n| c\\|d | [[e|f]] |\n| g |",
        ),
        (DeleteColumn, "| ‸b |\n|--|\n| [[e|f]] |\n|  |"),
    ] {
        assert_eq!(change(command, table), after, "{command:?}");
    }
    assert_eq!(change(DeleteColumn, "|a‸|\n|-|"), "|a‸|\n|-|");
    assert_eq!(
        change(AddColumnRight, "a|b\n-|-\nc|d|more‸"),
        "|a|b|  |  |\n|-|-| --- | --- |\n|c|d|more| ‸ |"
    );
}

#[test]
fn unusual_rows_keep_their_text() {
    for (command, before, after) in [
        (DeleteRow, "|a‸|b|\n|-|-|\n|-|-|", "|‸-|-|\n|-|-|"),
        (DeleteRow, "|a‸|\n|-|\n|a|\n|-|\n|a|", "|‸a|\n|-|\n|-|\n|a|"),
        (
            AddColumnAtEnd,
            "a | b‸\n--|--\nc | C:\\",
            "|a | b| ‸ |\n|--|--| --- |\n|c | C:\\ |  |",
        ),
        (
            AddRowAbove,
            "| a | b |\n|--|-‸-|\n| c | d |",
            "|  | ‸ |\n|--|--|\n| a | b |\n| c | d |",
        ),
        (ClearCell, "| a |\n|-‸-|", "| a |\n|-‸-|"),
    ] {
        assert_eq!(change(command, before), after, "{command:?} in {before}");
    }
    assert_eq!(
        run(next_cell, "| a | b |\n|--|--|\n| C:\\‸"),
        "| a | b |\n|--|--|\n| C:\\ | ‸ |"
    );
}

#[test]
fn rows_are_pasted_over_the_cells() {
    for (before, pasted, after) in [
        (
            "| a | b‸ |\n|:-|-|\n| c\\|d | e |\n\nend",
            "1\t2\r\n3\t[[n|m]] | 4\r\n\"5\n\"\"6\"\"\"\t7\r\n",
            "| a | 1 | 2 |\n|:-|-| --- |\n| c\\|d | 3 | [[n\\|m]] \\| 4 |\n|  | 5<br>\"6\" | ‸7 |\n\nend",
        ),
        (
            "| a‸ | b |\n|-|-|\n| c | d |",
            "| x\\|y | [[p|q]] |\n|--|--|\n| z |",
            "| x\\|y | [[p|q]] |\n|-|-|\n| ‸z | d |",
        ),
        ("| ‹a | b‸ |\n|-|-|", "n", "| n | ‸n |\n|-|-|"),
        (
            "- a\n  \n  ‸\n",
            "x|y\tz\n1\t\n",
            "- a\n  \n  | ‸x\\|y | z |\n  | --- | --- |\n  | 1 |  |\n",
        ),
        (
            "‸",
            "#\tName\n1\tAna\n",
            "| ‸# | Name |\n| --- | --- |\n| 1 | Ana |",
        ),
        (
            "‸",
            "\tJan\nAna\t3",
            "| ‸ | Jan |\n| --- | --- |\n| Ana | 3 |",
        ),
        (
            "| a |\n|‹-|\n| b‸ |",
            "x\ty",
            "| a |  |\n|-| --- |\n| x | ‸y |",
        ),
    ] {
        let paste = |note, at: &editor::Selections| paste_cells(note, at, pasted);
        assert_eq!(run(paste, before), after, "{pasted}");
    }
    for (before, pasted) in [
        ("| a‸ |\n|-|", "x"),
        ("| Ana‸ |\n|-|\n| paid |", "Monday\nTuesday"),
        ("| a |\n|-‸|", "x\ty"),
        ("text‸", "a\tb"),
        ("‸", "\ta\n\tb"),
        ("‸", "1.\tFirst\n2.\tSecond"),
        ("‸", "•\tFirst\n•\tSecond"),
        ("‸", "one\ttwo"),
        ("‸", "a\tb\nc"),
    ] {
        let paste = |note, at: &editor::Selections| paste_cells(note, at, pasted);
        assert_eq!(try_run(paste, before), None, "{pasted}");
    }
}
