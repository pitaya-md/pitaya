//! Counts what stylesheets use that this crate does not support: `issues <file.css>...`

use std::collections::BTreeMap;
use std::process::ExitCode;

use css::{Issue, Stylesheet};

fn main() -> ExitCode {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for path in std::env::args().skip(1) {
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("{path}: {error}");
                return ExitCode::FAILURE;
            }
        };
        for diagnostic in Stylesheet::parse(path.as_str(), &source).diagnostics() {
            let name = match &diagnostic.issue {
                Issue::UnsupportedProperty(name) => format!("property {name}"),
                Issue::UnsupportedValue { property, value } => {
                    let word = value.split([' ', '(']).next().unwrap_or_default();
                    format!("value {property}: {word}")
                }
                Issue::UnsupportedSelector { feature, .. } => format!("selector {feature}"),
                Issue::UnsupportedAtRule(name) => format!("at-rule @{name}"),
                issue => issue.to_string(),
            };
            *counts.entry(name).or_default() += 1;
        }
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    for (name, count) in counts {
        println!("{count:6} {name}");
    }
    ExitCode::SUCCESS
}
