use super::run;
use note_text::commands::{ListForm, toggle_list};
use pretty_assertions::assert_eq;

#[test]
fn lines_become_items_and_text_again() {
    use ListForm::{Bulleted, Numbered};
    for (form, before, after) in [
        (Bulleted, "a‸", "- a‸"),
        (Bulleted, "- a‸", "a‸"),
        (Bulleted, "- [x] a‸", "- a‸"),
        (Bulleted, "# a‸", "- a‸"),
        (Bulleted, "a‸\n===", "- a‸"),
        (Bulleted, "a\n==‸=", "- a‸"),
        (Bulleted, "‹a\nb\n===‸", "- ‹a\nb‸"),
        (Bulleted, "‸", "- ‸"),
        (Bulleted, "1. a‸", "- a‸"),
        (Bulleted, "* a\nb‸", "* a\n* b‸"),
        (Bulleted, "> a‸", "> - a‸"),
        (Bulleted, "```\na‸\n```", "```\na‸\n```"),
        (Numbered, "‹a\nb\n\nc‸", "1. ‹a\n2. b\n\n3. c‸"),
        (Numbered, "1. a\nb‸", "1. a\n2. b‸"),
        (Numbered, "‹1. a\n2. b‸", "‹a\nb‸"),
        (
            Numbered,
            "‹- a\n  - b\n  - c\n- d‸",
            "‹1. a\n   1. b\n   2. c\n2. d‸",
        ),
        (
            Bulleted,
            "‹1. a\n   1. b\n   text\n2. c‸",
            "‹- a\n  - b\n  text\n- c‸",
        ),
        (Numbered, "‹- a\n  more‸", "‹1. a\n   more‸"),
        (Bulleted, "- a\n- b‸\n- c", "- a\n\nb‸\n\n- c"),
        (Bulleted, "> - a\n> - b‸", "> - a\n>\n> b‸"),
        (Bulleted, "- a\r\n- b‸", "- a\r\n\r\nb‸"),
    ] {
        let result = run(|note, at| toggle_list(note, at, form), before);
        assert_eq!(result, after, "for {before:?}");
    }
}
