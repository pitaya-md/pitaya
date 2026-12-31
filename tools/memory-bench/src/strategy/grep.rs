use std::{cmp::Reverse, collections::BTreeSet, ops::RangeInclusive};

use anyhow::Result;

use super::{Part, Reply, Strategy, pages};
use crate::{vault::Note, words::keywords};

const AROUND: usize = 2;

/// `grep` for the words of the question, with the lines around each match. The files with more of
/// the words come first, which stands for an agent that is good at choosing its patterns.
pub struct Grep<'a> {
    notes: &'a [Note],
    lowercase: Vec<String>,
}

impl<'a> Grep<'a> {
    pub fn new(notes: &'a [Note]) -> Self {
        let lowercase = notes.iter().map(|note| note.source.to_lowercase());
        Self {
            notes,
            lowercase: lowercase.collect(),
        }
    }
}

impl Strategy for Grep<'_> {
    fn name(&self) -> &'static str {
        "grep with lines around"
    }

    fn ask(&mut self, question: &str, budget: usize) -> Result<Vec<Reply>> {
        let words = keywords(question);
        let mut files: Vec<(usize, usize)> = self
            .lowercase
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let found = words.iter().filter(|word| text.contains(word.as_str()));
                (found.count(), index)
            })
            .filter(|(found, _)| *found > 0)
            .collect();
        files.sort_by_key(|(found, index)| (Reverse(*found), *index));
        let parts = files.into_iter().flat_map(|(_, index)| {
            let note = &self.notes[index];
            let lines: Vec<&str> = note.source.lines().collect();
            let windows = windows(&self.lowercase[index], &words, lines.len());
            windows.into_iter().enumerate().map(move |(order, window)| {
                let shown = window
                    .clone()
                    .map(|number| format!("{number}:{}\n", lines[number - 1]));
                Part {
                    path: note.path.clone(),
                    text: shown.collect(),
                    lines: window,
                    header: if order == 0 {
                        format!("{}\n", note.path)
                    } else {
                        "--\n".to_owned()
                    },
                }
            })
        });
        Ok(pages(&format!("grep {}", words.join("|")), parts, budget))
    }
}

fn windows(text: &str, words: &[String], last: usize) -> Vec<RangeInclusive<usize>> {
    let matched: BTreeSet<usize> = text
        .lines()
        .zip(1..)
        .filter(|(line, _)| words.iter().any(|word| line.contains(word.as_str())))
        .map(|(_, number)| number)
        .collect();
    let mut windows: Vec<RangeInclusive<usize>> = Vec::new();
    for number in matched {
        let start = number.saturating_sub(AROUND).max(1);
        let end = (number + AROUND).min(last);
        match windows.last_mut() {
            Some(open) if start <= open.end() + 1 => *open = *open.start()..=end,
            _ => windows.push(start..=end),
        }
    }
    windows
}
