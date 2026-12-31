use std::{borrow::Cow, collections::HashMap, ops::Range};

use super::{
    ConflictSide, Merge,
    diff::{Edit, diff},
    lines::Lines,
    markers::{push_conflict, push_line_end},
    start::{LastWord, common_start, continues, have_lost_the_same},
};

/// Replaces the ancestor's lines `old` with the lines `new` of one side.
#[derive(Clone)]
struct Hunk {
    side: ConflictSide,
    old: Range<usize>,
    new: Range<usize>,
}

/// Insertions at the same place overlap. An insertion that touches the edge of a replaced range
/// does not.
fn overlap(one: &Range<usize>, other: &Range<usize>) -> bool {
    (one.start < other.end && other.start < one.end) || (one.is_empty() && one == other)
}

struct Sides<'a> {
    ancestor: Lines<'a>,
    local: Lines<'a>,
    remote: Lines<'a>,
}

impl<'a> Sides<'a> {
    fn hunks(&self) -> Vec<Hunk> {
        let mut ids = HashMap::new();
        let mut number = |lines: &Lines<'a>| -> Vec<u32> {
            lines
                .iter()
                .map(|line| {
                    let next = ids.len() as u32;
                    *ids.entry(line).or_insert(next)
                })
                .collect()
        };
        let ancestor = number(&self.ancestor);
        let local = number(&self.local);
        let remote = number(&self.remote);
        let mut hunks = Vec::new();
        push_hunks(ConflictSide::Local, &diff(&ancestor, &local), &mut hunks);
        push_hunks(ConflictSide::Remote, &diff(&ancestor, &remote), &mut hunks);
        hunks.sort_by_key(|hunk| (hunk.old.start, hunk.old.end));
        hunks
    }

    /// The ancestor's `lines` with the hunks of one side applied, or `None` without any.
    fn apply(&self, side: ConflictSide, lines: &Range<usize>, hunks: &[Hunk]) -> Option<Vec<u8>> {
        let source = match side {
            ConflictSide::Local => &self.local,
            ConflictSide::Remote => &self.remote,
        };
        let mut hunks = hunks.iter().filter(|hunk| hunk.side == side).peekable();
        hunks.peek()?;
        let mut text = Vec::new();
        let mut position = lines.start;
        for hunk in hunks {
            text.extend_from_slice(self.ancestor.get(position..hunk.old.start));
            text.extend_from_slice(source.get(hunk.new.clone()));
            position = hunk.old.end;
        }
        text.extend_from_slice(self.ancestor.get(position..lines.end));
        Some(text)
    }
}

fn push_hunks(side: ConflictSide, edits: &[Edit], hunks: &mut Vec<Hunk>) {
    let (mut old, mut new) = (0, 0);
    for run in edits.split_inclusive(|edit| matches!(edit, Edit::Equal(_))) {
        let start = (old, new);
        let mut unchanged = 0;
        for edit in run {
            match edit {
                Edit::Delete(len) => old += len,
                Edit::Insert(len) => new += len,
                Edit::Equal(len) => unchanged = *len,
            }
        }
        if start != (old, new) {
            hunks.push(Hunk {
                side,
                old: start.0..old,
                new: start.1..new,
            });
        }
        old += unchanged;
        new += unchanged;
    }
}

/// Each run of lines of `old` that is not in `new`, and the lines of `new` that it has instead.
pub(super) fn changed_lines(old: &[u8], new: &[u8]) -> Vec<(Range<usize>, Range<usize>)> {
    let sides = Sides {
        ancestor: Lines::new(old),
        local: Lines::new(new),
        remote: Lines::new(old),
    };
    let hunks = sides.hunks().into_iter();
    hunks.map(|hunk| (hunk.old, hunk.new)).collect()
}

/// The last line of a side may lack a line break, and the other side may add lines after it.
pub(super) fn push_lines(merged: &mut Vec<u8>, lines: &[u8]) {
    if !lines.is_empty() {
        push_line_end(merged);
        merged.extend_from_slice(lines);
    }
}

