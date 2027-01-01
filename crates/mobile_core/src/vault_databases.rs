use std::sync::Arc;

use jiff::{Timestamp, civil, tz::TimeZone};
use markdown::{Date, Frontmatter, PropertyChange, Value, patch_frontmatter};
use notes_index::{Note, NoteFile, Snapshot};
use properties::{
    Actor, Authors, BaseType, Collation, Device, Factory, Person, PropertyMap, PropertyOption,
    PropertyTypes, ResolvedProperty, SchemaError, VaultSchema,
    database::{
        BuiltPreset, Database, DatabaseConfig, DatabaseNote, EDITED_KEY, Environment, Evaluation,
        Filter, FilterOperator, Group, GroupKey, IsoDay, Preset, PresetNote, Row, RowId,
        SortDirection, TITLE_KEY, View, ViewKind, change_settings, database_note_path, is_row_path,
        new_row_text, row_title, shared_values,
    },
    from_json, to_json, value_list,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use uuid::Uuid;
use vault::{FileName, StatePath, VaultPath};

use crate::{
    CoreError, OpenVault, Problem,
    error::json,
    open_vault::{milliseconds, parse},
};

const DATABASE: &str = "database";
const SCHEMA: &str = "schema/properties.json";
const NEW_ROW: &str = "Untitled.md";
const MOST_EXAMPLES: usize = 3;
const MOST_HEADINGS: usize = 3;
const ME: &str = "$me";
const TODAY: &str = "$today";

#[derive(Serialize)]
struct DatabaseFolder {
    folder: String,
    /// The note that has its views.
    note: String,
}

/// A folder with notes and without views.
#[derive(Serialize)]
struct PlainFolder {
    folder: String,
    notes: usize,
    /// How many different properties its notes have.
    properties: usize,
}

/// What the phone knows and the files do not.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reader {
    /// The day on the clock of the phone.
    today: String,
    /// Such as `America/Sao_Paulo`.
    time_zone: String,
    /// Such as `pt-BR`.
    locale: String,
    user: Option<String>,
    device: String,
    members: Vec<Named>,
    devices: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    id: String,
    label: String,
}

/// A database as one of its views shows it. Rows are named by their place in `rows`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    views: Vec<ViewName>,
    view: ViewName,
    sort: Option<SortKey>,
    sort_choices: Vec<SortChoice>,
    /// The property that groups the rows.
    group: Option<String>,
    group_choices: Vec<PropertyName>,
    /// The filters that the view has, and those that the phone offers.
    filters: Vec<ShownFilter>,
    properties: Vec<PropertyName>,
    columns: Vec<Column>,
    /// What a tap in the menu of a row changes.
    status: Option<Status>,
    groups: Vec<ShownGroup>,
    rows: Vec<ShownRow>,
    /// Only a calendar has days.
    days: Vec<ShownDay>,
    undated: Vec<usize>,
    templates: Vec<TemplateName>,
}

#[derive(Serialize)]
struct ViewName {
    id: String,
    name: String,
    kind: &'static str,
}

