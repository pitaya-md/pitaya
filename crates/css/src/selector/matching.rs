use super::{
    AttributeOperation, AttributeOperator, ChildPosition, Combinator, Compound, Selector, Simple,
    StateTest,
};
use crate::{Element, ElementState};

pub(crate) struct Matcher {
    remaining_steps: u32,
}

/// Far above what real selectors take, and low enough that nested `:is()` lists, whose cost is
/// exponential in their depth, cannot stall the caller.
const STEP_LIMIT: u32 = 1 << 16;

/// How far a failure reaches. It keeps backtracking linear: a combinator retries only when a
/// different candidate can change the outcome.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Matched,
    RetryLaterSibling,
    RetryDescendant,
    Failed,
}

impl Matcher {
    /// Returns `None` when the selector took too many steps.
    pub(crate) fn matches<E: Element>(selector: &Selector, element: &E) -> Option<bool> {
        let mut matcher = Self {
            remaining_steps: STEP_LIMIT,
        };
        let is_match = matcher.matches_selector(selector, element, None);
        (matcher.remaining_steps > 0).then_some(is_match)
    }

    fn matches_selector<E: Element>(
        &mut self,
        selector: &Selector,
        element: &E,
        anchor: Option<&E>,
    ) -> bool {
        self.matches_compound(&selector.subject, element, anchor)
            && self.match_context(&selector.context, element, anchor) == Outcome::Matched
    }

    fn match_context<E: Element>(
        &mut self,
        context: &[(Combinator, Compound)],
        element: &E,
        anchor: Option<&E>,
    ) -> Outcome {
        let Some(((combinator, compound), rest)) = context.split_first() else {
            return Outcome::Matched;
        };
        let step = |element: &E| match combinator {
            Combinator::Descendant | Combinator::Child => element.parent(),
            Combinator::NextSibling | Combinator::LaterSibling => element.previous_sibling(),
        };
        let mut candidate = step(element);
        while let Some(current) = candidate {
            let outcome = if self.remaining_steps == 0 {
                Outcome::Failed
            } else if self.matches_compound(compound, &current, anchor) {
                self.match_context(rest, &current, anchor)
            } else {
                Outcome::RetryLaterSibling
            };
            match (outcome, combinator) {
                (Outcome::Matched | Outcome::Failed, _) | (_, Combinator::NextSibling) => {
                    return outcome;
                }
                (_, Combinator::Child) | (Outcome::RetryDescendant, Combinator::LaterSibling) => {
                    return Outcome::RetryDescendant;
                }
                (_, Combinator::Descendant | Combinator::LaterSibling) => {}
            }
            candidate = step(&current);
        }
        match combinator {
            Combinator::Descendant | Combinator::Child => Outcome::Failed,
            Combinator::NextSibling | Combinator::LaterSibling => Outcome::RetryDescendant,
        }
    }

    fn matches_compound<E: Element>(
        &mut self,
        compound: &Compound,
        element: &E,
        anchor: Option<&E>,
    ) -> bool {
        compound.iter().all(|simple| {
            self.remaining_steps = self.remaining_steps.saturating_sub(1);
            self.remaining_steps > 0 && self.matches_simple(simple, element, anchor)
        })
    }

    /// Looks for an element that a selector inside of `:has()` matches, below the anchor or after
    /// it.
    fn matches_relative<E: Element>(&mut self, selector: &Selector, anchor: &E) -> bool {
        let outermost = selector.context.last().map(|(combinator, _)| *combinator);
        let is_below = matches!(
            outermost,
            Some(Combinator::Descendant | Combinator::Child) | None
        );
        let mut pending: Vec<E> = if is_below {
            anchor.first_child().into_iter().collect()
        } else {
            anchor.next_sibling().into_iter().collect()
        };
        while let Some(candidate) = pending.pop() {
            if self.remaining_steps == 0 {
                return false;
            }
            if self.matches_selector(selector, &candidate, Some(anchor)) {
                return true;
            }
            pending.extend(candidate.next_sibling());
            pending.extend(candidate.first_child());
        }
        false
    }

