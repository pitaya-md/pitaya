use std::{cmp::Ordering, sync::Arc};

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::{
    Database, Environment, IsoDay, Row, Sort, SortDirection,
    environment::{Comparable, is_checked},
    field::Field,
};
use crate::{BaseType, Collation, SortKey, value_list};

/// A sort that is ready to read many rows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RowSort {
    field: Field,
    /// The position of each select option.
    ranks: Option<FxHashMap<String, u32>>,
    direction: SortDirection,
}

/// What one sort reads from a row. All rows of a sort have the same kind.
#[derive(Clone, Debug, PartialEq)]
enum SortValue {
    Checked(bool),
    Rank(u32),
    Number(f64),
    Day(IsoDay),
    Text(SortKey),
}

/// The place of a row among the others.
#[derive(Clone, Debug)]
pub(super) struct RowKey {
    values: SmallVec<[Option<SortValue>; 1]>,
    /// The place that a person gave the row, or the end.
    manual: u32,
    title: SortKey,
    path: Arc<str>,
}

impl RowSort {
    pub(super) fn new(sort: &Sort, database: &Database) -> Self {
        let field = Field::new(&sort.key, database);
        let ranks = match &field {
            Field::Property {
                property: Some(property),
                base: BaseType::Select,
                ..
            } => property.definition().map(|definition| {
                let options = definition.sorted_options(&database.environment().collation);
                (0..)
                    .zip(options)
                    .map(|(rank, option)| (option.id.to_string(), rank))
                    .collect()
            }),
            _ => None,
        };
        Self {
            field,
            ranks,
            direction: sort.direction,
        }
    }

    fn read(&self, row: &Row, environment: &Environment) -> Option<SortValue> {
        let base = self.field.base();
        self.field.with(row, |value| {
            let values = value_list(value);
            let first = values.first()?;
            if let Some(ranks) = &self.ranks {
                let last = u32::try_from(ranks.len()).unwrap_or(u32::MAX);
                let rank =
                    |value: &markdown::Value| ranks.get(&*value.to_text()).copied().unwrap_or(last);
                return values.iter().map(rank).min().map(SortValue::Rank);
            }
            if base == BaseType::Checkbox {
                return Some(SortValue::Checked(is_checked(Some(first))));
            }
            Some(
                match Comparable::read(first, base, &environment.time_zone)? {
                    Comparable::Number(number) => SortValue::Number(number),
                    Comparable::Day(day) => SortValue::Day(day),
                    Comparable::Text(text) => {
                        SortValue::Text(environment.collation.natural_key(&text))
                    }
                },
            )
        })
    }
}

impl SortValue {
    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Checked(left), Self::Checked(right)) => left.cmp(right),
            (Self::Rank(left), Self::Rank(right)) => left.cmp(right),
            (Self::Number(left), Self::Number(right)) => {
                left.partial_cmp(right).unwrap_or(Ordering::Equal)
            }
            (Self::Day(left), Self::Day(right)) => left.cmp(right),
            (Self::Text(left), Self::Text(right)) => left.cmp(right),
            _ => Ordering::Equal,
        }
    }
}

impl RowKey {
    pub(super) fn new(
        row: &Row,
        sorts: &[RowSort],
        manual: &FxHashMap<String, u32>,
        environment: &Environment,
    ) -> Self {
        Self {
            values: sorts
                .iter()
                .map(|sort| sort.read(row, environment))
                .collect(),
            manual: manual.get(&row.title).copied().unwrap_or(u32::MAX),
            title: environment.collation.natural_key(&row.title),
            path: row.path.clone(),
        }
    }

    /// Rows without a value come last in both directions.
    pub(super) fn compare(
        &self,
        other: &Self,
        sorts: &[RowSort],
        collation: &Collation,
    ) -> Ordering {
        for ((left, right), sort) in self.values.iter().zip(&other.values).zip(sorts) {
            let order = match (left, right) {
                (Some(left), Some(right)) => match sort.direction {
                    SortDirection::Ascending => left.compare(right),
                    SortDirection::Descending => right.compare(left),
                },
                (left, right) => right.is_some().cmp(&left.is_some()),
            };
            if order.is_ne() {
                return order;
            }
        }
        self.manual
            .cmp(&other.manual)
            .then_with(|| self.title.cmp(&other.title))
            .then_with(|| collation.compare(&self.path, &other.path))
            .then_with(|| self.path.cmp(&other.path))
    }
}

/// The manual order after a person drops one row before or after another. Returns nothing when a row is
/// missing or the two are the same.
pub fn reorder_titles(
    rows: &[&Row],
    dragged: &str,
    target: &str,
    is_after: bool,
) -> Option<Vec<String>> {
    let title = |path: &str| {
        rows.iter()
            .find(|row| *row.path == *path)
            .map(|row| &row.title)
    };
    let (dragged, target) = (title(dragged)?, title(target)?);
    let mut titles: Vec<_> = rows
        .iter()
        .map(|row| row.title.clone())
        .filter(|title| title != dragged)
        .collect();
    let index = titles.iter().position(|title| title == target)?;
    titles.insert(index + usize::from(is_after), dragged.clone());
    Some(titles)
}
