use std::{cmp::Ordering, collections::BTreeMap, mem};

use markdown::Value;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::{
    Change, Database, IsoDay, Row, RowId, View,
    environment::{Comparable, is_checked},
    filter::{RowFilter, Search},
    sort::{RowKey, RowSort},
};
use crate::{BaseType, Collation, PropertyOption, SortKey, value_list};

/// What the rows of a group have in common.
#[derive(Clone, Debug, PartialEq)]
pub enum GroupKey {
    /// The only group of a view that does not group its rows.
    All,
    Option(PropertyOption),
    Checked(bool),
    Value {
        /// Lower case text that is the same for all rows of the group.
        key: String,
        /// The value as the first row of the group has it.
        value: Value,
    },
    NoValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub key: GroupKey,
    pub rows: Vec<RowId>,
}

/// The rows of one view after its filters, in order and in groups.
#[derive(Clone, Debug)]
pub struct Evaluation {
    view: View,
    plan: Plan,
    manual: FxHashMap<String, u32>,
    revision: u64,
    /// The rows that match, by id.
    entries: Vec<Option<Entry>>,
    rows: Vec<RowId>,
    groups: Vec<Group>,
    /// The keys of the groups of values, which come before the last group.
    value_keys: Vec<ValueKey>,
    days: BTreeMap<IsoDay, Vec<RowId>>,
    undated: Vec<RowId>,
}

/// The view with everything that it takes from the schema and the other rows.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    filters: Vec<RowFilter>,
    search: Search,
    sorts: Vec<RowSort>,
    grouping: Grouping,
    /// The property that gives a row its day in a calendar.
    date: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Grouping {
    None,
    Options {
        key: String,
        options: Vec<PropertyOption>,
    },
    Checkbox {
        key: String,
    },
    Values {
        key: String,
        base: BaseType,
    },
}

#[derive(Clone, Debug)]
struct Entry {
    key: RowKey,
    /// Empty when the row has no value for the group.
    groups: SmallVec<[Member; 1]>,
    day: Option<IsoDay>,
}

#[derive(Clone, Debug, PartialEq)]
enum Member {
    /// The index of a group that exists without rows.
    Fixed(usize),
    Value(ValueKey),
}

/// Orders the groups of values as a person expects.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct ValueKey {
    order: SortKey,
    text: String,
}

impl GroupKey {
    /// The name of a group that is not a value of the notes has to come from the interface.
    pub fn label(&self) -> Option<String> {
        match self {
            Self::Option(option) => Some(option.label.to_string()),
            Self::Value { value, .. } => Some(value.to_text().into_owned()),
            Self::All | Self::Checked(_) | Self::NoValue => None,
        }
    }

    /// The value that a row needs to be in the group.
    pub fn value(&self) -> Option<Value> {
        match self {
            Self::Option(option) => Some(Value::String(option.id.to_string())),
            Self::Checked(value) => Some(Value::Bool(*value)),
            Self::Value { value, .. } => Some(value.clone()),
            Self::All | Self::NoValue => None,
        }
    }
}

impl Plan {
    fn new(database: &Database, view: &View, search: Search) -> Self {
        Self {
            filters: view
                .filters
                .iter()
                .map(|filter| RowFilter::new(filter, database))
                .collect(),
            search,
            sorts: view
                .sort
                .iter()
                .map(|sort| RowSort::new(sort, database))
                .collect(),
            grouping: Grouping::new(database.group_key(view), database),
            date: database.date_key(view).map(str::to_owned),
        }
    }

    /// Reads everything that the view needs from a row that matches.
    fn read(
        &self,
        row: &Row,
        manual: &FxHashMap<String, u32>,
        database: &Database,
    ) -> Option<Entry> {
        let environment = database.environment();
        let matches = self
            .filters
            .iter()
            .all(|filter| filter.matches(row, environment))
            && self.search.matches(row);
        if !matches {
            return None;
        }
        let day = self
            .date
            .as_deref()
            .and_then(|key| value_list(row.properties.get(key)).first())
            .and_then(|value| IsoDay::read(value, &environment.time_zone));
        Some(Entry {
            key: RowKey::new(row, &self.sorts, manual, environment),
            groups: self.grouping.members(row, database),
            day,
        })
    }
}

impl Grouping {
    fn new(key: Option<&str>, database: &Database) -> Self {
        let Some(property) = key.and_then(|key| database.property(key)) else {
            return Self::None;
        };
        let key = property.key().to_owned();
        match (
            property.base(&database.environment().types),
            property.definition(),
        ) {
            (BaseType::Select, Some(definition)) => {
                let options = definition.sorted_options(&database.environment().collation);
                Self::Options {
                    key,
                    options: options.into_iter().cloned().collect(),
                }
            }
            (BaseType::Checkbox, _) => Self::Checkbox { key },
            (base, _) => Self::Values { key, base },
        }
    }

