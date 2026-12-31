use std::sync::Arc;

use jiff::tz::TimeZone;
use markdown::{Date, Value};

use super::{FilterOperator, IsoDay};
use crate::{BaseType, Collation, PropertyTypes, VaultSchema, is_empty, value_list};

/// Everything outside the rows that the result of a view depends on.
#[derive(Clone, Debug)]
pub struct Environment {
    pub schema: Arc<VaultSchema>,
    pub types: Arc<PropertyTypes>,
    pub collation: Arc<Collation>,
    /// The value of `$me`, see [`crate::Authors::current`].
    pub current_user: Option<String>,
    /// The value of `$today`.
    pub today: Date,
    /// Gives the times in notes their day.
    pub time_zone: TimeZone,
}

const CURRENT_USER: &str = "$me";
const TODAY: &str = "$today";

impl Environment {
    /// The value of a filter with its tokens replaced. Returns nothing when `$me` has no user.
    pub(super) fn resolve(&self, value: Option<&Value>) -> Option<Value> {
        let resolve_one = |value: &Value| match value {
            Value::String(token) if token == CURRENT_USER => {
                self.current_user.clone().map(Value::String)
            }
            Value::String(token) if token == TODAY => Some(Value::String(self.today.to_string())),
            value => Some(value.clone()),
        };
        match value {
            None => Some(Value::Null),
            Some(Value::List(items)) => items
                .iter()
                .map(resolve_one)
                .collect::<Option<_>>()
                .map(Value::List),
            Some(value) => resolve_one(value),
        }
    }
}

/// One value of a property in the form in which it is compared.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Comparable {
    Number(f64),
    Day(IsoDay),
    /// Without blanks around it, in lower case.
    Text(String),
}

impl Comparable {
    pub(super) fn read(value: &Value, base: BaseType, time_zone: &TimeZone) -> Option<Self> {
        if is_empty(value) {
            return None;
        }
        match base {
            BaseType::Number => read_number(value).map(Self::Number),
            BaseType::Date => IsoDay::read(value, time_zone).map(Self::Day),
            _ => Some(Self::Text(fold(&value.to_text()))),
        }
    }

    /// Reads every value of a property that can hold a list.
    pub(super) fn read_all(
        value: Option<&Value>,
        base: BaseType,
        time_zone: &TimeZone,
    ) -> impl Iterator<Item = Self> {
        value_list(value)
            .iter()
            .filter_map(move |value| Self::read(value, base, time_zone))
    }

    pub(super) fn into_text(self) -> String {
        match self {
            Self::Number(number) => Value::Float(number).to_text().into_owned(),
            Self::Day(day) => day.to_string(),
            Self::Text(text) => text,
        }
    }
}

fn read_number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(number) => Some(*number as f64),
        Value::Float(number) => Some(*number).filter(|number| number.is_finite()),
        Value::Bool(value) => Some(f64::from(*value)),
        Value::String(text) => crate::text::parse_number(text),
        Value::Null | Value::List(_) | Value::Map(_) => None,
    }
}

pub(super) fn is_checked(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::String(text)) => text == "true",
        _ => false,
    }
}

pub(super) fn fold(text: &str) -> String {
    crate::text::trim(text).to_lowercase()
}

impl FilterOperator {
    /// The operators that make sense for a property.
    pub fn for_base(base: BaseType) -> &'static [Self] {
        match base {
            BaseType::Number | BaseType::Date => &[
                Self::Is,
                Self::IsNot,
                Self::Greater,
                Self::GreaterOrEqual,
                Self::Less,
                Self::LessOrEqual,
                Self::IsEmpty,
                Self::IsNotEmpty,
            ],
            BaseType::Select | BaseType::Person | BaseType::Tags => {
                &[Self::Is, Self::IsNot, Self::IsEmpty, Self::IsNotEmpty]
            }
            BaseType::Checkbox => &[Self::Is],
            BaseType::Text | BaseType::Url | BaseType::Email | BaseType::Phone => &[
                Self::Is,
                Self::IsNot,
                Self::Contains,
                Self::NotContains,
                Self::IsEmpty,
                Self::IsNotEmpty,
            ],
        }
    }
}
