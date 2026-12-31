use std::fmt;

use css::{Issue, Longhand, Value};
use gpui::SharedString;

/// Something that a plugin uses and that is not drawn, or not as a browser would.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unsupported {
    Element(SharedString),
    /// What a control or another element has that is not drawn.
    Attribute {
        element: SharedString,
        attribute: SharedString,
    },
    /// A name that no icon has.
    Icon(SharedString),
    Property(SharedString),
    Value {
        property: SharedString,
        value: SharedString,
    },
    /// A part of a selector, such as `::marker`. Rules that use it do not apply.
    Selector(SharedString),
    /// `@container` and the like.
    AtRule(SharedString),
    MediaCondition(SharedString),
}

impl Unsupported {
    pub(crate) fn value(property: Longhand, value: &Value) -> Self {
        Self::Value {
            property: property.name().into(),
            value: value.to_string().into(),
        }
    }

    /// `None` for mistakes in the sheet itself, which no browser would apply either.
    pub(crate) fn from_issue(issue: &Issue) -> Option<Self> {
        let text = |text: &str| SharedString::from(text.to_owned());
        Some(match issue {
            Issue::UnsupportedProperty(property) => Self::Property(text(property)),
            Issue::UnsupportedValue { property, value } => Self::Value {
                property: text(property),
                value: text(value),
            },
            Issue::UnsupportedSelector { feature, .. } => Self::Selector(text(feature)),
            Issue::SelectorTooComplex(selector) => Self::Selector(text(selector)),
            Issue::UnsupportedAtRule(rule) => Self::AtRule(text(&format!("@{rule}"))),
            Issue::UnsupportedMediaCondition(condition) => Self::MediaCondition(text(condition)),
            _ => return None,
        })
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Element(name) => write!(formatter, "<{name}>"),
            Self::Attribute { element, attribute } => {
                write!(formatter, "{attribute} of <{element}>")
            }
            Self::Property(name)
            | Self::Selector(name)
            | Self::AtRule(name)
            | Self::MediaCondition(name) => formatter.write_str(name),
            Self::Icon(name) => write!(formatter, "the icon {name}"),
            Self::Value { property, value } => write!(formatter, "{property}: {value}"),
        }
    }
}
