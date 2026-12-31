//! Turns the options that a theme declares for Style Settings into options of Pitaya. Each value is
//! tried on the page of Obsidian, and what changes there is what the option does here.

use std::{
    borrow::Cow,
    cell::OnceCell,
    collections::HashSet,
    num::NonZero,
    panic::resume_unwind,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, ScopedJoinHandle},
};

use css::{Color, ColorScheme};
use serde_json::{Map, Value};
use theme::MOST_OPTIONS;

use super::{
    convert::{Converter, Look, Sheets, block},
    fit::{Fit, Probes, VARIABLE},
    pictures::{PictureFiles, Pictures},
    rules::{Declaration, Rule},
    style_settings::{self, CLASS, Choices, Declared, Kind},
};

mod offer;
mod plan;

use offer::{Names, Offer};
use plan::{Condition, Conditions, Plan};

/// The choice of a select that puts nothing on the page.
const NOTHING: &str = "none";
/// Fewer options under a heading go with those of the heading around it.
const LEAST_IN_GROUP: usize = 3;
/// How many values of other options are tried for one that does nothing alone.
const MOST_CONDITIONS: usize = 3;
const SCHEMES: [ColorScheme; 2] = [ColorScheme::Light, ColorScheme::Dark];

/// A theme with its options.
#[derive(Default)]
pub(super) struct Converted {
    /// For the light and for the dark look. One is empty when the theme says nothing about it.
    pub stylesheets: [String; 2],
    /// As in the manifest of a theme.
    pub options: Vec<Value>,
    /// What the person chose in Obsidian, by the id of the option.
    pub choices: Map<String, Value>,
    pub left_out: LeftOutOptions,
    pub pictures: Pictures,
}

/// What a theme lets the person choose in Obsidian and not in Pitaya.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftOutOptions {
    pub count: usize,
    /// How many of them the person had changed.
    pub chosen: usize,
}

/// Converts a theme. `chosen` is what the plugin keeps, when it is on in Obsidian.
pub(super) fn convert(source: &str, chosen: Option<&Map<String, Value>>) -> Converted {
    let (declared, others) = style_settings::read(source);
    let classes: Vec<_> = declared
        .iter()
        .filter_map(|option| option.default_class(chosen.is_some()))
        .chain(chosen.map(|_| CLASS.to_owned()))
        .collect();
    let files = Arc::<PictureFiles>::default();
    let looks = thread::scope(|scope| {
        let looks = SCHEMES.map(|scheme| {
            let (declared, classes) = (&declared, &classes);
            let sheets = Sheets::new(source, scheme, Arc::clone(&files));
            scope.spawn(move || SchemeLook::new(source, sheets, declared, classes))
        });
        looks.map(|look| {
            look.join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    });

    let mut names = Names::default();
    let mut groups = Vec::new();
    let mut converted = Converted {
        left_out: LeftOutOptions {
            count: others.len(),
            chosen: others.iter().filter(|key| is_chosen(key, chosen)).count(),
        },
        ..Converted::default()
    };
    let mut needed = HashSet::new();
    for trials in looks.iter().flat_map(|look| &look.options) {
        let is_used = trials.changes.iter().any(|change| !change.is_empty());
        needed.extend(trials.needs.filter(|_| is_used));
    }
    let mut offers = Vec::new();
    let mut combined = Combined::new(&classes);
    for (index, option) in declared.iter().enumerate() {
        let of_schemes = [&looks[0].options[index], &looks[1].options[index]];
        let offer = match converted.options.len() < MOST_OPTIONS {
            true => {
                let is_needed = |value| {
                    needed.contains(&Position {
                        option: index,
                        value,
                    })
                };
                Offer::new(option, of_schemes, is_needed, chosen.is_some(), &mut names)
            }
            false => None,
        };
        let was_chosen = is_chosen(&option.key, chosen);
        let choice = offer.as_ref().zip(chosen);
        let choice = choice.and_then(|(offer, chosen)| offer.choice(option, chosen));
        if was_chosen && choice.is_none() {
            converted.left_out.chosen += 1;
        }
        match &offer {
            Some(offer) => {
                if let Some(Some(choice)) = choice {
                    combined.add(option, offer, &choice);
                    converted.choices.insert(offer.id.clone(), choice);
                }
                converted.options.push(offer.entry.clone());
                groups.push(&option.headings);
            }
            None => converted.left_out.count += 1,
        }
        offers.push(offer);
    }
    for (entry, headings) in converted.options.iter_mut().zip(&groups) {
        let count = groups.iter().filter(|own| *own == headings).count();
        entry["group"] = match headings {
            (first, Some(last)) if count >= LEAST_IN_GROUP => format!("{first}: {last}"),
            (first, _) => first.clone(),
        }
        .into();
    }
    converted.stylesheets = looks.map(|look| {
        let (mut effects, mut measures) = (Vec::new(), Vec::new());
        for ((offer, trials), option) in offers.iter().zip(&look.options).zip(&declared) {
            let Some(offer) = offer else {
                continue;
            };
            let effects = match option.kind {
                Kind::Toggle { .. } | Kind::Classes(_) => &mut effects,
                _ => &mut measures,
            };
            let needed = match trials.needs {
                None => Some(String::new()),
                Some(needed) => {
                    let offer = offers[needed.option].as_ref();
                    offer.and_then(|offer| offer.class_of(needed.value))
                }
            };
            if let Some(needed) = needed {
                offer.effects(trials, &needed, effects);
            }
        }
        effects.extend(look.combined(&combined, &effects));
        effects.extend(measures);
        look.stylesheet(&effects)
    });
    converted.pictures = files.take(&converted.stylesheets);
    converted
}

fn join<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    thread.join().unwrap_or_else(|panic| resume_unwind(panic))
}

/// What an option does to the page in one color scheme, in the order of its values.
#[derive(Default)]
struct Trials {
    /// The color that the option has before the person changes it.
    color: Option<Color>,
    changes: Vec<Change>,
    /// What must be chosen in another option for this one to do anything.
    needs: Option<Position>,
}

/// Where a value of an option is. The first value of a select is that it does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Position {
    option: usize,
    value: usize,
}