#[derive(Clone, Serialize)]
struct PropertyName {
    key: String,
    name: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SortKey {
    key: String,
    is_descending: bool,
}

#[derive(Serialize)]
struct SortChoice {
    label: String,
    sort: SortKey,
}

#[derive(Serialize, Deserialize)]
struct FilterText {
    key: String,
    op: String,
    value: Json,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownFilter {
    label: String,
    is_on: bool,
    filter: FilterText,
}

#[derive(Serialize)]
struct Column {
    key: String,
    name: String,
    /// `status`, or the base type.
    kind: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Choice {
    id: String,
    label: String,
    color: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    key: String,
    holds_many: bool,
    choices: Vec<Choice>,
}

#[derive(Serialize)]
struct ShownGroup {
    /// Names the group when a row is added to it.
    id: String,
    label: String,
    option: Option<Choice>,
    person: Option<String>,
    rows: Vec<usize>,
}

#[derive(Serialize)]
struct ShownRow {
    path: String,
    title: String,
    excerpt: String,
    /// One for each column.
    cells: Vec<Cell>,
    status: Option<Choice>,
    owner: Option<String>,
    due: Option<Due>,
}

#[derive(Serialize)]
struct ShownDay {
    day: String,
    rows: Vec<usize>,
}

#[derive(Serialize)]
struct TemplateName {
    id: String,
    name: String,
    /// The first headings of its text.
    headings: String,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Cell {
    Empty,
    Option(Choice),
    Person(String),
    Due(Due),
    Tags(String),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Due {
    label: String,
    tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Tone {
    Late,
    Soon,
    Plain,
}

/// A change of the settings in the text of a folder note.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
enum SettingsChange {
    /// Makes the note a database, if it is not one.
    Start,
    AddView {
        kind: String,
        /// The view that shows. A new board keeps its groups.
        from: String,
    },
    DuplicateView {
        view: String,
    },
    RenameView {
        view: String,
        name: String,
    },
    RemoveView {
        view: String,
    },
    Sort {
        view: String,
        sort: Option<SortKey>,
    },
    Group {
        view: String,
        key: Option<String>,
    },
    Filter {
        view: String,
        filter: FilterText,
        is_on: bool,
    },
    Columns {
        view: String,
        keys: Vec<String>,
    },
    /// `text` is what [`OpenVault::row_template`] returns.
    AddTemplate {
        name: String,
        text: String,
    },
    /// Keeps the place of a row whose note has a new path.
    RenameRow {
        from: String,
        to: String,
    },
}

#[derive(Serialize)]
struct ChangedSettings {
    text: String,
    /// The view that was added.
    view: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PresetCard {
    id: String,
    name: String,
    hint: String,
    sample_count: usize,
    property_count: usize,
    /// The preset itself, for [`OpenVault::create_database`].
    text: String,
}

#[derive(Serialize)]
struct CreatedDatabase {
    folder: String,
    files: Vec<String>,
    /// Whether the properties of the vault are others now.
    schema: bool,
}

/// The properties that the phone gives a meaning.
#[derive(Default)]
struct Roles {
    status: Option<ResolvedProperty>,
    /// The option of `status` that says that a row is done.
    done: Option<String>,
    owner: Option<String>,
    date: Option<String>,
}

/// The whole file, so that a change keeps what a newer version wrote.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct StoredSchema(Json);

impl Default for StoredSchema {
    fn default() -> Self {
        Self(serde_json::json!({ "version": 1, "properties": [] }))
    }
}

impl StoredSchema {
    fn read(&self) -> Result<VaultSchema, SchemaError> {
        VaultSchema::parse(&self.0.to_string(), &PropertyTypes::default())
    }
}

struct Reading<'a> {
    database: &'a Database,
    authors: &'a Authors,
    roles: Roles,
    today: civil::Date,
}

fn failed(error: impl std::error::Error) -> CoreError {
    CoreError::new(Problem::Other, &error)
}

fn refused(reason: &str) -> CoreError {
    CoreError::Failed {
        problem: Problem::Other,
        reason: reason.to_owned(),
    }
}

fn read<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, CoreError> {
    serde_json::from_str(text).map_err(failed)
}

fn is_database(note: &Note) -> bool {
    note.properties().contains_key(DATABASE)
}

fn databases_in(notes: &Snapshot) -> impl Iterator<Item = DatabaseFolder> + '_ {
    notes.notes().filter_map(|(path, note)| {
        let folder = path.parent().filter(|folder| !folder.is_root())?;
        let is_page = path.as_str() == database_note_path(folder.as_str());
        (is_page && is_database(note)).then(|| DatabaseFolder {
            folder: folder.as_str().to_owned(),
            note: path.as_str().to_owned(),
        })
    })
}

fn rows_of<'a>(
    notes: &'a Snapshot,
    folder: &'a VaultPath,
) -> impl Iterator<Item = NoteFile<'a>> + use<'a> {
    let files = notes.notes_in(folder);
    files.filter(|file| is_row_path(file.path.as_str(), folder.as_str()))
}

fn row_of(file: &NoteFile<'_>) -> Row {
    Row::new(
        file.path.as_str().into(),
        file.note.properties().clone(),
        file.note.excerpt().to_owned(),
        milliseconds(file.modified) as i64,
        file.size,
    )
}

fn body_of(source: &str) -> &str {
    &source[Frontmatter::read(source).map_or(0, |block| block.range().end)..]
}

fn choice(option: &PropertyOption) -> Choice {
    Choice {
        id: option.id.to_string(),
        label: option.label.to_string(),
        color: option.color.to_string(),
    }
}

/// The option of a value. An id that the property does not have shows as it is.
fn option_of(property: &ResolvedProperty, value: &Value) -> Choice {
    let id = value.to_text();
    let known = property
        .definition()
        .and_then(|definition| definition.option(&id));
    known.map(choice).unwrap_or_else(|| Choice {
        id: id.to_string(),
        label: id.to_string(),
        color: "gray".to_owned(),
    })
}

fn group_id(key: &GroupKey) -> String {
    match key {
        GroupKey::All => String::new(),
        GroupKey::Option(option) => option.id.to_string(),
        GroupKey::Checked(is_on) => is_on.to_string(),
        GroupKey::Value { key, .. } => format!("={key}"),
        GroupKey::NoValue => "-".to_owned(),
    }
}

fn day_of(date: Date) -> Option<civil::Date> {
    date.to_string().parse().ok()
}

fn view_name(view: &View) -> ViewName {
    ViewName {
        id: view.id.clone(),
        name: view.name.clone(),
        kind: view.kind.id(),
    }
}

fn headings(body: &str) -> String {
    let lines = body.lines().filter_map(|line| {
        let line = line.trim();
        let text = line.trim_start_matches('#');
        let level = line.len() - text.len();
        ((1..=6).contains(&level) && text.starts_with(' ')).then(|| text.trim())
    });
    let found: Vec<_> = lines
        .filter(|text| !text.is_empty())
        .take(MOST_HEADINGS)
        .collect();
    found.join(" · ")
}

impl Reader {
    /// For questions whose answer is the same for everyone.
    fn nobody() -> Self {
        Self {
            today: "1970-01-01".to_owned(),
            time_zone: "UTC".to_owned(),
            locale: "und".to_owned(),
            user: None,
            device: String::new(),
            members: Vec::new(),
            devices: Vec::new(),
        }
    }

    fn authors(&self) -> Authors {
        let device = |named: &Named| Device {
            id: named.id.clone(),
            label: named.label.clone(),
        };
        let person = |named: &Named| Person {
            id: named.id.clone(),
            label: named.label.clone(),
            email: None,
            avatar_url: None,
        };
        Authors {
            user: self.user.clone(),
            members: self.members.iter().map(person).collect(),
            device: self.device.clone(),
            devices: self.devices.iter().map(device).collect(),
        }
    }

    fn environment(&self, schema: VaultSchema) -> Result<Environment, CoreError> {
        let collation = Collation::new(&self.locale).or_else(|_| Collation::new("und"));
        let today = Date::parse(&self.today).ok_or_else(|| refused("the day is not a date"))?;
        Ok(Environment {
            schema: schema.into(),
            types: Arc::new(PropertyTypes::default()),
            collation: Arc::new(collation.map_err(failed)?),
            current_user: self.authors().current(),
            today,
            time_zone: TimeZone::get(&self.time_zone).unwrap_or_else(|_| TimeZone::system()),
        })
    }
}

impl FilterText {
    fn new(filter: &Filter) -> Self {
        Self {
            key: filter.key.clone(),
            op: filter.operator.id().to_owned(),
            value: filter.value.as_ref().map_or(Json::Null, to_json),
        }
    }

