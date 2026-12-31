use pretty_assertions::assert_eq;

use crate::{declare, resolve};

#[test]
fn resolves_relative_lengths() {
    let source = "html { font-size: 20px }
        body { font-size: 1.5em }
        p { font-size: 50%; width: 2em; height: 2rem; margin: 10vw 10vh 1in 50% }";
    let outcome = resolve(source, "html\n  body\n    p");
    let value = |property| outcome.value("p", property).unwrap();
    assert_eq!(value("font-size"), "15px");
    assert_eq!(value("width"), "30px");
    assert_eq!(value("height"), "40px");
    assert_eq!(value("margin-top"), "100px");
    assert_eq!(value("margin-right"), "80px");
    assert_eq!(value("margin-bottom"), "96px");
    assert_eq!(value("margin-left"), "50%");
}

#[test]
fn expands_shorthands() {
    let outcome = declare("margin: 1px 2px 3px; border: solid red; flex: 1; inset: auto 0");
    let value = |property| outcome.value("x", property);
    assert_eq!(value("margin-left").as_deref(), Some("2px"));
    assert_eq!(value("margin-bottom").as_deref(), Some("3px"));
    assert_eq!(value("border-top-style").as_deref(), Some("solid"));
    assert_eq!(value("border-left-color").as_deref(), Some("#ff0000"));
    assert_eq!(value("border-left-width").as_deref(), Some("initial"));
    assert_eq!(value("flex-basis").as_deref(), Some("0px"));
    assert_eq!(value("flex-shrink").as_deref(), Some("1"));
    assert_eq!(value("top").as_deref(), Some("auto"));
    assert_eq!(value("right").as_deref(), Some("0px"));
    assert_eq!(outcome.issues(), []);
}
