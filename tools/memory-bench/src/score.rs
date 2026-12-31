use anyhow::{Result, ensure};

use crate::{
    questions::{Kind, Line, Question},
    strategy::{Passage, Reply, Strategy},
    tokens,
};

pub const BUDGETS: [usize; 3] = [300, 1_000, 3_000];
/// The budget that decides, fixed before the first run.
pub const DECIDING: usize = 1_000;
/// The same budget if the token count is a quarter too low or too high.
pub const DOUBTS: [usize; 2] = [800, 1_250];
/// Wraps a call and its reply in the messages of an agent. An assumption, not a measurement.
pub const CALL: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub budget: usize,
    pub lines_found: usize,
    pub received: usize,
    /// An old answer that nothing marks as old was shown.
    pub old_memory: bool,
    pub old_note: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub family: String,
    pub kind: Kind,
    pub lines: usize,
    pub readings: Vec<Reading>,
    /// Everything the agent sent and received up to the end of the call that completed the answer.
    pub until_found: Option<usize>,
    pub spent: usize,
}

impl Outcome {
    pub fn at(&self, budget: usize) -> Option<&Reading> {
        self.readings
            .iter()
            .find(|reading| reading.budget == budget)
    }

    pub fn is_found(&self, budget: usize) -> bool {
        self.lines > 0
            && self
                .at(budget)
                .is_some_and(|reading| reading.lines_found == self.lines)
    }

    pub fn shows_only_old(&self, budget: usize) -> bool {
        !self.is_found(budget)
            && self
                .at(budget)
                .is_some_and(|reading| reading.old_memory || reading.old_note)
    }
}

pub fn run(strategy: &mut dyn Strategy, questions: &[Question]) -> Result<Vec<Outcome>> {
    questions
        .iter()
        .map(|question| score(strategy, question))
        .collect()
}

fn score(strategy: &mut dyn Strategy, question: &Question) -> Result<Outcome> {
    let mut readings = Vec::new();
    for budget in BUDGETS.into_iter().chain(DOUBTS) {
        let replies = strategy.ask(&question.text, budget)?;
        check(&replies)?;
        readings.push(read(&replies, question, budget));
    }
    let replies = strategy.keep_asking(&question.text)?;
    check(&replies)?;
    let mut spent = 0;
    let mut until_found = None;
    for (index, reply) in replies.iter().enumerate() {
        spent += CALL + tokens::count(&reply.request) + tokens::count(&reply.text);
        let found = lines_found(&replies[..=index], question, usize::MAX);
        if !question.answers.is_empty() && found == question.answers.len() {
            until_found = Some(spent);
            break;
        }
    }
    Ok(Outcome {
        family: question.family.clone(),
        kind: question.kind,
        lines: question.answers.len(),
        readings,
        until_found,
        spent,
    })
}

fn check(replies: &[Reply]) -> Result<()> {
    for reply in replies {
        let mut end = 0;
        for passage in &reply.passages {
            ensure!(
                passage.shown.start >= end && reply.text.get(passage.shown.clone()).is_some(),
                "a passage of {} is not in the text of the reply",
                passage.path
            );
            end = passage.shown.end;
        }
    }
    Ok(())
}

fn read(replies: &[Reply], question: &Question, budget: usize) -> Reading {
    let old = |is_memory: bool| {
        let mut lines = question.outdated.iter();
        lines.any(|line| {
            line.is_memory == is_memory
                && sightings(replies, line)
                    .any(|sighting| sighting.position <= budget && !sighting.is_marked)
        })
    };
    Reading {
        budget,
        lines_found: lines_found(replies, question, budget),
        received: replies.iter().map(|reply| tokens::count(&reply.text)).sum(),
        old_memory: old(true),
        old_note: old(false),
    }
}

fn lines_found(replies: &[Reply], question: &Question, budget: usize) -> usize {
    let is_seen =
        |line: &Line| sightings(replies, line).any(|sighting| sighting.position <= budget);
    let entries = question.answers.iter();
    entries.filter(|lines| lines.iter().any(is_seen)).count()
}

struct Sighting {
    /// Tokens received up to the end of the words that answer.
    position: usize,
    /// The reply says next to the text that it is superseded.
    is_marked: bool,
}

fn sightings<'a>(replies: &'a [Reply], line: &'a Line) -> impl Iterator<Item = Sighting> + 'a {
    let mut before = 0;
    replies.iter().flat_map(move |reply| {
        let received = before;
        before += tokens::count(&reply.text);
        let mut header = 0;
        reply.passages.iter().filter_map(move |passage| {
            let start = std::mem::replace(&mut header, passage.shown.end);
            let end = find(reply, passage, line)?;
            let around = reply.text[start..passage.shown.end].to_lowercase();
            Some(Sighting {
                position: received + tokens::count(&reply.text[..end]),
                is_marked: around.contains("superseded"),
            })
        })
    })
}

/// Where the words that answer end in the text. Snippets lose the marks of Markdown, so these do
/// not count.
fn find(reply: &Reply, passage: &Passage, line: &Line) -> Option<usize> {
    if passage.path != line.note || !passage.lines.contains(&line.number) {
        return None;
    }
    let is_mark = |character: &char| matches!(character, '`' | '*');
    let wanted: String = line.text.chars().filter(|mark| !is_mark(mark)).collect();
    let mut plain = String::new();
    let mut ends = Vec::new();
    for (offset, character) in reply.text[passage.shown.clone()].char_indices() {
        if !is_mark(&character) {
            plain.push(character);
            ends.resize(plain.len(), offset + character.len_utf8());
        }
    }
    let end = plain.find(&wanted)? + wanted.len();
    Some(passage.shown.start + ends.get(end - 1)?)
}
