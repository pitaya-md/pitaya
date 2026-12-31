mod cascade;
mod color;
mod conditions;
mod hostile;
mod selectors;
mod tree;
mod values;
mod variables;

use std::sync::Arc;

use css::{
    ColorScheme, ComputedStyle, Diagnostic, Environment, Issue, Resolver, Stylesheet, Stylist,
};
use tree::Tree;

const ENVIRONMENT: Environment = Environment {
    viewport_width: 1000.0,
    viewport_height: 800.0,
    color_scheme: ColorScheme::Light,
    font_size: 16.0,
};

struct Outcome {
    tree: Tree,
    styles: Vec<ComputedStyle>,
    diagnostics: Vec<Diagnostic>,
}

impl Outcome {
    /// The value of `property` on the element with this id, as CSS text.
    fn value(&self, id: &str, property: &str) -> Option<String> {
        let style = &self.styles[self.tree.find(id)];
        if property.starts_with("--") {
            return style.variable(property).map(String::from);
        }
        style
            .declared()
            .find(|(longhand, _)| longhand.name() == property)
            .map(|(_, value)| value.to_string())
    }

    fn issues(&self) -> Vec<Issue> {
        self.diagnostics.iter().map(|d| d.issue.clone()).collect()
    }
}

fn resolve_sheets(sheets: &[&str], tree: &str, environment: Environment) -> Outcome {
    let tree = Tree::parse(tree);
    let sheets: Vec<_> = sheets
        .iter()
        .map(|source| Arc::new(Stylesheet::parse("test.css", source)))
        .collect();
    let mut diagnostics: Vec<_> = sheets
        .iter()
        .flat_map(|sheet| sheet.diagnostics().to_vec())
        .collect();
    let stylist = Stylist::new(sheets);
    let mut resolver = Resolver::new(&stylist, environment);
    let mut styles: Vec<ComputedStyle> = Vec::new();
    for index in 0..tree.len() {
        let parent = tree.parent_of(index).map(|parent| &styles[parent]);
        let style = resolver.resolve(&tree.node(index), parent);
        styles.push(style);
    }
    diagnostics.extend_from_slice(resolver.diagnostics());
    Outcome {
        tree,
        styles,
        diagnostics,
    }
}

fn resolve(source: &str, tree: &str) -> Outcome {
    resolve_sheets(&[source], tree, ENVIRONMENT)
}

/// Resolves declarations on a single element with the id `x`.
fn declare(declarations: &str) -> Outcome {
    resolve(&format!("#x {{ {declarations} }}"), "html\n  div#x")
}
