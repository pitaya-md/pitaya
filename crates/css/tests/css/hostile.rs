use std::fmt::Write;

use css::Issue;
use proptest::prelude::*;

use crate::resolve;

/// Resolves on a stack as small as a plugin thread may have.
fn resolve_on_small_stack(source: String, tree: String) -> Vec<Issue> {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || resolve(&source, &tree).issues())
        .expect("the thread starts")
        .join()
        .expect("resolving does not panic")
}

#[test]
fn deep_nesting_is_reported() {
    let deep = |open: &str, close: &str| open.repeat(100_000) + &close.repeat(100_000);
    let sources = [
        deep("a{", "}"),
        deep("@media all{", "}"),
        deep("@supports(", ")"),
        format!("p{{width:{}}}", deep("calc(", ")")),
        format!("p{{--a:{}}}", deep("(", ")")),
        format!("p{{color:{}}}", deep("var(--a,", ")")),
        format!("{}{{width:1px}}", deep(":not(", ")")),
        format!("{}p{{width:1px}}", "a ".repeat(100_000)),
        "[".repeat(100_000),
    ];
    for source in sources {
        let start: String = source.chars().take(20).collect();
        let issues = resolve_on_small_stack(source, "html\n  p".into());
        assert!(!issues.is_empty(), "`{start}` was silent");
    }
}

#[test]
fn exponential_variables_are_cut_off() {
    let mut source = String::from("p { --v0: aaaaaaaaaaaaaaaa; ");
    for index in 1..60 {
        let previous = index - 1;
        write!(source, "--v{index}: var(--v{previous}) var(--v{previous});").unwrap();
    }
    source.push('}');
    let issues = resolve(&source, "html\n  p").issues();
    assert!(
        issues
            .iter()
            .any(|issue| matches!(issue, Issue::ExpansionTooLarge(_)))
    );
}

#[test]
fn exponential_selectors_are_cut_off() {
    let mut source = String::new();
    for _ in 0..30 {
        source.push_str(":is(a, p) :is(a, p) { ");
    }
    source.push_str("width: 1px");
    let mut tree = String::from("html\n");
    for depth in 1..60 {
        writeln!(tree, "{}p", " ".repeat(depth)).unwrap();
    }
    let issues = resolve_on_small_stack(source, tree);
    assert!(
        issues
            .iter()
            .any(|issue| matches!(issue, Issue::SelectorTooComplex(_)))
    );
}

fn fragment() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        ":",
        ";",
        ",",
        " ",
        "\n",
        "/*",
        "*/",
        "\"",
        "'",
        "\\",
        "!",
        "&",
        ">",
        "+",
        "~",
        "|",
        "*",
        ".",
        "#",
        "@",
        "%",
        "-",
        "--",
        "0",
        "1e39",
        "-1",
        "50%",
        "px",
        "em",
        "p",
        "x",
        "a",
        "é",
        "\u{0}",
        "--a",
        "var(",
        "var(--a",
        "calc(",
        "min(",
        "color-mix(",
        "in srgb",
        "in hsl longer hue",
        "rgb(",
        "oklch(",
        "none",
        "red",
        "url(",
        "@media",
        "@layer",
        "@supports",
        "(width",
        ">=",
        ":is(",
        ":not(",
        ":nth-child(",
        "2n+1",
        "::before",
        ":hover",
        "color:",
        "--a:",
        "border:",
        "font:",
        "flex:",
        "box-shadow:",
        "font-size:",
        "!important",
        "inherit",
        "currentcolor",
        "U+26",
        "<!--",
        "-->",
    ])
}

proptest! {
    #[test]
    fn arbitrary_fragments_never_panic(fragments in prop::collection::vec(fragment(), 0..60)) {
        resolve(&fragments.concat(), "html\n  p#x.a\n    a");
    }

    #[test]
    fn arbitrary_values_never_panic(fragments in prop::collection::vec(fragment(), 0..20)) {
        let value = fragments.concat();
        resolve(
            &format!("p {{ --a: {value}; color: {value}; width: {value}; border: var(--a) }}"),
            "html\n  p",
        );
    }

    #[test]
    fn arbitrary_text_never_panics(source in "\\PC{0,200}") {
        resolve(&source, "html\n  p");
    }
}
