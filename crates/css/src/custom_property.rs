mod cycles;
mod template;

use std::sync::Arc;

use indexmap::IndexMap;
use rustc_hash::FxBuildHasher;

use crate::diagnostic::Position;
use crate::{Issue, Location};
pub(crate) use template::{Expansion, Template};

#[derive(Clone, Debug)]
pub(crate) enum CustomValue {
    Template(Template),
    Invalid,
    Inherit,
}

pub(crate) struct CustomDeclaration<'a> {
    pub(crate) name: &'a Arc<str>,
    pub(crate) value: &'a CustomValue,
    pub(crate) sheet: &'a Arc<str>,
    pub(crate) position: Position,
}

#[derive(Clone, Debug)]
pub(crate) struct CustomProperty {
    pub(crate) value: Arc<str>,
    pub(crate) location: Location,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CustomProperties {
    properties: IndexMap<Arc<str>, CustomProperty, FxBuildHasher>,
}

impl CustomProperties {
    pub(crate) fn get(&self, name: &str) -> Option<&CustomProperty> {
        self.properties.get(name)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &CustomProperty)> {
        self.properties
            .iter()
            .map(|(name, property)| (name.as_ref(), property))
    }

    /// Applies declarations with unique names on top of the inherited properties.
    pub(crate) fn inherit(
        &self,
        declarations: &[CustomDeclaration<'_>],
        mut report: impl FnMut(Location, Issue),
    ) -> Self {
        let mut resolved = self.clone();
        let mut expansion = Expansion::default();
        for component in cycles::dependency_order(declarations) {
            if let [index] = component.members[..]
                && !component.is_cyclic
            {
                let declaration = &declarations[index];
                let location = declaration.position.in_sheet(declaration.sheet);
                match resolved.expand(declaration, &mut expansion) {
                    Ok(Some(value)) => {
                        let property = CustomProperty { value, location };
                        resolved
                            .properties
                            .insert(declaration.name.clone(), property);
                    }
                    Ok(None) => {}
                    Err(issue) => {
                        resolved.properties.swap_remove(declaration.name);
                        if let Some(issue) = issue {
                            report(location, issue);
                        }
                    }
                }
                continue;
            }
            let mut members: Vec<_> = component
                .members
                .iter()
                .map(|index| &declarations[*index])
                .collect();
            members.sort_by_key(|declaration| declaration.name);
            let names: Vec<_> = members
                .iter()
                .map(|declaration| declaration.name.as_ref())
                .collect();
            let issue = Issue::VariableCycle(crate::diagnostic::excerpt(&names.join(", ")));
            for declaration in members {
                resolved.properties.swap_remove(declaration.name);
                report(
                    declaration.position.in_sheet(declaration.sheet),
                    issue.clone(),
                );
            }
        }
        resolved
    }

    /// Returns the value to set, `None` to keep the inherited one, or an error when the property
    /// has no value.
    fn expand(
        &self,
        declaration: &CustomDeclaration<'_>,
        expansion: &mut Expansion,
    ) -> Result<Option<Arc<str>>, Option<Issue>> {
        match declaration.value {
            CustomValue::Invalid => Err(None),
            CustomValue::Inherit => Ok(None),
            CustomValue::Template(template) => expansion
                .expand(template, self)
                .map(Some)
                .map_err(|error| Some(error.into_issue(declaration.name))),
        }
    }
}