    fn matches_simple<E: Element>(
        &mut self,
        simple: &Simple,
        element: &E,
        anchor: Option<&E>,
    ) -> bool {
        match simple {
            Simple::Universal => true,
            Simple::Type(name) => element.local_name() == &**name,
            Simple::Id(id) => element.id() == Some(id),
            Simple::Class(class) => element.has_class(class),
            Simple::Attribute(test) => match (element.attribute(&test.name), &test.operation) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(value), Some(operation)) => operation.matches(value),
            },
            Simple::Root => element.parent().is_none(),
            Simple::Anchor => anchor.is_some_and(|anchor| anchor.is(element)),
            Simple::Empty => element.is_empty(),
            Simple::Language(language) => language_of(element)
                .is_some_and(|actual| dash_matches(&actual.to_ascii_lowercase(), language)),
            Simple::Link => {
                matches!(element.local_name(), "a" | "area") && element.attribute("href").is_some()
            }
            Simple::Never => false,
            Simple::State(test) => test.matches(element.state()),
            Simple::Position(position) => position.matches(element),
            Simple::Is(list) | Simple::Where(list) => list
                .iter()
                .any(|selector| self.matches_selector(selector, element, anchor)),
            Simple::Not(list) => !list
                .iter()
                .any(|selector| self.matches_selector(selector, element, anchor)),
            Simple::Has(list) => list
                .iter()
                .any(|selector| self.matches_relative(selector, element)),
        }
    }
}

/// `:lang()` looks at the closest element that names its language.
fn language_of<E: Element>(element: &E) -> Option<String> {
    if let Some(language) = element.attribute("lang") {
        return Some(language.to_owned());
    }
    std::iter::successors(element.parent(), Element::parent)
        .find_map(|ancestor| ancestor.attribute("lang").map(str::to_owned))
}

fn dash_matches(actual: &str, expected: &str) -> bool {
    actual
        .strip_prefix(expected)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

impl StateTest {
    fn matches(self, state: ElementState) -> bool {
        match self {
            Self::Hover => state.hover,
            Self::Focus => state.focus,
            Self::FocusVisible => state.focus_visible,
            Self::FocusWithin => state.focus_within,
            Self::Active => state.active,
            Self::Disabled => state.disabled,
            Self::Enabled => state.enabled,
            Self::Checked => state.checked,
            Self::PlaceholderShown => state.placeholder_shown,
        }
    }
}

impl AttributeOperation {
    fn matches(&self, actual: &str) -> bool {
        if self.ignores_case {
            self.compare(
                &actual.to_ascii_lowercase(),
                &self.value.to_ascii_lowercase(),
            )
        } else {
            self.compare(actual, &self.value)
        }
    }

    fn compare(&self, actual: &str, expected: &str) -> bool {
        match self.operator {
            AttributeOperator::Equals => actual == expected,
            AttributeOperator::Includes => {
                actual.split_ascii_whitespace().any(|word| word == expected)
            }
            AttributeOperator::DashMatch => dash_matches(actual, expected),
            _ if expected.is_empty() => false,
            AttributeOperator::Prefix => actual.starts_with(expected),
            AttributeOperator::Suffix => actual.ends_with(expected),
            AttributeOperator::Substring => actual.contains(expected),
        }
    }
}

impl ChildPosition {
    fn matches<E: Element>(self, element: &E) -> bool {
        if self.of_type {
            let step = if self.from_end {
                E::next_sibling
            } else {
                E::previous_sibling
            };
            let before = std::iter::successors(step(element), step)
                .filter(|sibling| sibling.local_name() == element.local_name())
                .count();
            return self.matches_index(before);
        }
        if (self.step, self.offset) == (0, 1) {
            return if self.from_end {
                element.is_last_child()
            } else {
                element.is_first_child()
            };
        }
        let before = if self.from_end {
            element.siblings_after()
        } else {
            element.siblings_before()
        };
        self.matches_index(before)
    }

    fn matches_index(self, before: usize) -> bool {
        let Ok(index) = i64::try_from(before) else {
            return false;
        };
        let distance = index + 1 - i64::from(self.offset);
        match i64::from(self.step) {
            0 => distance == 0,
            step => distance % step == 0 && distance / step >= 0,
        }
    }
}
