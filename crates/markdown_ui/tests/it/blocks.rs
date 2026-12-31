use crate::support::{preview, shown};
use pretty_assertions::assert_eq;

#[test]
fn block_syntax_is_hidden() {
    for (source, text) in [
        ("# One\n###### Six ##", "One\nSix"),
        ("Title\n===\n\ntext", "Title\n\ntext"),
        ("- a\n* b\n1. c", "{bullet} a\n{bullet} b\n1. c"),
        (
            "- a\n  - b\n    more\n\n  after",
            "{bullet} a\n{bullet} b\nmore\n\nafter",
        ),
        ("1. a\n   - b", "1. a\n{bullet} b"),
        (
            "- [ ] a\n- [x] b\n1. [ ] c",
            "{to do} a\n{done} b\n{to do} c",
        ),
        ("> a\n> b\n> > c", "a\nb\nc"),
        ("> - a\n>   b", "{bullet} a\nb"),
        ("- > a\n  > b", "{bullet} a\nb"),
        ("a\n\n---\n\n***", "a\n\n{rule}\n\n{rule}"),
        ("```rust\nlet a;\n  b\n```", "{copy}\nlet a;\n  b\n"),
        ("- ```\n  a\n    b\n  ```", "{bullet} {copy}\na\n  b\n"),
        ("    a\n      b", "a\n  b"),
        ("$$\nx\n$$", "\nx\n"),
        ("| a | b |\n| - | - |\n| c \\| d |", "| a | b |\n| c | d |"),
        ("> | a |\n> | - |\n> | c |", "| a |\n| c |"),
        ("![[a.png]]", "{image}"),
        ("[^1]: note\n    more", "1 note\nmore"),
    ] {
        assert_eq!(shown(source), text, "{source}");
    }
}

#[test]
fn frontmatter_is_left_out_when_it_can_be_read() {
    let start = |source: &str| preview(source).body_start();
    assert_eq!(start("---\na: b\n---\ntext"), 13);
    assert_eq!(start("text"), 0);
    assert_eq!(start("---\na: [\n---\ntext"), 0);
    assert_eq!(start("---\na: b\n---"), 0);
}
