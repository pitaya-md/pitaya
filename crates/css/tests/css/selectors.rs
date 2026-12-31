use css::Issue;
use pretty_assertions::assert_eq;

use crate::resolve;

const TREE: &str = "
html
  body.theme-x[data-scheme=dark-blue]
    ul#list.menu
      li#one.item
        a#link[href=https://a.b][lang=en-US]:hover
      li#two.item.active
        pre
          code#block
      li#three.item:focus
    p#text
      code#inline
      em#last:active
";

#[track_caller]
fn assert_matches(selector: &str, expected: &[&str]) {
    let outcome = resolve(&format!("{selector} {{ opacity: 0.5 }}"), TREE);
    let ids = [
        "html", "body", "list", "one", "link", "two", "pre", "block", "three", "text", "inline",
        "last",
    ];
    let matched: Vec<_> = ids
        .into_iter()
        .filter(|id| outcome.value(id, "opacity").is_some())
        .collect();
    assert_eq!(matched, expected, "`{selector}` {:?}", outcome.diagnostics);
}

#[test]
fn matches_combinators() {
    assert_matches("body code", &["block", "inline"]);
    assert_matches("p > code", &["inline"]);
    assert_matches("ul > a", &[]);
    assert_matches("li + li", &["two", "three"]);
    assert_matches("#one ~ .item", &["two", "three"]);
    assert_matches("body > ul li:hover, body ul a:hover", &["link"]);
    assert_matches("html li.active + li", &["three"]);
    assert_matches("ul ~ p em", &["last"]);
}

#[test]
fn an_unsupported_selector_is_dropped_alone() {
    let source = "em, li:defined, p::marker, p::before em { opacity: 0.5 }";
    let outcome = resolve(source, TREE);
    assert!(outcome.value("last", "opacity").is_some());
    assert!(outcome.value("one", "opacity").is_none());
    let unsupported = |selector: &str, feature: &str| Issue::UnsupportedSelector {
        selector: selector.into(),
        feature: feature.into(),
    };
    assert_eq!(
        outcome.issues(),
        [
            unsupported("li:defined", ":defined"),
            unsupported("p::marker", "::marker"),
            unsupported("p::before em", "::before"),
        ]
    );
}

#[test]
fn nested_rules_match_relative_to_their_parent() {
    assert_matches("ul, p { & > code, > em", &["inline", "last"]);
    let source = "ul, p {
        > code { opacity: 0.1 }
        .active { opacity: 0.2 }
        &.menu { opacity: 0.3 }
        li &, body & em { opacity: 0.4 }
        a:hover { opacity: 0.6 }
    }";
    let outcome = resolve(source, TREE);
    let opacity = |id| outcome.value(id, "opacity");
    assert_eq!(outcome.issues(), []);
    assert_eq!(opacity("inline").as_deref(), Some("0.1"));
    assert_eq!(opacity("block"), None);
    assert_eq!(opacity("two").as_deref(), Some("0.2"));
    assert_eq!(opacity("list").as_deref(), Some("0.3"));
    assert_eq!(opacity("last").as_deref(), Some("0.4"));
    assert_eq!(opacity("link").as_deref(), Some("0.6"));
}
