use markdown::{Frontmatter, FrontmatterError, Value};
use serde_json::{Map, Number, Value as Json};

/// The properties of a note, in the order in which the note has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropertyMap(Vec<(String, Value)>);

impl PropertyMap {
    /// Reads the frontmatter of a note. A note without frontmatter has no properties.
    pub fn read(source: &str) -> Result<Self, FrontmatterError> {
        match Frontmatter::read(source) {
            Some(frontmatter) => Self::from_frontmatter(&frontmatter),
            None => Ok(Self::default()),
        }
    }

    pub fn from_frontmatter(frontmatter: &Frontmatter) -> Result<Self, FrontmatterError> {
        let properties = frontmatter.properties().map_err(Clone::clone)?;
        Ok(properties
            .iter()
            .map(|property| (property.key.clone(), property.value.clone()))
            .collect())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Changes a value in place, or adds it after the others.
    pub fn set(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        match self.0.iter_mut().find(|(name, _)| *name == key) {
            Some((_, old)) => *old = value,
            None => self.0.push((key, value)),
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let index = self.0.iter().position(|(name, _)| name == key)?;
        Some(self.0.remove(index).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(key, _)| key.as_str())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn into_value(self) -> Value {
        Value::Map(self.0)
    }
}

impl FromIterator<(String, Value)> for PropertyMap {
    fn from_iter<T: IntoIterator<Item = (String, Value)>>(entries: T) -> Self {
        let mut map = Self::default();
        for (key, value) in entries {
            map.set(key, value);
        }
        map.0.shrink_to_fit();
        map
    }
}

impl IntoIterator for PropertyMap {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// Tells whether a property counts as having no value.
pub fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::List(items) => items.is_empty(),
        _ => false,
    }
}

/// The values of a property that can hold one or many. An empty value has none.
pub fn value_list(value: Option<&Value>) -> &[Value] {
    match value {
        None => &[],
        Some(value) if is_empty(value) => &[],
        Some(Value::List(items)) => items,
        Some(value) => std::slice::from_ref(value),
    }
}

/// JSON has no NaN and no infinity, so they become null.
pub fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(value) => Json::Bool(*value),
        Value::Integer(number) => Json::from(*number),
        Value::Float(number) => match whole_number(*number) {
            Value::Integer(number) => Json::from(number),
            _ => Number::from_f64(*number).map_or(Json::Null, Json::Number),
        },
        Value::String(text) => Json::String(text.clone()),
        Value::List(items) => items.iter().map(to_json).collect(),
        Value::Map(entries) => entries
            .iter()
            .map(|(key, value)| (key.clone(), to_json(value)))
            .collect::<Map<_, _>>()
            .into(),
    }
}

pub fn from_json(value: &Json) -> Value {
    match value {
        Json::Null => Value::Null,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => number.as_i64().map_or_else(
            || Value::Float(number.as_f64().unwrap_or(f64::NAN)),
            Value::Integer,
        ),
        Json::String(text) => Value::String(text.clone()),
        Json::Array(items) => Value::List(items.iter().map(from_json).collect()),
        Json::Object(entries) => Value::Map(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), from_json(value)))
                .collect(),
        ),
    }
}

/// Every whole number up to this one has its own `f64`.
const LAST_EXACT_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Stores a number the way YAML reads it back.
pub(crate) fn whole_number(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() <= LAST_EXACT_INTEGER {
        Value::Integer(number as i64)
    } else {
        Value::Float(number)
    }
}
