use super::run;
use markdown_ui::commands::toggle_link;
use pretty_assertions::assert_eq;

#[test]
fn text_becomes_a_link_and_text_again() {
    for (text, link) in [
        ("a ‹b‸ c", "a [b](‸) c"),
        ("a b‸", "a [b](‸)"),
        ("a ‹*b* c‸", "a [*b* c](‸)"),
        ("- ‹a‸", "- [a](‸)"),
        ("‹https://a.b/c‸", "[‸](https://a.b/c)"),
        ("‸", "[‸]()"),
    ] {
        assert_eq!(run(toggle_link, text), link, "for {text:?}");
        let again = run(toggle_link, link);
        let plain = |marked: &str| marked.replace(['‹', '‸'], "");
        assert_eq!(plain(&again), plain(text), "back from {link:?}");
    }
    for (before, after) in [
        ("[a ‸b](/c \"d\")", "a ‸b"),
        ("[a ‸b][c]\n\n[c]: d", "a ‸b\n\n[c]: d"),
        ("[[a‸]]", "[[a‸]]"),
        ("`a‸b`", "`a‸b`"),
        ("‹a [b](c)‸", "‹a [b](c)‸"),
        ("‹a\n\nb‸", "‹a\n\nb‸"),
        ("‹a]‸ [", "‹a]‸ ["),
    ] {
        assert_eq!(run(toggle_link, before), after, "for {before:?}");
    }
}
