#[allow(dead_code)]
mod support;

use std::ops::Range;

use markdown::{Document, Edit};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use support::{check_ranges, outline};

/// Pieces that open, close, nest and interrupt every construct.
const PIECES: &[&str] = &[
    "\n",
    "\n",
    "\n",
    "\n\n",
    "\r\n",
    " ",
    "  ",
    "    ",
    "\t",
    "a",
    "word",
    "é",
    "日本",
    "🎉",
    "\u{a0}",
    "# ",
    "## h ##",
    "===",
    "---",
    "***",
    "- ",
    "* ",
    "+ ",
    "1. ",
    "2) ",
    "- [ ] ",
    "- [x] ",
    "> ",
    ">",
    "> [!note]- ",
    "[!tip]+",
    "```",
    "~~~",
    "````js",
    "`",
    "``",
    "*",
    "**",
    "***",
    "_",
    "__",
    "~~",
    "==",
    "[",
    "]",
    "[[",
    "]]",
    "![[",
    "@[[",
    "![",
    "](",
    "](/url \"t\")",
    ")",
    "(",
    "|",
    "\\|",
    "| a | b |\n| - | :-: |\n",
    "|-|",
    "$",
    "$$",
    "$$\n",
    "\\(",
    "\\)",
    "\\[\n",
    "\\]\n",
    "%%",
    "%%\n",
    "[^1]",
    "[^1]: ",
    "^[",
    "[foo]",
    "[foo]: /url\n",
    "\n[foo]: /a&amp;b\n",
    "[t][foo]",
    "![i][FOO]",
    "[foo]: ",
    "^",
    " ^id",
    "#tag",
    "#a/b",
    "<",
    ">",
    "<div>",
    "</div>",
    "<!--",
    "-->",
    "<a href=\"x\">",
    "<pre>",
    "</pre>",
    "&amp;",
    "&",
    ";",
    "\\",
    "\\\n",
    "https://a.b/c",
    "www.x.y",
    "a@b.co",
    ":",
    "!",
    "📅 2026-10-20",
    "🔁 every week",
    "...",
    "key: value\n",
    "tags: [a, b]\n",
    "- [",
    "'",
    "\"",
    "\n<<<<<<< LOCAL\n",
    "\n=======\n",
    "\n>>>>>>> REMOTE\n",
];

/// Pieces of long lists, where one item decides how the next one is read.
const LIST_PIECES: &[&str] = &[
    "\n- ",
    "\n- ",
    "\n- ",
    "\n* ",
    "\n1. ",
    "\n2. ",
    "\n3) ",
    "\n  - ",
    "\n    1. ",
    "\n",
    "\n\n",
    "\r\n",
    "\n  ",
    "\n---",
    "\n$$",
    "\n  $$",
    "\n```",
    "\n  ```",
    "\n  > ",
    "\n[a]: /b",
    "\n[a]: /c",
    "[a]",
    "[ ] ",
    "text",
    " ^id",
    " ",
    "#tag",
];

fn source() -> impl Strategy<Value = String> {
    prop_oneof![2 => any_source(), 1 => list_source()]
}

fn list_source() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(LIST_PIECES), 0..60)
        .prop_map(|pieces| pieces.concat())
}

fn any_source() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        20 => prop::sample::select(PIECES).prop_map(str::to_owned),
        1 => any::<char>().prop_map(String::from),
    ];
    let body = prop::collection::vec(piece, 0..60).prop_map(|pieces| pieces.concat());
    (any::<prop::sample::Index>(), body).prop_map(|(kind, body)| match kind.index(6) {
        0 => format!("---\n{body}"),
        1 => format!("---\ntags: [a]\n---\n{body}"),
        _ => body,
    })
}

fn floor_boundary(source: &str, at: usize) -> usize {
    (0..=at)
        .rev()
        .find(|at| source.is_char_boundary(*at))
        .unwrap_or(0)
}

type Change = (prop::sample::Index, prop::sample::Index, String);

