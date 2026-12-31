use super::run;
use markdown_ui::commands::{TextStyle, toggle_style};
use pretty_assertions::assert_eq;

fn toggle(style: TextStyle, marked: &str) -> String {
    run(
        |note, selections| toggle_style(note, selections, style),
        marked,
    )
}

#[test]
fn markers_go_where_they_work() {
    for (style, before, after) in [
        (TextStyle::Strong, "‹a ‸b", "**‹a** ‸b"),
        (TextStyle::Strong, "‹**a**‸", "‹a‸"),
        (TextStyle::Strong, "**a‹b‸c**", "**a**‹b‸**c**"),
        (TextStyle::Strong, "**a ‹b‸ c**", "**a** ‹b‸ **c**"),
        (TextStyle::Strong, "**a ‹b‸**", "**a** ‹b‸"),
        (TextStyle::Strong, "**a** ‹b‸", "**a** **‹b‸**"),
        (TextStyle::Strong, "**a**‹ b‸", "**a** **‹b‸**"),
        (TextStyle::Strong, "‹a **b** c‸", "**‹a b c‸**"),
        (TextStyle::Strong, "‹a **b‸**", "**‹a b‸**"),
        (TextStyle::Strong, "a *b‹c* d‸", "a ***bc* d**"),
        (TextStyle::Strong, "‹a [b‸](c)", "**‹a [b‸](c)**"),
        (TextStyle::Strong, "[a ‹b‸](c)", "[a **‹b‸**](c)"),
        (TextStyle::Strong, "‹x [[a]]‸", "**‹x [[a]]‸**"),
        (TextStyle::Strong, "x [[‹a‸]]", "x **[[a]]**"),
        (TextStyle::Code, "‹a`b‸", "``‹a`b‸``"),
        (TextStyle::Code, "‹`a‸", "`` ‹`a‸ ``"),
        (TextStyle::Code, "‹a `b` c‸", "`‹a b c‸`"),
        (TextStyle::Strong, "```\n‹a‸\n```", "```\n‹a‸\n```"),
        (TextStyle::Strong, "‹ ‸a", "‹ ‸a"),
    ] {
        let result = toggle(style, before);
        let text = |marked: &str| marked.replace(['‹', '‸'], "");
        if ["a *b‹c* d‸", "x [[‹a‸]]", "**a**‹ b‸", "‹a ‸b"].contains(&before) {
            assert_eq!(text(&result), text(after), "for {before:?}");
        } else {
            assert_eq!(result, after, "for {before:?}");
        }
    }
}
