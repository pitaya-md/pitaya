use super::run;
use markdown_ui::commands::{indent, insert_newline};
use pretty_assertions::assert_eq;

#[test]
fn enter_goes_on_with_the_construct() {
    for (before, after) in [
        ("- a‸", "- a\n- ‸"),
        ("* a‸b", "* a\n* ‸b"),
        ("- a ‸ b", "- a \n- ‸b"),
        ("+\ta‸", "+\ta\n+\t‸"),
        ("- [x] a‸", "- [x] a\n- [ ] ‸"),
        ("- [ ] a‸ b\n- [x] c", "- [ ] a\n- [ ] ‸b\n- [x] c"),
        ("1. a‸", "1. a\n2. ‸"),
        ("3) a‸\n4) b", "3) a\n4) ‸\n5) b"),
        ("1. a\n1. b‸\n1. c", "1. a\n1. b\n1. ‸\n1. c"),
        ("- a\n  - b‸\n- c", "- a\n  - b\n  - ‸\n- c"),
        ("- a‸\n  - b", "- a\n- ‸\n  - b"),
        ("- a\n\t- b‸", "- a\n\t- b\n\t- ‸"),
        ("- a\n  more‸", "- a\n  more\n- ‸"),
        ("- - a‸", "- - a\n  - ‸"),
        ("> a‸", "> a\n> ‸"),
        ("> - a‸", "> - a\n> - ‸"),
        ("- > a‸", "- > a\n  > ‸"),
        ("> > a‸", "> > a\n> > ‸"),
        ("> [!note] a‸", "> [!note] a\n> ‸"),
        ("> - [ ] a\n>   b‸", "> - [ ] a\n>   b\n> - [ ] ‸"),
        ("- # a‸", "- # a\n- ‸"),
        ("- a\r\n- b‸\r\n", "- a\r\n- b\r\n- ‸\r\n"),
        ("- a‹b‸c", "- a\n- ‸c"),
    ] {
        assert_eq!(run(insert_newline, before), after, "for {before:?}");
    }
}

#[test]
fn tab_nests_an_item_with_its_children() {
    for (before, after) in [
        ("- a\n- b‸", "- a\n  - b‸"),
        ("- a\n- ‸", "- a\n  - ‸"),
        ("- a\n- b‸\n  - c\n- d", "- a\n  - b‸\n    - c\n- d"),
        ("- a\n  - b\n- c‸", "- a\n  - b\n  - c‸"),
        ("- a\n\t- b\n- c‸", "- a\n\t- b\n\t- c‸"),
        ("- a\n\t- b\n- c\n- d‸", "- a\n\t- b\n- c\n\t- d‸"),
        ("- a\n    - b\n- c\n- d‸", "- a\n    - b\n- c\n    - d‸"),
        ("1. a\n2. b‸\n3. c", "1. a\n   1. b‸\n2. c"),
        (
            "1. a\n   1. b\n2. c‸\n3. d",
            "1. a\n   1. b\n   2. c‸\n2. d",
        ),
        ("1. a\n   - b\n2. c‸", "1. a\n   - b\n   - c‸"),
        ("- a\n‹- b\n- c‸\n- d", "- a\n  ‹- b\n  - c‸\n- d"),
        ("- a\n- b\n\n  c‸", "- a\n  - b\n\n    c‸"),
        ("> - a\n> - b‸", "> - a\n>   - b‸"),
        ("- a\r\n- b‸\r\n- c", "- a\r\n  - b‸\r\n- c"),
        ("- a\n- b‸\n- c\n- d‸", "- a\n  - b‸\n- c\n  - d‸"),
        ("- [ ] a\n- [x] b‸", "- [ ] a\n  - [x] b‸"),
        ("- a‸\n- b", "- a‸\n- b"),
        ("* a\n\n\n* b‸", "* a\n\n\n  * b‸"),
    ] {
        assert_eq!(run(indent, before), after, "for {before:?}");
    }
}
