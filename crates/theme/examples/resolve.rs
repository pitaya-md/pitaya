//! Prints what a community theme resolves to, and everything in it that has no effect:
//! `cargo run -p theme --example resolve -- <theme directory> <light|dark>`

use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

use css::{ColorScheme, Environment};
use theme::Manifest;

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args().skip(1);
    let (Some(directory), Some(scheme)) = (arguments.next(), arguments.next()) else {
        return Err("expected a theme directory and a scheme".into());
    };
    let color_scheme = match scheme.as_str() {
        "light" => ColorScheme::Light,
        "dark" => ColorScheme::Dark,
        _ => return Err("the scheme is `light` or `dark`".into()),
    };
    let directory = PathBuf::from(directory);
    let manifest = Manifest::parse(&fs::read_to_string(directory.join("manifest.json"))?)?;
    let path = directory.join(manifest.stylesheet(color_scheme).as_str());
    let environment = Environment {
        viewport_width: 1280.0,
        viewport_height: 800.0,
        color_scheme,
        font_size: 16.0,
    };
    let resolved = theme::resolve(&manifest, &fs::read_to_string(path)?, environment);
    let output = serde_json::json!({
        "theme": resolved.theme,
        "variables": resolved.theme.css_variables(),
    });
    println!("{}", serde_json::to_string_pretty(&output)?);
    for issue in &manifest.option_issues {
        eprintln!("manifest.json: {issue}");
    }
    for diagnostic in &resolved.diagnostics {
        eprintln!("{diagnostic}");
    }
    Ok(())
}
