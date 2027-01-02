use language::tr;
use markdown::{Frontmatter, PropertyChange, Value};

use super::Entries;
use crate::{
    PropertyMap,
    resolved::DATABASE_KEY,
    text::{slug, trim, unique},
};

const VERSION: i64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKind {
    Table,
    Board,
    Calendar,
    Gallery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterOperator {
    Is,
    IsNot,
    Contains,
    NotContains,
    IsEmpty,
    IsNotEmpty,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub key: String,
    pub operator: FilterOperator,
    /// `$me` stands for the current user and `$today` for the current day.
    pub value: Option<Value>,
    /// Fields of a newer version of the app, like every other `other` here.
    pub other: PropertyMap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sort {
    pub key: String,
    pub direction: SortDirection,
    pub other: PropertyMap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub id: String,
    pub kind: ViewKind,
    pub name: String,
    pub group: Option<String>,
    /// The property that places a row in a calendar.
    pub date: Option<String>,
    pub cover: Option<String>,
    /// The keys to show. An empty list shows every property.
    pub columns: Vec<String>,
    pub filters: Entries<Filter>,
    pub sort: Entries<Sort>,
    /// The titles of the rows that a person moved, in their order.
    pub order: Vec<String>,
    pub other: PropertyMap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowTemplate {
    pub id: String,
    pub name: String,
    pub properties: PropertyMap,
    pub body: String,
    pub other: PropertyMap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DatabaseConfig {
    /// The id of the view that the database opens with. Without one, or while its view cannot be
    /// read, it is the first view.
    pub default_view: Option<String>,
    pub views: Entries<View>,
    pub templates: Entries<RowTemplate>,
    pub other: PropertyMap,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{}", tr!("the database settings are not a mapping"))]
    NotMapping,
    #[error(
        "{}",
        tr!(
            "the database settings have version {version}, which this app does not know",
            version = .0
        )
    )]
    UnknownVersion(String),
    #[error("{}", tr!("the database settings cannot be read"))]
    Unreadable,
}

/// The settings in the folder note of a database.
#[derive(Clone, Debug, PartialEq)]
pub struct DatabaseNote {
    pub config: DatabaseConfig,
    /// Why the settings are not complete. The rows stay visible.
    pub error: Option<ConfigError>,
}

impl ViewKind {
    pub const ALL: [Self; 4] = [Self::Table, Self::Board, Self::Calendar, Self::Gallery];

    pub fn id(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Board => "board",
            Self::Calendar => "calendar",
            Self::Gallery => "gallery",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Table => tr!("Table").as_str(),
            Self::Board => tr!("Board").as_str(),
            Self::Calendar => tr!("Calendar").as_str(),
            Self::Gallery => tr!("Gallery").as_str(),
        }
    }
}

impl FilterOperator {
    pub const ALL: [Self; 10] = [
        Self::Is,
        Self::IsNot,
        Self::Contains,
        Self::NotContains,
        Self::IsEmpty,
        Self::IsNotEmpty,
        Self::Greater,
        Self::GreaterOrEqual,
        Self::Less,
        Self::LessOrEqual,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Is => "is",
            Self::IsNot => "is_not",
            Self::Contains => "contains",
            Self::NotContains => "not_contains",
            Self::IsEmpty => "is_empty",
            Self::IsNotEmpty => "is_not_empty",
            Self::Greater => "gt",
            Self::GreaterOrEqual => "gte",
            Self::Less => "lt",
            Self::LessOrEqual => "lte",
        }
    }
}

impl DatabaseNote {
    /// Reads the settings of a note. Returns nothing when the note is not a database.
    ///
    /// Frontmatter that YAML cannot read still makes a database, with the default table.
    pub fn read(source: &str) -> Option<Self> {
        let frontmatter = Frontmatter::read(source)?;
        if frontmatter.properties().is_ok() {
            return frontmatter.get(DATABASE_KEY).map(Self::from_value);
        }
        let has_key = source[frontmatter.yaml_range()].lines().any(|line| {
            line.strip_prefix(DATABASE_KEY)
                .is_some_and(|rest| rest.trim_start().starts_with(':'))
        });
        has_key.then(|| Self {
            config: DatabaseConfig::default(),
            error: Some(ConfigError::Unreadable),
        })
    }