/// How a page differs from the one that the theme shows by itself.
#[derive(Clone, Debug, Default, PartialEq)]
struct Change {
    set: Vec<Rule>,
    /// What the theme sets by itself and this page does not have.
    unset: Vec<(&'static str, Cow<'static, str>)>,
}

/// What an option does under one condition on `body`.
struct Effect {
    condition: String,
    /// The same condition, when it is not met.
    opposite: String,
    change: Change,
}

/// A theme in one color scheme, with everything that its options do.
struct SchemeLook {
    sheets: Sheets,
    converter: Converter,
    base: Vec<Rule>,
    options: Vec<Trials>,
}

impl SchemeLook {
    fn new(source: &str, sheets: Sheets, declared: &[Declared], classes: &[String]) -> Self {
        let scheme = sheets.scheme();
        let converter = Converter::new(&sheets, classes);
        let base = converter.rules();
        let mut look = Self {
            sheets,
            converter,
            base,
            options: Vec::new(),
        };
        if look.base.is_empty() || declared.is_empty() {
            look.options = declared.iter().map(|_| Trials::default()).collect();
            return look;
        }
        let page = look.sheets.page(classes);
        let conditions = Conditions::new(source, declared, classes);
        let plans: Vec<_> = declared
            .iter()
            .enumerate()
            .map(|(index, option)| Plan::new(option, index, &page, scheme, classes))
            .collect();
        let added: String = plans.iter().map(|plan| plan.stylesheet.as_str()).collect();
        let sheets = look.sheets.with(&added);
        // Some options take much longer than others, so each thread takes the next one.
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        let next = AtomicUsize::new(0);
        let work = || {
            let mut done = Vec::new();
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(plan) = plans.get(index) else {
                    return done;
                };
                done.push((index, look.trials(plan, &sheets, conditions.of(index))));
            }
        };
        let mut trials = thread::scope(|scope| {
            let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            threads.into_iter().flat_map(join).collect::<Vec<_>>()
        });
        trials.sort_by_key(|(index, _)| *index);
        look.options = trials.into_iter().map(|(_, trials)| trials).collect();
        look
    }

    fn trials(&self, plan: &Plan, sheets: &Sheets, conditions: &[Condition]) -> Trials {
        let conditions = conditions.iter().map(Some);
        for condition in [None].into_iter().chain(conditions) {
            let changes = self.changes(plan, sheets, condition);
            if changes.iter().any(|change| !change.is_empty()) {
                return Trials {
                    color: plan.color,
                    changes,
                    needs: condition.map(|condition| condition.value),
                };
            }
        }
        Trials {
            color: plan.color,
            ..Trials::default()
        }
    }

    /// What each page of an option changes, compared with the page without the option.
    fn changes(&self, plan: &Plan, sheets: &Sheets, condition: Option<&Condition>) -> Vec<Change> {
        let on = |classes: &[String]| match condition {
            Some(condition) => condition.on(classes),
            None => classes.to_vec(),
        };
        let look = |classes: &[String]| self.converter.look_of(&sheets.page(&on(classes)));
        let own = OnceCell::new();
        let before = || match condition {
            Some(_) => own.get_or_init(|| look(&plan.classes)),
            None => &self.converter.look,
        };
        if let Some(probes) = &plan.probes {
            // Most options do nothing here, and one page is enough to know it.
            let [others @ .., last] = &plan.pages[..] else {
                return Vec::new();
            };
            let last = look(last);
            if last == *before() {
                return Vec::new();
            }
            let mut looks: Vec<_> = others.iter().map(|classes| look(classes)).collect();
            looks.push(last);
            return vec![fitted(before(), &looks, probes)];
        }
        let rules = sheets.rules_of(&on(&plan.classes));
        let changes =
            plan.pages
                .iter()
                .map(|classes| match sheets.rules_of(&on(classes)) == rules {
                    true => Change::default(),
                    false => self.change(before(), &look(classes)),
                });
        changes.collect()
    }

    fn change(&self, theirs: &Look, look: &Look) -> Change {
        let mut change = Change::default();
        for rule in look.all() {
            let before = theirs.rule(rule.selector);
            let declarations = rule.declarations.iter();
            let declarations: Vec<_> = declarations
                .filter(|declaration| !before.contains(declaration))
                .cloned()
                .collect();
            if !declarations.is_empty() {
                change.set.push(Rule {
                    selector: rule.selector,
                    declarations,
                });
            }
        }
        for rule in &self.base {
            let now = look.rule(rule.selector);
            let names = rule.declarations.iter().map(|(name, _)| name);
            let before = theirs.rule(rule.selector);
            let has = |rule: &[Declaration], name: &str| rule.iter().any(|(own, _)| *own == name);
            let gone = names.filter(|name| has(before, name) && !has(now, name));
            change
                .unset
                .extend(gone.map(|name| (rule.selector, name.clone())));
        }
        change
    }

    /// Each option is tried alone, so what the person chose for several may not add up to what
    /// they saw. This is how it looks together, as long as none of these choices changes.
    fn combined(&self, combined: &Combined, effects: &[Effect]) -> Option<Effect> {
        let [first, others @ ..] = &combined.conditions[..] else {
            return None;
        };
        if others.is_empty() || self.base.is_empty() {
            return None;
        }
        let look = self.converter.look_of(&self.sheets.page(&combined.classes));
        let mut change = self.change(&self.converter.look, &look);
        for rule in effects.iter().flat_map(|effect| &effect.change.set) {
            let theirs = look.rule(rule.selector);
            let names = rule.declarations.iter().map(|(name, _)| name);
            for name in names {
                let theirs = theirs.iter().find(|(own, _)| own == name);
                if let Some(declaration) = theirs {
                    change.add(rule.selector, declaration);
                }
            }
        }
        change.unset.clear();
        let condition = format!(":where({}){first}", others.concat());
        (!change.is_empty()).then(|| Effect {
            opposite: format!(":not({condition})"),
            condition,
            change,
        })
    }

    fn stylesheet(&self, effects: &[Effect]) -> String {
        if self.base.is_empty() {
            return String::new();
        }
        let mut text = String::new();
        for rule in &self.base {
            self.write_base(rule, effects, &mut text);
        }
        for Effect {
            condition, change, ..
        } in effects
        {
            for rule in &change.set {
                let selector = under(condition, rule.selector);
                text.push_str(&block(&selector, &rule.declarations));
            }
        }
        text
    }

    /// Writes a rule of the theme. What an option takes away applies only while it does not.
    fn write_base(&self, rule: &Rule, effects: &[Effect], text: &mut String) {
        let mut groups: Vec<(String, Vec<_>)> = vec![(String::new(), Vec::new())];
        for declaration in &rule.declarations {
            let taken = (rule.selector, declaration.0.clone());
            let effects = effects.iter();
            let guards: String = effects
                .filter(|effect| effect.change.unset.contains(&taken))
                .map(|effect| effect.opposite.as_str())
                .collect();
            match groups.iter_mut().find(|(own, _)| *own == guards) {
                Some((_, declarations)) => declarations.push(declaration),
                None => groups.push((guards, vec![declaration])),
            }
        }
        for (guards, declarations) in groups {
            if guards.is_empty() {
                if !declarations.is_empty() || rule.selector == "body" {
                    text.push_str(&block(rule.selector, declarations));
                }
                continue;
            }
            let selector = under(&format!(":where({guards})"), rule.selector);
            text.push_str(&block(&selector, declarations));
        }
    }
}

