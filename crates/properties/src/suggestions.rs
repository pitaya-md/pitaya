use indexmap::IndexMap;
use markdown::Value;
use rustc_hash::FxBuildHasher;

use crate::{
    Collation, PropertyMap, ResolvedProperty, VaultSchema,
    resolved::{is_internal, is_scalar},
    text::trim,
};

/// How many notes use a property, and how often each value appears.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropertyUsage {
    pub notes: usize,
    pub values: IndexMap<String, usize, FxBuildHasher>,
}

/// Every property of a vault: those of the schema first, then those that only notes have.
#[derive(Clone, Debug, Default)]
pub struct SuggestionIndex {
    entries: IndexMap<String, (ResolvedProperty, PropertyUsage), FxBuildHasher>,
}

impl SuggestionIndex {
    pub fn build<'a>(
        schema: &VaultSchema,
        notes: impl IntoIterator<Item = &'a PropertyMap>,
    ) -> Self {
        let mut entries: IndexMap<_, _, _> = schema
            .properties()
            .iter()
            .map(|definition| {
                let property = ResolvedProperty::Defined(definition.clone());
                let key = definition.key.as_str().to_lowercase();
                (key, (property, PropertyUsage::default()))
            })
            .collect();
        for (key, value) in notes.into_iter().flat_map(PropertyMap::iter) {
            let folded = key.to_lowercase();
            if is_internal(&folded) || !(is_scalar(value) || entries.contains_key(&folded)) {
                continue;
            }
            let (_, usage) = entries.entry(folded).or_insert_with(|| {
                (
                    ResolvedProperty::observe(key, Some(value)),
                    PropertyUsage::default(),
                )
            });
            usage.count(value);
        }
        Self { entries }
    }

    /// The properties whose name or key looks like `query`, the best match first.
    pub fn suggest(&self, query: &str, collation: &Collation) -> Vec<&ResolvedProperty> {
        let query = trim(query).to_lowercase();
        let mut matches: Vec<_> = self
            .entries
            .values()
            .filter_map(|(property, usage)| {
                let score = score(&query, property.name()).max(score(&query, property.key()));
                (score > 0).then_some((score, usage.notes, property))
            })
            .collect();
        matches.sort_by(|left, right| {
            (right.0, right.1)
                .cmp(&(left.0, left.1))
                .then_with(|| collation.compare(left.2.name(), right.2.name()))
        });
        matches
            .into_iter()
            .map(|(_, _, property)| property)
            .collect()
    }

    /// Returns nothing for a key that neither the schema nor a note has.
    pub fn usage(&self, key: &str) -> Option<&PropertyUsage> {
        self.entries
            .get(&key.to_lowercase())
            .map(|(_, usage)| usage)
    }
}

impl PropertyUsage {
    fn count(&mut self, value: &Value) {
        self.notes += 1;
        let values = match value {
            Value::List(items) => items.as_slice(),
            value => std::slice::from_ref(value),
        };
        for value in values {
            if is_scalar(value) && *value != Value::Null {
                *self.values.entry(value.to_text().into_owned()).or_default() += 1;
            }
        }
    }
}

fn score(query: &str, candidate: &str) -> u8 {
    if query.is_empty() {
        return 1;
    }
    let candidate = candidate.to_lowercase();
    if candidate == query {
        return 100;
    }
    if candidate.starts_with(query) {
        return 75;
    }
    if candidate.contains(query) {
        return 50;
    }
    let mut rest = candidate.chars();
    let has_every_letter = query.chars().all(|letter| rest.any(|c| c == letter));
    if has_every_letter { 25 } else { 0 }
}
