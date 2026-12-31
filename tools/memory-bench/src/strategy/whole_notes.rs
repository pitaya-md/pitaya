use anyhow::Result;

use super::{Passage, Ranking, Reply, Strategy, query};
use crate::{tokens, vault::Note};

const LISTED: usize = 10;

/// What an agent does today with plain files: search, then read the best notes from the first line
/// to the last. The order is the one of the app's search, which is better than what files give.
pub struct WholeNotes<'a>(Ranking<'a>);

impl<'a> WholeNotes<'a> {
    pub fn new(notes: &'a [Note]) -> Self {
        Self(Ranking::new(notes))
    }
}

impl Strategy for WholeNotes<'_> {
    fn name(&self) -> &'static str {
        "whole notes"
    }

    fn ask(&mut self, question: &str, budget: usize) -> Result<Vec<Reply>> {
        let (words, query) = query(question);
        let notes = self.0.best(&query, LISTED)?;
        let paths: Vec<&str> = notes.iter().map(|note| note.path.as_str()).collect();
        let mut replies = vec![Reply {
            request: format!("search {words}"),
            text: paths.join("\n"),
            passages: Vec::new(),
        }];
        let mut spent = tokens::count(&replies[0].text);
        for note in notes {
            if spent >= budget {
                break;
            }
            spent += tokens::count(&note.source);
            replies.push(Reply {
                request: format!("read {}", note.path),
                text: note.source.clone(),
                passages: vec![Passage {
                    path: note.path.clone(),
                    lines: 1..=note.source.lines().count(),
                    shown: 0..note.source.len(),
                }],
            });
        }
        Ok(replies)
    }
}
