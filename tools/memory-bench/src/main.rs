//! Measures the tokens that agents spend to find an answer, against reading whole notes.

mod questions;
mod random;
mod report;
mod score;
mod stats;
mod strategy;
mod tokens;
mod vault;
mod verdict;
mod words;

use std::{env, process::ExitCode};

use anyhow::{Context, Result, bail};
use questions::{Question, Split};
use report::{Column, Run};
use vault::Corpus;

const SEED: u64 = 7;
const SIZES: [usize; 3] = [100, 600, 3_000];
const USAGE: &str = "usage: memory_bench [--held-out | --misses] [--seed <number>]";

struct Options {
    split: Split,
    misses: bool,
    seed: u64,
}

impl Options {
    fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Self> {
        let mut options = Self {
            split: Split::Tuning,
            misses: false,
            seed: SEED,
        };
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--held-out" => options.split = Split::HeldOut,
                "--misses" => options.misses = true,
                "--seed" => {
                    let seed = arguments.next().context(USAGE)?;
                    options.seed = seed.parse().context(USAGE)?;
                }
                _ => bail!(USAGE),
            }
        }
        if options.misses && options.split == Split::HeldOut {
            bail!("the held-out questions stay unseen, so their misses cannot be listed");
        }
        Ok(options)
    }
}

fn measure(options: &Options, sizes: &[usize]) -> Result<Run> {
    let corpus = Corpus::load(options.seed)?;
    let questions = Question::load(&corpus, options.split)?;
    let mut vaults = Vec::new();
    for size in sizes {
        let notes = corpus.vault(*size);
        let mut columns = Vec::new();
        for mut strategy in strategy::all(&notes)? {
            columns.push(Column {
                name: strategy.name(),
                outcomes: score::run(strategy.as_mut(), &questions)?,
            });
        }
        vaults.push((notes.len(), columns));
    }
    Ok(Run {
        split: options.split,
        seed: options.seed,
        questions,
        vaults,
    })
}