    fn filter(&self) -> Result<Filter, CoreError> {
        let mut operators = FilterOperator::ALL.into_iter();
        let operator = operators.find(|operator| operator.id() == self.op);
        let operator = operator.ok_or_else(|| refused("the filter has no known operator"))?;
        let value = (!self.value.is_null()).then(|| from_json(&self.value));
        Ok(Filter::new(self.key.clone(), operator, value))
    }
}

fn is_same_filter(left: &Filter, right: &Filter) -> bool {
    left.key == right.key && left.operator == right.operator && left.value == right.value
}

fn operator_name(operator: FilterOperator, base: BaseType) -> &'static str {
    let is_date = base == BaseType::Date;
    match operator {
        FilterOperator::Is => "is",
        FilterOperator::IsNot => "is not",
        FilterOperator::IsEmpty => "is empty",
        FilterOperator::IsNotEmpty => "is not empty",
        FilterOperator::Contains => "contains",
        FilterOperator::NotContains => "does not contain",
        FilterOperator::Greater if is_date => "is after",
        FilterOperator::Greater => "is more than",
        FilterOperator::GreaterOrEqual if is_date => "is on or after",
        FilterOperator::GreaterOrEqual => "is at least",
        FilterOperator::Less if is_date => "is before",
        FilterOperator::Less => "is less than",
        FilterOperator::LessOrEqual if is_date => "is on or before",
        FilterOperator::LessOrEqual => "is at most",
    }
}

impl Roles {
    fn new(database: &Database, view: &View) -> Self {
        let types = &database.environment().types;
        let first_of = |base| {
            let mut properties = database.properties().iter();
            let found = properties.find(|property| {
                property.base(types) == base && !database.is_read_only(property.key())
            });
            found.map(|property| property.key().to_owned())
        };
        let is_date = |key: &&str| {
            let property = database.property(key);
            property.is_some_and(|property| property.base(types) == BaseType::Date)
        };
        let status = database.accent(view).cloned();
        let options = status.as_ref().and_then(ResolvedProperty::definition);
        let options = options.map_or(&[][..], |definition| definition.options());
        let done = options.iter().find(|option| {
            let label = option.label.as_str().to_lowercase();
            label.contains("done") || label.contains("complete")
        });
        let sorted = view.sort.iter().next().map(|sort| &*sort.key);
        let date = (view.date.as_deref().filter(is_date)).or_else(|| sorted.filter(is_date));
        Self {
            done: done.map(|option| option.id.to_string()),
            owner: first_of(BaseType::Person),
            date: date
                .map(ToOwned::to_owned)
                .or_else(|| first_of(BaseType::Date)),
            status,
        }
    }
}

impl Reading<'_> {
    fn base(&self, key: &str) -> BaseType {
        let property = self.database.property(key);
        property.map_or(BaseType::Text, |it| {
            it.base(&self.database.environment().types)
        })
    }

    fn name(&self, key: &str) -> String {
        match key {
            TITLE_KEY => "Name".to_owned(),
            EDITED_KEY => "Edited".to_owned(),
            key => (self.database.property(key))
                .map_or(key, |it| it.name())
                .to_owned(),
        }
    }

    fn person(&self, value: &Value) -> String {
        let id = value.to_text();
        match self.authors.resolve(&id) {
            Actor::Person { person, .. } => person.label.clone(),
            Actor::Device {
                label: Some(label), ..
            } => label.to_owned(),
            Actor::Device { .. } | Actor::Unknown => id.into_owned(),
        }
    }

    fn is_done(&self, row: &Row) -> bool {
        let Some((status, done)) = self.roles.status.as_ref().zip(self.roles.done.as_ref()) else {
            return false;
        };
        let values = value_list(row.properties.get(status.key()));
        values.iter().any(|value| value.to_text() == *done)
    }

    /// The day of a value in the words of a list. Only work that a person still has to do is late.
    fn due(&self, value: &Value, can_be_late: bool) -> Option<Due> {
        let day = IsoDay::read(value, &self.database.environment().time_zone)?.date()?;
        let day = day_of(day)?;
        let days = (day - self.today).get_days();
        let due = |label: &str, tone| Due {
            label: label.to_owned(),
            tone,
        };
        let late = if can_be_late { Tone::Late } else { Tone::Plain };
        Some(match days {
            0 => due("Today", Tone::Soon),
            1 => due("Tomorrow", Tone::Soon),
            -1 => due("Yesterday", late),
            ..0 if can_be_late => due(&format!("{} days late", -days), Tone::Late),
            2 => due(&day.strftime("%a").to_string(), Tone::Soon),
            3..7 => due(&day.strftime("%a").to_string(), Tone::Plain),
            _ => due(&day.strftime("%b %-d").to_string(), Tone::Plain),
        })
    }

    fn text(&self, key: &str, values: &[Value]) -> String {
        let property = self.database.property(key);
        let base = self.base(key);
        let items = values.iter().map(|value| match (base, property) {
            (BaseType::Select, Some(property)) => option_of(property, value).label,
            (BaseType::Person, _) => self.person(value),
            (BaseType::Checkbox, _) if value.to_text() == "true" => "Yes".to_owned(),
            (BaseType::Checkbox, _) => "No".to_owned(),
            (BaseType::Tags, _) => format!("#{}", value.to_text()),
            _ => value.to_text().into_owned(),
        });
        let separator = if base == BaseType::Tags { " " } else { ", " };
        items.collect::<Vec<_>>().join(separator)
    }

    fn cell(&self, row: &Row, property: &ResolvedProperty) -> Cell {
        let key = property.key();
        let values = value_list(row.properties.get(key));
        let Some(first) = values.first() else {
            return Cell::Empty;
        };
        let is_status = self.roles.status.as_ref().map(ResolvedProperty::key) == Some(key);
        match self.base(key) {
            BaseType::Date => {
                let can_be_late = !self.is_done(row) && !self.database.is_read_only(key);
                let text = || Cell::Text(self.text(key, values));
                self.due(first, can_be_late).map_or_else(text, Cell::Due)
            }
            BaseType::Select if is_status => Cell::Option(option_of(property, first)),
            BaseType::Person => Cell::Person(self.person(first)),
            BaseType::Tags => Cell::Tags(self.text(key, values)),
            _ => Cell::Text(self.text(key, values)),
        }
    }

    fn row(&self, row: &Row, columns: &[&ResolvedProperty]) -> ShownRow {
        let first = |key: &str| value_list(row.properties.get(key)).first();
        let status = self.roles.status.as_ref();
        let status = status.and_then(|status| Some(option_of(status, first(status.key())?)));
        let owner = self.roles.owner.as_deref().and_then(first);
        let due = self.roles.date.as_deref().and_then(first);
        ShownRow {
            path: row.path.to_string(),
            title: row.title.clone(),
            excerpt: row.excerpt.clone(),
            cells: columns
                .iter()
                .map(|property| self.cell(row, property))
                .collect(),
            status,
            owner: owner.map(|owner| self.person(owner)),
            due: due.and_then(|due| self.due(due, !self.is_done(row))),
        }
    }

    fn filter_label(&self, filter: &Filter) -> String {
        let base = match filter.key.as_str() {
            EDITED_KEY => BaseType::Date,
            key => self.base(key),
        };
        let values = value_list(filter.value.as_ref()).iter();
        let values = values.map(|value| match &*value.to_text() {
            ME => "me".to_owned(),
            TODAY => "today".to_owned(),
            _ => self.text(&filter.key, std::slice::from_ref(value)),
        });
        let values = values.collect::<Vec<_>>().join(", ");
        let operator = operator_name(filter.operator, base);
        let label = format!("{} {operator} {values}", self.name(&filter.key));
        label.trim_end().to_owned()
    }

