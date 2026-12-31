use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::custom_property::{CustomDeclaration, CustomProperties, Expansion};
use crate::diagnostic::excerpt;
use crate::parse::{Context, parser};
use crate::property::{Assignments, Property};
use crate::stylesheet::{Declaration, DeclarationKind, PropertyValue, StyleRule, Stylesheet};
use crate::stylist::{Match, RuleId, Stylist};
use crate::{
    Color, Diagnostic, Element, Environment, Issue, Location, Longhand, PseudoElement, Value,
};

/// The values of every property set on an element or inherited by it. A property without a value
/// has its initial one.
#[derive(Clone, Debug)]
pub struct ComputedStyle {
    /// Sorted by property.
    values: Vec<ComputedValue>,
    variables: Arc<CustomProperties>,
    font_size: f32,
    root_font_size: f32,
}

#[derive(Clone, Debug)]
struct ComputedValue {
    longhand: Longhand,
    value: Value,
    /// The sheet of the winning declaration. `None` when the value is only inherited.
    sheet: Option<u32>,
}

impl ComputedStyle {
    pub fn get(&self, longhand: Longhand) -> Option<&Value> {
        let index = self
            .values
            .binary_search_by_key(&longhand, |computed| computed.longhand)
            .ok()?;
        let value = &self.values[index].value;
        (*value != Value::Initial).then_some(value)
    }

    /// The values that rules set on this element, leaving out what it only inherits.
    pub fn declared(&self) -> impl Iterator<Item = (Longhand, &Value)> {
        self.values
            .iter()
            .filter(|computed| computed.sheet.is_some())
            .map(|computed| (computed.longhand, &computed.value))
    }

    /// The part of [`Self::declared`] that comes from one sheet, by its index in the stylist.
    pub fn declared_by(&self, sheet: usize) -> impl Iterator<Item = (Longhand, &Value)> {
        self.values
            .iter()
            .filter(move |computed| computed.sheet.is_some_and(|index| index as usize == sheet))
            .map(|computed| (computed.longhand, &computed.value))
    }

    pub fn variable(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(|property| &*property.value)
    }

    pub fn variable_location(&self, name: &str) -> Option<&Location> {
        self.variables.get(name).map(|property| &property.location)
    }

    pub fn variables(&self) -> impl Iterator<Item = (&str, &str)> {
        self.variables
            .iter()
            .map(|(name, property)| (name, &*property.value))
    }

    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    pub fn color(&self) -> Color {
        match self.get(Longhand::Color) {
            Some(Value::Color(color)) => *color,
            _ => Color::BLACK,
        }
    }
}

/// Resolves the elements of one tree, parents before children. It remembers what elements have in
/// common, so keep one for a whole pass and drop it when the tree or the environment changes.
pub struct Resolver<'a> {
    stylist: &'a Stylist,
    /// The `style` attributes seen so far. Their rules come after those of the stylist's sheets.
    style_attributes: Vec<&'a Stylesheet>,
    environment: Environment,
    media: Vec<Vec<bool>>,
    variables: FxHashMap<VariablesKey, SharedVariables>,
    values: FxHashMap<ValueKey, CachedValue>,
    diagnostics: Vec<Diagnostic>,
    reported: FxHashSet<Diagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DeclarationId {
    rule: RuleId,
    index: u32,
}

type VariablesKey = (usize, SmallVec<[DeclarationId; 4]>);

struct SharedVariables {
    variables: Arc<CustomProperties>,
    /// Keeps the address in the key from being reused.
    _inherited: Arc<CustomProperties>,
}

#[derive(PartialEq, Eq, Hash)]
struct ValueKey {
    declaration: DeclarationId,
    variables: usize,
    font_size: u32,
    parent_font_size: u32,
    parent_font_weight: u32,
    root_font_size: u32,
    color: [u32; 4],
}

struct CachedValue {
    /// `None` when the declaration is invalid once its variables are known.
    assignments: Option<Arc<Assignments>>,
    /// Keeps the address in the key from being reused.
    _variables: Arc<CustomProperties>,
}

struct Winners {
    longhands: [Option<DeclarationId>; Longhand::COUNT],
    variables: Vec<DeclarationId>,
}

