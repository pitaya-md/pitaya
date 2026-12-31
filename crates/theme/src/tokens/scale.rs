use css::Color;
use indexmap::IndexMap;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use super::{Reader, TokenGroup};

/// Colors by step, such as `50` or `d-900`. Community themes may add steps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scale(IndexMap<Box<str>, Color>);

impl Scale {
    pub fn get(&self, step: &str) -> Option<Color> {
        self.0.get(step).copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, Color)> {
        self.0.iter().map(|(step, color)| (&**step, *color))
    }
}

impl<'a> FromIterator<(&'a str, Color)> for Scale {
    fn from_iter<I: IntoIterator<Item = (&'a str, Color)>>(steps: I) -> Self {
        Self(
            steps
                .into_iter()
                .map(|(step, color)| (step.into(), color))
                .collect(),
        )
    }
}

impl Serialize for Scale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (step, color) in self.iter() {
            map.serialize_entry(step, &color.to_string())?;
        }
        map.end()
    }
}

macro_rules! scales {
    ($($scale:ident $prefix:literal;)*) => {
        const PREFIXES: &[&str] = &[$($prefix,)*];

        #[derive(Clone, Debug, PartialEq, Serialize)]
        #[serde(rename_all = "camelCase")]
        pub struct Primitive {
            $(pub $scale: Scale,)*
        }

        impl TokenGroup for Primitive {
            fn visit(&self, visit: &mut dyn FnMut(&str, String)) {
                $(for (step, color) in self.$scale.iter() {
                    visit(&format!("{}{step}", $prefix), color.to_string());
                })*
            }

            fn follow(&mut self, other: &Self, keeps: &dyn Fn(&str) -> bool) {
                $(for (step, color) in other.$scale.iter() {
                    if !keeps(&format!("{}{step}", $prefix)) {
                        self.$scale.0.insert(step.into(), color);
                    }
                })*
            }

            fn read(&mut self, reader: &mut Reader<'_>) {
                $(for name in reader.names_starting_with($prefix) {
                    if let Some(step) = step_of(name, $prefix)
                        && let Some(color) = reader.value(name)
                    {
                        self.$scale.0.insert(step.into(), color);
                    }
                })*
            }
        }
    };
}

scales! {
    stone "--stone-";
    mist "--mist-";
    ink "--ink-";
    slate "--slate-";
    amber "--amber-";
    rose "--rose-";
    amber_dark "--amber-d-";
    rose_dark "--rose-d-";
    red "--red-";
    green "--green-";
    yellow "--yellow-";
}

/// `--amber-d-900` belongs to `--amber-d-` alone, while `--red-d-900` is a step of `--red-`.
fn step_of<'a>(name: &'a str, prefix: &str) -> Option<&'a str> {
    let step = name.strip_prefix(prefix)?;
    let is_in_longer_scale = PREFIXES
        .iter()
        .any(|other| other.len() > prefix.len() && name.starts_with(other));
    let digits = step.strip_prefix("d-").unwrap_or(step);
    let is_step = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    (is_step && !is_in_longer_scale).then_some(step)
}