    pub fn from_value(value: &Value) -> Self {
        let Value::Map(entries) = value else {
            return Self {
                config: DatabaseConfig::default(),
                error: (*value != Value::Null).then_some(ConfigError::NotMapping),
            };
        };
        let mut fields: PropertyMap = entries.iter().cloned().collect();
        let error = match fields.remove("version") {
            None | Some(Value::Integer(VERSION)) => None,
            Some(version) => Some(ConfigError::UnknownVersion(version.to_text().into_owned())),
        };
        let mut config = DatabaseConfig {
            default_view: take_text(&mut fields, "defaultView"),
            views: Entries::default(),
            templates: Entries::read(take(&mut fields, "templates"), RowTemplate::read),
            other: PropertyMap::default(),
        };
        let mut ids = Vec::new();
        config.views = Entries::read(take(&mut fields, "views"), |value| {
            let view = View::read(value).filter(|view| !ids.contains(&view.id))?;
            ids.push(view.id.clone());
            Some(view)
        });
        config.other = fields;
        if config.views.is_empty() {
            config.add_view(ViewKind::Table);
        }
        Self { config, error }
    }

    /// The change that stores the settings in the note.
    ///
    /// Settings of a newer version are refused, because this version would damage them.
    pub fn change(&self) -> Result<PropertyChange, ConfigError> {
        match &self.error {
            Some(error @ (ConfigError::UnknownVersion(_) | ConfigError::Unreadable)) => {
                Err(error.clone())
            }
            Some(ConfigError::NotMapping) | None => Ok(self.config.change()),
        }
    }
}

impl Default for DatabaseConfig {
    /// One table.
    fn default() -> Self {
        let mut config = Self {
            default_view: None,
            views: Entries::default(),
            templates: Entries::default(),
            other: PropertyMap::default(),
        };
        config.add_view(ViewKind::Table);
        config
    }
}

impl DatabaseConfig {
    /// The change that makes a note a database with these settings.
    pub fn change(&self) -> PropertyChange {
        PropertyChange::Set {
            key: DATABASE_KEY.to_owned(),
            value: self.to_value(),
        }
    }

    /// The value in the order that every device writes, so that a sync can merge it by line.
    pub fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("version", Value::Integer(VERSION));
        let default_view = self.default_view.as_deref().map(text);
        set_some(&mut fields, "defaultView", default_view);
        set_some(&mut fields, "views", self.views.write(View::to_value));
        set_some(
            &mut fields,
            "templates",
            self.templates.write(RowTemplate::to_value),
        );
        with_other(fields, &self.other)
    }

    pub fn view(&self, id: &str) -> Option<&View> {
        self.views.iter().find(|view| view.id == id)
    }

    pub fn view_mut(&mut self, id: &str) -> Option<&mut View> {
        self.views.iter_mut().find(|view| view.id == id)
    }

    /// The view that shows when nobody chose one.
    pub fn opening_view(&self) -> Option<&View> {
        let chosen = self.default_view.as_deref().and_then(|id| self.view(id));
        chosen.or_else(|| self.views.iter().next())
    }

    /// Adds a view with the first free id, such as `table-2`, and returns it.
    pub fn add_view(&mut self, kind: ViewKind) -> String {
        let id = unique(kind.id().to_owned(), '-', |id| {
            self.view(id).is_some() || has_id(self.views.unknown(), id)
        });
        self.views.push(View::new(id.clone(), kind));
        id
    }

    /// The last view stays, because a database always has one.
    pub fn remove_view(&mut self, id: &str) {
        if self.views.len() > 1 && self.view(id).is_some() {
            self.views.retain(|view| view.id != id);
            self.default_view.take_if(|default| default == id);
        }
    }

    /// Adds a template with an id made from its name, and returns the id.
    pub fn add_template(&mut self, name: &str, mut properties: PropertyMap, body: &str) -> String {
        properties.remove(DATABASE_KEY);
        let base = Some(slug(name))
            .filter(|slug| !slug.is_empty())
            .unwrap_or_else(|| "template".to_owned());
        let id = unique(base, '-', |id| {
            self.templates.iter().any(|template| template.id == id)
                || has_id(self.templates.unknown(), id)
        });
        let name = Some(trim(name)).filter(|name| !name.is_empty());
        self.templates.push(RowTemplate {
            id: id.clone(),
            name: name.unwrap_or(tr!("Template").as_str()).to_owned(),
            properties,
            body: trim(body).to_owned(),
            other: PropertyMap::default(),
        });
        id
    }

    /// Keeps the manual order of a row whose note has a new name. Returns whether it had one.
    pub fn rename_row(&mut self, from: &str, to: &str) -> bool {
        let mut has_changed = false;
        for title in self.views.iter_mut().flat_map(|view| &mut view.order) {
            if title == from {
                to.clone_into(title);
                has_changed = true;
            }
        }
        has_changed
    }
}

