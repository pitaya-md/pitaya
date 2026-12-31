use std::ops::Range;

use super::{DifferenceKind, DifferenceLine, Suggestion};

/// A suggestion split into the places that it changes. The person takes or leaves each one, and all
/// of them are answered together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuggestionReview {
    suggestion: Suggestion,
    lines: Vec<DifferenceLine>,
    hunks: Vec<Hunk>,
}

/// Lines that change together, with unchanged ones around them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Where it is in [`SuggestionReview::lines`].
    pub lines: Range<usize>,
    pub is_accepted: bool,
}

impl SuggestionReview {
    /// Starts with every hunk accepted.
    pub fn new(suggestion: Suggestion) -> Self {
        let lines = suggestion.difference();
        let mut hunks: Vec<Hunk> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if line.kind == DifferenceKind::Same {
                continue;
            }
            match hunks.last_mut() {
                Some(hunk) if hunk.lines.end == index => hunk.lines.end += 1,
                _ => hunks.push(Hunk {
                    lines: index..index + 1,
                    is_accepted: true,
                }),
            }
        }
        Self {
            suggestion,
            lines,
            hunks,
        }
    }

    /// The same choices for the same hunks, over a text that the person changed elsewhere since.
    #[must_use]
    pub fn moved_to(&self, suggestion: Suggestion) -> Self {
        let mut moved = Self::new(suggestion);
        let mut answered = self.hunks.iter();
        for hunk in &mut moved.hunks {
            let lines = &moved.lines[hunk.lines.clone()];
            let mut rest = answered.clone();
            if let Some(same) = rest.find(|old| self.lines[old.lines.clone()] == *lines) {
                hunk.is_accepted = same.is_accepted;
                answered = rest;
            }
        }
        moved
    }

    pub fn suggestion(&self) -> &Suggestion {
        &self.suggestion
    }

    pub fn lines(&self) -> &[DifferenceLine] {
        &self.lines
    }

    pub fn hunks(&self) -> &[Hunk] {
        &self.hunks
    }

    /// Does nothing for a hunk that does not exist.
    pub fn set_accepted(&mut self, hunk: usize, is_accepted: bool) {
        if let Some(hunk) = self.hunks.get_mut(hunk) {
            hunk.is_accepted = is_accepted;
        }
    }

    pub fn is_rejected(&self) -> bool {
        self.hunks.iter().all(|hunk| !hunk.is_accepted)
    }

    /// The whole file with the accepted hunks only.
    pub fn text(&self) -> String {
        let mut hunks = self.hunks.iter().peekable();
        let mut text = String::new();
        for (index, line) in self.lines.iter().enumerate() {
            while hunks.next_if(|hunk| hunk.lines.end <= index).is_some() {}
            let is_accepted = hunks.peek().is_some_and(|hunk| hunk.is_accepted);
            let stays = match line.kind {
                DifferenceKind::Same => true,
                DifferenceKind::Removed => !is_accepted,
                DifferenceKind::Added => is_accepted,
            };
            if stays {
                text.push_str(&line.text);
            }
        }
        text
    }
}
