use std::cmp::Reverse;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::selector::{Compound, Matcher, Selector, Simple, StateTest, SubjectKey, compound_keys};
use crate::stylesheet::{Declaration, LayerName, StyleRule, Stylesheet};
use crate::{Element, ElementState, Location, PseudoElement};

#[derive(Debug)]
pub struct Stylist {
    sheets: Vec<Arc<Stylesheet>>,
    selectors: Vec<IndexedSelector>,
    /// The selectors of elements, then those of each kind of pseudo-element.
    indexes: [SelectorIndex; 1 + PseudoElement::COUNT],
    dependencies: Dependencies,
}

/// What selectors look at. A caller that restyles after changes uses it to find out what a change
/// can affect.
#[derive(Debug, Default)]
struct Dependencies {
    attributes: FxHashSet<Box<str>>,
    ids: FxHashSet<Box<str>>,
    states: SelectorIndex,
    has_descendant_tests: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RuleId {
    pub(crate) sheet: u32,
    pub(crate) rule: u32,
}

/// Selectors are sorted by how normal declarations cascade: the last one wins.
#[derive(Debug)]
struct IndexedSelector {
    rule: RuleId,
    index_in_rule: u32,
    important_rank: u32,
}

#[derive(Debug, Default)]
struct SelectorIndex {
    ids: FxHashMap<Box<str>, Vec<u32>>,
    classes: FxHashMap<Box<str>, Vec<u32>>,
    attributes: FxHashMap<Box<str>, Vec<u32>>,
    types: FxHashMap<Box<str>, Vec<u32>>,
    root: Vec<u32>,
    universal: Vec<u32>,
}

#[derive(Clone, Copy)]
pub struct Match<'a> {
    pub(crate) rule_id: RuleId,
    pub(crate) important_rank: u32,
    sheet: &'a Stylesheet,
    rule: &'a StyleRule,
    selector: &'a Selector,
}

impl<'a> Match<'a> {
    pub fn sheet(&self) -> &'a Stylesheet {
        self.sheet
    }

    pub fn location(&self) -> Location {
        self.selector.position.in_sheet(&self.sheet.name)
    }

    pub fn selector(&self) -> &'a str {
        &self.selector.text
    }

    /// Tells rules of one stylist apart.
    pub fn rule_key(&self) -> u64 {
        u64::from(self.rule_id.sheet) << 32 | u64::from(self.rule_id.rule)
    }

    pub fn pseudo_element(&self) -> Option<PseudoElement> {
        self.selector.pseudo_element
    }

    pub fn declarations(&self) -> &'a [Declaration] {
        &self.rule.declarations
    }
}

impl Stylist {
    /// Later sheets win over earlier ones. Put defaults in an `@layer` to keep them below
    /// everything else.
    pub fn new(sheets: Vec<Arc<Stylesheet>>) -> Self {
        let layers = LayerOrder::new(&sheets);
        let mut pending: Vec<_> = sheets
            .iter()
            .enumerate()
            .flat_map(|(sheet_index, sheet)| {
                sheet
                    .rules
                    .iter()
                    .enumerate()
                    .map(move |(rule_index, rule)| (sheet_index, rule_index, rule))
            })
            .flat_map(|(sheet_index, rule_index, rule)| {
                let layer = layers.rank(&rule.layer);
                let rule_id = RuleId {
                    sheet: sheet_index as u32,
                    rule: rule_index as u32,
                };
                rule.selectors
                    .iter()
                    .enumerate()
                    .map(move |(index, selector)| (layer, selector, rule_id, index as u32))
            })
            .collect();
        pending.sort_by_key(|(layer, selector, ..)| (*layer, selector.specificity()));

        let mut by_importance: Vec<_> = (0..pending.len()).collect();
        by_importance.sort_by_key(|index| Reverse(pending[*index].0));
        let mut important_ranks = vec![0; pending.len()];
        for (rank, index) in by_importance.into_iter().enumerate() {
            important_ranks[index] = rank as u32;
        }

        let mut indexes = <[SelectorIndex; 1 + PseudoElement::COUNT]>::default();
        let mut dependencies = Dependencies::default();
        let mut selectors = Vec::with_capacity(pending.len());
        for ((_, selector, rule, index_in_rule), important_rank) in
            pending.into_iter().zip(important_ranks)
        {
            indexes[index_of(selector.pseudo_element)]
                .insert(selector.subject_keys(), selectors.len() as u32);
            dependencies.add_selector(selector);
            selectors.push(IndexedSelector {
                rule,
                index_in_rule,
                important_rank,
            });
        }
        Self {
            sheets,
            selectors,
            indexes,
            dependencies,
        }
    }

    pub fn sheets(&self) -> &[Arc<Stylesheet>] {
        &self.sheets
    }

    /// Whether an attribute decides over the style of any element, other than `id` and `class`.
    pub fn depends_on_attribute(&self, name: &str) -> bool {
        self.dependencies.attributes.contains(name)
    }

    pub fn depends_on_id(&self, id: &str) -> bool {
        self.dependencies.ids.contains(id)
    }

    /// The part of the element's state that can decide over its own style or that of another.
    pub fn state_that_matters<E: Element>(&self, element: &E) -> ElementState {
        let state = element.state();
        let tests = self.dependencies.states.candidates(element).into_iter();
        tests.fold(ElementState::default(), |mut matters, test| {
            StateTest::ALL[test as usize].copy(state, &mut matters);
            matters
        })
    }

