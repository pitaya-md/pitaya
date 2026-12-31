//! The bracket that belongs to the one beside a caret.

use crate::{selection::Selections, snapshot::Snapshot};
use std::ops::Range;

/// How far a bracket is from the other one at most, so that a frame never waits for a long text.
const REACH: usize = 10_000;

/// The brackets of every pair that a caret in `shown` touches.
pub(crate) fn matching_brackets(
    text: &Snapshot,
    selections: &Selections,
    shown: &Range<usize>,
) -> Vec<Range<usize>> {
    let heads = selections.iter().filter(|selection| selection.is_caret());
    let heads = heads.map(|selection| selection.head);
    heads
        .filter(|head| shown.start <= *head && *head <= shown.end)
        .filter_map(|head| pair_at(text, head))
        .flat_map(|(first, second)| [first..first + 1, second..second + 1])
        .collect()
}

/// The bracket before the caret counts first.
fn pair_at(text: &Snapshot, caret: usize) -> Option<(usize, usize)> {
    let before = caret.checked_sub(1);
    let beside = before.into_iter().chain([caret]);
    beside
        .filter_map(|at| matching_bracket(text, at).map(|other| (at, other)))
        .next()
}

/// A closing bracket of another kind where the right one has to be means that there is no pair.
fn matching_bracket(text: &Snapshot, at: usize) -> Option<usize> {
    let mut after = text.bytes_at(at);
    let (kind, is_opening) = bracket(after.next()?)?;
    if is_opening {
        let count = other_bracket(after, kind, is_opening)?;
        Some(at + 1 + count)
    } else {
        let count = other_bracket(text.bytes_at(at).reversed(), kind, is_opening)?;
        Some(at - 1 - count)
    }
}

/// How many bytes are before the bracket that ends the pair.
fn other_bracket(bytes: impl Iterator<Item = u8>, kind: u8, is_opening: bool) -> Option<usize> {
    let mut inside = 0;
    let brackets = bytes.take(REACH).enumerate();
    for (index, (other, opens)) in brackets.filter_map(|(index, it)| Some((index, bracket(it)?))) {
        if opens == is_opening {
            inside += 1;
        } else if inside == 0 {
            return (other == kind).then_some(index);
        } else {
            inside -= 1;
        }
    }
    None
}

/// The opening bracket of its kind, and whether it is that one. No byte of a longer character
/// looks like a bracket.
fn bracket(byte: u8) -> Option<(u8, bool)> {
    match byte {
        b'(' | b'[' | b'{' => Some((byte, true)),
        b')' => Some((b'(', false)),
        b']' => Some((b'[', false)),
        b'}' => Some((b'{', false)),
        _ => None,
    }
}