impl View {
    pub fn new(id: String, kind: ViewKind) -> Self {
        Self {
            id,
            kind,
            name: kind.display_name().to_owned(),
            group: None,
            date: None,
            cover: None,
            columns: Vec::new(),
            filters: Entries::default(),
            sort: Entries::default(),
            order: Vec::new(),
            other: PropertyMap::default(),
        }
    }

    /// Sorts only by this key. Without a direction the rows have their manual order.
    pub fn set_sort(&mut self, key: &str, direction: Option<SortDirection>) {
        self.sort = direction
            .map(|direction| Sort {
                key: key.to_owned(),
                direction,
                other: PropertyMap::default(),
            })
            .into_iter()
            .collect();
    }

    /// Every property that the view uses.
    pub(super) fn keys(&self) -> impl Iterator<Item = &str> {
        [&self.group, &self.date, &self.cover]
            .into_iter()
            .flatten()
            .chain(&self.columns)
            .chain(self.filters.iter().map(|filter| &filter.key))
            .chain(self.sort.iter().map(|sort| &sort.key))
            .map(String::as_str)
    }

    pub(super) fn keys_mut(&mut self) -> impl Iterator<Item = &mut String> {
        [&mut self.group, &mut self.date, &mut self.cover]
            .into_iter()
            .flatten()
            .chain(&mut self.columns)
            .chain(self.filters.iter_mut().map(|filter| &mut filter.key))
            .chain(self.sort.iter_mut().map(|sort| &mut sort.key))
    }

    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let id = take_text(&mut fields, "id")?;
        Self::read_fields(id, fields)
    }

    /// Reads everything but the id, which a preset does not have.
    pub(super) fn read_fields(id: String, mut fields: PropertyMap) -> Option<Self> {
        let kind = take_text(&mut fields, "type")?;
        let kind = ViewKind::ALL.into_iter().find(|known| known.id() == kind)?;
        Some(Self {
            id,
            kind,
            name: take_text(&mut fields, "name").unwrap_or_else(|| kind.display_name().to_owned()),
            group: take_text(&mut fields, "group"),
            date: take_text(&mut fields, "date"),
            cover: take_text(&mut fields, "cover"),
            columns: take_texts(&mut fields, "columns"),
            filters: Entries::read(take(&mut fields, "filters"), Filter::read),
            sort: Entries::read(take(&mut fields, "sort"), Sort::read),
            order: take_texts(&mut fields, "order"),
            other: fields,
        })
    }

    fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("id", text(&self.id));
        self.write_fields(fields)
    }

    pub(super) fn write_fields(&self, mut fields: PropertyMap) -> Value {
        fields.set("type", text(self.kind.id()));
        fields.set("name", text(&self.name));
        for (key, value) in [
            ("group", &self.group),
            ("date", &self.date),
            ("cover", &self.cover),
        ] {
            set_some(&mut fields, key, value.as_deref().map(text));
        }
        set_some(&mut fields, "columns", texts(&self.columns));
        set_some(&mut fields, "filters", self.filters.write(Filter::to_value));
        set_some(&mut fields, "sort", self.sort.write(Sort::to_value));
        set_some(&mut fields, "order", texts(&self.order));
        with_other(fields, &self.other)
    }
}

