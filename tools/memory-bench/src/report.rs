use std::fmt::Write;

use crate::{
    questions::{Kind, Question, Split},
    score::{BUDGETS, CALL, DECIDING, DOUBTS, Outcome},
    stats::{Estimate, percentile},
    strategy::GIVE_UP,
    verdict::{Comparison, Verdict},
};

pub struct Run {
    pub split: Split,
    pub seed: u64,
    pub questions: Vec<Question>,
    pub vaults: Vec<(usize, Vec<Column>)>,
}

/// What one strategy did with every question. The first column is what the others are held against.
pub struct Column {
    pub name: &'static str,
    pub outcomes: Vec<Outcome>,
}

impl Column {
    fn answerable(&self) -> impl Iterator<Item = &Outcome> {
        self.outcomes
            .iter()
            .filter(|outcome| outcome.kind != Kind::Absent)
    }

    fn found(&self, budget: usize) -> String {
        percent(Estimate::of(self.answerable().map(|outcome| {
            let is_found = f64::from(u8::from(outcome.is_found(budget)));
            (outcome.family.as_str(), is_found)
        })))
    }
}

const LIMITS: &str = "## What this cannot show

- How a real agent behaves. It may ask better or worse questions, stop too early, trust a wrong
  passage, or never call the tool. Here every agent notices the answer the moment it is shown, and
  asks only once in the same words.
- Whether a passage is enough to understand the answer. It counts as found when the words that
  answer are shown from the right line.
- What the definitions of the tools cost. They are in the context of each session, used or not.
- How real vaults look. The notes and questions were written for this test, and the notes around
  them were made from templates.";

impl Run {
    pub fn report(&self) -> String {
        let mut text = String::new();
        self.write(&mut text)
            .expect("writing to a string does not fail");
        text
    }

    fn write(&self, out: &mut String) -> std::fmt::Result {
        let absent = self.count(Kind::Absent);
        let answerable = self.questions.len() - absent;
        writeln!(
            out,
            "# Agent memory benchmark, {} questions\n",
            self.split.name()
        )?;
        writeln!(
            out,
            "{answerable} questions with an answer and {absent} without one, seed {}. A range in \
             brackets is where\n95 of 100 other question sets like this one would fall.\n",
            self.seed
        )?;
        self.write_verdicts(out)?;
        self.write_found(out)?;
        self.write_cost(out)?;
        self.write_kinds(out)?;
        self.write_old(out)?;
        self.write_absent(out)?;
        self.write_method(out)?;
        writeln!(out, "{LIMITS}")
    }

    fn count(&self, kind: Kind) -> usize {
        let questions = self.questions.iter();
        questions.filter(|question| question.kind == kind).count()
    }

    /// One row for each strategy in each vault.
    fn rows(&self, out: &mut String, cells: impl Fn(&Column) -> Vec<String>) -> std::fmt::Result {
        for (notes, columns) in &self.vaults {
            for column in columns {
                let cells = cells(column).join(" | ");
                writeln!(out, "| {notes} | {} | {cells} |", column.name)?;
            }
        }
        writeln!(out)
    }

    fn write_verdicts(&self, out: &mut String) -> std::fmt::Result {
        let Some((_, first)) = self.vaults.first() else {
            return Ok(());
        };
        writeln!(
            out,
            "## Is it better than reading whole notes?\n\n\
             YES needs all three: at {DECIDING} tokens it finds as much, to within 5 points of 100; \
             the answer\ncosts fewer tokens; and no more old decisions pass for current ones. The \
             whole range must agree.\nThe rule was set before the first run.\n\n\
             | Notes | Strategy | Answers found, difference in points | Tokens to the answer, \
             whole notes = 100% | Verdict |\n| --- | --- | --- | --- | --- |"
        )?;
        for (index, column) in first.iter().enumerate().skip(1) {
            let mut verdicts = Vec::new();
            for (notes, columns) in &self.vaults {
                let other = &columns[0].outcomes;
                let Some(comparison) = Comparison::new(&columns[index].outcomes, other) else {
                    continue;
                };
                let verdict = comparison.verdict();
                verdicts.push(verdict);
                writeln!(
                    out,
                    "| {notes} | {} | {} | {} | {verdict} |",
                    column.name,
                    points(comparison.found),
                    percent(Some(comparison.cost)),
                )?;
            }
            let holds = verdicts.iter().all(|verdict| *verdict == Verdict::Yes);
            let answer = if holds { "YES" } else { "not shown" };
            writeln!(out, "| all | **{}** | | | **{answer}** |", column.name)?;
        }
        writeln!(out)
    }

