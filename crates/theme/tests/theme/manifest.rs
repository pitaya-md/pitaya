use css::ColorScheme;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use theme::{Manifest, StylesheetPath};

fn manifest(changes: Value) -> String {
    let mut manifest = json!({
        "id": "quiet-theme",
        "name": "quiet-theme",
        "displayName": "Quiet Theme",
        "author": "Pitaya",
        "version": "1.0.0",
        "colorschemes": { "dark": "dark.css", "light": "light.css" },
    });
    for (field, value) in changes.as_object().expect("changes are an object") {
        manifest[field] = value.clone();
    }
    manifest.to_string()
}

#[track_caller]
fn assert_rejected(changes: Value, expected: &str) {
    let error = Manifest::parse(&manifest(changes)).expect_err("the manifest is invalid");
    assert_eq!(error.to_string(), expected);
}

#[test]
fn reads_a_manifest() {
    let source = manifest(json!({
        "authorUrl": "https://example.com/themes",
        "minAppVersion": "0.2.0",
        "unknown": 1,
    }));
    let manifest = Manifest::parse(&source).expect("the manifest is valid");
    assert_eq!(&*manifest.display_name, "Quiet Theme");
    assert_eq!(manifest.min_app_version.as_deref(), Some("0.2.0"));
    assert_eq!(
        manifest.author_url.as_ref().and_then(|url| url.host_str()),
        Some("example.com")
    );
    assert_eq!(manifest.stylesheet(ColorScheme::Dark).as_str(), "dark.css");
    assert_eq!(manifest.theme_name(ColorScheme::Light), "quiet-theme-light");
}

#[test]
fn rejects_invalid_fields() {
    assert_rejected(
        json!({ "colorschemes": { "dark": "../dark.css", "light": "light.css" } }),
        "Dark theme path must be relative and safe",
    );
    assert_rejected(
        json!({ "id": "", "author": 3, "colorschemes": { "dark": "dark.css" } }),
        "`id` must be a non-empty string; `author` must be a non-empty string; \
         Light theme path must be relative and safe",
    );
    assert_rejected(
        json!({ "authorUrl": "nowhere" }),
        "`authorUrl` must be a URL",
    );
    assert_rejected(
        json!({ "minAppVersion": null }),
        "`minAppVersion` must be a non-empty string",
    );
    assert_rejected(
        json!({ "colorschemes": "dark.css" }),
        "`colorschemes` must be an object",
    );
    for name in ["Quiet", "-quiet", "quiet theme", "quiet.theme"] {
        let error = Manifest::parse(&manifest(json!({ "name": name })));
        assert!(error.is_err(), "`{name}` was accepted");
    }
}

#[test]
fn stylesheet_paths_stay_inside_the_theme() {
    let path = |source| StylesheetPath::new(source).map(|path| path.to_string());
    assert_eq!(path("dark.css").as_deref(), Some("dark.css"));
    assert_eq!(path(" ./css\\dark.css ").as_deref(), Some("css/dark.css"));
    assert_eq!(path("..dark.css").as_deref(), Some("..dark.css"));
    for unsafe_path in [
        "",
        " ",
        ".",
        "./",
        "..",
        "../dark.css",
        "css/../../dark.css",
        "css\\..\\dark.css",
        "/dark.css",
        "\\\\server\\dark.css",
        "C:\\dark.css",
        "c:dark.css",
    ] {
        assert_eq!(path(unsafe_path), None, "`{unsafe_path}` was accepted");
    }
}
