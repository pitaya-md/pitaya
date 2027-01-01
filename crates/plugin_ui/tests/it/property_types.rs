use gpui::TestAppContext;
use plugin_host::PluginKind;
use plugin_ui::{PluginPackage, PluginState};
use pretty_assertions::assert_eq;
use properties::{ResolvedProperty, ValueEdit};
use property_ui::{VaultProperties, edit_property};
use test_window::{TestWindow, vault_path};

use crate::support::{init, plugins, start, wait_until};

const SCHEMA: &str = r#"{ "version": 1, "properties": [{
    "id": "11111111-1111-4111-8111-111111111111",
    "key": "rating",
    "name": "Rating",
    "type": "books:rating",
    "createdAt": "2026-10-11T12:00:00.000Z"
}] }"#;

const RATING: &str = "{
    type: 'rating', baseType: 'number', displayName: 'Rating', icon: 'star',
    deserialize: (value) => value,
    serialize: (value) => value === 0 ? { stars: 0 } : Math.round(value),
    validate: (value) => value > 100
        ? (() => { for (;;) {} })()
        : { valid: value <= 5, message: 'Use 0 to 5' },
}, { type: 'broken', baseType: 'color', displayName: 'Broken', icon: 'star' }";

fn package() -> PluginPackage {
    let manifest = r#"{"id": "books", "name": "Books", "version": "1.0.0"}"#;
    PluginPackage {
        kind: PluginKind::Pitaya,
        source: format!(
            "const {{ definePlugin }} = require('@pitaya.md/api');
            module.exports.default = definePlugin({{
                manifest: {manifest},
                contributes: {{ propertyTypes: [{RATING}] }},
            }});"
        ),
        manifest: serde_json::from_str(manifest).unwrap(),
        styles: None,
        folder: vault_path(".pitaya/plugins/books"),
    }
}

/// Sets the property of the note, and gives the problem that the user sees.
fn set(rating: &str, window: &TestWindow, cx: &mut TestAppContext) -> Option<String> {
    let vault = window.vault(cx);
    let edited = cx.update(|cx| {
        let properties = VaultProperties::of(&vault, cx);
        let definition = properties.read(cx).schema().get("rating").unwrap().clone();
        let edit = ValueEdit::Draft(rating.to_owned());
        let property = ResolvedProperty::Defined(definition);
        edit_property(&vault, vault_path("Book.md"), property, edit, cx)
    });
    let edited = cx.foreground_executor().block_test(edited);
    edited.err().map(|error| error.to_string())
}

#[gpui::test]
fn a_property_has_the_type_of_a_plugin(cx: &mut TestAppContext) {
    let notes = [
        (".pitaya/schema/properties.json", SCHEMA),
        ("Book.md", "---\nrating: 1\n---\ntext"),
    ];
    let window = TestWindow::new(&notes, init, cx);
    let vault = window.vault(cx);
    let properties = cx.update(|cx| VaultProperties::of(&vault, cx));
    let added = |cx: &mut TestAppContext| {
        properties.read_with(cx, |properties, _| {
            let names = properties.types().iter().map(|(kind, _)| kind.to_string());
            names.filter(|name| name.contains(':')).collect::<Vec<_>>()
        })
    };
    let id = start(&window, package(), cx);
    wait_until("the type is there", cx, |cx| added(cx) == ["books:rating"]);

    assert_eq!(set("3.7", &window, cx), None);
    let saved = Some("---\nrating: 4\n---\ntext".to_owned());
    assert_eq!(window.on_disk("Book.md"), saved);
    assert_eq!(set("9", &window, cx).as_deref(), Some("Use 0 to 5"));
    assert_eq!(
        set("0", &window, cx).as_deref(),
        Some("books turned the value into something that is not a number")
    );
    assert_eq!(
        set("many", &window, cx).as_deref(),
        Some("Expected a number")
    );

    let problem = set("200", &window, cx).unwrap();
    assert!(
        problem.starts_with("books could not check the value"),
        "{problem}"
    );
    wait_until("the stuck plugin is stopped", cx, |cx| {
        plugins(&window, cx).read_with(cx, |plugins, _| {
            matches!(plugins.state(&id), Some(PluginState::Failed(_)))
        })
    });
    assert!(added(cx).is_empty());
    assert!(set("2", &window, cx).unwrap().contains("is not active"));
    assert_eq!(window.on_disk("Book.md"), saved);
}
