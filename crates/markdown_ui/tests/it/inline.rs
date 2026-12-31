use crate::support::shown;
use pretty_assertions::assert_eq;

#[test]
fn syntax_is_hidden() {
    for (source, text) in [
        ("*a* _b_ **c** __d__ ***e*** ~~f~~ ==g==", "a b c d e f g"),
        ("`code` ``a ` b``", "code a ` b"),
        ("[text](/url \"title\")", "text"),
        ("[*text*][label]\n\n[label]: /url", "text\n\n[label]: /url"),
        (
            "<https://a.b> and https://c.d",
            "https://a.b{external} and https://c.d{external}",
        ),
        (
            "[[Note]] [[Note#Part]] [[Note|alias]]",
            "Note Note#Part alias",
        ),
        ("@[[Ana]] and #tag/sub", "@Ana and #tag/sub"),
        (
            "text[^1] and ^[inline]\n\n[^1]: note",
            "text1 and ^[inline]\n\n1 note",
        ),
        ("\\*not\\* it", "*not* it"),
        ("$x^2$ and %%aside%%", "x^2 and %%aside%%"),
        ("first\\\nsecond", "first\nsecond"),
        ("![[a.png]] ![alt](b.png)", "{image} {image}"),
        ("![[Note#Part]]", "{note}"),
    ] {
        assert_eq!(shown(source), text, "{source}");
    }
}
