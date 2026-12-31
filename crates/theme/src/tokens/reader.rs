use std::collections::{BTreeSet, HashSet};
use std::fmt::Display;

use css::{ComputedStyle, Environment, FromCss, Location};

/// Reads tokens from the variables that the cascade left on an element.
pub(crate) struct Reader<'a> {
    style: &'a ComputedStyle,
    environment: &'a Environment,
    pub(crate) names: BTreeSet<&'a str>,
    pub(crate) known: HashSet<Box<str>>,
    pub(crate) invalid: Vec<InvalidToken>,
}

pub(crate) struct InvalidToken {
    pub(crate) location: Location,
    pub(crate) variable: Box<str>,
    pub(crate) value: Box<str>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(style: &'a ComputedStyle, environment: &'a Environment) -> Self {
        Self {
            style,
            environment,
            names: style.variables().map(|(name, _)| name).collect(),
            known: HashSet::new(),
            invalid: Vec::new(),
        }
    }

    /// Leaves `token` alone when the variable has no value or one of the wrong type.
    pub(crate) fn read<T: FromCss + Display>(&mut self, variable: &str, token: &mut T) {
        if let Some(value) = self.value(variable) {
            *token = value;
        }
    }

    pub(crate) fn value<T: FromCss>(&mut self, variable: &str) -> Option<T> {
        let is_new = self.known.insert(variable.into());
        let text = self.style.variable(variable)?;
        let value = T::from_css(text, self.environment);
        if value.is_none()
            && is_new
            && let Some(location) = self.style.variable_location(variable)
        {
            self.invalid.push(InvalidToken {
                location: location.clone(),
                variable: variable.into(),
                value: text.into(),
            });
        }
        value
    }

    pub(crate) fn names_starting_with(&self, prefix: &'static str) -> Vec<&'a str> {
        self.names
            .range(prefix..)
            .take_while(|name| name.starts_with(prefix))
            .copied()
            .collect()
    }
}
