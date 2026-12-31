mod grep;
mod recall;
mod snippets;
mod whole_notes;

use std::{
    ops::{Range, RangeInclusive},
    time::UNIX_EPOCH,
};

use anyhow::Result;
use markdown::Frontmatter;
use search::{CancelToken, Document, Index, Query, Snapshot};

pub use grep::Grep;
pub use recall::MemoryRecall;
pub use snippets::Snippets;
pub use whole_notes::WholeNotes;

use crate::{tokens, vault::Note, words::keywords};

/// An agent that spent this much without finding the answer gives up.
pub const GIVE_UP: usize = 10_000;
/// The most that one search call returns before the agent has to ask for the next part.
const PAGE: usize = 300;

/// One call of a tool and what came back.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub request: String,
    /// All that the agent reads, headers and warnings included.
    pub text: String,
    /// The parts of `text` that come from notes, in order.
    pub passages: Vec<Passage>,
}

#[derive(Clone, Debug)]
pub struct Passage {
    pub path: String,
    /// Lines of the note, counted from 1.
    pub lines: RangeInclusive<usize>,
    /// Bytes of the text of the reply.
    pub shown: Range<usize>,
}

/// A way for an agent to look for an answer.
pub trait Strategy {
    fn name(&self) -> &'static str;

    /// The calls of an agent that wants to read about `budget` tokens.
    fn ask(&mut self, question: &str, budget: usize) -> Result<Vec<Reply>>;

    /// The calls of an agent that goes on until it has the answer or gives up.
    fn keep_asking(&mut self, question: &str) -> Result<Vec<Reply>> {
        self.ask(question, GIVE_UP)
    }
}

pub fn all(notes: &[Note]) -> Result<Vec<Box<dyn Strategy + '_>>> {
    Ok(vec![
        Box::new(WholeNotes::new(notes)),
        Box::new(Grep::new(notes)),
        Box::new(Snippets::new(notes)),
        Box::new(MemoryRecall::new(notes)?),
    ])
}

struct Part {
    path: String,
    lines: RangeInclusive<usize>,
    header: String,
    text: String,
}

/// Puts the parts that fit in the budget into pages, each of them one call.
fn pages(request: &str, parts: impl Iterator<Item = Part>, budget: usize) -> Vec<Reply> {
    let mut replies = Vec::new();
    let mut page = Reply::default();
    let mut left = budget;
    let mut page_left = PAGE;
    for part in parts {
        let cost = tokens::count(&part.header) + tokens::count(&part.text);
        if cost > left {
            break;
        }
        if cost > page_left && !page.text.is_empty() {
            replies.push(std::mem::take(&mut page));
            page_left = PAGE;
        }
        left -= cost;
        page_left = page_left.saturating_sub(cost);
        page.text.push_str(&part.header);
        let start = page.text.len();
        page.text.push_str(&part.text);
        page.passages.push(Passage {
            path: part.path,
            lines: part.lines,
            shown: start..page.text.len(),
        });
    }
    replies.push(page);
    for (number, reply) in replies.iter_mut().enumerate() {
        reply.request = format!("{request} page {}", number + 1);
    }
    replies
}

/// The search of the app over the notes of a vault, best match first.
struct Ranking<'a> {
    notes: &'a [Note],
    snapshot: Snapshot,
}

impl<'a> Ranking<'a> {
    fn new(notes: &'a [Note]) -> Self {
        let mut index = Index::new();
        index.insert(notes.iter().enumerate().map(|(id, note)| {
            let name = note.path.rsplit('/').next().unwrap_or(&note.path);
            Document {
                id: id.to_string(),
                title: name.trim_end_matches(".md").to_owned(),
                path: note.path.clone(),
                body: body(&note.source).to_owned(),
                tags: Vec::new(),
                properties: Vec::new(),
                modified: UNIX_EPOCH,
            }
        }));
        Self {
            notes,
            snapshot: index.snapshot(),
        }
    }

    fn best(&self, query: &Query, limit: usize) -> Result<Vec<&'a Note>> {
        let results = self.snapshot.search(query, limit, &CancelToken::new())?;
        results
            .hits
            .iter()
            .map(|hit| Ok(&self.notes[hit.note.id.parse::<usize>()?]))
            .collect()
    }
}

/// People and agents type the words that matter into a search box, not the whole question.
fn query(question: &str) -> (String, Query) {
    let words = keywords(question).join(" ");
    let query = Query::parse(&words);
    (words, query)
}

fn body(source: &str) -> &str {
    Frontmatter::read(source).map_or(source, |frontmatter| &source[frontmatter.range().end..])
}
