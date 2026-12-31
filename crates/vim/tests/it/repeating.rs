//! Macros, mappings, jumps and the commands that work on many lines.

use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use vim::Mode;

use crate::support::{VimTest, check};

#[gpui::test]
fn macros(cx: &mut TestAppContext) {
    check(
        &[
            // Typing, a search, a typed line and a count.
            ("|a\nb\nc", "qaA!<escape>jq@a", "a!\nb!\n|c"),
            ("|a\nb\nc\nd", "qaI- <escape>jq2@a", "- a\n- b\n- c\n|d"),
            ("|a\nb\nc\nd", "qaxjq@a@@", "\n\n\n|d"),
            ("|x1\nx2\nx3", "qa/x<enter>rYq@a", "x1\nY2\n|Y3"),
            ("|a a\na a", "qb:s/a/x/g<enter>jq@b", "x x\n|x x"),
            (
                "|one two three",
                "qacwONE<ctrl-w>1<escape>wq@a",
                "1 1 |three",
            ),
            ("|a\nb", "qaxqjqAxqk@a", "|\n"),
            // A move that leads nowhere ends it.
            ("|a\nb\nc", "qaA!<escape>jq9@a", "a!\nb!\nc|!"),
            // The register is text that can be edited.
            ("|x\na\nb", "qaA!<escape>jq\"Ap", "x!\naA!<Esc>|j\nb"),
            ("|A!<Esc>\nb", "\"cy$j@c", "A!<Esc>\nb|!"),
            // One macro is one step to undo, and one that runs itself stops.
            ("|a\nb\nc\nd", "qaxjq2@au", "\n|b\nc\nd"),
            ("|abcdef", "\"qyyqqxq:let<escape>@q", "|cdef"),
            // Runs that only fill a register all count.
            ("|a", "\"byyqa\"Byyq2@a\"bp", "a\n|a\na\na\na"),
        ],
        cx,
    );
}

#[gpui::test]
fn mappings(cx: &mut TestAppContext) {
    check(
        &[
            ("|one two", ":nmap Q dw<enter>Q", "|two"),
            ("|one\ntwo", ":nmap ;; A;‹Esc›<enter>;;", "one|;\ntwo"),
            // The first `;` alone goes on as it is.
            ("|a.b.c", "f.;x", "a.b|c"),
            ("|a b c d", "3Q", "|d"),
            // A mapping to itself, with others in between, ends.
            ("|a\nb\nc", ":map j k<enter>:map k j<enter>jx", "a\n|\nc"),
            (
                "|a\nb\nc",
                ":mapclear<enter>:noremap j jj<enter>jx",
                "a\nb\n|",
            ),
            ("|a\nb\nc", ":unmap j<enter>jx", "a\n|\nc"),
            // What a command asks for is no mapping.
            ("|a j", ":nmap j x<enter>fjrz", "a |z"),
            ("|one two", ":omap q iw<enter>dq", "| two"),
            ("|one two", ":vmap q U<enter>veq", "|ONE two"),
            ("|a a", ":nmap S :s/a/b/g‹CR›<enter>S", "|b b"),
            ("|a\nb", ":map :low :2d<enter>:low<enter>", "|a"),
            ("|ab", ":mapclear<enter>:imap jk ‹Esc›<enter>aXjkx", "a|b"),
        ],
        cx,
    );
    let mut test = VimTest::new("|", cx);
    test.keys("ajxj");
    test.cx
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    test.keys("k");
    assert_eq!(
        (test.mode(), test.state().as_str()),
        (Mode::Insert, "jxjk|")
    );
    test.keys("jk");
    assert_eq!(
        (test.mode(), test.state().as_str()),
        (Mode::Normal, "jxj|k")
    );
}

#[gpui::test]
fn many_lines(cx: &mut TestAppContext) {
    check(
        &[
            ("|ax\nb\ncx\nd", ":g/x/d<enter>", "b\n|d"),
            ("|ax\nb\ncx\nd", ":v/x/d<enter>", "ax\n|cx"),
            ("|ax\nb\ncx\nd", ":g!/x/d<enter>", "ax\n|cx"),
            ("|x\nx\nx\nd", ":2,3g/x/d<enter>", "x\n|d"),
            ("|x\nx\nx", ":g/x/d<enter>", "|"),
            ("|x\nx\nx\ny", ":g/x/j<enter>", "x x\nx| y"),
            ("|ax\nb\ncx", ":g/x/s/x/!/<enter>", "a!\nb\n|c!"),
            ("|ax\nb\ncx", ":g/x/norm A!<enter>", "ax!\nb\ncx|!"),
            (
                "|ax\nb\ncx",
                ":g/x/norm Onew<enter>",
                "new\nax\nb\nne|w\ncx",
            ),
            ("|a\nb\nx", ":g/x/norm dgg<enter>u", "a\nb\n|x"),
            ("|a\nb\nx\nx", ":g/x/d<enter>u", "a\nb\n|x\nx"),
            ("|a\nb\nc", ":1,2normal A!<enter>", "a!\nb|!\nc"),
            ("|a\nb\nc", "Vj:norm Ix<enter>", "xa\n|xb\nc"),
            ("|one two", ":norm dw<enter>", "|two"),
            ("|b\nc\na\n", ":sort<enter>", "|a\nb\nc\n"),
            ("|b\nc\na", ":sor!<enter>", "|c\nb\na"),
            ("|c\nb\na", ":1,2sort<enter>", "|b\nc\na"),
            ("|a10\nb\na9\na-1", ":sort n<enter>", "|b\na-1\na9\na10"),
            ("|b\nA\na\nb", ":sort iu<enter>", "|A\na\nb"),
            ("|1 b\n2 a\nx", ":sort /[ab]/<enter>", "|x\n2 a\n1 b"),
        ],
        cx,
    );
}

#[gpui::test]
fn nothing_changes_a_read_only_text(cx: &mut TestAppContext) {
    let mut test = VimTest::new("|b x\na x", cx);
    test.keys("qaxAc<escape>quu");
    test.editor.update(test.cx, |editor, cx| {
        editor
            .buffer()
            .update(cx, |buffer, _| buffer.set_read_only(true));
    });
    for keys in [
        "9999@a",
        ":norm Ac<enter>",
        ":%norm Rab<enter>",
        ":g/x/d<enter>",
        ":g/x/norm cwz<enter>",
        ":sort<enter>",
        "ic<escape>",
    ] {
        test.keys(keys).keys("gg0");
        assert_eq!(
            (test.mode(), test.state().as_str()),
            (Mode::Normal, "|b x\na x"),
            "`{keys}`"
        );
    }
}
