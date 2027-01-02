use std::sync::Arc;

use markdown::{Date, Value};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    DatabaseConfig, Entries, Environment, Evaluation, FilterOperator, GroupKey, IsoDay, Row,
    RowTemplate, View, ViewKind,
};
use crate::{
    BaseType, PropertyMap, ResolvedProperty, is_empty,
    resolved::{DATABASE_KEY, TAGS_KEY},
    value_list,
};

/// The place of a row in its [`Database`]. It stays the same until the row is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId(u32);

/// One row that was added, replaced or removed. Every [`Evaluation`] needs each change once.
#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub(super) row: RowId,
    pub(super) revision: u64,
}

/// The rows of one folder with the settings of its folder note.
#[derive(Debug)]
pub struct Database {
    config: DatabaseConfig,
    environment: Environment,
    rows: Vec<Option<Row>>,
    ids: FxHashMap<Arc<str>, RowId>,
    free: Vec<RowId>,
    uses: FxHashMap<String, KeyUse>,
    properties: Vec<ResolvedProperty>,
    revision: u64,
}

/// Where the rows have a value for a key. Rows are compared by id.
#[derive(Debug)]
struct KeyUse {
    rows: usize,
    first: RowId,
    /// The first row whose value is not empty. It gives the type of a key without a definition.
    first_filled: Option<RowId>,
}

impl RowId {
    pub(super) fn index(self) -> usize {
        self.0 as usize
    }

    fn at(index: usize) -> Self {
        Self(index as u32)
    }
}

impl Database {
    /// When two rows have the same path, the last one stays.
    pub fn new(
        config: DatabaseConfig,
        rows: impl IntoIterator<Item = Row>,
        environment: Environment,
    ) -> Self {
        let mut database = Self {
            config,
            environment,
            rows: Vec::new(),
            ids: FxHashMap::default(),
            free: Vec::new(),
            uses: FxHashMap::default(),
            properties: Vec::new(),
            revision: 0,
        };
        for row in rows {
            database.replace(row);
        }
        database.properties = database.resolve_properties();
        database
    }

    pub fn config(&self) -> &DatabaseConfig {
        &self.config
    }

    /// Replaces the settings. Views have to be evaluated again.
    pub fn set_config(&mut self, config: DatabaseConfig) {
        self.config = config;
        self.invalidate();
    }

    pub fn environment(&self) -> &Environment {
        &self.environment
    }

    /// Replaces the schema, the user, the day or the locale. Views have to be evaluated again.
    pub fn set_environment(&mut self, environment: Environment) {
        self.environment = environment;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.properties = self.resolve_properties();
        self.revision += 1;
    }

