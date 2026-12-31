use markdown::Value;

use super::{
    Database, Environment, Filter, FilterOperator, Row,
    environment::{Comparable, is_checked},
    field::Field,
};
use crate::{BaseType, resolved::DATABASE_KEY, value_list};

/// A filter that is ready to test many rows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RowFilter {
    field: Field,
    test: Test,
}

#[derive(Clone, Debug, PartialEq)]
enum Test {
    Always,
    Never,
    Checked(bool),
    HasValue(bool),
    AnyOf {
        targets: Vec<Comparable>,
        expected: bool,
    },
    ContainsAll(Vec<String>),
    ContainsNone(Vec<String>),
    Compare {
        operator: FilterOperator,
        target: Comparable,
    },
}

impl RowFilter {
    pub(super) fn new(filter: &Filter, database: &Database) -> Self {
        let field = Field::new(&filter.key, database);
        let test = Test::new(filter, field.base(), database.environment());
        Self { field, test }
    }

    pub(super) fn matches(&self, row: &Row, environment: &Environment) -> bool {
        let base = self.field.base();
        self.field.with(row, |value| {
            let mut values = Comparable::read_all(value, base, &environment.time_zone);
            match &self.test {
                Test::Always => true,
                Test::Never => false,
                Test::Checked(expected) => is_checked(value) == *expected,
                Test::HasValue(expected) => values.next().is_some() == *expected,
                Test::AnyOf { targets, expected } => {
                    values.any(|value| targets.contains(&value)) == *expected
                }
                Test::ContainsAll(needles) => values
                    .map(Comparable::into_text)
                    .any(|text| needles.iter().all(|needle| text.contains(needle.as_str()))),
                Test::ContainsNone(needles) => !values
                    .map(Comparable::into_text)
                    .any(|text| needles.iter().any(|needle| text.contains(needle.as_str()))),
                Test::Compare { operator, target } => values.any(|value| {
                    let order = match (&value, target) {
                        (Comparable::Number(value), Comparable::Number(target)) => {
                            value.partial_cmp(target)
                        }
                        (Comparable::Day(value), Comparable::Day(target)) => {
                            Some(value.cmp(target))
                        }
                        (Comparable::Text(value), Comparable::Text(target)) => {
                            Some(environment.collation.compare_natural(value, target))
                        }
                        _ => None,
                    };
                    let Some(order) = order else {
                        return false;
                    };
                    match operator {
                        FilterOperator::Greater => order.is_gt(),
                        FilterOperator::GreaterOrEqual => order.is_ge(),
                        FilterOperator::Less => order.is_lt(),
                        _ => order.is_le(),
                    }
                }),
            }
        })
    }
}

impl Test {
    fn new(filter: &Filter, base: BaseType, environment: &Environment) -> Self {
        let value = environment.resolve(filter.value.as_ref());
        if base == BaseType::Checkbox {
            return Self::Checked(value == Some(Value::Bool(true)));
        }
        let Some(value) = value else {
            return match filter.operator {
                FilterOperator::IsNot | FilterOperator::NotContains => Self::Always,
                _ => Self::Never,
            };
        };
        let mut targets = Comparable::read_all(Some(&value), base, &environment.time_zone);
        match filter.operator {
            FilterOperator::IsEmpty => return Self::HasValue(false),
            FilterOperator::IsNotEmpty => return Self::HasValue(true),
            FilterOperator::Is
            | FilterOperator::IsNot
            | FilterOperator::Contains
            | FilterOperator::NotContains => {}
            operator => {
                return targets
                    .next()
                    .map_or(Self::Always, |target| Self::Compare { operator, target });
            }
        }
        let targets: Vec<_> = targets.collect();
        if targets.is_empty() {
            return Self::Always;
        }
        let needles =
            |targets: Vec<Comparable>| targets.into_iter().map(Comparable::into_text).collect();
        match filter.operator {
            FilterOperator::Contains => Self::ContainsAll(needles(targets)),
            FilterOperator::NotContains => Self::ContainsNone(needles(targets)),
            operator => Self::AnyOf {
                targets,
                expected: operator == FilterOperator::Is,
            },
        }
    }
}

/// The words that a person searches for. A row matches when it has all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Search(Vec<String>);

impl Search {
    pub(super) fn new(text: &str) -> Self {
        Self(
            text.to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        )
    }

    pub(super) fn matches(&self, row: &Row) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let mut haystack = format!("{}\n{}", row.title, row.excerpt);
        for (key, value) in row.properties.iter() {
            if key != DATABASE_KEY {
                for value in value_list(Some(value)) {
                    haystack.push('\n');
                    haystack.push_str(&value.to_text());
                }
            }
        }
        let haystack = haystack.to_lowercase();
        self.0.iter().all(|word| haystack.contains(word.as_str()))
    }
}