    fn filters(&self, view: &View) -> Vec<ShownFilter> {
        let text = |text: &str| Some(Value::String(text.to_owned()));
        let status = self.roles.status.as_ref().map(ResolvedProperty::key);
        let not_done = status
            .zip(self.roles.done.as_deref())
            .map(|(key, done)| Filter::new(key, FilterOperator::IsNot, text(done)));
        let mine = self.roles.owner.as_deref();
        let mine = mine.map(|key| Filter::new(key, FilterOperator::Is, text(ME)));
        let offered: Vec<_> = not_done.into_iter().chain(mine).collect();
        let others = view.filters.iter();
        let others =
            others.filter(|filter| !offered.iter().any(|offer| is_same_filter(offer, filter)));
        let filters = offered.iter().chain(others);
        let shown = filters.map(|filter| ShownFilter {
            label: self.filter_label(filter),
            is_on: view
                .filters
                .iter()
                .any(|known| is_same_filter(known, filter)),
            filter: FilterText::new(filter),
        });
        shown.collect()
    }

    fn sort_choices(&self, current: Option<&SortKey>) -> Vec<SortChoice> {
        let choice = |label: String, key: &str, is_descending| SortChoice {
            label,
            sort: SortKey {
                key: key.to_owned(),
                is_descending,
            },
        };
        let mut choices = vec![
            choice("Name, A to Z".to_owned(), TITLE_KEY, false),
            choice("Name, Z to A".to_owned(), TITLE_KEY, true),
            choice("Last edited".to_owned(), EDITED_KEY, true),
        ];
        if let Some(key) = &self.roles.date {
            let name = self.name(key);
            choices.push(choice(format!("{name}, soonest first"), key, false));
            choices.push(choice(format!("{name}, latest first"), key, true));
        }
        if let Some(current) = current
            && !choices.iter().any(|choice| choice.sort == *current)
        {
            let arrow = if current.is_descending { "↓" } else { "↑" };
            let label = format!("{} {arrow}", self.name(&current.key));
            choices.push(choice(label, &current.key, current.is_descending));
        }
        choices
    }

    /// An option without rows still shows where a row can go, unless a filter hides its rows.
    fn group(
        &self,
        view: &View,
        group: &Group,
        place: &impl Fn(&[RowId]) -> Vec<usize>,
    ) -> Option<ShownGroup> {
        let key = self.database.group_key(view);
        let value = group.key.value();
        let is_hidden = || {
            let filters = view.filters.iter();
            let mut filters = filters.filter(|filter| {
                Some(filter.key.as_str()) == key && filter.operator == FilterOperator::IsNot
            });
            let hides = |filter: &Filter| {
                let values = value_list(filter.value.as_ref());
                value.as_ref().is_some_and(|value| values.contains(value))
            };
            group.key == GroupKey::NoValue || filters.any(hides)
        };
        if group.rows.is_empty() && is_hidden() {
            return None;
        }
        let name = key.map(|key| self.name(key)).unwrap_or_default();
        let is_person = key.is_some_and(|key| self.base(key) == BaseType::Person);
        let person = value.as_ref().filter(|_| is_person);
        let person = person.map(|value| self.person(value));
        Some(ShownGroup {
            id: group_id(&group.key),
            label: match &group.key {
                GroupKey::All => String::new(),
                GroupKey::Checked(true) => name,
                GroupKey::Checked(false) => format!("Not {name}"),
                GroupKey::NoValue => format!("No {name}"),
                key => person.clone().or_else(|| key.label()).unwrap_or_default(),
            },
            option: match &group.key {
                GroupKey::Option(option) => Some(choice(option)),
                _ => None,
            },
            person,
            rows: place(&group.rows),
        })
    }

