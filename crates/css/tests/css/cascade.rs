use pretty_assertions::assert_eq;

use crate::resolve;

const TREE: &str = "html\n  body.a\n    p#x.b.c";

#[track_caller]
fn assert_width(source: &str, expected: &str) {
    let outcome = resolve(source, TREE);
    let width = outcome.value("x", "width");
    assert_eq!(
        width.as_deref(),
        Some(expected),
        "{:?}",
        outcome.diagnostics
    );
}

#[test]
fn specificity_beats_source_order() {
    assert_width(".b { width: 1px } p { width: 2px }", "1px");
    assert_width("#x { width: 1px } body p.b.c { width: 2px }", "1px");
    assert_width(".b { width: 1px } .c { width: 2px }", "2px");
    assert_width("p { width: 1px } * { width: 2px }", "1px");
}

#[test]
fn important_declarations_win() {
    assert_width("p { width: 1px !important } #x { width: 2px }", "1px");
    assert_width(
        "p { width: 1px ! IMPORTANT } .b { width: 2px !important }",
        "2px",
    );
}

#[test]
fn layers_order_before_specificity() {
    assert_width("p { width: 1px } @layer a { #x { width: 2px } }", "1px");
    assert_width(
        "@layer a, b; @layer b { p { width: 1px } } @layer a { #x { width: 2px } }",
        "1px",
    );
    assert_width(
        "@layer a { p { width: 1px } @layer b { #x { width: 2px } } }",
        "1px",
    );
    assert_width(
        "@layer { p { width: 1px } } @layer { p { width: 2px } }",
        "2px",
    );
}

#[test]
fn inherits_only_inherited_properties() {
    let source = "body { color: red; width: 5px; font-size: 20px }
        p { height: inherit; width: inherit; color: initial }";
    let outcome = resolve(source, TREE);
    let style = &outcome.styles[outcome.tree.find("x")];
    assert_eq!(style.font_size(), 20.0);
    assert_eq!(style.color().to_string(), "#000000");
    assert_eq!(outcome.value("x", "font-size"), None);
    assert_eq!(outcome.value("x", "width").as_deref(), Some("5px"));
    assert_eq!(outcome.value("x", "height").as_deref(), Some("initial"));
}
