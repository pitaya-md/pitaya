mod font_face;
mod parsing;

use std::sync::Arc;

use crate::custom_property::{CustomValue, Template};
use crate::diagnostic::Position;
use crate::media::MediaQueryList;
use crate::property::{Assignments, Property};
use crate::selector::SelectorList;
use crate::url::urls_in;
use crate::{Diagnostic, Location, Url, Value};
pub use font_face::{FontFace, FontSource};
pub(crate) use parsing::parse_declaration_value;

#[derive(Debug)]
pub struct Stylesheet {
    pub(crate) name: Arc<str>,
    pub(crate) rules: Vec<StyleRule>,
    pub(crate) media: Vec<MediaRule>,
    pub(crate) layers: Vec<LayerName>,
    font_faces: Vec<FontFace>,
    diagnostics: Vec<Diagnostic>,
}

pub(crate) type LayerName = Vec<Box<str>>;

#[derive(Debug)]
pub(crate) struct MediaRule {
    pub(crate) queries: MediaQueryList,
    /// The enclosing `@media`, which comes earlier in the same list.
    pub(crate) parent: Option<usize>,
}

#[derive(Debug)]
pub(crate) struct StyleRule {
    pub(crate) selectors: SelectorList,
    pub(crate) declarations: Vec<Declaration>,
    pub(crate) media: Option<usize>,
    pub(crate) layer: LayerName,
}

#[derive(Debug)]
pub struct Declaration {
    pub(crate) kind: DeclarationKind,
    pub(crate) is_important: bool,
    pub(crate) position: Position,
}

#[derive(Debug)]
pub(crate) enum DeclarationKind {
    Custom {
        name: Arc<str>,
        value: CustomValue,
    },
    Property {
        property: Property,
        value: PropertyValue,
    },
}

#[derive(Debug)]
pub(crate) enum PropertyValue {
    Inherit,
    Initial,
    Unset,
    Resolved(Assignments),
    Deferred(Template),
}

impl Stylesheet {
    pub fn parse(name: &str, source: &str) -> Self {
        parsing::parse(name.into(), source)
    }

    /// Reads the declarations of a `style` attribute. The sheet has no selector, so it only applies
    /// to the element that [`crate::Resolver::resolve_styled`] is given it for.
    pub fn parse_style_attribute(name: &str, source: &str) -> Self {
        parsing::parse_style_attribute(name.into(), source)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// The fonts that the sheet brings, whatever `@media` they are in.
    pub fn font_faces(&self) -> &[FontFace] {
        &self.font_faces
    }

    pub fn declarations(&self) -> impl Iterator<Item = &Declaration> {
        self.rules.iter().flat_map(|rule| &rule.declarations)
    }

    pub fn location_of(&self, declaration: &Declaration) -> Location {
        declaration.position.in_sheet(&self.name)
    }
}

impl Declaration {
    pub fn name(&self) -> &str {
        match &self.kind {
            DeclarationKind::Custom { name, .. } => name,
            DeclarationKind::Property { property, .. } => property.name(),
        }
    }

    pub fn is_custom_property(&self) -> bool {
        matches!(self.kind, DeclarationKind::Custom { .. })
    }

    pub fn references(&self) -> Vec<&str> {
        let mut names = Vec::new();
        if let Some(template) = self.template() {
            template.each_reference(&mut |name| names.push(name.as_ref()));
        }
        names
    }

    /// The files that the declaration names, whether or not an element has it.
    pub fn urls(&self) -> Vec<Url> {
        if let DeclarationKind::Property {
            value: PropertyValue::Resolved(assignments),
            ..
        } = &self.kind
        {
            let urls = assignments.iter().filter_map(|(_, value)| match value {
                Value::Url(url) => Some(url.clone()),
                _ => None,
            });
            return urls.collect();
        }
        self.template()
            .map(|template| urls_in(template.text()))
            .unwrap_or_default()
    }

    /// `None` for a value that is resolved already.
    fn template(&self) -> Option<&Template> {
        match &self.kind {
            DeclarationKind::Custom {
                value: CustomValue::Template(template),
                ..
            }
            | DeclarationKind::Property {
                value: PropertyValue::Deferred(template),
                ..
            } => Some(template),
            _ => None,
        }
    }
}
