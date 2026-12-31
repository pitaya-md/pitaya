//! An option in the words of Pitaya.

use std::collections::HashSet;

use serde_json::{Map, Value, json};
use theme::{OptionName, Unit, parse_option_color};

use super::{Change, Effect, NOTHING, Trials};
use crate::theme::style_settings::{Declared, Kind, parse_color};

/// An option as Pitaya offers it.
pub(super) struct Offer {
    pub(super) id: String,
    pub(super) entry: Value,
    /// The name in Pitaya of each value in Obsidian, for a select.
    pub(super) values: Vec<(Option<String>, String, usize)>,
    is_on: bool,
}

impl Offer {
    /// Nothing for an option that changes nothing here.
    pub(super) fn new(
        option: &Declared,
        trials: [&Trials; 2],
        is_needed: impl Fn(usize) -> bool,
        plugin_is_on: bool,
        names: &mut Names,
    ) -> Option<Self> {
        let changes = |index: usize| {
            let changes = trials.map(|trials| trials.changes.get(index));
            changes.map(|change| change.filter(|change| !change.is_empty()))
        };
        let has_effect = |index| is_needed(index) || changes(index).iter().any(Option::is_some);
        let is_on = option.default_class(plugin_is_on).is_some();
        let mut values = Vec::new();
        let kind = match &option.kind {
            Kind::Toggle { .. } if !has_effect(0) => return None,
            Kind::Toggle { .. } => json!({ "type": "toggle", "default": is_on }),
            Kind::Classes(choices) | Kind::Values(choices) => {
                let default = choices
                    .default
                    .as_deref()
                    .filter(|_| plugin_is_on || matches!(option.kind, Kind::Values(_)));
                let default = default
                    .and_then(|default| choices.position(default))
                    .map_or(0, |index| index + 1);
                let mut own = HashSet::new();
                let mut entries = Vec::new();
                let nothing = (NOTHING, if default == 0 { "Default" } else { "None" });
                let all = choices.choices.iter();
                let all = all.map(|choice| (choice.value.as_str(), choice.name.as_str()));
                for (index, (value, name)) in [nothing].into_iter().chain(all).enumerate() {
                    if index != default && !has_effect(index) {
                        continue;
                    }
                    let id = unique(slug(value), |id| own.insert(id.to_owned()));
                    entries.push(json!({ "value": id, "name": name }));
                    if index == default {
                        entries.rotate_right(1);
                        values.insert(0, (Some(value.to_owned()), id, index));
                    } else {
                        values.push((Some(value.to_owned()), id, index));
                    }
                }
                if entries.len() < 2 {
                    return None;
                }
                let default = &values.first()?.1;
                json!({ "type": "select", "default": default, "choices": entries })
            }
            _ if !has_effect(0) => return None,
            Kind::Color { .. } => {
                let [light, dark] = trials.map(|trials| trials.color);
                let (light, dark) = (light.or(dark)?, dark.or(light)?);
                let default = json!({ "light": light.to_string(), "dark": dark.to_string() });
                json!({ "type": "color", "default": default })
            }
            Kind::Number {
                default,
                min,
                max,
                step,
                unit,
            } => json!({
                "type": "number",
                "default": default,
                "min": min,
                "max": if min < max { *max } else { min + step },
                "step": step,
                "unit": Unit::new(unit).map_or("", Unit::as_str),
            }),
        };
        let id = names.take(&option.id, values.iter().map(|(_, id, _)| id.as_str()));
        let mut entry = Map::new();
        entry.insert("id".into(), id.clone().into());
        entry.insert("name".into(), option.name.clone().into());
        if let Some(description) = &option.description {
            entry.insert("description".into(), description.clone().into());
        }
        if let Value::Object(kind) = kind {
            entry.extend(kind);
        }
        Some(Self {
            id,
            entry: entry.into(),
            values,
            is_on,
        })
    }

    /// The class that a value puts on `body`, as in a selector.
    pub(super) fn class_of(&self, value: usize) -> Option<String> {
        if self.values.is_empty() {
            return Some(format!(".option-{}", self.id));
        }
        let mut values = self.values.iter();
        let (_, name, _) = values.find(|(.., index)| *index == value)?;
        Some(format!(".option-{}-{name}", self.id))
    }

