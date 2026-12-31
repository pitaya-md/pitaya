use crate::support::shown;
use pretty_assertions::assert_eq;

#[test]
fn a_caret_reveals_only_the_construct_it_is_in() {
    for (marked, text) in [
        ("a **b‸** _c_ [d](/u)", "a **b** c d"),
        ("a **b** _c‸_ [d](/u)", "a b _c_ d"),
        ("‸a **b** _c_ `d`", "a b c d"),
        ("a **b** _c_ `d` e‸", "a b c d e"),
        ("a **b**‸ c", "a **b** c"),
        ("a ‸**b** c", "a **b** c"),
        ("**b _c‸_ d** e", "b _c_ d e"),
        ("**b‸ _c_ d** e", "**b c d** e"),
        ("***b‸*** c", "***b*** c"),
        ("[**b‸**](/u) c", "[**b**](/u) c"),
        ("[a **b‸** c](/u)", "a **b** c"),
        ("[[Note‸]] [[b]]", "[[Note]] b"),
        ("a \\*b\\*‸ c", "a *b\\* c"),
    ] {
        assert_eq!(shown(marked), text, "{marked}");
    }
}
