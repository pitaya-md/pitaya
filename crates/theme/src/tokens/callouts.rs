use std::collections::HashMap;

use css::Color;
use indexmap::IndexMap;
use serde::Serialize;

use super::{Reader, TokenGroup, serialize_css};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Callout {
    #[serde(serialize_with = "serialize_css")]
    pub color: Color,
    #[serde(serialize_with = "serialize_css")]
    pub background_color: Color,
}

/// Callouts by type, such as `note`. Community themes may add types.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Callouts(IndexMap<Box<str>, Callout>);

/// A type of callout that something else than the theme declares, such as a plugin. What it leaves
/// out stays as the theme has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalloutType {
    /// The name that its look goes by. A callout can also have one of its other names.
    pub name: Box<str>,
    /// The title of a callout that has none.
    pub label: Option<Box<str>>,
    pub color: Option<Color>,
    pub background_color: Option<Color>,
}

/// Declared types by each of their names, in lower case.
pub type CalloutTypes = HashMap<Box<str>, CalloutType>;

const PREFIX: &str = "--callout-";
const COLOR: &str = "-color";
const BACKGROUND: &str = "-bg";

impl Callouts {
    pub fn get(&self, kind: &str) -> Option<Callout> {
        self.0.get(kind).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, Callout)> {
        self.0.iter().map(|(kind, callout)| (&**kind, *callout))
    }

    /// A new type starts out as a note, so a theme can set only one of its colors.
    fn entry(&mut self, kind: &str) -> &mut Callout {
        let note = self.get("note").unwrap_or(Callout {
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
        });
        self.0.entry(kind.into()).or_insert(note)
    }
}

impl<'a> FromIterator<(&'a str, Callout)> for Callouts {
    fn from_iter<I: IntoIterator<Item = (&'a str, Callout)>>(callouts: I) -> Self {
        Self(
            callouts
                .into_iter()
                .map(|(kind, callout)| (kind.into(), callout))
                .collect(),
        )
    }
}

impl TokenGroup for Callouts {
    fn visit(&self, visit: &mut dyn FnMut(&str, String)) {
        for (kind, callout) in self.iter() {
            let color = callout.color.to_string();
            let background = callout.background_color.to_string();
            visit(&format!("{PREFIX}{kind}{COLOR}"), color);
            visit(&format!("{PREFIX}{kind}{BACKGROUND}"), background);
        }
    }

    fn follow(&mut self, other: &Self, keeps: &dyn Fn(&str) -> bool) {
        for (kind, callout) in other.iter() {
            if !keeps(&format!("{PREFIX}{kind}{COLOR}")) {
                self.entry(kind).color = callout.color;
            }
            if !keeps(&format!("{PREFIX}{kind}{BACKGROUND}")) {
                self.entry(kind).background_color = callout.background_color;
            }
        }
    }

    fn read(&mut self, reader: &mut Reader<'_>) {
        let mut names = reader.names_starting_with(PREFIX);
        names.sort_by_key(|name| !name.starts_with("--callout-note-"));
        for name in names {
            let rest = &name[PREFIX.len()..];
            if let Some(kind) = rest.strip_suffix(COLOR) {
                if let Some(color) = reader.value(name) {
                    self.entry(kind).color = color;
                }
            } else if let Some(kind) = rest.strip_suffix(BACKGROUND)
                && let Some(color) = reader.value(name)
            {
                self.entry(kind).background_color = color;
            }
        }
    }
}