/// What follows a color or a number, written with the variable of the option.
fn fitted(theirs: &Look, looks: &[Look], probes: &Probes) -> Change {
    let [first, others @ ..] = looks else {
        return Change::default();
    };
    let mut change = Change::default();
    for rule in first.all() {
        let before = theirs.rule(rule.selector);
        let others: Vec<_> = others.iter().map(|look| look.rule(rule.selector)).collect();
        let declarations = rule.declarations.iter().filter_map(|declaration| {
            let (name, value) = declaration;
            let same = others.iter().map(|rule| {
                let own = rule.iter().find(|(own, _)| own == name);
                own.map(|(_, value)| value.as_str())
            });
            let values: Option<Vec<_>> = [Some(value.as_str())].into_iter().chain(same).collect();
            let values = values?;
            if values.iter().all(|other| other == value) && before.contains(declaration) {
                return None;
            }
            Some((name.clone(), probes.fit(&values)?.value))
        });
        let declarations: Vec<_> = declarations.collect();
        if !declarations.is_empty() {
            change.set.push(Rule {
                selector: rule.selector,
                declarations,
            });
        }
    }
    let values = change.set.iter().flat_map(|rule| &rule.declarations);
    match values.into_iter().any(|(_, value)| Fit::follows(value)) {
        true => change,
        false => Change::default(),
    }
}

