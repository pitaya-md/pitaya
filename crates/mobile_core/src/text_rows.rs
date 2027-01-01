use serde::Serialize;
use text_changes::{ChangeRow, Changes, LineKind, WordCount};

use crate::{CoreError, error::json};

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Row<'a> {
    Gap {
        count: usize,
    },
    Line {
        kind: &'static str,
        segments: Vec<Segment<'a>>,
    },
}

#[derive(Serialize)]
struct Segment<'a> {
    text: &'a str,
    changed: bool,
}

/// Words that came and went between two texts.
#[derive(Serialize)]
struct ChangedWords {
    added: usize,
    removed: usize,
}

fn segments<'a>(text: &'a str, changed: &[std::ops::Range<usize>]) -> Vec<Segment<'a>> {
    let mut segments = Vec::with_capacity(changed.len() * 2 + 1);
    let mut end = 0;
    let mut push = |text: &'a str, changed| {
        if !text.is_empty() {
            segments.push(Segment { text, changed });
        }
    };
    for range in changed {
        push(&text[end..range.start], false);
        push(&text[range.clone()], true);
        end = range.end;
    }
    push(&text[end..], false);
    segments
}

/// The lines that differ between two texts, with some around them, as JSON.
#[uniffi::export]
pub fn text_changes(before: &str, after: &str) -> Result<String, CoreError> {
    let changes = Changes::between(before, after);
    let rows = changes.rows.iter().map(|row| match row {
        ChangeRow::Hidden(count) => Row::Gap { count: *count },
        ChangeRow::Line {
            kind,
            text,
            changed,
        } => Row::Line {
            kind: match kind {
                LineKind::Same => "same",
                LineKind::Added => "add",
                LineKind::Removed => "del",
            },
            segments: segments(text, changed),
        },
    });
    json(&rows.collect::<Vec<_>>())
}

/// How many words came and went between two texts, as JSON.
#[uniffi::export]
pub fn changed_words(before: &str, after: &str) -> Result<String, CoreError> {
    let WordCount { added, removed } = WordCount::between(before, after);
    json(&ChangedWords { added, removed })
}