impl Filter {
    pub fn new(key: impl Into<String>, operator: FilterOperator, value: Option<Value>) -> Self {
        Self {
            key: key.into(),
            operator,
            value,
            other: PropertyMap::default(),
        }
    }

    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let key = take_text(&mut fields, "key")?;
        let operator = take_text(&mut fields, "op")?;
        let operator = FilterOperator::ALL
            .into_iter()
            .find(|known| known.id() == operator)?;
        let value = fields.remove("value").filter(|value| *value != Value::Null);
        Some(Self {
            key,
            operator,
            value,
            other: fields,
        })
    }

    fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("key", text(&self.key));
        fields.set("op", text(self.operator.id()));
        set_some(&mut fields, "value", self.value.clone());
        with_other(fields, &self.other)
    }
}

impl Sort {
    pub fn new(key: impl Into<String>, direction: SortDirection) -> Self {
        Self {
            key: key.into(),
            direction,
            other: PropertyMap::default(),
        }
    }

    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let key = take_text(&mut fields, "key")?;
        let direction = match take(&mut fields, "dir") {
            Value::String(direction) if direction == "desc" => SortDirection::Descending,
            _ => SortDirection::Ascending,
        };
        Some(Self {
            key,
            direction,
            other: fields,
        })
    }

    fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("key", text(&self.key));
        let direction = match self.direction {
            SortDirection::Ascending => "asc",
            SortDirection::Descending => "desc",
        };
        fields.set("dir", text(direction));
        with_other(fields, &self.other)
    }
}

impl RowTemplate {
    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let id = take_text(&mut fields, "id")?;
        Self::read_fields(id, fields)
    }

    pub(super) fn read_fields(id: String, mut fields: PropertyMap) -> Option<Self> {
        Some(Self {
            id,
            name: take_text(&mut fields, "name")?,
            properties: read_map(&take(&mut fields, "properties")).unwrap_or_default(),
            body: match take(&mut fields, "body") {
                Value::String(body) => body,
                _ => String::new(),
            },
            other: fields,
        })
    }

    fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("id", text(&self.id));
        self.write_fields(fields)
    }

    pub(super) fn write_fields(&self, mut fields: PropertyMap) -> Value {
        fields.set("name", text(&self.name));
        if !self.properties.is_empty() {
            fields.set("properties", self.properties.clone().into_value());
        }
        if !self.body.is_empty() {
            fields.set("body", text(&self.body));
        }
        with_other(fields, &self.other)
    }
}

pub(super) fn text(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn texts(items: &[String]) -> Option<Value> {
    (!items.is_empty()).then(|| Value::List(items.iter().map(|item| text(item)).collect()))
}

pub(super) fn read_map(value: &Value) -> Option<PropertyMap> {
    match value {
        Value::Map(entries) => Some(entries.iter().cloned().collect()),
        _ => None,
    }
}

pub(super) fn take(fields: &mut PropertyMap, key: &str) -> Value {
    fields.remove(key).unwrap_or(Value::Null)
}

fn read_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(trim(text).to_owned()).filter(|text| !text.is_empty()),
        _ => None,
    }
}

pub(super) fn take_text(fields: &mut PropertyMap, key: &str) -> Option<String> {
    read_text(&take(fields, key))
}

fn take_texts(fields: &mut PropertyMap, key: &str) -> Vec<String> {
    let Value::List(items) = take(fields, key) else {
        return Vec::new();
    };
    let mut texts: Vec<String> = Vec::with_capacity(items.len());
    let mut seen = rustc_hash::FxHashSet::default();
    for text in items.iter().filter_map(read_text) {
        if seen.insert(text.clone()) {
            texts.push(text);
        }
    }
    texts
}

pub(super) fn set_some(fields: &mut PropertyMap, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        fields.set(key, value);
    }
}

/// A field that this version writes wins over one that it could not read.
fn with_other(mut fields: PropertyMap, other: &PropertyMap) -> Value {
    for (key, value) in other.iter() {
        if !fields.contains_key(key) {
            fields.set(key, value.clone());
        }
    }
    fields.into_value()
}

fn has_id<'a>(mut values: impl Iterator<Item = &'a Value>, id: &str) -> bool {
    values.any(|value| {
        read_map(value).and_then(|mut fields| take_text(&mut fields, "id")) == Some(id.to_owned())
    })
}