impl<'a> Resolver<'a> {
    pub fn new(stylist: &'a Stylist, environment: Environment) -> Self {
        let media = stylist
            .sheets()
            .iter()
            .map(|sheet| evaluate_media(sheet, &environment))
            .collect();
        Self {
            stylist,
            style_attributes: Vec::new(),
            environment,
            media,
            variables: FxHashMap::default(),
            values: FxHashMap::default(),
            diagnostics: Vec::new(),
            reported: FxHashSet::default(),
        }
    }

    pub fn resolve<E: Element>(
        &mut self,
        element: &E,
        parent: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        let matches = self.matches(element);
        self.cascade(&matches, parent)
    }

    /// Resolves an element with the declarations of its `style` attribute, which win over rules.
    pub fn resolve_styled<E: Element>(
        &mut self,
        element: &E,
        style: Option<&'a Stylesheet>,
        parent: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        let matches = self.matches(element);
        self.cascade_with(&matches, style, parent)
    }

    /// Resolves an element from what [`Self::matches`] returned for it and its `style` attribute.
    pub fn cascade_with(
        &mut self,
        matches: &[Match<'a>],
        style: Option<&'a Stylesheet>,
        parent: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        let rule = style.map(|style| {
            let sheet = self.stylist.sheets().len() + self.style_attributes.len();
            self.style_attributes.push(style);
            RuleId {
                sheet: sheet as u32,
                rule: 0,
            }
        });
        self.cascade_styled(matches, rule, parent)
    }

    /// Resolves what rules say about a pseudo-element. `None` when they say nothing.
    pub fn resolve_pseudo_element<E: Element>(
        &mut self,
        element: &E,
        pseudo_element: PseudoElement,
        style: &ComputedStyle,
    ) -> Option<ComputedStyle> {
        let matches = self.matches_of(element, Some(pseudo_element));
        (!matches.is_empty()).then(|| self.cascade(&matches, Some(style)))
    }

    pub fn matches<E: Element>(&mut self, element: &E) -> Vec<Match<'a>> {
        self.matches_of(element, None)
    }