    /// The number of rows before any filter.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn row(&self, id: RowId) -> Option<&Row> {
        self.rows.get(id.index())?.as_ref()
    }

    pub fn id(&self, path: &str) -> Option<RowId> {
        self.ids.get(path).copied()
    }

    pub fn rows(&self) -> impl Iterator<Item = (RowId, &Row)> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| Some((RowId::at(index), row.as_ref()?)))
    }

    /// Adds a row, or replaces the one that has the same path.
    pub fn upsert(&mut self, row: Row) -> Change {
        let (id, moves_a_sample) = self.replace(row);
        self.record(id, moves_a_sample)
    }

    /// Returns nothing when there is no such row.
    pub fn remove(&mut self, path: &str) -> Option<Change> {
        let id = self.ids.remove(path)?;
        let row = self.rows[id.index()].take();
        self.free.push(id);
        let moves_a_sample = self.update_uses(id, row.as_ref());
        Some(self.record(id, moves_a_sample))
    }

    fn record(&mut self, row: RowId, moves_a_sample: bool) -> Change {
        if moves_a_sample {
            self.properties = self.resolve_properties();
        }
        self.revision += 1;
        Change {
            row,
            revision: self.revision,
        }
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the id, and whether the properties have to be resolved again.
    fn replace(&mut self, row: Row) -> (RowId, bool) {
        let id = self.ids.get(&row.path).copied().unwrap_or_else(|| {
            let id = self.free.pop().unwrap_or_else(|| {
                self.rows.push(None);
                RowId::at(self.rows.len() - 1)
            });
            self.ids.insert(row.path.clone(), id);
            id
        });
        let old = self.rows[id.index()].replace(row);
        (id, self.update_uses(id, old.as_ref()))
    }

    /// Counts the keys of a row again after it changed from `old`.
    fn update_uses(&mut self, id: RowId, old: Option<&Row>) -> bool {
        let new = self.rows[id.index()].as_ref();
        let mut moves_a_sample = false;
        let mut lost = Vec::new();
        for (key, value) in old.into_iter().flat_map(|row| row.properties.iter()) {
            let Some(use_) = self.uses.get_mut(key) else {
                continue;
            };
            let new_value = new.and_then(|row| row.properties.get(key));
            let is_sample = use_.first == id || use_.first_filled == Some(id);
            moves_a_sample |= is_sample;
            if new_value.is_none() {
                use_.rows -= 1;
            }
            let loses_the_key = new_value.is_none_or(is_empty) && !is_empty(value);
            if is_sample && (new_value.is_none() || loses_the_key) {
                lost.push(key);
            }
        }
        for (key, value) in new.into_iter().flat_map(|row| row.properties.iter()) {
            let is_new = old.is_none_or(|row| !row.properties.contains_key(key));
            let filled = (!is_empty(value)).then_some(id);
            match self.uses.get_mut(key) {
                None => {
                    moves_a_sample = true;
                    let use_ = KeyUse {
                        rows: 1,
                        first: id,
                        first_filled: filled,
                    };
                    self.uses.insert(key.to_owned(), use_);
                }
                Some(use_) => {
                    use_.rows += usize::from(is_new);
                    if id < use_.first {
                        use_.first = id;
                        moves_a_sample = true;
                    }
                    if filled.is_some() && use_.first_filled.is_none_or(|first| id < first) {
                        use_.first_filled = filled;
                        moves_a_sample = true;
                    }
                }
            }
        }
        for key in lost {
            let Some(use_) = self.uses.get_mut(key) else {
                continue;
            };
            if use_.rows == 0 {
                self.uses.remove(key);
                continue;
            }
            let next = |accepts: fn(&Value) -> bool| {
                (id.index()..self.rows.len()).map(RowId::at).find(|id| {
                    self.rows[id.index()]
                        .as_ref()
                        .and_then(|row| row.properties.get(key))
                        .is_some_and(accepts)
                })
            };
            if use_.first == id
                && let Some(first) = next(|_| true)
            {
                use_.first = first;
            }
            if use_.first_filled == Some(id) {
                use_.first_filled = next(|value| !is_empty(value));
            }
        }
        moves_a_sample
    }

    /// The properties that the rows or the settings use: first those of the schema in its order,
    /// then the others in the order in which the rows have them.
    fn resolve_properties(&self) -> Vec<ResolvedProperty> {
        let referenced: Vec<_> = self
            .config
            .views
            .iter()
            .flat_map(View::keys)
            .chain(
                self.config
                    .templates
                    .iter()
                    .flat_map(|template| template.properties.keys()),
            )
            .filter(|key| !key.starts_with('$'))
            .collect();
        let schema = self.environment.schema.properties();
        let is_used = |key: &str| {
            key != DATABASE_KEY && self.uses.contains_key(key) || referenced.contains(&key)
        };
        let mut properties: Vec<_> = schema
            .iter()
            .filter(|definition| is_used(definition.key.as_str()))
            .cloned()
            .map(ResolvedProperty::Defined)
            .collect();

        let mut observed: Vec<_> = self
            .uses
            .iter()
            .filter(|(key, _)| *key != DATABASE_KEY)
            .filter_map(|(key, use_)| {
                let row = self.row(use_.first)?;
                let position = row.properties.keys().position(|name| name == key)?;
                let sample = use_
                    .first_filled
                    .and_then(|id| self.row(id)?.properties.get(key));
                Some(((use_.first, position), key.as_str(), sample))
            })
            .collect();
        observed.sort_unstable_by_key(|(place, _, _)| *place);
        let unused = referenced.iter().map(|key| (*key, None));
        let mut seen: FxHashSet<_> = schema
            .iter()
            .map(|definition| definition.key.as_str())
            .collect();
        for (key, sample) in observed
            .into_iter()
            .map(|(_, key, sample)| (key, sample))
            .chain(unused)
        {
            if !seen.insert(key) {
                continue;
            }
            if key == TAGS_KEY {
                properties.push(ResolvedProperty::Tags);
                continue;
            }
            properties.push(match sample {
                Some(Value::Map(_)) => continue,
                Some(Value::List(_)) => ResolvedProperty::observe_list(key),
                sample => ResolvedProperty::observe(key, sample),
            });
        }
        properties
    }

    /// Every property that a view can show.
    pub fn properties(&self) -> &[ResolvedProperty] {
        &self.properties
    }

    pub fn property(&self, key: &str) -> Option<&ResolvedProperty> {
        self.properties
            .iter()
            .find(|property| property.key() == key)
    }

    /// The columns of a view in their order.
    pub fn columns(&self, view: &View) -> Vec<&ResolvedProperty> {
        if view.columns.is_empty() {
            return self.properties.iter().collect();
        }
        view.columns
            .iter()
            .filter_map(|key| self.property(key))
            .collect()
    }

    /// The settings for a preset. A view without columns shows what its notes have, and a preset
    /// has no notes, so each view names its columns.
    pub fn shared_config(&self) -> DatabaseConfig {
        let mut config = self.config.clone();
        for view in config.views.iter_mut() {
            let columns = self.columns(view).into_iter();
            view.columns = columns.map(|column| column.key().to_owned()).collect();
        }
        config
    }

    /// Tells whether only the app writes this key.
    pub fn is_read_only(&self, key: &str) -> bool {
        key.starts_with('$')
            || self
                .property(key)
                .and_then(|property| property.info(&self.environment.types))
                .is_some_and(|info| info.read_only)
    }

    /// The property that groups the rows. A board always has one, if the notes do.
    pub fn group_key<'a>(&'a self, view: &'a View) -> Option<&'a str> {
        let group = view.group.as_deref();
        if view.kind != ViewKind::Board || group.is_some_and(|key| self.property(key).is_some()) {
            return group;
        }
        self.first_of(BaseType::Select)
    }

    /// The property that gives a row its day in a calendar.
    pub fn date_key<'a>(&'a self, view: &'a View) -> Option<&'a str> {
        if view.kind != ViewKind::Calendar {
            return None;
        }
        let date = view.date.as_deref();
        let date = date.filter(|key| self.property(key).is_some());
        date.or_else(|| self.first_of(BaseType::Date))
    }

    fn first_of(&self, base: BaseType) -> Option<&str> {
        let types = &self.environment.types;
        let mut keys = self
            .properties
            .iter()
            .filter(|property| property.base(types) == base);
        let key = keys.find(|property| !self.is_read_only(property.key()))?;
        Some(key.key())
    }

    /// The select property that gives cards their color.
    pub fn accent(&self, view: &View) -> Option<&ResolvedProperty> {
        let is_select = |property: &&ResolvedProperty| {
            property.base(&self.environment.types) == BaseType::Select
        };
        self.group_key(view)
            .and_then(|key| self.property(key))
            .filter(is_select)
            .or_else(|| self.properties.iter().find(is_select))
    }

    /// The value that takes a row from one group of `property` to another. Of a list only the item
    /// for the group changes. Nothing means that the row loses the property.
    pub fn moved_value(
        &self,
        id: RowId,
        property: &ResolvedProperty,
        from: Option<&GroupKey>,
        to: &GroupKey,
    ) -> Option<Value> {
        let types = &self.environment.types;
        let holds_many = property.base(types) == BaseType::Tags
            || property
                .definition()
                .is_some_and(|definition| definition.holds_many(types));
        if !holds_many {
            return to.value();
        }
        let lower = |value: &Value| value.to_text().trim().to_lowercase();
        let [left, added] = [from.and_then(GroupKey::value), to.value()];
        let gone = [&left, &added].map(|value| value.as_ref().map(lower));
        let current = self.row(id)?.properties.get(property.key());
        let kept = value_list(current).iter();
        let kept = kept.filter(|item| !gone.contains(&Some(lower(item))));
        let items: Vec<_> = kept.cloned().chain(added).collect();
        (!items.is_empty()).then_some(Value::List(items))
    }

    /// The value of `key` that moves a row to a day. A time of the day stays.
    pub fn value_on_day(&self, id: RowId, key: &str, day: Date) -> Value {
        let row = self.row(id);
        let current = row.and_then(|row| value_list(row.properties.get(key)).first());
        let zone = &self.environment.time_zone;
        let moved = current.and_then(|value| IsoDay::time_on(value, day, zone));
        Value::String(moved.unwrap_or_else(|| day.to_string()))
    }

    /// The properties that a new row needs to appear in `group` of `view`, on top of those of
    /// its template.
    pub fn new_row_properties(
        &self,
        view: &View,
        group: Option<&GroupKey>,
        template: Option<&RowTemplate>,
    ) -> PropertyMap {
        let mut properties = template
            .map(|template| template.properties.clone())
            .unwrap_or_default();
        for filter in view.filters.iter() {
            if filter.operator == FilterOperator::Is
                && !self.is_read_only(&filter.key)
                && let Some(value) = self.environment.resolve(filter.value.as_ref())
                && !is_empty(&value)
            {
                properties.set(filter.key.as_str(), value);
            }
        }
        if let Some(key) = self.group_key(view).filter(|key| !self.is_read_only(key))
            && let Some(value) = group.and_then(GroupKey::value)
        {
            properties.set(key, value);
        }
        properties
    }

    /// Filters, sorts and groups the rows for the view with this id.
    pub fn evaluate(&self, view: &str, search: &str) -> Option<Evaluation> {
        Some(Evaluation::new(
            self,
            self.config.view(view)?.clone(),
            search,
        ))
    }

    /// The manual order of a view after a person drops one row right before or after another. The
    /// rows that a filter or a search hides keep their place. Returns nothing when a row is missing
    /// or the two are the same.
    pub fn moved_order(
        &self,
        view: &View,
        dragged: &str,
        target: &str,
        is_after: bool,
    ) -> Option<Vec<String>> {
        let title = |path: &str| Some(&self.row(self.id(path)?)?.title);
        let (dragged, target) = (title(dragged)?, title(target)?);
        let whole = View {
            filters: Entries::default(),
            ..view.clone()
        };
        let whole = Evaluation::new(self, whole, "");
        let rows = whole.rows().iter().filter_map(|id| self.row(*id));
        let mut titles: Vec<_> = rows
            .map(|row| row.title.clone())
            .filter(|title| title != dragged)
            .collect();
        let index = titles.iter().position(|title| title == target)?;
        titles.insert(index + usize::from(is_after), dragged.clone());
        Some(titles)
    }
}
