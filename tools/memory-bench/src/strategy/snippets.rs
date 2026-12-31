use anyhow::Result;

use super::{Part, Ranking, Reply, Strategy, body, pages, query};
use crate::vault::Note;

const NOTES: usize = 100;
const PER_NOTE: usize = 3;
/// A snippet starts up to 60 letters before the match, which can be some short lines above it.
const LINES_AROUND: usize = 4;

/// The result list of the app's search as it is: a path, a line and the words around the match.
pub struct Snippets<'a>(Ranking<'a>);

impl<'a> Snippets<'a> {
    pub fn new(notes: &'a [Note]) -> Self {
        Self(Ranking::new(notes))
    }
}

impl Strategy for Snippets<'_> {
    fn name(&self) -> &'static str {
        "search snippets"
    }

    fn ask(&mut self, question: &str, budget: usize) -> Result<Vec<Reply>> {
        let (words, query) = query(question);
        let notes = self.0.best(&query, NOTES)?;
        let parts = notes.into_iter().flat_map(|note| {
            let body = body(&note.source);
            let above = note.source[..note.source.len() - body.len()]
                .lines()
                .count();
            let last = note.source.lines().count();
            let found = query.matches(body, PER_NOTE).snippets.into_iter();
            found.map(move |snippet| {
                let line = above + snippet.line + 1;
                Part {
                    path: note.path.clone(),
                    lines: line.saturating_sub(LINES_AROUND).max(1)
                        ..=(line + LINES_AROUND).min(last),
                    header: format!("{}:{line}: ", note.path),
                    text: format!("{}\n", snippet.text),
                }
            })
        });
        Ok(pages(&format!("search {words}"), parts, budget))
    }
}