    pub fn matches_of<E: Element>(
        &mut self,
        element: &E,
        pseudo_element: Option<PseudoElement>,
    ) -> Vec<Match<'a>> {
        let mut too_complex = Vec::new();
        let mut matches = self.stylist.matches(element, pseudo_element, |rejected| {
            too_complex.push(Diagnostic {
                location: rejected.location(),
                issue: Issue::SelectorTooComplex(rejected.selector().into()),
            });
        });
        matches.retain(|matched| self.is_active(matched));
        for diagnostic in too_complex {
            self.report(diagnostic.location, diagnostic.issue);
        }
        matches
    }

    pub fn active_selectors(&self) -> impl Iterator<Item = Match<'a>> {
        self.stylist
            .selectors()
            .filter(|matched| self.is_active(matched))
    }

    fn is_active(&self, matched: &Match<'_>) -> bool {
        let (_, rule) = self.stylist.rule(matched.rule_id);
        rule.media
            .is_none_or(|media| self.media[matched.rule_id.sheet as usize][media])
    }

    /// What could not be resolved so far. Each problem appears once, however many elements it
    /// affects.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    fn report(&mut self, location: Location, issue: Issue) {
        let diagnostic = Diagnostic { location, issue };
        if self.reported.insert(diagnostic.clone()) {
            self.diagnostics.push(diagnostic);
        }
    }

    fn declaration(&self, id: DeclarationId) -> (&'a Stylesheet, &'a Declaration) {
        let (sheet, rule) = self.rule(id.rule);
        (sheet, &rule.declarations[id.index as usize])
    }

    fn rule(&self, id: RuleId) -> (&'a Stylesheet, &'a StyleRule) {
        match (id.sheet as usize).checked_sub(self.stylist.sheets().len()) {
            Some(index) => {
                let sheet = self.style_attributes[index];
                (sheet, &sheet.rules[id.rule as usize])
            }
            None => self.stylist.rule(id),
        }
    }

    /// Resolves an element from what [`Self::matches`] returned for it.
    pub fn cascade(
        &mut self,
        matches: &[Match<'a>],
        parent: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        self.cascade_styled(matches, None, parent)
    }

    fn cascade_styled(
        &mut self,
        matches: &[Match<'a>],
        style: Option<RuleId>,
        parent: Option<&ComputedStyle>,
    ) -> ComputedStyle {
        let style = style.map(|id| (id, self.rule(id).1.declarations.as_slice()));
        let winners = find_winners(matches, style);
        let variables = self.resolve_variables(winners.variables, parent);

        let medium = self.environment.font_size;
        let mut context = Context::new(&self.environment);
        if let Some(parent) = parent {
            context.font_size = Some(parent.font_size);
            context.parent_font_size = parent.font_size;
            context.root_font_size = parent.root_font_size;
            context.current_color = Some(parent.color());
            if let Some(Value::FontWeight(weight)) = parent.get(Longhand::FontWeight) {
                context.parent_font_weight = weight.value();
            }
        }

        let mut compute = |longhand: Longhand, context: &Context| {
            let Some(winner) = winners.longhands[longhand as usize] else {
                return inherited(longhand, parent);
            };
            self.compute(winner, longhand, context, &variables, parent)
        };

        let computed_size = compute(Longhand::FontSize, &context);
        let font_size = match &computed_size {
            Some(ComputedValue {
                value: Value::Length(size),
                ..
            }) => size.px,
            _ => medium,
        };
        context.font_size = Some(font_size);
        if parent.is_none() {
            context.root_font_size = font_size;
        }

        let color = match compute(Longhand::Color, &context) {
            Some(ComputedValue {
                value: Value::CurrentColor,
                ..
            }) => inherited(Longhand::Color, parent),
            color => color,
        };
        context.current_color = Some(match &color {
            Some(ComputedValue {
                value: Value::Color(color),
                ..
            }) => *color,
            _ => Color::BLACK,
        });

        let values = Longhand::ALL
            .iter()
            .filter_map(|longhand| match longhand {
                Longhand::FontSize => computed_size.clone(),
                Longhand::Color => color.clone(),
                longhand => compute(*longhand, &context),
            })
            .collect();
        ComputedStyle {
            values,
            variables,
            font_size,
            root_font_size: context.root_font_size,
        }
    }

    fn resolve_variables(
        &mut self,
        mut declarations: Vec<DeclarationId>,
        parent: Option<&ComputedStyle>,
    ) -> Arc<CustomProperties> {
        let inherited = parent.map_or_else(Arc::default, |style| style.variables.clone());
        if declarations.is_empty() {
            return inherited;
        }
        let name_of = |id: &DeclarationId| self.declaration(*id).1.name();
        declarations.sort_by_key(name_of);
        declarations.reverse();
        declarations.dedup_by_key(|id| name_of(id));

        let key = (
            Arc::as_ptr(&inherited) as usize,
            SmallVec::from_slice(&declarations),
        );
        if let Some(shared) = self.variables.get(&key) {
            return shared.variables.clone();
        }
        let declarations: Vec<_> = declarations
            .iter()
            .filter_map(|id| {
                let (sheet, declaration) = self.declaration(*id);
                let DeclarationKind::Custom { name, value } = &declaration.kind else {
                    return None;
                };
                Some(CustomDeclaration {
                    name,
                    value,
                    sheet: &sheet.name,
                    position: declaration.position,
                })
            })
            .collect();
        let mut issues = Vec::new();
        let variables = Arc::new(inherited.inherit(&declarations, |location, issue| {
            issues.push((location, issue));
        }));
        issues.sort_by_key(|(location, _): &(Location, _)| (location.line, location.column));
        for (location, issue) in issues {
            self.report(location, issue);
        }
        self.variables.insert(
            key,
            SharedVariables {
                variables: variables.clone(),
                _inherited: inherited,
            },
        );
        variables
    }

    fn compute(
        &mut self,
        id: DeclarationId,
        longhand: Longhand,
        context: &Context,
        variables: &Arc<CustomProperties>,
        parent: Option<&ComputedStyle>,
    ) -> Option<ComputedValue> {
        let (sheet, declaration) = self.declaration(id);
        let DeclarationKind::Property { property, value } = &declaration.kind else {
            return None;
        };
        let declared = |value: &Value| ComputedValue {
            longhand,
            value: value.clone(),
            sheet: Some(id.rule.sheet),
        };
        let initial = || declared(&longhand.initial());
        let find = |assignments: &Assignments| {
            let assigned = assignments.iter().find(|(set, _)| *set == longhand);
            Some(assigned.map_or_else(initial, |(_, value)| declared(value)))
        };
        let template = match value {
            PropertyValue::Resolved(assignments) => return find(assignments),
            PropertyValue::Initial => return Some(initial()),
            PropertyValue::Unset => return inherited(longhand, parent),
            PropertyValue::Inherit => {
                let inherited = parent.and_then(|parent| parent.get(longhand));
                return Some(inherited.map_or_else(initial, declared));
            }
            PropertyValue::Deferred(template) => template,
        };

        let key = ValueKey {
            declaration: id,
            variables: Arc::as_ptr(variables) as usize,
            font_size: context.font_size.unwrap_or_default().to_bits(),
            parent_font_size: context.parent_font_size.to_bits(),
            parent_font_weight: context.parent_font_weight.to_bits(),
            root_font_size: context.root_font_size.to_bits(),
            color: context.current_color.map_or(
                [0; 4],
                |Color {
                     red,
                     green,
                     blue,
                     alpha,
                 }| { [red, green, blue, alpha].map(f32::to_bits) },
            ),
        };
        if let Some(cached) = self.values.get(&key) {
            return match &cached.assignments {
                Some(assignments) => find(assignments),
                None => inherited(longhand, parent),
            };
        }
        let assignments = match Expansion::default().expand(template, variables) {
            Ok(text) => parse_expanded(*property, &text, context),
            Err(error) => Err(error.into_issue(property.name())),
        };
        let assignments = match assignments {
            Ok(assignments) => Some(Arc::new(assignments)),
            Err(issue) => {
                self.report(declaration.position.in_sheet(&sheet.name), issue);
                None
            }
        };
        self.values.insert(
            key,
            CachedValue {
                assignments: assignments.clone(),
                _variables: variables.clone(),
            },
        );
        match assignments {
            Some(assignments) => find(&assignments),
            None => inherited(longhand, parent),
        }
    }
}

fn parse_expanded(property: Property, text: &str, context: &Context) -> Result<Assignments, Issue> {
    property
        .parse(&mut parser(text), context)
        .map_err(|_| Issue::UnsupportedValue {
            property: property.name().into(),
            value: excerpt(text),
        })
}

fn inherited(longhand: Longhand, parent: Option<&ComputedStyle>) -> Option<ComputedValue> {
    if !longhand.is_inherited() {
        return None;
    }
    Some(ComputedValue {
        longhand,
        value: parent?.get(longhand)?.clone(),
        sheet: None,
    })
}

fn find_winners(matches: &[Match<'_>], style: Option<(RuleId, &[Declaration])>) -> Winners {
    let mut winners = Winners {
        longhands: [None; Longhand::COUNT],
        variables: Vec::new(),
    };
    let mut apply = |rule: RuleId, declarations: &[Declaration], is_important: bool| {
        for (index, declaration) in declarations.iter().enumerate() {
            if declaration.is_important != is_important {
                continue;
            }
            let id = DeclarationId {
                rule,
                index: index as u32,
            };
            match &declaration.kind {
                DeclarationKind::Custom { .. } => winners.variables.push(id),
                DeclarationKind::Property { property, .. } => {
                    for longhand in property.longhands() {
                        winners.longhands[*longhand as usize] = Some(id);
                    }
                }
            }
        }
    };
    for matched in matches {
        apply(matched.rule_id, matched.declarations(), false);
    }
    if let Some((rule, declarations)) = style {
        apply(rule, declarations, false);
    }
    let mut important: SmallVec<[&Match<'_>; 4]> = matches
        .iter()
        .filter(|matched| {
            let mut declarations = matched.declarations().iter();
            declarations.any(|declaration| declaration.is_important)
        })
        .collect();
    important.sort_by_key(|matched| matched.important_rank);
    for matched in important {
        apply(matched.rule_id, matched.declarations(), true);
    }
    if let Some((rule, declarations)) = style {
        apply(rule, declarations, true);
    }
    winners
}

fn evaluate_media(sheet: &Stylesheet, environment: &Environment) -> Vec<bool> {
    let mut results: Vec<bool> = Vec::with_capacity(sheet.media.len());
    for rule in &sheet.media {
        let is_enclosing_met = rule.parent.is_none_or(|parent| results[parent]);
        results.push(is_enclosing_met && rule.queries.matches(environment));
    }
    results
}