    fn page(&self, evaluation: &Evaluation) -> Page {
        let (database, view) = (self.database, evaluation.view());
        let types = &database.environment().types;
        let named = |property: &ResolvedProperty| PropertyName {
            key: property.key().to_owned(),
            name: property.name().to_owned(),
        };
        let can_group = |property: &&ResolvedProperty| {
            matches!(
                property.base(types),
                BaseType::Select | BaseType::Person | BaseType::Checkbox
            )
        };
        let columns = database.columns(view);
        let status = self.roles.status.as_ref();
        let column = |property: &&ResolvedProperty| {
            let is_status = status.map(ResolvedProperty::key) == Some(property.key());
            let base = format!("{:?}", property.base(types)).to_lowercase();
            Column {
                key: property.key().to_owned(),
                name: property.name().to_owned(),
                kind: if is_status { "status".to_owned() } else { base },
            }
        };
        let shown = evaluation.rows().iter();
        let shown = shown.filter_map(|id| Some((*id, database.row(*id)?)));
        let (ids, rows): (Vec<_>, Vec<_>) = shown.unzip();
        let places: FxHashMap<_, _> = ids.into_iter().zip(0..).collect();
        let place = |ids: &[RowId]| -> Vec<usize> {
            ids.iter()
                .filter_map(|id| places.get(id).copied())
                .collect()
        };
        let sort = view.sort.iter().next().map(|sort| SortKey {
            key: sort.key.clone(),
            is_descending: sort.direction == SortDirection::Descending,
        });
        let definition = status.and_then(ResolvedProperty::definition);
        let days = evaluation.days().iter().map(|(day, rows)| ShownDay {
            day: day.to_string(),
            rows: place(rows),
        });
        let templates = database.config().templates.iter();
        let templates = templates.map(|template| TemplateName {
            id: template.id.clone(),
            name: template.name.clone(),
            headings: headings(&template.body),
        });
        let groups = evaluation.groups().iter();
        let group_key = database.group_key(view);
        let group_key = group_key.filter(|key| database.property(key).is_some());
        Page {
            views: database.config().views.iter().map(view_name).collect(),
            view: view_name(view),
            sort_choices: self.sort_choices(sort.as_ref()),
            sort,
            group: group_key.map(ToOwned::to_owned),
            group_choices: (database.properties().iter())
                .filter(can_group)
                .map(named)
                .collect(),
            filters: self.filters(view),
            properties: database.properties().iter().map(named).collect(),
            status: definition.map(|definition| Status {
                key: definition.key.to_string(),
                holds_many: definition.holds_many(types),
                choices: (definition
                    .sorted_options(&database.environment().collation)
                    .into_iter())
                .map(choice)
                .collect(),
            }),
            groups: groups
                .filter_map(|group| self.group(view, group, &place))
                .collect(),
            rows: rows.iter().map(|row| self.row(row, &columns)).collect(),
            columns: columns.iter().map(column).collect(),
            days: days.collect(),
            undated: place(evaluation.undated()),
            templates: templates.collect(),
        }
    }
}

impl SettingsChange {
    /// Returns the id of the view that it adds.
    fn apply(self, config: &mut DatabaseConfig) -> Option<String> {
        match self {
            Self::Start => None,
            Self::AddView { kind, from } => {
                let kind = ViewKind::ALL.into_iter().find(|it| it.id() == kind)?;
                let from = config.view(&from).cloned();
                let id = config.add_view(kind);
                let view = config.view_mut(&id)?;
                let group = from.and_then(|from| from.group);
                view.group = group.filter(|_| kind == ViewKind::Board);
                Some(id)
            }
            Self::DuplicateView { view } => {
                let from = config.view(&view)?.clone();
                let id = config.add_view(from.kind);
                let name = format!("{} copy", from.name);
                let view = config.view_mut(&id)?;
                *view = View {
                    id: id.clone(),
                    name,
                    ..from
                };
                Some(id)
            }
            Self::RenameView { view, name } => {
                config.view_mut(&view)?.name = name;
                None
            }
            Self::RemoveView { view } => {
                config.remove_view(&view);
                None
            }
            Self::Sort { view, sort } => {
                let view = config.view_mut(&view)?;
                let direction = sort.as_ref().map(|sort| match sort.is_descending {
                    true => SortDirection::Descending,
                    false => SortDirection::Ascending,
                });
                view.set_sort(sort.as_ref().map_or("", |sort| &sort.key), direction);
                None
            }
            Self::Group { view, key } => {
                config.view_mut(&view)?.group = key;
                None
            }
            Self::Filter {
                view,
                filter,
                is_on,
            } => {
                let filter = filter.filter().ok()?;
                let filters = &mut config.view_mut(&view)?.filters;
                filters.retain(|known| !is_same_filter(known, &filter));
                if is_on {
                    filters.push(filter);
                }
                None
            }
            Self::Columns { view, keys } => {
                config.view_mut(&view)?.columns = keys;
                None
            }
            Self::AddTemplate { name, text } => {
                let properties = PropertyMap::read(&text).ok()?;
                config.add_template(&name, properties, body_of(&text));
                None
            }
            Self::RenameRow { from, to } => {
                config.rename_row(row_title(&from), row_title(&to));
                None
            }
        }
    }
}

fn preset_card(preset: &Preset) -> Result<PresetCard, CoreError> {
    Ok(PresetCard {
        id: preset.id.clone(),
        name: preset.name.clone(),
        hint: preset.hint.clone(),
        sample_count: preset.samples.len(),
        property_count: preset.properties.len(),
        text: preset.to_json().map_err(failed)?,
    })
}

/// What has many parts goes in and out as JSON, in the shapes of `src/platform/databases.ts`.
/// `reader` is what the phone knows: its day, its language and who uses it.
#[uniffi::export]
impl OpenVault {
    /// The folders with views.
    pub fn databases(&self) -> Result<String, CoreError> {
        json(&databases_in(&self.notes()?).collect::<Vec<_>>())
    }

    /// The folders that can become databases, those with more notes first.
    pub fn plain_folders(&self, most: u32) -> Result<String, CoreError> {
        let notes = self.notes()?;
        let mut folders = indexmap::IndexMap::<VaultPath, (usize, FxHashSet<&str>)>::new();
        let databases: Vec<_> = databases_in(&notes).collect();
        for (path, note) in notes.notes() {
            let Some(folder) = path.parent().filter(|folder| !folder.is_root()) else {
                continue;
            };
            let (count, keys) = folders.entry(folder).or_default();
            *count += 1;
            keys.extend(note.properties().keys());
        }
        folders.retain(|folder, _| !databases.iter().any(|it| it.folder == folder.as_str()));
        folders.sort_by(|left, (left_notes, _), right, (right_notes, _)| {
            (right_notes, left).cmp(&(left_notes, right))
        });
        let folders = folders.into_iter().take(most as usize);
        let folders = folders.map(|(folder, (notes, keys))| PlainFolder {
            folder: folder.as_str().to_owned(),
            notes,
            properties: keys.len(),
        });
        json(&folders.collect::<Vec<_>>())
    }

    /// One view of a database. Without `view`, or when it is gone, the one that the database opens
    /// with. `None` when the folder has no views.
    pub fn database_page(
        &self,
        folder: &str,
        view: Option<String>,
        search: &str,
        reader: &str,
    ) -> Result<Option<String>, CoreError> {
        let (folder, reader) = (parse(folder)?, read::<Reader>(reader)?);
        let notes = self.notes()?;
        let Some(database) = self.database(&notes, &folder, &reader)? else {
            return Ok(None);
        };
        let config = database.config();
        let view = view.and_then(|id| config.view(&id));
        let Some(view) = view.or_else(|| config.opening_view()) else {
            return Ok(None);
        };
        let Some(evaluation) = database.evaluate(&view.id, search) else {
            return Ok(None);
        };
        let today = day_of(database.environment().today);
        let reading = Reading {
            roles: Roles::new(&database, view),
            database: &database,
            authors: &reader.authors(),
            today: today.ok_or_else(|| refused("the day is not a date"))?,
        };
        json(&reading.page(&evaluation)).map(Some)
    }

    /// Makes a row that shows in a group of a view, and returns its path.
    pub fn add_database_row(
        &self,
        folder: &str,
        view: &str,
        group: Option<String>,
        template: Option<String>,
        reader: &str,
    ) -> Result<String, CoreError> {
        let (folder, reader) = (parse(folder)?, read::<Reader>(reader)?);
        let notes = self.notes()?;
        let database = self.database(&notes, &folder, &reader)?;
        let database = database.ok_or_else(|| refused("the folder is not a database any more"))?;
        let evaluation = database.evaluate(view, "");
        let evaluation = evaluation.ok_or_else(|| refused("the view is gone"))?;
        let mut groups = evaluation.groups().iter().map(|group| &group.key);
        let group = group.and_then(|id| groups.find(|key| group_id(key) == id));
        let mut templates = database.config().templates.iter();
        let template = template.and_then(|id| templates.find(|template| template.id == id));
        let properties = database.new_row_properties(evaluation.view(), group, template);
        let body = template.map_or("", |template| &template.body);
        let schema = &database.environment().schema;
        let text = new_row_text(&properties, body, schema, &Timestamp::now().into());
        self.create_near(&folder, NEW_ROW, &text.map_err(failed)?)
    }