    /// Whether what is inside of an element can decide over its style, as `:has()` allows.
    pub fn depends_on_descendants(&self) -> bool {
        self.dependencies.has_descendant_tests
    }

    pub(crate) fn rule(&self, id: RuleId) -> (&Stylesheet, &StyleRule) {
        let sheet = &self.sheets[id.sheet as usize];
        (sheet, &sheet.rules[id.rule as usize])
    }

    pub(crate) fn matches<E: Element>(
        &self,
        element: &E,
        pseudo_element: Option<PseudoElement>,
        mut too_complex: impl FnMut(Match<'_>),
    ) -> Vec<Match<'_>> {
        let mut candidates = self.indexes[index_of(pseudo_element)].candidates(element);
        candidates.sort_unstable();
        candidates.dedup();
        candidates
            .into_iter()
            .filter_map(|candidate| {
                let candidate = self.resolve(&self.selectors[candidate as usize]);
                match Matcher::matches(candidate.selector, element) {
                    Some(is_match) => is_match.then_some(candidate),
                    None => {
                        too_complex(candidate);
                        None
                    }
                }
            })
            .collect()
    }

    fn resolve(&self, selector: &IndexedSelector) -> Match<'_> {
        let (sheet, rule) = self.rule(selector.rule);
        Match {
            rule_id: selector.rule,
            important_rank: selector.important_rank,
            sheet,
            rule,
            selector: &rule.selectors[selector.index_in_rule as usize],
        }
    }

    pub(crate) fn selectors(&self) -> impl Iterator<Item = Match<'_>> {
        self.selectors.iter().map(|selector| self.resolve(selector))
    }
}

const fn index_of(pseudo_element: Option<PseudoElement>) -> usize {
    match pseudo_element {
        None => 0,
        Some(pseudo_element) => 1 + pseudo_element as usize,
    }
}

impl Dependencies {
    fn add_selector(&mut self, selector: &Selector) {
        selector.each_compound(&mut |compound| self.add_compound(compound));
    }

    fn add_compound(&mut self, compound: &Compound) {
        for simple in compound {
            match simple {
                Simple::Attribute(test) => {
                    self.attributes.insert(test.name().into());
                }
                Simple::Link => {
                    self.attributes.insert("href".into());
                }
                Simple::Language(_) => {
                    self.attributes.insert("lang".into());
                }
                Simple::Id(id) => {
                    self.ids.insert(id.clone());
                }
                Simple::State(test) => {
                    self.states.insert(compound_keys(compound), *test as u32);
                }
                Simple::Has(_) => self.has_descendant_tests = true,
                _ => {}
            }
        }
    }
}

impl SelectorIndex {
    fn insert(&mut self, keys: Option<Vec<SubjectKey<'_>>>, id: u32) {
        let Some(keys) = keys else {
            self.universal.push(id);
            return;
        };
        for key in keys {
            let (map, name) = match key {
                SubjectKey::Id(name) => (&mut self.ids, name),
                SubjectKey::Class(name) => (&mut self.classes, name),
                SubjectKey::Attribute(name) => (&mut self.attributes, name),
                SubjectKey::Type(name) => (&mut self.types, name),
                SubjectKey::Root => {
                    self.root.push(id);
                    continue;
                }
            };
            map.entry(name.into()).or_default().push(id);
        }
    }

    fn candidates<E: Element>(&self, element: &E) -> Vec<u32> {
        let mut candidates = self.universal.clone();
        let mut add = |map: &FxHashMap<Box<str>, Vec<u32>>, name: &str| {
            if let Some(ids) = map.get(name) {
                candidates.extend_from_slice(ids);
            }
        };
        if let Some(id) = element.id() {
            add(&self.ids, id);
        }
        element.each_class(&mut |class| add(&self.classes, class));
        if !self.attributes.is_empty() {
            element.each_attribute(&mut |name| add(&self.attributes, name));
        }
        add(&self.types, element.local_name());
        if !self.root.is_empty() && element.parent().is_none() {
            candidates.extend_from_slice(&self.root);
        }
        candidates
    }
}

/// Ranks layers: nested layers come before the layer around them, and rules outside of any layer
/// come last.
struct LayerOrder<'a>(FxHashMap<&'a [Box<str>], u32>);

impl<'a> LayerOrder<'a> {
    fn new(sheets: &'a [Arc<Stylesheet>]) -> Self {
        let mut first_seen: FxHashMap<&[Box<str>], usize> = FxHashMap::default();
        for name in sheets.iter().flat_map(|sheet| &sheet.layers) {
            for depth in 1..=name.len() {
                let next = first_seen.len();
                first_seen.entry(&name[..depth]).or_insert(next);
            }
        }
        let mut names: Vec<_> = first_seen.keys().copied().collect();
        names.sort_by_cached_key(|name| {
            (1..=name.len())
                .map(|depth| first_seen[&name[..depth]])
                .chain([usize::MAX])
                .collect::<Vec<_>>()
        });
        Self(
            names
                .into_iter()
                .enumerate()
                .map(|(rank, name)| (name, rank as u32))
                .collect(),
        )
    }

    fn rank(&self, name: &LayerName) -> u32 {
        self.0.get(name.as_slice()).copied().unwrap_or(u32::MAX)
    }
}