    fn write_found(&self, out: &mut String) -> std::fmt::Result {
        let [small, middle, large] = BUDGETS;
        let [low, high] = DOUBTS;
        writeln!(
            out,
            "## Questions answered within a budget\n\n\
             The last two columns are the {DECIDING} token budget if the count is a quarter wrong \
             either way.\n\n\
             | Notes | Strategy | {small} | {middle} | {large} | {low} | {high} |\n\
             | --- | --- | --- | --- | --- | --- | --- |"
        )?;
        self.rows(out, |column| {
            let budgets = BUDGETS.into_iter().chain(DOUBTS);
            budgets.map(|budget| column.found(budget)).collect()
        })
    }

    fn write_cost(&self, out: &mut String) -> std::fmt::Result {
        writeln!(
            out,
            "## Tokens until the answer is found\n\n\
             Requests, replies and {CALL} tokens around each call, up to the end of the call that \
             has the answer.\nA question that a strategy never answers counts as the most \
             expensive, not as missing.\n\n\
             | Notes | Strategy | Cheapest tenth | Middle | Most expensive tenth | Never found |\n\
             | --- | --- | --- | --- | --- | --- |"
        )?;
        self.rows(out, |column| {
            let mut costs: Vec<usize> = column
                .answerable()
                .map(|outcome| outcome.until_found.unwrap_or(usize::MAX))
                .collect();
            costs.sort_unstable();
            let never = costs.iter().filter(|cost| **cost == usize::MAX).count();
            let shown = [10, 50, 90].map(|percent| match percentile(&costs, percent) {
                Some(usize::MAX) | None => "never".to_owned(),
                Some(cost) => cost.to_string(),
            });
            let mut cells = shown.to_vec();
            cells.push(format!("{never} of {}", costs.len()));
            cells
        })
    }

    fn write_kinds(&self, out: &mut String) -> std::fmt::Result {
        let kinds = Kind::ALL.into_iter().filter(|kind| *kind != Kind::Absent);
        let kinds: Vec<Kind> = kinds.collect();
        let titles = kinds
            .iter()
            .map(|kind| format!("{} ({})", kind.label(), self.count(*kind)));
        writeln!(
            out,
            "## Where each one wins and loses\n\n\
             Questions answered within {DECIDING} tokens. In brackets, the ones that it answers \
             and whole notes do not,\nand the ones that it loses to whole notes.\n\n\
             | Notes | Strategy | {} |\n| --- | --- |{}",
            titles.collect::<Vec<_>>().join(" | "),
            " --- |".repeat(kinds.len())
        )?;
        for (notes, columns) in &self.vaults {
            for column in columns {
                write!(out, "| {notes} | {} |", column.name)?;
                for kind in &kinds {
                    let pairs = column.outcomes.iter().zip(&columns[0].outcomes);
                    let (mut found, mut won, mut lost) = (0, 0, 0);
                    for (outcome, other) in pairs.filter(|(outcome, _)| outcome.kind == *kind) {
                        match (outcome.is_found(DECIDING), other.is_found(DECIDING)) {
                            (true, true) => found += 1,
                            (true, false) => (found, won) = (found + 1, won + 1),
                            (false, true) => lost += 1,
                            (false, false) => {}
                        }
                    }
                    write!(out, " {found} (+{won} -{lost}) |")?;
                }
                writeln!(out)?;
            }
        }
        writeln!(out)
    }

