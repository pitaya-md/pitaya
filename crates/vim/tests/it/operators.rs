use gpui::TestAppContext;

use crate::support::check;

#[gpui::test]
fn deleting(cx: &mut TestAppContext) {
    check(
        &[
            ("|abc", "x", "|bc"),
            ("ab|c", "x", "a|b"),
            ("|abc", "2x", "|c"),
            ("ab|c", "X", "a|c"),
            ("|one two", "dw", "|two"),
            ("one |two\nthree", "dw", "one| \nthree"),
            ("|a b c d", "2d2w", "|"),
            ("|a b c d", "d3w", "|d"),
            ("one t|wo", "db", "one |wo"),
            ("o|ne two", "de", "o| two"),
            ("on|e two", "de", "o|n"),
            ("one| two", "D", "on|e"),
            ("|a\nb\nc", "dd", "|b\nc"),
            ("a\nb\n|c", "dd", "a\n|b"),
            ("|a\nb\nc", "2dd", "|c"),
            ("|a\nb\nc", "dj", "|c"),
            ("a\nb\n|c", "dk", "|a"),
            ("|only", "dd", "|"),
            ("|a, b", "dt,", "|, b"),
            ("|a, b", "df,", "| b"),
            ("a\n|b\n\nc", "d}", "a\n|\nc"),
            ("a |bc\n\nd", "d}", "a| \n\nd"),
            ("abc|\nd", "x", "a|b\nd"),
            ("|f(a) b", "d%", "| b"),
        ],
        cx,
    );
}

#[gpui::test]
fn text_objects(cx: &mut TestAppContext) {
    check(
        &[
            ("one t|wo three", "diw", "one | three"),
            ("one t|wo three", "daw", "one |three"),
            ("one t|wo", "daw", "on|e"),
            ("a \"b| c\" d", "di\"", "a \"|\" d"),
            ("a \"b| c\" d", "da\"", "a |d"),
            ("f(a, (b|), c)", "di(", "f(a, (|), c)"),
            ("f(a, (b|), c)", "d2i(", "f(|)"),
            ("[a](b|)", "dab", "[a|]"),
            ("a [b| c]", "ci[x<escape>", "a [|x]"),
            ("One. T|wo. Three", "dis", "One. | Three"),
            ("One. T|wo. Three", "das", "One. |Three"),
            ("a\nb|\n\nc", "dip", "|\nc"),
            ("a\nb|\n\nc", "dap", "|c"),
        ],
        cx,
    );
}

#[gpui::test]
fn changing_and_typing(cx: &mut TestAppContext) {
    check(
        &[
            ("|one two", "cwx<escape>", "|x two"),
            ("o|ne two", "cwx<escape>", "o|x two"),
            ("  o|ne", "ccx<escape>", "  |x"),
            ("on|e two", "Cx<escape>", "on|x"),
            ("|abc", "sx<escape>", "|xbc"),
            ("a|b", "ix<escape>", "a|xb"),
            ("a|b", "ax<escape>", "ab|x"),
            ("  a|b", "Ix<escape>", "  |xab"),
            ("|ab", "Ax<escape>", "ab|x"),
            ("  a|b\nc", "ox<escape>", "  ab\n  |x\nc"),
            ("a\n|b", "Ox<escape>", "a\n|x\nb"),
            ("|a", "3ix<escape>", "xx|xa"),
            ("|a", "2ox<escape>", "a\nx\n|x"),
            ("|abcd", "Rxy<escape>", "x|ycd"),
            ("|abc", "rx", "|xbc"),
            ("|abc", "2rx", "x|xc"),
            ("|abc", "5rx", "|abc"),
            ("|abc", "2~", "AB|c"),
            ("|one two", "gUw", "|ONE two"),
            ("|One\nTwo", "guG", "|one\ntwo"),
            ("|one two", "g~~", "|ONE TWO"),
            ("|a\n  b", "J", "a| b"),
            ("|a\nb\nc", "3J", "a b| c"),
            ("|a\n  b", "gJ", "a|  b"),
            ("|a\nb\nc", ">j", "  |a\n  b\nc"),
            ("    |a", "<<", "  |a"),
            ("a |7 b", "<ctrl-a>", "a |8 b"),
            ("|x-7", "<ctrl-a>", "x-|8"),
            ("|a -7", "10<ctrl-a>", "a |3"),
        ],
        cx,
    );
}

#[gpui::test]
fn registers_and_pasting(cx: &mut TestAppContext) {
    check(
        &[
            ("|one two", "ywP", "one| one two"),
            ("|a\nb", "yyp", "a\n|a\nb"),
            ("a\n|b", "yyP", "a\n|b\nb"),
            ("|a\nb", "yyjp", "a\nb\n|a"),
            ("|ab", "xp", "b|a"),
            ("|a\nb", "ddp", "b\n|a"),
            ("|a\nb", "yy2p", "a\n|a\na\nb"),
            ("|one two", "\"ayw\"bdw\"aP", "one| two"),
            ("|a\nb\nc", "\"ayyj\"Ayyj\"ap", "a\nb\nc\n|a\nb"),
            ("|one two", "ywdw\"0P", "one| two"),
            ("|one two", "yw\"_dwP", "one| two"),
            ("|a\nb\nc", "dddd\"1p\"2p", "c\nb\n|a"),
            ("|one two", "\"+yw<cmd-v>", "one |one two"),
        ],
        cx,
    );
}

#[gpui::test]
fn undoing_and_repeating(cx: &mut TestAppContext) {
    check(
        &[
            ("|one two", "cwxyz<escape>u", "|one two"),
            ("|a b c", "dwdwuu", "|a b c"),
            ("|a b c", "dwu<ctrl-r>", "|b c"),
            ("|one two three", "cwx<escape>w.", "x |x three"),
            ("|a b c d", "dw..", "|d"),
            ("|a\nb\nc\nd", "2dd.", "|"),
            ("|a\nb\nc", "A;<escape>j.j.", "a;\nb;\nc|;"),
            ("|a\nb", "ox<escape>j.", "a\nx\nb\n|x"),
            ("|abcdef", "vld.", "|ef"),
            ("|abcdef", "x3.", "|ef"),
            ("|a b a b", "Rxy<escape>w.", "xyb x|yb"),
        ],
        cx,
    );
}