    /// Makes a folder with the views, the properties and maybe the example notes of a preset.
    pub fn create_database(
        &self,
        parent: &str,
        name: &str,
        preset: &str,
        has_samples: bool,
    ) -> Result<String, CoreError> {
        let name = FileName::parse(name.trim()).map_err(failed)?;
        let preset = Preset::parse(preset).map_err(failed)?;
        let parent = match parent {
            "" => VaultPath::root(),
            parent => parse(parent)?,
        };
        let wanted = parent.join(&name);
        let built = self.build(&preset)?;
        let settings = patch_frontmatter("", &[built.config.change()]).map_err(failed)?;
        let folder = self.vault.snapshot().available_path(&wanted);
        let note = parse(&database_note_path(folder.as_str()))?;
        self.vault.create(&note, settings.apply(""))?;
        let mut files = vec![note.as_str().to_owned()];
        let now = Timestamp::now().into();
        for sample in built.samples.iter().filter(|_| has_samples) {
            let text = new_row_text(&sample.properties, &sample.body, &built.schema, &now);
            let name = format!("{}.md", sample.title);
            files.push(self.create_near(&folder, &name, &text.map_err(failed)?)?);
        }
        json(&CreatedDatabase {
            folder: folder.as_str().to_owned(),
            files,
            schema: built.changes_schema,
        })
    }

    /// A note of the folder that has views but not the name of the folder, as after another program
    /// renamed the folder.
    pub fn detached_database(&self, folder: &str) -> Result<Option<String>, CoreError> {
        let (folder, notes) = (parse(folder)?, self.notes()?);
        let found = rows_of(&notes, &folder).find(|file| is_database(file.note));
        Ok(found.map(|file| file.path.as_str().to_owned()))
    }

    /// A note as a template for rows: without the values that the app writes itself.
    pub fn row_template(&self, note: &str) -> Result<String, CoreError> {
        let (path, notes) = (parse(note)?, self.notes()?);
        let text = self.vault.read(&path)?.text.to_string();
        let folder = path.parent().unwrap_or_else(VaultPath::root);
        let database = self.database(&notes, &folder, &Reader::nobody())?;
        let database = database.ok_or_else(|| refused("the folder is not a database any more"))?;
        let (own, _) = database.template_of(&text).map_err(failed)?;
        let all = PropertyMap::read(&text).map_err(failed)?;
        let automatic = all.keys().filter(|key| !own.contains_key(key));
        let removals = automatic.map(|key| PropertyChange::Remove {
            key: key.to_owned(),
        });
        let patch = patch_frontmatter(&text, &removals.collect::<Vec<_>>()).map_err(failed)?;
        Ok(patch.apply(&text))
    }

    /// The database as people can share it, with up to three of its last notes as examples. Its
    /// hint is the text of the folder note, if nobody wrote another.
    pub fn database_preset(
        &self,
        folder: &str,
        hint: Option<String>,
        has_templates: bool,
        has_examples: bool,
    ) -> Result<String, CoreError> {
        let (folder, notes) = (parse(folder)?, self.notes()?);
        let database = self.database(&notes, &folder, &Reader::nobody())?;
        let database = database.ok_or_else(|| refused("the folder is not a database any more"))?;
        let schema = &database.environment().schema;
        let mut rows: Vec<_> = database.rows().map(|(_, row)| row).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.modified));
        rows.truncate(if has_examples { MOST_EXAMPLES } else { 0 });
        let examples = rows.into_iter().map(|row| {
            let text = self.vault.read(&parse(&row.path)?)?.text;
            Ok(PresetNote {
                title: row.title.clone(),
                properties: shared_values(&row.properties, schema),
                body: body_of(&text).trim().to_owned(),
            })
        });
        let examples = examples.collect::<Result<Vec<_>, CoreError>>()?;
        let text = self
            .vault
            .read(&parse(&database_note_path(folder.as_str()))?)?
            .text;
        let hint = hint.unwrap_or_else(|| body_of(&text).trim().to_owned());
        let mut config = database.shared_config();
        if !has_templates {
            config.templates = Default::default();
        }
        let preset = Preset::from_database(folder.name(), &hint, &config, schema, &examples);
        json(&preset_card(&preset)?)
    }

    /// The definitions of the properties that the rows around a note have in common.
    pub fn shared_properties(&self, note: &str) -> Result<String, CoreError> {
        let (path, notes) = (parse(note)?, self.notes()?);
        let folder = path.parent().unwrap_or_else(VaultPath::root);
        let database = match is_row_path(path.as_str(), folder.as_str()) {
            true => self.database(&notes, &folder, &Reader::nobody())?,
            false => None,
        };
        let properties = database.as_ref().map_or(&[][..], Database::properties);
        let definitions = properties
            .iter()
            .map(|property| match property.definition() {
                Some(definition) => serde_json::to_value(&**definition).map_err(failed),
                None => Ok(serde_json::json!({
                    "id": format!("observed:{}", property.key()),
                    "key": property.key(),
                    "name": property.name(),
                    "type": property.kind().name(),
                    "createdAt": "1970-01-01T00:00:00.000Z",
                    "observed": true,
                })),
            });
        json(&definitions.collect::<Result<Vec<_>, CoreError>>()?)
    }
}

impl OpenVault {
    fn schema(&self) -> Result<VaultSchema, CoreError> {
        let path = StatePath::parse(SCHEMA).map_err(failed)?;
        let stored = self.vault.read_state::<StoredSchema>(&path)?;
        stored.unwrap_or_default().read().map_err(failed)
    }

