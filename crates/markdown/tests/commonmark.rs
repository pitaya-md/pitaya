//! The examples in `fixtures/commonmark-0.31.2.json` come from the CommonMark Spec by John
//! MacFarlane, <https://spec.commonmark.org/0.31.2/>, under CC BY-SA 4.0.

#[allow(dead_code)]
mod support;

use support::to_html;

/// Examples whose text is product syntax, with the reason.
const PRODUCT_SYNTAX: &[(u64, &str)] = &[
    (96, "a `---` pair at the start of a note is frontmatter"),
    (98, "a `---` pair at the start of a note is frontmatter"),
    (548, "`[[` opens a wikilink"),
    (559, "`[[` opens a wikilink"),
    (590, "`![[` opens an embed"),
];

#[test]
fn passes_the_commonmark_suite() {
    let fixture = include_str!("fixtures/commonmark-0.31.2.json");
    let examples: serde_json::Value = serde_json::from_str(fixture).expect("valid fixture");
    let mut failures = Vec::new();
    for example in examples.as_array().expect("a list of examples") {
        let number = example["example"].as_u64().expect("a number");
        if PRODUCT_SYNTAX.iter().any(|(skipped, _)| *skipped == number) {
            continue;
        }
        let markdown = example["markdown"].as_str().expect("markdown");
        let expected = example["html"].as_str().expect("html");
        let actual = std::panic::catch_unwind(|| to_html(markdown))
            .unwrap_or_else(|_| "panicked".to_owned());
        if actual != expected {
            failures.push(format!(
                "example {number}\n--- markdown\n{markdown}\n--- expected\n{expected}\n--- actual\n{actual}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} examples fail\n{}",
        failures.len(),
        failures.join("\n")
    );
}
