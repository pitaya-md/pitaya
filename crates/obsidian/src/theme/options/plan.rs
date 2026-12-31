//! The pages that are tried for an option, and what may have to be chosen with it.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fmt::Write,
};

use css::{Color, ColorScheme};
use theme::parse_option_color;

use super::{MOST_CONDITIONS, Position};
use crate::theme::{
    convert::{Page, TEXT_SIZE},
    fit::Probes,
    style_settings::{Declared, Kind},
};

/// The pages that show what an option does.
pub(super) struct Plan {
    pub(super) color: Option<Color>,
    pub(super) probes: Option<Probes>,
    /// The classes on `body` before the person changes the option.
    pub(super) classes: Vec<String>,
    /// Those of each page.
    pub(super) pages: Vec<Vec<String>>,
    /// The variables that the plugin writes, each under a class of its own.
    pub(super) stylesheet: String,
}

impl Plan {
    pub(super) fn new(
        option: &Declared,
        index: usize,
        page: &Page,
        scheme: ColorScheme,
        classes: &[String],
    ) -> Self {
        let mut plan = Self {
            color: None,
            probes: None,
            classes: classes.to_vec(),
            pages: Vec::new(),
            stylesheet: String::new(),
        };
        let with = |class: &str| {
            let mut classes = classes.to_vec();
            classes.push(class.to_owned());
            classes
        };
        let without = |class: Option<&str>| {
            let classes = classes.iter();
            let classes = classes.filter(|own| Some(own.as_str()) != class);
            classes.cloned().collect::<Vec<_>>()
        };
        match &option.kind {
            Kind::Toggle { .. } => plan.pages.push(match classes.contains(&option.id) {
                true => without(Some(&option.id)),
                false => with(&option.id),
            }),
            Kind::Classes(choices) => {
                let own = choices.choices.iter().map(|choice| choice.value.as_str());
                let current = own.clone().find(|own| classes.iter().any(|it| it == own));
                let bare = without(current);
                plan.pages.push(bare.clone());
                plan.pages.extend(own.map(|class| {
                    let mut classes = bare.clone();
                    classes.push(class.to_owned());
                    classes
                }));
            }
            Kind::Values(choices) => {
                plan.pages.push(classes.to_vec());
                for (number, choice) in choices.choices.iter().enumerate() {
                    let value = match choices.is_quoted {
                        true => format!("'{}'", choice.value),
                        false => choice.value.clone(),
                    };
                    let is_safe = !value.contains([';', '{', '}']);
                    let value = format!("--{}: {value};", option.id);
                    plan.probe(index, number, if is_safe { &value } else { "" }, classes);
                }
            }
            Kind::Color {
                light,
                dark,
                variables,
                has_opacity,
            } => {
                let declared = match scheme {
                    ColorScheme::Light => light.or(*dark),
                    ColorScheme::Dark => dark.or(*light),
                };
                let color = page.variable(&format!("--{}", option.id)).or(declared);
                let color = color.map(|color| match has_opacity {
                    true => color,
                    false => Color { alpha: 1., ..color },
                });
                let color = color.and_then(|color| parse_option_color(&color.to_string()));
                let Some(color) = color else {
                    return plan;
                };
                plan.color = Some(color);
                let probes = Probes::colors(color);
                for (number, color) in probes.as_colors().iter().enumerate() {
                    let variables = variables.iter();
                    let variables: String = variables
                        .map(|(name, format)| format.declarations(name, *color, *has_opacity))
                        .collect();
                    plan.probe(index, number, &variables, classes);
                }
                plan.probes = Some(probes);
            }
            Kind::Number {
                default,
                min,
                max,
                unit,
                ..
            } => {
                let probes = Probes::numbers(*default, *min, *max, TEXT_SIZE, unit);
                for (number, value) in probes.as_numbers().iter().enumerate() {
                    let variable = format!("--{}: {value}{unit};", option.id);
                    plan.probe(index, number, &variable, classes);
                }
                plan.probes = Some(probes);
            }
        }
        plan
    }