fn main() -> ExitCode {
    let result = Options::parse(env::args().skip(1)).and_then(|options| {
        let run = measure(&options, &SIZES)?;
        println!(
            "{}",
            if options.misses {
                run.misses()
            } else {
                run.report()
            }
        );
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::{
        questions::Kind,
        score::{BUDGETS, DECIDING, Outcome},
        strategy::{Passage, Reply, Strategy, WholeNotes},
        vault::Note,
        verdict::{Comparison, Verdict},
    };

    /// Answers every question with the same replies, whatever the budget.
    struct Fixed(Vec<Reply>);

    impl Strategy for Fixed {
        fn name(&self) -> &'static str {
            "fixed"
        }

        fn ask(&mut self, _: &str, _: usize) -> Result<Vec<Reply>> {
            Ok(self.0.clone())
        }
    }

    /// Knows the answers, so it shows the best result that the scoring can give.
    struct Oracle<'a> {
        notes: &'a [Note],
        questions: &'a [Question],
        with_outdated: bool,
    }

    impl Strategy for Oracle<'_> {
        fn name(&self) -> &'static str {
            "oracle"
        }

        fn ask(&mut self, text: &str, _: usize) -> Result<Vec<Reply>> {
            let question = self.questions.iter().find(|question| question.text == text);
            let question = question.context("an unknown question")?;
            let outdated = question.outdated.iter().filter(|_| self.with_outdated);
            let lines = question
                .answers
                .iter()
                .map(|lines| &lines[0])
                .chain(outdated);
            let mut reply = Reply::default();
            for line in lines {
                let note = self.notes.iter().find(|note| note.path == line.note);
                let source = &note.context("an unknown note")?.source;
                let start = reply.text.len();
                reply.text += source.lines().nth(line.number - 1).unwrap_or_default();
                reply.passages.push(Passage {
                    path: line.note.clone(),
                    lines: line.number..=line.number,
                    shown: start..reply.text.len(),
                });
                reply.text.push('\n');
            }
            Ok(vec![reply])
        }
    }

    fn everything<'a>(notes: impl IntoIterator<Item = &'a Note>) -> Fixed {
        let mut reply = Reply::default();
        for note in notes {
            let start = reply.text.len();
            reply.text += &note.source;
            reply.passages.push(Passage {
                path: note.path.clone(),
                lines: 1..=note.source.lines().count(),
                shown: start..reply.text.len(),
            });
        }
        Fixed(vec![reply])
    }

    struct Bench {
        notes: Vec<Note>,
        questions: Vec<Question>,
        whole_notes: Vec<Outcome>,
    }

    static BENCH: LazyLock<Bench> = LazyLock::new(Bench::new);

    impl Bench {
        fn new() -> Self {
            let corpus = Corpus::load(SEED).unwrap();
            let questions = Question::load(&corpus, Split::Tuning).unwrap();
            let notes = corpus.vault(100);
            Self {
                whole_notes: score::run(&mut WholeNotes::new(&notes), &questions).unwrap(),
                questions,
                notes,
            }
        }

        fn oracle(&self, with_outdated: bool) -> Oracle<'_> {
            Oracle {
                notes: &self.notes,
                questions: &self.questions,
                with_outdated,
            }
        }

        fn judge(&self, mut strategy: impl Strategy) -> (usize, Verdict) {
            let outcomes = score::run(&mut strategy, &self.questions).unwrap();
            let found = outcomes.iter().filter(|outcome| outcome.is_found(DECIDING));
            let comparison = Comparison::new(&outcomes, &self.whole_notes).unwrap();
            (found.count(), comparison.verdict())
        }
    }

    #[test]
    fn broken_strategies_are_refused_and_a_perfect_one_is_not() {
        let bench = &*BENCH;
        let answerable = |question: &&Question| question.kind != Kind::Absent;
        let all = bench.questions.iter().filter(answerable).count();
        assert_eq!(bench.judge(bench.oracle(false)), (all, Verdict::Yes));

        assert_eq!(bench.judge(Fixed(Vec::new())), (0, Verdict::FindsLess));

        let invented = bench
            .notes
            .iter()
            .filter(|note| note.path.contains("Notes/Work/"));
        assert_eq!(bench.judge(everything(invented)), (0, Verdict::FindsLess));

        let (found, verdict) = bench.judge(everything(&bench.notes));
        assert!(found * 5 < all, "{found} of {all}");
        assert_eq!(verdict, Verdict::FindsLess);
        assert_eq!(
            bench.judge(bench.oracle(true)),
            (all, Verdict::ShowsOldAsCurrent)
        );
    }

    #[test]
    fn everything_costs_more_even_when_the_answer_is_first() {
        let bench = &*BENCH;
        struct AnswerThenEverything<'a>(Oracle<'a>, Fixed);
        impl Strategy for AnswerThenEverything<'_> {
            fn name(&self) -> &'static str {
                "answer, then everything"
            }
            fn ask(&mut self, question: &str, budget: usize) -> Result<Vec<Reply>> {
                let mut reply = self.0.ask(question, budget)?.remove(0);
                reply.text += &self.1.0[0].text;
                Ok(vec![reply])
            }
        }
        let strategy = AnswerThenEverything(bench.oracle(false), everything(&bench.notes));
        assert_eq!(bench.judge(strategy).1, Verdict::CostsMore);
    }

    #[test]
    fn the_right_words_from_the_wrong_place_are_not_an_answer() {
        let bench = &*BENCH;
        let mut lying = everything(&bench.notes);
        for passage in &mut lying.0[0].passages {
            passage.path = "Memory/Elsewhere.md".to_owned();
        }
        let outcomes = score::run(&mut lying, &bench.questions).unwrap();
        assert!(outcomes.iter().all(|outcome| outcome.until_found.is_none()));
    }

    #[test]
    fn an_old_memory_counts_as_marked_when_its_status_is_shown() {
        let bench = &*BENCH;
        let whole = |outcome: &&Outcome| {
            BUDGETS.iter().any(|budget| {
                outcome
                    .at(*budget)
                    .is_some_and(|reading| reading.old_memory)
            })
        };
        assert_eq!(bench.whole_notes.iter().filter(whole).count(), 0);
    }

    #[test]
    fn the_misses_of_the_held_out_set_stay_hidden() {
        let options = ["--held-out", "--misses"].map(str::to_owned);
        assert!(Options::parse(options.into_iter()).is_err());
    }
}
