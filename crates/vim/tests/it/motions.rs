use gpui::TestAppContext;

use crate::support::check;

#[gpui::test]
fn characters_and_lines(cx: &mut TestAppContext) {
    check(
        &[
            ("a|bcd", "l", "ab|cd"),
            ("abc|d", "l", "abc|d"),
            ("|abcd", "h", "|abcd"),
            ("|abcd", "2l", "ab|cd"),
            ("abc|d\nx\nabcd", "jj", "abcd\nx\nabc|d"),
            ("abcd\n|x\nabcd", "k", "|abcd\nx\nabcd"),
            ("|ab\nabcd\nx", "$j", "ab\nabc|d\nx"),
            ("  a|b ", "0", "|  ab "),
            ("  ab| ", "^", "  |ab "),
            ("|  ab  ", "g_", "  a|b  "),
            ("|a\n  b\nc", "+", "a\n  |b\nc"),
            ("a\n  b\n|c", "-", "a\n  |b\nc"),
        ],
        cx,
    );
}

#[gpui::test]
fn words(cx: &mut TestAppContext) {
    check(
        &[
            ("|one two", "w", "one |two"),
            ("|one, two", "w", "one|, two"),
            ("|one, two", "W", "one, |two"),
            ("|one\n\ntwo", "w", "one\n|\ntwo"),
            ("one tw|o", "b", "one |two"),
            ("one, |two", "2b", "|one, two"),
            ("|one two", "e", "on|e two"),
            ("on|e two", "e", "one tw|o"),
            ("one t|wo", "ge", "on|e two"),
            ("|é ação x", "ww", "é ação |x"),
        ],
        cx,
    );
}
