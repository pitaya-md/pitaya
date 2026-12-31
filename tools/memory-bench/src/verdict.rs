use std::fmt;

use crate::{
    questions::Kind,
    score::{DECIDING, Outcome},
    stats::Estimate,
};

/// Losing up to this share of the answers still counts as finding as much.
const TOLERANCE: f64 = 0.05;

/// One strategy against another over the same questions.
#[derive(Debug)]
pub struct Comparison {
    /// Difference in the share of questions answered within the deciding budget.
    pub found: Estimate,
    /// Tokens until the answer, as a share of what the other strategy needs. Where this strategy
    /// fails, the agent goes back to the other one and pays for both.
    pub cost: Estimate,
    pub old_shown: usize,
    pub old_shown_by_other: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    FindsLess,
    CostsMore,
    ShowsOldAsCurrent,
    Unclear,
}

impl fmt::Display for Verdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Yes => "YES",
            Self::FindsLess => "NO, it finds less",
            Self::CostsMore => "NO, it does not save tokens",
            Self::ShowsOldAsCurrent => "NO, it shows old decisions as current",
            Self::Unclear => "UNCLEAR, the ranges are too wide",
        })
    }
}

impl Comparison {
    pub fn new(strategy: &[Outcome], other: &[Outcome]) -> Option<Self> {
        let pairs = || {
            let pairs = strategy.iter().zip(other);
            pairs.filter(|(outcome, _)| outcome.kind != Kind::Absent)
        };
        let found = pairs().map(|(outcome, other)| {
            let share = |outcome: &Outcome| f64::from(u8::from(outcome.is_found(DECIDING)));
            (outcome.family.as_str(), share(outcome) - share(other))
        });
        let cost = pairs().map(|(outcome, other)| {
            let other_cost = other.until_found.unwrap_or(other.spent);
            let cost = outcome.until_found.unwrap_or(outcome.spent + other_cost);
            (
                outcome.family.as_str(),
                (cost as f64 / other_cost as f64).ln(),
            )
        });
        let ratio = Estimate::of(cost)?;
        let old_shown = |outcomes: &[Outcome]| {
            let readings = outcomes.iter().filter_map(|outcome| outcome.at(DECIDING));
            readings.filter(|reading| reading.old_memory).count()
        };
        Some(Self {
            found: Estimate::of(found)?,
            cost: Estimate {
                mean: ratio.mean.exp(),
                low: ratio.low.exp(),
                high: ratio.high.exp(),
            },
            old_shown: old_shown(strategy),
            old_shown_by_other: old_shown(other),
        })
    }

    pub fn verdict(&self) -> Verdict {
        if self.found.high < 0.0 {
            Verdict::FindsLess
        } else if self.cost.low >= 1.0 {
            Verdict::CostsMore
        } else if self.old_shown > self.old_shown_by_other {
            Verdict::ShowsOldAsCurrent
        } else if self.found.low >= -TOLERANCE && self.cost.high < 1.0 {
            Verdict::Yes
        } else {
            Verdict::Unclear
        }
    }
}