    /// Every row of a folder. `None` when it has no views.
    fn database(
        &self,
        notes: &Snapshot,
        folder: &VaultPath,
        reader: &Reader,
    ) -> Result<Option<Database>, CoreError> {
        let page = notes.note(&parse(&database_note_path(folder.as_str()))?);
        let Some(settings) = page.and_then(|page| page.properties().get(DATABASE)) else {
            return Ok(None);
        };
        let config = DatabaseNote::from_value(settings).config;
        let rows = rows_of(notes, folder).map(|file| row_of(&file));
        let environment = reader.environment(self.schema()?)?;
        Ok(Some(Database::new(config, rows, environment)))
    }

    /// Adds what a preset needs to the properties of the vault.
    fn build(&self, preset: &Preset) -> Result<BuiltPreset, CoreError> {
        let path = StatePath::parse(SCHEMA).map_err(failed)?;
        let build = |stored: &StoredSchema| {
            let mut factory = Factory {
                new_id: &mut Uuid::new_v4,
                now: Timestamp::now().into(),
            };
            preset.build(&stored.read()?, &PropertyTypes::default(), &mut factory)
        };
        let stored = self.vault.read_state::<StoredSchema>(&path)?;
        let built = build(&stored.unwrap_or_default()).map_err(failed)?;
        if !built.changes_schema {
            return Ok(built);
        }
        let update = |stored: &mut StoredSchema| {
            let built = build(stored)?;
            stored.0 = serde_json::from_str(&built.schema.to_json()?)?;
            Ok::<_, SchemaError>(built)
        };
        self.vault.update_state(&path, update)?.map_err(failed)
    }

    fn create_near(&self, folder: &VaultPath, name: &str, text: &str) -> Result<String, CoreError> {
        let wanted = folder.join(&FileName::parse(name).map_err(failed)?);
        let path = self.vault.snapshot().available_path(&wanted);
        self.vault.create(&path, text)?;
        Ok(path.as_str().to_owned())
    }
}

/// The text of a folder note after a change of its settings.
#[uniffi::export]
pub fn change_database(text: &str, change: &str) -> Result<String, CoreError> {
    let change = read::<SettingsChange>(change)?;
    if matches!(change, SettingsChange::Start) && DatabaseNote::read(text).is_none() {
        let start = [DatabaseConfig::default().change()];
        let patch = patch_frontmatter(text, &start).map_err(failed)?;
        return json(&ChangedSettings {
            text: patch.apply(text),
            view: None,
        });
    }
    let mut view = None;
    let patch = change_settings(text, |config| view = change.apply(config)).map_err(failed)?;
    json(&ChangedSettings {
        text: patch.apply(text),
        view,
    })
}

/// Whether a text has the views of a database.
#[uniffi::export]
pub fn is_database_text(text: &str) -> bool {
    DatabaseNote::read(text).is_some()
}

/// The presets that the app offers, the empty one first.
#[uniffi::export]
pub fn database_presets() -> Result<String, CoreError> {
    let presets = Preset::built_in().map_err(failed)?;
    json(
        &presets
            .iter()
            .map(preset_card)
            .collect::<Result<Vec<_>, _>>()?,
    )
}

