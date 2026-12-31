use css::{Color, ColorScheme};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use theme::{Manifest, OptionChoices, OptionName, OptionValue, Resolved, parse_option_color};

use crate::environment;

fn manifest(options: Value) -> Manifest {
    let manifest = json!({
        "id": "quiet",
        "name": "quiet",
        "displayName": "Quiet",
        "author": "Pitaya",
        "version": "1.0.0",
        "colorschemes": { "dark": "dark.css", "light": "light.css" },
        "options": options,
    });
    Manifest::parse(&manifest.to_string()).expect("options never refuse a theme")
}

fn issues(options: Value) -> Vec<String> {
    let manifest = manifest(options);
    let issues = manifest.option_issues.iter();
    issues.map(ToString::to_string).collect()
}

fn choices(value: Value) -> OptionChoices {
    value.as_object().expect("choices are an object").clone()
}

fn resolve(manifest: &Manifest, chosen: Value, source: &str) -> Resolved {
    let environment = environment(ColorScheme::Light);
    theme::resolve_with_options(manifest, &choices(chosen), source, environment)
}

fn color(text: &str) -> Color {
    parse_option_color(text).expect("the color is valid")
}

fn quiet() -> Manifest {
    manifest(json!([
        { "id": "warm", "type": "toggle", "name": "Warm" },
        { "id": "surface", "type": "color", "name": "Surface",
          "default": { "light": "#ffffff", "dark": "#101010" } },
        { "id": "accent", "type": "select", "name": "Accent", "default": "plain", "choices": [
            { "value": "plain", "name": "Plain" }, { "value": "green", "name": "Green" },
        ] },
        { "id": "size", "type": "number", "name": "Size",
          "default": 14, "min": 10, "max": 20, "unit": "px" },
    ]))
}

const SOURCE: &str = "
    body { --bg-primary: var(--option-surface); --ui-font-size: var(--option-size) }
    body.option-warm { --text-primary: #400000 }
    body.option-accent-green { --accent: #008000 }
    body.option-size { --text-muted: #123456 }
    body.option-surface { --border: #654321 }
";

#[test]
fn the_choices_reach_the_stylesheet() {
    let quiet = quiet();
    let without = resolve(&quiet, json!({}), SOURCE);
    assert_eq!(without.diagnostics, []);
    let tokens = &without.theme.tokens.semantic;
    assert_eq!(tokens.bg.primary, color("#ffffff"));
    assert_ne!(tokens.text.primary, color("#400000"));
    assert_ne!(tokens.text.muted, color("#123456"));
    assert_ne!(tokens.border.default, color("#654321"));

    let chosen = json!({
        "warm": true, "accent": "green", "size": 18,
        "surface": { "light": "#fafafa", "dark": "#222222" },
    });
    let with = resolve(&quiet, chosen, SOURCE).theme.tokens.semantic;
    assert_eq!(with.bg.primary, color("#fafafa"));
    assert_eq!(with.text.primary, color("#400000"));
    assert_eq!(with.accent.default, color("#008000"));
    assert_eq!(with.text.muted, color("#123456"));
    assert_eq!(with.border.default, color("#654321"));
}

/// The file belongs to the person, and an update of the theme can change what its options accept.
#[test]
fn a_choice_that_the_theme_does_not_accept_has_no_effect() {
    let quiet = quiet();
    let expected = resolve(&quiet, json!({}), SOURCE);
    for chosen in [
        json!({ "gone": true, "warm": "yes", "accent": "blue", "size": 300, "surface": "#000000" }),
        json!({ "surface": { "light": "red; } body { --bg-primary: black" }, "size": "2px" }),
    ] {
        assert_eq!(resolve(&quiet, chosen, SOURCE), expected);
    }
}

#[test]
fn writes_only_what_differs_from_the_theme() {
    let quiet = quiet();
    let [warm, surface, accent, _] = &quiet.options[..] else {
        panic!("the theme has four options");
    };
    let green = OptionName::new("green").expect("the name is valid");
    let mut stored = choices(json!({ "gone": 1 }));
    let light = ColorScheme::Light;
    warm.choose(&OptionValue::Toggle(true), light, &mut stored);
    accent.choose(&OptionValue::Select(green), light, &mut stored);
    surface.choose(&OptionValue::Color(color("#FAFAFA")), light, &mut stored);
    let dark = OptionValue::Color(color("#222"));
    surface.choose(&dark, ColorScheme::Dark, &mut stored);
    assert_eq!(
        Value::from(stored.clone()),
        json!({
            "gone": 1, "warm": true, "accent": "green",
            "surface": { "light": "#fafafa", "dark": "#222222" },
        })
    );
    for option in [warm, surface, accent] {
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            option.choose(&option.default_value(scheme), scheme, &mut stored);
        }
    }
    assert_eq!(Value::from(stored), json!({ "gone": 1 }));
}

#[test]
fn leaves_out_invalid_options_and_says_why() {
    let toggle = |id: &str| json!({ "id": id, "type": "toggle", "name": "Name" });
    let select = |id: &str, value: &str| {
        let choices = json!([{ "value": value, "name": "Name" }]);
        json!({ "id": id, "type": "select", "name": "Name", "default": value, "choices": choices })
    };
    let needs_id = "option 1 needs an `id` with only lowercase letters, digits and hyphens";
    for id in ["", "Wide", "a b", "-a", "a{", "é"] {
        assert_eq!(issues(json!([toggle(id)])), [needs_id], "{id}");
    }
    assert_eq!(
        issues(json!([select("a", "B")])),
        ["option `a` needs a valid `choices`"]
    );
    assert_eq!(
        issues(json!([toggle("a"), toggle("a")])),
        ["option `a` repeats an id"]
    );
    assert_eq!(
        issues(json!([select("a", "b-c"), select("a-b", "c")])),
        ["option `a-b` makes the class `option-a-b-c`, which another option makes too"]
    );
    let number = json!({ "id": "n", "type": "number", "name": "N", "default": 9, "min": 0,
        "max": 5 });
    assert_eq!(
        issues(json!([number])),
        ["option `n` needs a valid `default`"]
    );
    assert_eq!(issues(json!({})), ["`options` must be a list"]);
    let kept = manifest(json!([toggle("a"), 1, toggle("b")])).options.len();
    assert_eq!(kept, 2);
}