    /// The groups that exist even without rows, except the last one of a list or of values.
    fn fixed_groups(&self) -> Vec<Group> {
        let keys = match self {
            Self::None => vec![GroupKey::All],
            Self::Options { options, .. } => {
                options.iter().cloned().map(GroupKey::Option).collect()
            }
            Self::Checkbox { .. } => vec![GroupKey::Checked(true), GroupKey::Checked(false)],
            Self::Values { .. } => Vec::new(),
        };
        keys.into_iter()
            .map(|key| Group {
                key,
                rows: Vec::new(),
            })
            .collect()
    }

    fn members(&self, row: &Row, database: &Database) -> SmallVec<[Member; 1]> {
        let mut members = SmallVec::new();
        let mut add = |member| {
            if !members.contains(&member) {
                members.push(member);
            }
        };
        match self {
            Self::None => add(Member::Fixed(0)),
            Self::Checkbox { key } => {
                add(Member::Fixed(usize::from(!is_checked(
                    row.properties.get(key),
                ))));
            }
            Self::Options { key, options } => {
                for value in value_list(row.properties.get(key)) {
                    let id = value.to_text();
                    let index = options.iter().position(|option| option.id.as_str() == id);
                    if let Some(index) = index {
                        add(Member::Fixed(index));
                    }
                }
            }
            Self::Values { key, base } => {
                let environment = database.environment();
                let time_zone = &environment.time_zone;
                for value in Comparable::read_all(row.properties.get(key), *base, time_zone) {
                    add(Member::Value(ValueKey::new(
                        value.into_text(),
                        &environment.collation,
                    )));
                }
            }
        }
        members
    }

    /// The first value of the row that belongs to the group `text`.
    fn value(&self, row: &Row, text: &str, database: &Database) -> Option<Value> {
        let Self::Values { key, base } = self else {
            return None;
        };
        let time_zone = &database.environment().time_zone;
        value_list(row.properties.get(key))
            .iter()
            .find(|value| {
                Comparable::read(value, *base, time_zone)
                    .is_some_and(|value| value.into_text() == text)
            })
            .cloned()
    }

    /// The key of a group that has at least one row.
    fn value_group(&self, database: &Database, text: &str, rows: &[RowId]) -> GroupKey {
        let value = rows
            .first()
            .and_then(|id| self.value(database.row(*id)?, text, database));
        GroupKey::Value {
            key: text.to_owned(),
            value: value.unwrap_or(Value::Null),
        }
    }

    fn has_rest(&self) -> bool {
        matches!(self, Self::Options { .. } | Self::Values { .. })
    }
}

impl ValueKey {
    fn new(text: String, collation: &Collation) -> Self {
        Self {
            order: collation.natural_key(&text),
            text,
        }
    }
}

impl Evaluation {
    pub(super) fn new(database: &Database, view: View, search: &str) -> Self {
        let plan = Plan::new(database, &view, Search::new(search));
        let manual = (0..)
            .zip(&view.order)
            .map(|(place, title)| (title.clone(), place))
            .collect();
        let mut evaluation = Self {
            view,
            plan,
            manual,
            revision: 0,
            entries: Vec::new(),
            rows: Vec::new(),
            groups: Vec::new(),
            value_keys: Vec::new(),
            days: BTreeMap::new(),
            undated: Vec::new(),
        };
        evaluation.evaluate(database);
        evaluation
    }

    fn evaluate(&mut self, database: &Database) {
        self.revision = database.revision();
        self.entries.clear();
        self.rows.clear();
        for (id, row) in database.rows() {
            let entry = self.plan.read(row, &self.manual, database);
            if entry.is_some() {
                self.rows.push(id);
            }
            self.entries.resize_with(id.index(), || None);
            self.entries.push(entry);
        }
        let order = Order {
            entries: &self.entries,
            sorts: &self.plan.sorts,
            collation: &database.environment().collation,
        };
        self.rows
            .sort_unstable_by(|left, right| order.compare(*left, *right));
        self.collect_groups(database);
        self.collect_days();
    }

    fn collect_groups(&mut self, database: &Database) {
        let mut groups = self.plan.grouping.fixed_groups();
        let mut rest = Vec::new();
        let mut values: FxHashMap<&ValueKey, Vec<RowId>> = FxHashMap::default();
        for id in &self.rows {
            let Some(entry) = &self.entries[id.index()] else {
                continue;
            };
            if entry.groups.is_empty() {
                rest.push(*id);
            }
            for member in &entry.groups {
                match member {
                    Member::Fixed(index) => groups[*index].rows.push(*id),
                    Member::Value(key) => values.entry(key).or_default().push(*id),
                }
            }
        }
        let mut values: Vec<_> = values.into_iter().collect();
        values.sort_unstable_by_key(|(key, _)| *key);
        self.value_keys = values.iter().map(|(key, _)| (*key).clone()).collect();
        for (key, rows) in values {
            groups.push(Group {
                key: self.plan.grouping.value_group(database, &key.text, &rows),
                rows,
            });
        }
        if self.plan.grouping.has_rest() {
            groups.push(Group {
                key: GroupKey::NoValue,
                rows: rest,
            });
        }
        self.groups = groups;
    }