/// Merges line by line. Lines that both sides changed in different ways become a conflict.
pub fn merge_markdown<'a>(ancestor: &[u8], local: &'a [u8], remote: &'a [u8]) -> Merge<'a> {
    merge_lines(ancestor, local, remote, |_, _| false, |_, _, _| None)
}

/// The same, but where both sides only added text and one of them has all that the other added, that
/// is no conflict. This happens when the sides got text from each other in another way.
pub fn merge_additions<'a>(
    ancestor: &[u8],
    local: &'a [u8],
    remote: &'a [u8],
    last: LastWord,
) -> Merge<'a> {
    let settle = |old: &[u8], local: &[u8], remote: &[u8]| {
        let last = last_word_of(ancestor, old, &[local, remote], last);
        settle_additions(old, local, remote, last)
    };
    merge_lines(ancestor, local, remote, |_, _| false, settle)
}

/// The same, but where both sides only added text, both additions stay, the remote one first. This
/// is for someone who wrote alone and goes on in a text that has none of that yet.
pub fn merge_all_additions<'a>(
    ancestor: &[u8],
    local: &'a [u8],
    remote: &'a [u8],
    last: LastWord,
) -> Merge<'a> {
    let settle = |old: &[u8], local: &[u8], remote: &[u8]| {
        let last = last_word_of(ancestor, old, &[local, remote], last);
        settle_additions(old, local, remote, last).or_else(|| {
            let is_addition = old.trim_ascii().is_empty();
            is_addition.then(|| {
                let mut both = remote.to_vec();
                push_lines(&mut both, local);
                both
            })
        })
    };
    merge_lines(ancestor, local, remote, |_, _| false, settle)
}

/// The same, but where `remote` only lacks something that `ancestor` and `local` have, that is no
/// conflict, and `local` stays. This happens when someone writes beside lines that the others do not
/// have yet. A line that the others deleted there comes back.
pub fn merge_into_older<'a>(ancestor: &[u8], local: &'a [u8], remote: &'a [u8]) -> Merge<'a> {
    let settle = |ancestor: &[u8], local: &[u8], remote: &[u8]| {
        let is_older = continues(ancestor, remote) && continues(local, remote);
        is_older.then(|| local.to_vec())
    };
    merge_lines(
        ancestor,
        local,
        remote,
        |_, remote| remote.is_empty(),
        settle,
    )
}

/// The side that has every line of the other one. If one of these lines is new, that side came after
/// the other, and a word that a new line has in common with a deleted one means nothing.
fn later_side<'a>(ancestor: &[u8], local: &'a [u8], remote: &'a [u8]) -> Option<&'a [u8]> {
    let ancestor = Lines::new(ancestor);
    let came_after = |later: &[u8], earlier: &[u8]| {
        let (later, earlier) = (Lines::new(later), Lines::new(earlier));
        let is_new = |line: &[u8]| !line.trim_ascii().is_empty() && ancestor.count(line) == 0;
        let has_kept_more = |line: &[u8]| {
            let kept = |side: &Lines<'_>| side.count(line).min(ancestor.count(line));
            kept(&later) > kept(&earlier)
        };
        let mut rest = later.iter();
        earlier.iter().all(|line| rest.any(|other| other == line))
            && earlier.iter().any(is_new)
            && !ancestor.iter().any(has_kept_more)
    };
    if came_after(remote, local) {
        Some(remote)
    } else {
        came_after(local, remote).then_some(local)
    }
}

/// A line that came from another place of the ancestor was finished before, so a longer line that
/// begins like it is another one.
pub(super) fn last_word_of(
    ancestor: &[u8],
    old: &[u8],
    sides: &[&[u8]],
    last: LastWord,
) -> LastWord {
    let (ancestor, old) = (Lines::new(ancestor), Lines::new(old));
    let is_moved = |line: &[u8]| {
        !line.trim_ascii().is_empty() && old.count(line) == 0 && ancestor.count(line) > 0
    };
    if sides
        .iter()
        .any(|side| Lines::new(side).iter().any(is_moved))
    {
        LastWord::Whole
    } else {
        last
    }
}