    fn probe(&mut self, option: usize, number: usize, variables: &str, classes: &[String]) {
        let class = format!("probe-{option}-{number}");
        // The selectors of the plugin have two classes for a color, and one for the rest.
        let selector = format!("body.{class}.{class}");
        // Writing to a `String` cannot fail.
        writeln!(self.stylesheet, "{selector} {{ {variables} }}").ok();
        let mut classes = classes.to_vec();
        classes.push(class);
        self.pages.push(classes);
    }
}

/// Something that the person can choose in one option for another one to take effect.
#[derive(Clone)]
pub(super) struct Condition {
    pub(super) value: Position,
    pub(super) class: String,
    /// The class that it takes the place of.
    pub(super) replaces: Option<String>,
}

impl Condition {
    pub(super) fn on(&self, classes: &[String]) -> Vec<String> {
        let classes = classes.iter();
        let kept = classes.filter(|class| Some(*class) != self.replaces.as_ref());
        kept.chain([&self.class]).cloned().collect()
    }
}

/// The conditions that each option may have, by its position, the most likely first.
pub(super) struct Conditions(Vec<Vec<Condition>>);

impl Conditions {
    /// Looks for the rules of the theme that name an option next to the class of another one.
    pub(super) fn new(source: &str, declared: &[Declared], classes: &[String]) -> Self {
        let (mut by_class, mut by_variable) = (HashMap::new(), HashMap::new());
        for (option, declared) in declared.iter().enumerate() {
            match &declared.kind {
                Kind::Toggle { .. } => {
                    by_class.insert(declared.id.as_str(), Position { option, value: 0 });
                }
                Kind::Classes(choices) => {
                    let values = choices.choices.iter().enumerate();
                    by_class.extend(values.map(|(index, choice)| {
                        let value = index + 1;
                        (choice.value.as_str(), Position { option, value })
                    }));
                }
                Kind::Color { variables, .. } => {
                    by_variable.extend(variables.iter().map(|(name, _)| (name.as_str(), option)));
                }
                Kind::Values(_) | Kind::Number { .. } => {
                    by_variable.insert(declared.id.as_str(), option);
                }
            }
        }
        let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '-' | '_');
        let mut counts = vec![HashMap::<Position, usize>::new(); declared.len()];
        for rule in source.split('}') {
            let Some((selector, body)) = rule.rsplit_once('{') else {
                continue;
            };
            let words = selector.split(|letter| !is_name(letter));
            let named: HashSet<_> = words.filter_map(|word| by_class.get(word)).collect();
            let named: Vec<_> = named.into_iter().copied().collect();
            if named.is_empty() {
                continue;
            }
            let used = body.split("var(--").skip(1).filter_map(|used| {
                let name = used.split(|letter| !is_name(letter)).next()?;
                let part = name.rsplit_once('-').map(|(name, _)| name);
                let option = by_variable.get(name);
                option.or_else(|| by_variable.get(part?)).copied()
            });
            let used: HashSet<_> = used.chain(named.iter().map(|value| value.option)).collect();
            for option in used {
                for value in named.iter().filter(|value| value.option != option) {
                    *counts[option].entry(*value).or_default() += 1;
                }
            }
        }
        let conditions = counts.into_iter().map(|counts| {
            let mut counts: Vec<_> = counts.into_iter().collect();
            counts.sort_by_key(|(value, count)| (Reverse(*count), value.option, value.value));
            let conditions = counts.into_iter();
            let conditions = conditions
                .filter_map(|(value, _)| declared[value.option].condition(value, classes));
            conditions.take(MOST_CONDITIONS).collect()
        });
        Self(conditions.collect())
    }

    pub(super) fn of(&self, option: usize) -> &[Condition] {
        &self.0[option]
    }
}
