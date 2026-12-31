use std::collections::BTreeSet;

use css::ColorScheme;
use pretty_assertions::assert_eq;
use theme::Theme;

/// Themes also work in the apps that use `packages/theme`, whose variables the fixture has.
#[test]
fn has_the_variables_of_the_typescript_themes() {
    let fixture: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/variables.json"))
            .expect("the fixture is valid");
    let expected: BTreeSet<_> = fixture.keys().map(String::as_str).collect();
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let actual = Theme::builtin(scheme).css_variables();
        let actual: BTreeSet<_> = actual.keys().map(String::as_str).collect();
        let missing: Vec<_> = expected.difference(&actual).collect();
        assert_eq!(missing, Vec::<&&str>::new());
        let own: Vec<_> = actual
            .difference(&expected)
            .filter(|name| {
                !name.contains("height")
                    && !name.contains("row-")
                    && !name.contains("workspace-card")
                    && !matches!(
                        **name,
                        "--scrollbar-track" | "--scrollbar-width" | "--scrollbar-radius"
                    )
                    && **name != "--settings-group-radius"
            })
            .collect();
        assert_eq!(own, [&"--caret-color"]);
    }
}