pub(super) fn settle_additions(
    ancestor: &[u8],
    local: &[u8],
    remote: &[u8],
    last: LastWord,
) -> Option<Vec<u8>> {
    if let Some(later) = later_side(ancestor, local, remote) {
        return Some(later.to_vec());
    }
    if !have_lost_the_same(ancestor, local, remote, last) {
        return None;
    }
    let start = common_start(local, remote, last, |_| false, |_| false, |_| None);
    match merge_markdown(&start, local, remote) {
        Merge::Clean(merged) => Some(merged.into_owned()),
        Merge::Conflict(_) => None,
    }
}

/// A part of three texts. A side is `None` where it has what the ancestor has.
pub(super) struct Piece<'a> {
    pub old: &'a [u8],
    pub local: Option<Vec<u8>>,
    pub remote: Option<Vec<u8>>,
}

/// `belong_together` gets the new lines of two changes that touch each other, and tells whether they
/// are one.
pub(super) fn pieces<'a>(
    ancestor: &'a [u8],
    local: &'a [u8],
    remote: &'a [u8],
    belong_together: impl Fn(&[u8], &[u8]) -> bool,
) -> Vec<Piece<'a>> {
    let sides = Sides {
        ancestor: Lines::new(ancestor),
        local: Lines::new(local),
        remote: Lines::new(remote),
    };
    let unchanged = |lines| Piece {
        old: sides.ancestor.get(lines),
        local: None,
        remote: None,
    };
    let belong = |one: &Hunk, next: &Hunk| {
        let (local, remote) = match (one.side, next.side) {
            (ConflictSide::Local, ConflictSide::Remote) => (one, next),
            (ConflictSide::Remote, ConflictSide::Local) => (next, one),
            _ => return false,
        };
        one.old.end == next.old.start
            && belong_together(
                sides.local.get(local.new.clone()),
                sides.remote.get(remote.new.clone()),
            )
    };
    let hunks = sides.hunks();
    let mut pieces = Vec::new();
    let mut position = 0;
    let mut rest = hunks.as_slice();
    while let Some(first) = rest.first() {
        let mut contested = first.old.clone();
        let mut len = 1;
        while let Some(next) = rest.get(len)
            && (overlap(&next.old, &contested) || rest[..len].iter().any(|hunk| belong(hunk, next)))
        {
            contested.end = contested.end.max(next.old.end);
            len += 1;
        }
        let (group, after) = rest.split_at(len);
        rest = after;
        pieces.push(unchanged(position..contested.start));
        position = contested.end;
        pieces.push(Piece {
            local: sides.apply(ConflictSide::Local, &contested, group),
            remote: sides.apply(ConflictSide::Remote, &contested, group),
            old: sides.ancestor.get(contested),
        });
    }
    pieces.push(unchanged(position..sides.ancestor.len()));
    pieces
}

/// `settle` gets the contested lines of the ancestor and what each side has there. The other
/// question is the one of [`pieces`].
fn merge_lines<'a>(
    ancestor: &[u8],
    local: &'a [u8],
    remote: &'a [u8],
    belong_together: impl Fn(&[u8], &[u8]) -> bool,
    settle: impl Fn(&[u8], &[u8], &[u8]) -> Option<Vec<u8>>,
) -> Merge<'a> {
    if local == remote || remote == ancestor {
        return Merge::Clean(Cow::Borrowed(local));
    }
    if local == ancestor {
        return Merge::Clean(Cow::Borrowed(remote));
    }

    let mut merged = Vec::with_capacity(local.len().max(remote.len()));
    let mut has_conflict = false;
    for Piece { old, local, remote } in pieces(ancestor, local, remote, belong_together) {
        match (local, remote) {
            (Some(local), Some(remote)) if local != remote => {
                if let Some(both) = settle(old, &local, &remote) {
                    push_lines(&mut merged, &both);
                } else {
                    has_conflict = true;
                    push_line_end(&mut merged);
                    push_conflict(&mut merged, &local, &remote);
                }
            }
            (Some(text), _) | (None, Some(text)) => push_lines(&mut merged, &text),
            (None, None) => push_lines(&mut merged, old),
        }
    }
    if has_conflict {
        Merge::Conflict(merged)
    } else {
        Merge::Clean(Cow::Owned(merged))
    }
}