fn changes() -> impl Strategy<Value = Vec<Change>> {
    let piece = prop_oneof![
        2 => prop::sample::select(PIECES),
        1 => prop::sample::select(LIST_PIECES),
    ];
    let inserted = prop::collection::vec(piece, 0..4).prop_map(|pieces| pieces.concat());
    let length = any::<prop::sample::Index>();
    prop::collection::vec((any::<prop::sample::Index>(), length, inserted), 1..12)
}

fn apply(source: &str, (start, length, inserted): &Change) -> (String, Edit) {
    let start = floor_boundary(source, start.index(source.len() + 1));
    let longest = (source.len() - start).min(12);
    let end = floor_boundary(source, start + length.index(longest + 1)).max(start);
    let edit = Edit {
        range: start..end,
        inserted: inserted.len(),
    };
    let next = format!("{}{inserted}{}", &source[..start], &source[end..]);
    (next, edit)
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(16)
}

proptest! {
    #![proptest_config(ProptestConfig { ..ProptestConfig::with_cases(cases()) })]

    #[test]
    fn edits_match_a_full_parse(source in source(), changes in changes()) {
        let mut source = source;
        let mut document = Document::parse(&source).expect("source fits");
        for change in &changes {
            let (next, edit) = apply(&source, change);
            let changes = document.edit(&next, &edit).expect("edit matches");
            let full = Document::parse(&next).expect("source fits");
            assert_eq!(document, full, "after {edit:?} from {source:?} to {next:?}");
            prop_assert!(next.get(changes.edited).is_some());
            let text = |range: Range<usize>| next[range].to_owned();
            assert_eq!(outline(&document, &text), outline(&full, &text));
            source = next;
        }
    }

    #[test]
    fn ranges_are_valid_for_markdown(source in source()) {
        check_ranges(&source, &Document::parse(&source).expect("source fits"));
    }

    #[test]
    fn ranges_are_valid_for_any_text(source in any::<String>()) {
        check_ranges(&source, &Document::parse(&source).expect("source fits"));
    }
}

/// Inputs that make a parser rescan or recurse without bounds.
#[test]
fn hostile_input_stays_linear() {
    let repeated = [
        "*a ",
        "*a **a ",
        "_a ",
        "[",
        "![",
        "[[",
        "](",
        "[a](<b",
        "[a](b \"",
        "`",
        "`a``",
        "$a ",
        "$a$",
        "\\(",
        "%%",
        "%% ",
        "==a ",
        "<!--",
        "<?",
        "<!A",
        "<![CDATA[",
        "<a ",
        "<a b='",
        ">",
        "> ",
        "- ",
        "1. ",
        "> $$\n",
        "> \\[\n",
        "\\[\n",
        "$$\n\n",
        "%%a\n",
        "[^",
        "^[",
        "&",
        "http://_",
        "www.",
        "a@",
        "| a ",
        "\\|",
        "[a]",
        "[a]: b\n",
        "[a][b",
        "a\n",
        "    a\n",
        "#",
        "# \n",
        "#a ",
        "~~a ",
        "!",
        "@[[",
        "[[a|",
        "|-",
        "x\n|-|\n",
        "(",
        "\t",
        "é",
        "**a *b ",
        "a**b",
        "***a* ",
        "^a ",
        "📅",
        "- [ ] 📅 ",
        "🔁 every ",
    ];
    let mut slow = Vec::new();
    for piece in repeated {
        for source in [
            piece.repeat(200_000 / piece.len()),
            format!(
                "{}{}",
                piece.repeat(100_000 / piece.len()),
                "](x)".repeat(20_000)
            ),
            format!("- [ ] {}", piece.repeat(200_000 / piece.len())),
        ] {
            let started = std::time::Instant::now();
            let document = Document::parse(&source).expect("source fits");
            let elapsed = started.elapsed();
            assert!(document.len() == source.len());
            if elapsed.as_secs() >= 2 {
                slow.push((piece, elapsed));
            }
        }
    }
    assert_eq!(slow, []);
}
