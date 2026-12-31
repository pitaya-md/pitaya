use gpui::TestAppContext;
use pretty_assertions::assert_eq;
use vim::Mode;

use crate::support::{VimTest, check};

#[gpui::test]
fn selecting(cx: &mut TestAppContext) {
    check(
        &[
            ("|abc", "v", "[a]bc"),
            ("|abc", "vl", "[ab]c"),
            ("ab|c", "vh", "a[bc]"),
            ("a|bc", "vlo", "a[bc]"),
            ("a|bc", "vloh", "[abc]"),
            ("a\n|b\nc", "V", "a\n[b]\nc"),
            ("a\n|b\nc", "Vj", "a\n[b\nc]"),
            ("one t|wo", "viw", "one [two]"),
            ("one t|wo", "viwd", "one| "),
            ("|abc", "vv", "|abc"),
            ("|abc", "vl<escape>", "a|bc"),
            ("|abc", "vl<escape>gv", "[ab]c"),
            ("|abc", "vly$p", "abca|b"),
            ("|one two", "yww<escape>viwp", "one |one "),
            ("|a\nb\nc", "Vjd", "|c"),
            ("|a\nb", "Vjd", "|"),
            ("|a\nb\nc", "Vj>", "  |a\n  b\nc"),
            ("|abc", "vlU", "|ABc"),
            ("|ab\ncd", "vjrx", "|xx\nxd"),
            ("|a\nb", "VjJ", "a| b"),
        ],
        cx,
    );
}

#[gpui::test]
fn the_mode_says_what_typing_does(cx: &mut TestAppContext) {
    let mut test = VimTest::new("|abc", cx);
    assert_eq!(test.mode(), Mode::Normal);
    test.keys("zQ");
    assert_eq!(test.state(), "|abc");
    test.keys("i");
    assert_eq!(test.mode(), Mode::Insert);
    test.keys("one two<ctrl-w>x");
    assert_eq!(test.state(), "one x|abc");
    test.keys("<ctrl-[>");
    assert_eq!(test.mode(), Mode::Normal);
    test.keys("<enter><tab><backspace>");
    assert_eq!(test.state().replace('|', ""), "one xabc");
}

#[gpui::test]
fn turning_it_off_gives_the_keys_back(cx: &mut TestAppContext) {
    let mut test = VimTest::new("|abc", cx);
    test.vim.update(test.cx, |vim, cx| vim.turn_off(cx));
    test.keys("x");
    assert_eq!(test.state(), "x|abc");
}
