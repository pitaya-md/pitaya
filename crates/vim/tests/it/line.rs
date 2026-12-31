use gpui::{TestAppContext, actions};

use crate::support::check;

actions!(line_test, [Save]);

#[gpui::test]
fn typed_commands_change_lines(cx: &mut TestAppContext) {
    check(
        &[
            ("|a\nb\nc", ":3<enter>", "a\nb\n|c"),
            ("|a\nb\nc", ":2d<enter>", "a\n|c"),
            ("|a\nb\nc", ":2,$d<enter>", "|a"),
            ("|a a\na", ":s/a/x/<enter>", "|x a\na"),
            ("|a a\na", ":%s/a/x/g<enter>", "x x\n|x"),
            ("|ab\nab\nab", "Vj:s/(a)b/\\1&/<enter>", "aab\n|aab\nab"),
            ("|a\nb", ":s/a/x/<enter>u", "|a\nb"),
            ("|abc", ":<escape>x", "|bc"),
            ("|abc", ":<backspace>x", "|bc"),
        ],
        cx,
    );
}