    fn collect_days(&mut self) {
        self.days.clear();
        self.undated.clear();
        if self.plan.date.is_none() {
            return;
        }
        for id in &self.rows {
            match self.entries[id.index()]
                .as_ref()
                .and_then(|entry| entry.day)
            {
                Some(day) => self.days.entry(day).or_default().push(*id),
                None => self.undated.push(*id),
            }
        }
    }

    /// Brings the result up to date after one row changed.
    ///
    /// Only that row is read again, unless it changes a type or the groups that the view uses.
    /// Apply every change in the order in which the database returned it. After a change to the
    /// settings or the environment, call [`Database::evaluate`] instead.
    pub fn apply(&mut self, database: &Database, change: &Change) {
        if change.revision <= self.revision {
            return;
        }
        let plan = Plan::new(database, &self.view, self.plan.search.clone());
        if change.revision != self.revision + 1 || plan != self.plan {
            self.plan = plan;
            self.evaluate(database);
            return;
        }
        self.revision = change.revision;
        let id = change.row;
        self.place(database, id, remove);
        let entry = database
            .row(id)
            .and_then(|row| self.plan.read(row, &self.manual, database));
        if self.entries.len() <= id.index() {
            self.entries.resize_with(id.index() + 1, || None);
        }
        self.entries[id.index()] = entry;
        self.place(database, id, insert);
    }

    /// Runs `change` on every list that has the row, as its current entry says.
    fn place(&mut self, database: &Database, id: RowId, change: ChangeList) {
        let Some(Some(entry)) = self.entries.get(id.index()) else {
            return;
        };
        let entry = entry.clone();
        let order = Order {
            entries: &self.entries,
            sorts: &self.plan.sorts,
            collation: &database.environment().collation,
        };
        let run = |rows: &mut Vec<RowId>| change(rows, id, &order);
        run(&mut self.rows);
        if self.plan.date.is_some() {
            match entry.day {
                Some(day) => {
                    let rows = self.days.entry(day).or_default();
                    run(rows);
                    if rows.is_empty() {
                        self.days.remove(&day);
                    }
                }
                None => {
                    run(&mut self.undated);
                }
            }
        }
        if entry.groups.is_empty()
            && let Some(rest) = self.groups.last_mut()
        {
            run(&mut rest.rows);
        }
        for member in entry.groups {
            let key = match member {
                Member::Fixed(index) => {
                    run(&mut self.groups[index].rows);
                    continue;
                }
                Member::Value(key) => key,
            };
            let at = match self.value_keys.binary_search(&key) {
                Ok(at) => at,
                Err(at) => {
                    let group = Group {
                        key: GroupKey::NoValue,
                        rows: Vec::new(),
                    };
                    self.groups.insert(at, group);
                    self.value_keys.insert(at, key.clone());
                    at
                }
            };
            let group = &mut self.groups[at];
            let changes_the_first_row = run(&mut group.rows) == Some(0);
            if group.rows.is_empty() {
                self.groups.remove(at);
                self.value_keys.remove(at);
            } else if changes_the_first_row {
                group.key = self
                    .plan
                    .grouping
                    .value_group(database, &key.text, &group.rows);
            }
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// The rows that match, in order.
    pub fn rows(&self) -> &[RowId] {
        &self.rows
    }

    /// The groups in order. A row with many values is in many groups.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// Each row once, in the order in which the groups show it first.
    pub fn rows_by_group(&self) -> Vec<RowId> {
        let mut seen = vec![false; self.entries.len()];
        let rows = self
            .groups
            .iter()
            .flat_map(|group| group.rows.iter().copied());
        rows.filter(|row| !mem::replace(&mut seen[row.index()], true))
            .collect()
    }

    /// The rows of a calendar by day.
    pub fn days(&self) -> &BTreeMap<IsoDay, Vec<RowId>> {
        &self.days
    }

    /// The rows of a calendar that have no day.
    pub fn undated(&self) -> &[RowId] {
        &self.undated
    }
}

struct Order<'a> {
    entries: &'a [Option<Entry>],
    sorts: &'a [RowSort],
    collation: &'a Collation,
}

impl Order<'_> {
    fn compare(&self, left: RowId, right: RowId) -> Ordering {
        let entry = |id: RowId| self.entries.get(id.index())?.as_ref();
        match (entry(left), entry(right)) {
            (Some(left), Some(right)) => left.key.compare(&right.key, self.sorts, self.collation),
            _ => Ordering::Equal,
        }
    }
}

/// Changes a sorted list and returns the place of the row in it.
type ChangeList = fn(&mut Vec<RowId>, RowId, &Order<'_>) -> Option<usize>;

fn find(rows: &[RowId], id: RowId, order: &Order<'_>) -> Result<usize, usize> {
    rows.binary_search_by(|other| order.compare(*other, id))
}

fn insert(rows: &mut Vec<RowId>, id: RowId, order: &Order<'_>) -> Option<usize> {
    let index = find(rows, id, order).unwrap_or_else(|index| index);
    rows.insert(index, id);
    Some(index)
}

fn remove(rows: &mut Vec<RowId>, id: RowId, order: &Order<'_>) -> Option<usize> {
    let index = find(rows, id, order).ok()?;
    rows.remove(index);
    Some(index)
}