    /// `needed` is the class that must be there too.
    pub(super) fn effects(&self, trials: &Trials, needed: &str, all: &mut Vec<Effect>) {
        let class = format!(".option-{}", self.id);
        let mut add = |condition: String, opposite: String, change: &Change| {
            if !change.is_empty() {
                let (condition, opposite) = match needed {
                    "" => (condition, opposite),
                    needed => {
                        let opposite = format!(":not({needed}{condition})");
                        (format!(":where({needed}){condition}"), opposite)
                    }
                };
                all.push(Effect {
                    condition,
                    opposite,
                    change: change.named(&self.id),
                });
            }
        };
        if self.values.is_empty() {
            let Some(change) = trials.changes.first() else {
                return;
            };
            let absent = format!(":not({class})");
            return match self.is_on {
                true => add(absent, class, change),
                false => add(class, absent, change),
            };
        }
        for (_, value, index) in &self.values[1..] {
            if let Some(change) = trials.changes.get(*index) {
                let class = format!("{class}-{value}");
                add(class.clone(), format!(":not({class})"), change);
            }
        }
    }

    /// What the person chose, or `Some(None)` when it is what the theme does by itself. Nothing
    /// when Pitaya cannot have the choice.
    pub(super) fn choice(
        &self,
        option: &Declared,
        chosen: &Map<String, Value>,
    ) -> Option<Option<Value>> {
        let value = chosen.get(&option.key);
        let own = match &option.kind {
            Kind::Toggle { .. } => {
                let is_on = value?.as_bool()?;
                (is_on != self.is_on).then(|| is_on.into())
            }
            Kind::Classes(_) | Kind::Values(_) => {
                let value = value?.as_str()?;
                let mut values = self.values.iter();
                let position = values.position(|(own, ..)| own.as_deref() == Some(value))?;
                (position > 0).then(|| self.values[position].1.clone().into())
            }
            Kind::Color { .. } => {
                let of = |scheme: &str| {
                    let own = chosen.get(&format!("{}@@{scheme}", option.key));
                    let color = parse_color(own.or(value)?.as_str()?)?;
                    parse_option_color(&color.to_string()).map(|color| color.to_string())
                };
                let mut colors = Map::new();
                for scheme in ["light", "dark"] {
                    let default = &self.entry["default"][scheme];
                    if let Some(color) = of(scheme).filter(|color| default != color.as_str()) {
                        colors.insert(scheme.into(), color.into());
                    }
                }
                if colors.is_empty() && of("light").or_else(|| of("dark")).is_none() {
                    return None;
                }
                (!colors.is_empty()).then(|| colors.into())
            }
            Kind::Number {
                default, min, max, ..
            } => {
                let value = value?;
                let text = || value.as_str()?.parse().ok();
                let number: f64 = value.as_f64().or_else(text)?;
                (*min..=*max).contains(&number).then_some(())?;
                (number != *default).then(|| number.into())
            }
        };
        Some(own)
    }
}

/// The classes that the options of a theme make, which must differ.
#[derive(Default)]
pub(super) struct Names(HashSet<String>);

impl Names {
    fn take<'a>(&mut self, name: &str, values: impl Iterator<Item = &'a str> + Clone) -> String {
        unique(slug(name), |id| {
            let mut classes: Vec<_> = values
                .clone()
                .map(|value| format!("{id}-{value}"))
                .collect();
            classes.push(id.to_owned());
            let is_free = classes.iter().all(|class| !self.0.contains(class));
            if is_free {
                self.0.extend(classes);
            }
            is_free
        })
    }
}

fn unique(name: String, mut is_free: impl FnMut(&str) -> bool) -> String {
    let mut id = name.clone();
    let mut number = 2;
    while !is_free(&id) {
        id = format!("{name}-{number}");
        number += 1;
    }
    id
}

/// A name with only lowercase letters, digits and hyphens.
fn slug(name: &str) -> String {
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let slug = words.join("-").to_ascii_lowercase();
    match OptionName::new(&slug) {
        Some(_) => slug,
        None => "option".to_owned(),
    }
}