/// A preset that someone shared. `None` when it cannot be read.
#[uniffi::export]
pub fn read_database_preset(text: &str) -> Result<Option<String>, CoreError> {
    let preset = Preset::parse(text).ok();
    preset
        .map(|preset| json(&preset_card(&preset)?))
        .transpose()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;
    use serde_json::json as value;

    use super::*;

    const SCHEMA_TEXT: &str = r#"{"version": 1, "properties": [
        {"id": "11111111-1111-4111-8111-111111111111", "key": "status", "name": "Status",
         "type": "select", "createdAt": "2026-01-01T00:00:00Z", "options": [
            {"id": "22222222-2222-4222-8222-222222222222", "label": "Doing", "color": "blue"},
            {"id": "33333333-3333-4333-8333-333333333333", "label": "Done", "color": "green"}]},
        {"id": "44444444-4444-4444-8444-444444444444", "key": "owner", "name": "Owner",
         "type": "person", "createdAt": "2026-01-01T00:00:00Z"},
        {"id": "55555555-5555-4555-8555-555555555555", "key": "due", "name": "Due",
         "type": "date", "createdAt": "2026-01-01T00:00:00Z"},
        {"id": "66666666-6666-4666-8666-666666666666", "key": "made", "name": "Made",
         "type": "created_time", "createdAt": "2026-01-01T00:00:00Z"}]}"#;
    const DOING: &str = "22222222-2222-4222-8222-222222222222";
    const DONE: &str = "33333333-3333-4333-8333-333333333333";

    fn vault(folder: &std::path::Path, files: &[(&str, &str)]) -> OpenVault {
        fs::create_dir_all(folder.join(".pitaya/schema")).unwrap();
        fs::write(folder.join(".pitaya/schema/properties.json"), SCHEMA_TEXT).unwrap();
        for (path, text) in files {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        OpenVault::new(folder.to_str().unwrap()).unwrap()
    }

    fn reader() -> String {
        value!({
            "today": "2026-10-05", "timeZone": "America/Sao_Paulo", "locale": "pt-BR",
            "user": "ana", "device": "phone", "devices": [],
            "members": [{"id": "ana", "label": "Ana Lima"}],
        })
        .to_string()
    }

    fn parsed(text: &str) -> Json {
        serde_json::from_str(text).unwrap()
    }

    fn page(vault: &OpenVault, view: Option<&str>, search: &str) -> Json {
        let page = vault.database_page("Work", view.map(ToOwned::to_owned), search, &reader());
        parsed(&page.unwrap().unwrap())
    }

    fn titles(page: &Json, places: &Json) -> Vec<String> {
        let places = places.as_array().unwrap().iter();
        let title = |place: &Json| &page["rows"][place.as_u64().unwrap() as usize]["title"];
        places
            .map(|place| title(place).as_str().unwrap().to_owned())
            .collect()
    }

    fn change(text: &str, change: Json) -> Json {
        parsed(&change_database(text, &change.to_string()).unwrap())
    }

    const PAGE: &str = "---\ndatabase:\n  version: 1\n  views:\n    - id: table\n      type: table\n      \
                        name: All\n    - id: board\n      type: board\n      name: Board\n      \
                        group: status\n    - id: calendar\n      type: calendar\n      name: Days\n\
                        ---\nWhat we do.\n";

    #[test]
    fn a_view_shows_rows_with_their_words() {
        let folder = tempfile::tempdir().unwrap();
        let note = |status: &str, due: &str| {
            format!("---\nstatus: {status}\nowner: ana\ndue: {due}\n---\nText\n")
        };
        let (late, done) = (note(DOING, "2026-10-01"), note(DONE, "2026-10-01"));
        let vault = vault(
            folder.path(),
            &[
                ("Work/Work.md", PAGE),
                ("Work/Report.md", &late),
                ("Work/Old.md", &done),
                ("Work/Idea.md", "Nothing yet\n"),
                ("Other/Note.md", "a\n"),
            ],
        );
        let found = parsed(&vault.databases().unwrap());
        assert_eq!(found, value!([{"folder": "Work", "note": "Work/Work.md"}]));
        let plain = parsed(&vault.plain_folders(8).unwrap());
        assert_eq!(
            plain,
            value!([{"folder": "Other", "notes": 1, "properties": 0}])
        );

        let table = page(&vault, None, "");
        assert_eq!(
            titles(&table, &table["groups"][0]["rows"]),
            ["Idea", "Old", "Report"]
        );
        let report = &table["rows"][2];
        assert_eq!(report["status"]["label"], "Doing");
        assert_eq!(report["owner"], "Ana Lima");
        assert_eq!(
            report["due"],
            value!({"label": "4 days late", "tone": "late"})
        );
        assert_eq!(
            table["rows"][1]["due"],
            value!({"label": "Oct 1", "tone": "plain"})
        );
        assert_eq!(table["rows"][0]["cells"][0], "empty");
        assert_eq!(table["filters"][0]["label"], "Status is not Done");
        assert_eq!(table["filters"][1]["label"], "Owner is me");

        let board = page(&vault, Some("board"), "");
        assert_eq!(board["groups"][0]["option"]["label"], "Doing");
        assert_eq!(titles(&board, &board["groups"][0]["rows"]), ["Report"]);
        assert_eq!(board["groups"][2]["label"], "No Status");
        let calendar = page(&vault, Some("calendar"), "");
        assert_eq!(calendar["days"][0]["day"], "2026-10-01");
        assert_eq!(titles(&calendar, &calendar["undated"]), ["Idea"]);
        let found = page(&vault, Some("board"), "rep");
        assert_eq!(found["rows"].as_array().unwrap().len(), 1);

        let group = Some(DOING.to_owned());
        let path = vault.add_database_row("Work", "board", group, None, &reader());
        assert_eq!(path.unwrap(), "Work/Untitled.md");
        let board = page(&vault, Some("board"), "");
        assert_eq!(
            titles(&board, &board["groups"][0]["rows"]),
            ["Report", "Untitled"]
        );

        let shared = vault.shared_properties("Work/Idea.md").unwrap();
        assert_eq!(parsed(&shared)[0]["key"], "status");
        assert_eq!(vault.shared_properties("Other/Note.md").unwrap(), "[]");
    }

    #[test]
    fn settings_change_only_the_folder_note() {
        let added = change(
            PAGE,
            value!({"addView": {"kind": "board", "from": "board"}}),
        );
        assert_eq!(added["view"], "board-2");
        let text = added["text"].as_str().unwrap();
        assert!(text.ends_with("---\nWhat we do.\n"), "{text}");
        let views = DatabaseNote::read(text).unwrap().config;
        assert_eq!(
            views.view("board-2").unwrap().group.as_deref(),
            Some("status")
        );

        let filter = value!({"key": "status", "op": "is_not", "value": DONE});
        let hide =
            |is_on: bool| value!({"filter": {"view": "table", "filter": filter, "isOn": is_on}});
        let hidden = change(PAGE, hide(true));
        let hidden = hidden["text"].as_str().unwrap();
        let filters = |text: &str| {
            let config = DatabaseNote::read(text).unwrap().config;
            config.view("table").unwrap().filters.len()
        };
        assert_eq!(filters(hidden), 1);
        assert_eq!(
            filters(change(hidden, hide(false))["text"].as_str().unwrap()),
            0
        );

        let started = change("Text\n", value!("start"));
        assert!(is_database_text(started["text"].as_str().unwrap()));
        assert_eq!(change(PAGE, value!("start"))["text"], PAGE);
        assert!(change_database("Text\n", r#"{"removeView": {"view": "table"}}"#).is_err());
        let newer = PAGE.replace("version: 1", "version: 9");
        assert!(change_database(&newer, r#"{"removeView": {"view": "table"}}"#).is_err());
    }

    #[test]
    fn a_shared_database_opens_in_another_vault() {
        let folder = tempfile::tempdir().unwrap();
        let report = format!("---\nstatus: {DONE}\nmade: 2026-10-01T10:00:00Z\n---\n# Plan\n");
        let files = [("Work/Work.md", PAGE), ("Work/Report.md", &report)];
        let vault = vault(folder.path(), &files);
        assert_eq!(
            vault.row_template("Work/Report.md").unwrap(),
            format!("---\nstatus: {DONE}\n---\n# Plan\n")
        );
        let card = parsed(&vault.database_preset("Work", None, true, true).unwrap());
        assert_eq!(card["hint"], "What we do.");
        let preset = card["text"].as_str().unwrap();
        assert!(
            !preset.contains(DONE) && !preset.contains("2026-10-01"),
            "{preset}"
        );

        let other = tempfile::tempdir().unwrap();
        fs::create_dir(other.path().join(".pitaya")).unwrap();
        let other_vault = OpenVault::new(other.path().to_str().unwrap()).unwrap();
        let make = || {
            other_vault
                .create_database("", "Plans", preset, true)
                .unwrap()
        };
        let made = parsed(&make());
        assert_eq!(made["files"], value!(["Plans/Plans.md", "Plans/Report.md"]));
        assert_eq!(made["schema"], true);
        let text = fs::read_to_string(other.path().join("Plans/Report.md")).unwrap();
        let schema = fs::read_to_string(other.path().join(".pitaya/schema/properties.json"));
        let id = PropertyMap::read(&text).unwrap();
        let id = id.get("status").unwrap().to_text().into_owned();
        assert!(schema.unwrap().contains(&id) && id != DONE);
        let again = parsed(&make());
        assert_eq!(again["folder"], "Plans 2");
        assert_eq!(again["schema"], false);

        fs::rename(other.path().join("Plans"), other.path().join("Moved")).unwrap();
        other_vault.entries().unwrap();
        let detached = other_vault.detached_database("Moved").unwrap();
        assert_eq!(detached.as_deref(), Some("Moved/Plans.md"));
    }
}