    fn write_old(&self, out: &mut String) -> std::fmt::Result {
        writeln!(
            out,
            "## Old decisions shown as current\n\n\
             Out of {} questions about something that changed, within {DECIDING} tokens. An old \
             text counts when\nnothing next to it says that it is superseded. A person's own note \
             never says so.\n\n\
             | Notes | Strategy | From an old memory | From a person's note | Only the old answer |\n\
             | --- | --- | --- | --- | --- |",
            self.count(Kind::Current)
        )?;
        self.rows(out, |column| {
            let count = |test: &dyn Fn(&Outcome) -> bool| {
                let outcomes = column.outcomes.iter();
                let current = outcomes.filter(|outcome| outcome.kind == Kind::Current);
                current.filter(|outcome| test(outcome)).count().to_string()
            };
            vec![
                count(&|outcome| {
                    outcome
                        .at(DECIDING)
                        .is_some_and(|reading| reading.old_memory)
                }),
                count(&|outcome| outcome.at(DECIDING).is_some_and(|reading| reading.old_note)),
                count(&|outcome| outcome.shows_only_old(DECIDING)),
            ]
        })
    }

    fn write_absent(&self, out: &mut String) -> std::fmt::Result {
        writeln!(
            out,
            "## When there is no answer\n\n\
             What {} questions without an answer bring back at a budget of {DECIDING}. Fewer tokens \
             are better.\nAn empty reply is the honest one.\n\n\
             | Notes | Strategy | Fewest tokens | Middle | Most tokens | Empty replies |\n\
             | --- | --- | --- | --- | --- | --- |",
            self.count(Kind::Absent)
        )?;
        self.rows(out, |column| {
            let outcomes = column.outcomes.iter();
            let absent = outcomes.filter(|outcome| outcome.kind == Kind::Absent);
            let mut received: Vec<usize> = absent
                .filter_map(|outcome| Some(outcome.at(DECIDING)?.received))
                .collect();
            received.sort_unstable();
            let empty = received.iter().filter(|tokens| **tokens == 0).count();
            let shown = [0, 50, 100].map(|percent| percentile(&received, percent));
            let mut cells: Vec<String> = shown
                .iter()
                .map(|tokens| tokens.unwrap_or_default().to_string())
                .collect();
            cells.push(format!("{empty} of {}", received.len()));
            cells
        })
    }

    fn write_method(&self, out: &mut String) -> std::fmt::Result {
        writeln!(
            out,
            "## How it was counted\n\n\
             - Tokens are an estimate from the letters, digits and signs of a text, the same for \
             every strategy.\n  Against two public tokenizers (cl100k and o200k) the total is \
             within 10% and any one note within 30%,\n  which a test holds. The tokenizer of Claude \
             is not public, so its numbers may be further away.\n\
             - Budgets count what the agent receives. The answer must be inside the first tokens of \
             the budget.\n\
             - An agent gives up after {GIVE_UP} tokens. The {CALL} tokens around each call are an \
             assumption.\n\
             - Whole notes come in the order of the app's search, which is better than an agent \
             has with plain\n  files. This makes the comparison harder for the others.\n"
        )
    }

    /// The questions that each strategy fails, for whoever improves one.
    pub fn misses(&self) -> String {
        let mut text = String::new();
        for (notes, columns) in &self.vaults {
            for column in columns {
                text += &format!("## {} in {notes} notes, within {DECIDING}\n\n", column.name);
                for (question, outcome) in self.questions.iter().zip(&column.outcomes) {
                    if question.kind != Kind::Absent && !outcome.is_found(DECIDING) {
                        let label = question.kind.label();
                        text += &format!("- {label}: {}\n", question.text);
                    }
                }
                text.push('\n');
            }
        }
        text
    }
}

fn percent(estimate: Option<Estimate>) -> String {
    estimate.map_or_else(String::new, |Estimate { mean, low, high }| {
        let [mean, low, high] = [mean, low, high].map(|share| share * 100.0);
        format!("{mean:.0}% [{low:.0} to {high:.0}]")
    })
}

fn points(estimate: Estimate) -> String {
    let [mean, low, high] = [estimate.mean, estimate.low, estimate.high].map(|share| share * 100.0);
    format!("{mean:+.0} [{low:+.0} to {high:+.0}]")
}