/// A selector of Pitaya while `body` meets a condition.
fn under(condition: &str, selector: &str) -> String {
    if selector == "body" {
        return format!("body{condition}");
    }
    let selectors = selector.split(", ");
    let selectors: Vec<_> = selectors
        .map(|selector| format!("body{condition} {selector}"))
        .collect();
    selectors.join(", ")
}

/// The switches and choices that the person changed, all together.
struct Combined {
    /// The classes that they had on `body` in Obsidian.
    classes: Vec<String>,
    /// What says the same in Pitaya.
    conditions: Vec<String>,
}

impl Combined {
    fn new(classes: &[String]) -> Self {
        Self {
            classes: classes.to_vec(),
            conditions: Vec::new(),
        }
    }

    fn add(&mut self, option: &Declared, offer: &Offer, choice: &Value) {
        match &option.kind {
            Kind::Toggle { .. } => {
                let class = format!(".option-{}", offer.id);
                self.classes.retain(|class| *class != option.id);
                self.conditions.push(match choice == &Value::Bool(true) {
                    true => {
                        self.classes.push(option.id.clone());
                        class
                    }
                    false => format!(":not({class})"),
                });
            }
            Kind::Classes(choices) => {
                let mut values = offer.values.iter();
                let Some((Some(value), name, _)) = values.find(|(_, name, _)| choice == name)
                else {
                    return;
                };
                self.classes
                    .retain(|class| choices.position(class).is_none());
                if value != NOTHING {
                    self.classes.push(value.clone());
                }
                self.conditions.push(format!(".option-{}-{name}", offer.id));
            }
            _ => {}
        }
    }
}

impl Change {
    fn add(&mut self, selector: &'static str, declaration: &Declaration) {
        let rule = self.set.iter_mut().find(|rule| rule.selector == selector);
        match rule {
            Some(rule) if rule.declarations.contains(declaration) => {}
            Some(rule) => rule.declarations.push(declaration.clone()),
            None => self.set.push(Rule {
                selector,
                declarations: vec![declaration.clone()],
            }),
        }
    }

    /// The change with the variable of the option.
    fn named(&self, id: &str) -> Self {
        let mut change = self.clone();
        let rules = change.set.iter_mut();
        for (_, value) in rules.flat_map(|rule| &mut rule.declarations) {
            if Fit::follows(value) {
                *value = value.replace(VARIABLE, &format!("var(--option-{id})"));
            }
        }
        change
    }

    fn is_empty(&self) -> bool {
        self.set.is_empty() && self.unset.is_empty()
    }
}

impl Declared {
    /// The class that is on `body` before the person changes the option.
    fn default_class(&self, plugin_is_on: bool) -> Option<String> {
        let class = match &self.kind {
            Kind::Toggle { default: true } => &self.id,
            Kind::Classes(choices) => {
                let default = choices.default.as_deref()?;
                &choices.choices[choices.position(default)?].value
            }
            _ => return None,
        };
        (plugin_is_on && class != NOTHING).then(|| class.clone())
    }

    /// Nothing for a value that the option has already.
    fn condition(&self, value: Position, classes: &[String]) -> Option<Condition> {
        let (class, replaces) = match &self.kind {
            Kind::Toggle { .. } => (&self.id, None),
            Kind::Classes(choices) => {
                let mut own = choices.choices.iter().map(|choice| &choice.value);
                let current = own.clone().find(|own| classes.contains(own));
                (own.nth(value.value.checked_sub(1)?)?, current.cloned())
            }
            _ => return None,
        };
        (!classes.contains(class)).then(|| Condition {
            value,
            class: class.clone(),
            replaces,
        })
    }
}

/// Whether the plugin keeps anything for an option.
fn is_chosen(key: &str, chosen: Option<&Map<String, Value>>) -> bool {
    let keys = ["", "@@light", "@@dark"].map(|end| format!("{key}{end}"));
    chosen.is_some_and(|chosen| keys.iter().any(|key| chosen.contains_key(key)))
}

impl Choices {
    fn position(&self, value: &str) -> Option<usize> {
        self.choices.iter().position(|choice| choice.value == value)
    }
}
