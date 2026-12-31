mod builtin;
mod community;
mod hooks;
mod manifest;
mod options;

use css::{ColorScheme, Environment};
use theme::{Manifest, Resolved};

fn environment(color_scheme: ColorScheme) -> Environment {
    Environment {
        viewport_width: 1280.0,
        viewport_height: 800.0,
        color_scheme,
        font_size: 16.0,
    }
}

const MANIFEST: &str = r#"{
    "id": "quiet-theme",
    "name": "quiet",
    "displayName": "Quiet",
    "author": "Pitaya",
    "version": "1.0.0",
    "colorschemes": { "dark": "dark.css", "light": "light.css" }
}"#;

fn resolve(source: &str, scheme: ColorScheme) -> Resolved {
    let manifest = Manifest::parse(MANIFEST).expect("the manifest is valid");
    theme::resolve(&manifest, source, environment(scheme))
}

fn resolve_light(source: &str) -> Resolved {
    resolve(source, ColorScheme::Light)
}

fn reports(resolved: &Resolved) -> Vec<String> {
    let reports = resolved.diagnostics.iter();
    reports.map(ToString::to_string).collect()
}
