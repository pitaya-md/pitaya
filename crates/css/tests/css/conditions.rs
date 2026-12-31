use pretty_assertions::assert_eq;

use crate::resolve;

#[track_caller]
fn assert_media(query: &str, expected: bool) {
    let source = format!("@media {query} {{ p {{ width: 1px }} }}");
    let outcome = resolve(&source, "html\n  p");
    let applies = outcome.value("p", "width").is_some();
    assert_eq!(applies, expected, "`{query}` {:?}", outcome.diagnostics);
}

/// The environment is a light 1000px by 800px window.
#[test]
fn evaluates_media_queries() {
    assert_media("(prefers-color-scheme: light)", true);
    assert_media("(prefers-color-scheme: dark)", false);
    assert_media("(min-width: 1000px) and (max-width: 1000px)", true);
    assert_media("(min-width: 63em)", false);
    assert_media("(width > 1000px)", false);
    assert_media("(600px <= width < 1200px)", true);
    assert_media("(1200px < width)", false);
    assert_media("screen and (height: 800px)", true);
    assert_media("print, (min-width: 1px)", true);
    assert_media("not screen", false);
    assert_media("(hover: hover) and (pointer: fine)", true);
    assert_media("(hover: none)", false);
    assert_media("(prefers-reduced-motion)", true);
    assert_media("not (min-width: 2000px)", true);
    assert_media(
        "((min-width: 2000px) or (max-height: 900px)) and (width)",
        false,
    );
}
