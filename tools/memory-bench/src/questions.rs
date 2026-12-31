use anyhow::{Result, bail};
use serde::Deserialize;

use crate::vault::{Corpus, read_json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Exact,
    OtherWords,
    OtherLanguage,
    Current,
    Contradiction,
    Absent,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Exact,
        Self::OtherWords,
        Self::OtherLanguage,
        Self::Current,
        Self::Contradiction,
        Self::Absent,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "words of the note",
            Self::OtherWords => "other words",
            Self::OtherLanguage => "other language",
            Self::Current => "current decision",
            Self::Contradiction => "two notes disagree",
            Self::Absent => "no answer",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Tuning,
    HeldOut,
}

impl Split {
    pub fn name(self) -> &'static str {
        match self {
            Self::Tuning => "tuning",
            Self::HeldOut => "held-out",
        }
    }
}

/// One line of one note, found by the piece of it that says the answer.
#[derive(Clone, Debug)]
pub struct Line {
    pub note: String,
    pub number: usize,
    pub text: String,
    pub is_memory: bool,
}

#[derive(Clone, Debug)]
pub struct Question {
    /// Questions about the same facts share a family, which is never in both sets.
    pub family: String,
    pub kind: Kind,
    pub text: String,
    /// Every entry is needed, and any line of an entry will do.
    pub answers: Vec<Vec<Line>>,
    pub outdated: Vec<Line>,
}

#[derive(Deserialize)]
struct WrittenQuestion {
    family: String,
    kind: Kind,
    question: String,
    answers: Vec<Vec<WrittenLine>>,
    #[serde(default)]
    outdated: Vec<WrittenLine>,
}

#[derive(Deserialize)]
struct WrittenLine {
    note: String,
    text: String,
}

impl Question {
    pub fn load(corpus: &Corpus, split: Split) -> Result<Vec<Self>> {
        let written: Vec<WrittenQuestion> = read_json(&format!("{}.json", split.name()))?;
        let find = |lines: Vec<WrittenLine>| -> Result<Vec<Line>> {
            lines.into_iter().map(|line| locate(corpus, line)).collect()
        };
        written
            .into_iter()
            .map(|question| {
                Ok(Self {
                    family: question.family,
                    kind: question.kind,
                    text: question.question,
                    answers: question
                        .answers
                        .into_iter()
                        .map(find)
                        .collect::<Result<_>>()?,
                    outdated: find(question.outdated)?,
                })
            })
            .collect()
    }
}

fn locate(corpus: &Corpus, WrittenLine { note, text }: WrittenLine) -> Result<Line> {
    let source = corpus.source(&note).unwrap_or_default();
    let found: Vec<usize> = source
        .lines()
        .zip(1..)
        .filter(|(line, _)| line.contains(&text))
        .map(|(_, number)| number)
        .collect();
    let [number] = found[..] else {
        bail!("{note} has \"{text}\" in {} lines, not in one", found.len());
    };
    Ok(Line {
        is_memory: note.starts_with("Memory/"),
        note,
        number,
        text,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use memory::{MemoryNote, Status};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::{SEED, words::keywords};

    const NAMES: [&str; 5] = ["lanterna", "maresia", "quintal", "tern", "azores"];

    fn both_sets(corpus: &Corpus) -> [Vec<Question>; 2] {
        [Split::Tuning, Split::HeldOut].map(|split| Question::load(corpus, split).unwrap())
    }

    #[test]
    fn a_third_of_the_questions_is_held_out_with_its_facts() {
        let [tuning, held_out] = both_sets(&Corpus::load(SEED).unwrap());
        let total = tuning.len() + held_out.len();
        assert!(total >= 120);
        assert!(held_out.len() * 3 >= total);
        let families = |set: &[Question]| -> BTreeSet<String> {
            set.iter().map(|question| question.family.clone()).collect()
        };
        assert!(families(&tuning).is_disjoint(&families(&held_out)));
        for kind in Kind::ALL {
            for set in [&tuning, &held_out] {
                assert!(set.iter().any(|question| question.kind == kind), "{kind:?}");
            }
        }
    }

    #[test]
    fn questions_are_of_the_kind_they_claim() {
        let corpus = Corpus::load(SEED).unwrap();
        for question in both_sets(&corpus).iter().flatten() {
            let text = &question.text;
            assert_eq!(question.answers.is_empty(), question.kind == Kind::Absent);
            assert_eq!(
                question.answers.len() == 2,
                question.kind == Kind::Contradiction,
                "{text}"
            );
            if question.kind == Kind::Current {
                assert!(!question.outdated.is_empty(), "{text}");
            }
            if question.kind == Kind::OtherWords {
                for line in question.answers.iter().flatten() {
                    let source = corpus.source(&line.note).unwrap();
                    let answer = keywords(source.lines().nth(line.number - 1).unwrap());
                    let mut shared = keywords(text);
                    shared.retain(|word| answer.contains(word) && !NAMES.contains(&word.as_str()));
                    assert_eq!(shared, [""; 0], "{text}");
                }
            }
        }
    }

    #[test]
    fn current_answers_are_active_and_old_memories_say_that_they_are_old() {
        let corpus = Corpus::load(SEED).unwrap();
        let vault = corpus.vault(600);
        let memories = vault.iter().filter(|note| note.path.starts_with("Memory/"));
        let status: BTreeMap<&str, Status> = memories
            .map(|note| {
                let memory = MemoryNote::read(&note.source).unwrap();
                (note.path.as_str(), memory.status)
            })
            .collect();
        for question in both_sets(&corpus).iter().flatten() {
            let current = question.answers.iter().flatten();
            for line in current.filter(|line| line.is_memory) {
                assert_eq!(status[line.note.as_str()], Status::Active, "{}", line.note);
            }
            for line in question.outdated.iter().filter(|line| line.is_memory) {
                assert_eq!(status[line.note.as_str()], Status::Superseded);
            }
        }
    }

    #[test]
    fn invented_notes_name_the_same_projects_and_never_hold_an_answer() {
        let corpus = Corpus::load(SEED).unwrap();
        let mut invented = corpus.vault(3_000);
        invented.retain(|note| corpus.source(&note.path).is_none());
        let projects = ["Lanterna", "Maresia", "Quintal", "Tern"];
        for name in projects {
            let same = invented.iter().filter(|note| note.source.contains(name));
            assert!(same.count() > 100, "{name}");
        }
        for question in both_sets(&corpus).iter().flatten() {
            for line in question
                .answers
                .iter()
                .chain([&question.outdated])
                .flatten()
            {
                let project = projects.iter().find(|name| question.text.contains(**name));
                let holder = invented.iter().find(|note| {
                    note.source.contains(&line.text)
                        && project.is_none_or(|name| note.source.contains(name))
                });
                assert!(holder.is_none(), "{} in {holder:?}", line.text);
            }
        }
    }
}
