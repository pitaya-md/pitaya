use css::Issue;
use pretty_assertions::assert_eq;

use crate::{declare, resolve};

#[test]
fn substitutes_through_inherited_variables() {
    let source = ":root { --a: 1px; --b: calc(var(--a) + 2px) }
        body { --a: 10px; --c: var(--b) }
        p { width: var(--c); height: var(--a) }";
    let outcome = resolve(source, "html\n  body\n    p");
    assert_eq!(outcome.value("p", "width").as_deref(), Some("3px"));
    assert_eq!(outcome.value("p", "height").as_deref(), Some("10px"));
}

#[test]
fn uses_fallbacks() {
    let outcome = declare(
        "--set: 4px; width: var(--unset, 5px); height: var(--unset, var(--none, var(--set)));
        color: var(--set, red); font-family: var(--unset, Inter, serif)",
    );
    assert_eq!(outcome.value("x", "width").as_deref(), Some("5px"));
    assert_eq!(outcome.value("x", "height").as_deref(), Some("4px"));
    assert_eq!(
        outcome.value("x", "font-family").as_deref(),
        Some("Inter, serif")
    );
    assert_eq!(outcome.value("x", "color"), None);
    assert_eq!(
        outcome.issues(),
        [Issue::UnsupportedValue {
            property: "color".into(),
            value: "4px".into()
        }]
    );
}

/// Every property in a cycle is invalid. One that only points at the cycle can still fall back.
#[test]
fn breaks_cycles() {
    let outcome = declare(
        "--a: var(--b); --b: var(--c, 1px); --c: var(--a); --self: var(--self, 1px);
        --outside: var(--a, 7px); --fine: 2px; width: var(--outside); height: var(--fine)",
    );
    for name in ["--a", "--b", "--c", "--self"] {
        assert_eq!(outcome.value("x", name), None, "{name}");
    }
    assert_eq!(outcome.value("x", "width").as_deref(), Some("7px"));
    assert_eq!(outcome.value("x", "height").as_deref(), Some("2px"));
    let cycle = |names: &str| Issue::VariableCycle(names.into());
    assert_eq!(
        outcome.issues(),
        [
            cycle("--a, --b, --c"),
            cycle("--a, --b, --c"),
            cycle("--a, --b, --c"),
            cycle("--self")
        ]
    );
}
