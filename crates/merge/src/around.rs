use std::str;

use super::{
    LastWord,
    lines::Lines,
    markdown::{Piece, last_word_of, pieces, push_lines, settle_additions},
    markers::{Marker, push_conflict, push_line_end},
};

/// What was merged beside the conflicts that wait for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedAround {
    /// The local text with what is new in the remote version.
    pub text: Vec<u8>,
    /// The remote version without its changes at the places of those conflicts. `None` when the
    /// text has all of them.
    pub start: Option<Vec<u8>>,
    /// The remote version with what is new in the local text, but without any conflict.
    pub sent: Vec<u8>,
    /// The same as `start` for a remote version that has become `sent`.
    pub sent_start: Option<Vec<u8>>,
}

struct Conflict<'a> {
    text: &'a [u8],
    local: &'a [u8],
    remote: Vec<u8>,
}

impl Conflict<'_> {
    /// Whether `there`, a version with `place` where the conflict is, came from someone who decided
    /// the conflict and kept the local side. Every line of the conflict has to be at that place or
    /// gone from the version, because a line that is repeated in the note tells nothing. `outside`
    /// is the text around the conflicts.
    fn is_decided_in(&self, place: &[u8], there: &[u8], outside: &[u8]) -> bool {
        let [local, remote] = [self.local, &self.remote].map(Lines::new);
        let [place, there, outside] = [place, there, outside].map(Lines::new);
        let is_text = |line: &&[u8]| !line.trim_ascii().is_empty();
        let missing = |line| there.count(line).saturating_sub(outside.count(line));
        let is_own = |line| local.count(line) > remote.count(line);
        let has_local = |line| place.count(line).min(missing(line)) >= local.count(line);
        let has_remote = |line| place.count(line) >= missing(line).min(remote.count(line));
        local.iter().filter(is_text).any(is_own)
            && local.iter().filter(is_text).all(has_local)
            && remote.iter().filter(is_text).all(has_remote)
    }

    /// The lines of both sides that a text has.
    fn kept_in(&self, there: &[u8]) -> Vec<u8> {
        let (local, remote) = (Lines::new(self.local), Lines::new(&self.remote));
        let lines = Lines::new(there);
        let is_kept = |line: &&[u8]| local.count(line) + remote.count(line) > 0;
        lines.iter().filter(is_kept).collect::<Vec<_>>().concat()
    }
}

/// Takes the markers out of `local` where `remote` has what someone else decided. The text still
/// has to be merged with `remote`. Returns `None` when nobody decided any of the conflicts.
pub fn take_decisions(ancestor: &[u8], local: &[u8], remote: &[u8]) -> Option<Vec<u8>> {
    let (outside, conflicts) = take_out(local)?;
    let mut decided = vec![None; conflicts.len()];
    for piece in pieces(ancestor, &outside, remote, |_, _| false) {
        let place = piece.remote.as_deref().unwrap_or(piece.old);
        for line in Lines::new(&piece.local.unwrap_or_default()).iter() {
            if let Some(number) = number_of(line)
                && let Some(conflict) = conflicts.get(number)
                && conflict.is_decided_in(place, remote, &outside)
            {
                decided[number] = Some(conflict.kept_in(place));
            }
        }
    }
    if decided.iter().all(Option::is_none) {
        return None;
    }
    let mut text = Vec::with_capacity(local.len());
    for line in Lines::new(&outside).iter() {
        match number_of(line).and_then(|number| Some((conflicts.get(number)?, &decided[number]))) {
            Some((_, Some(kept))) => push_lines(&mut text, kept),
            Some((conflict, None)) => push_lines(&mut text, conflict.text),
            None => text.extend_from_slice(line),
        }
    }
    Some(text)
}

/// The number of the conflict that a line of [`take_out`] stands for.
fn number_of(line: &[u8]) -> Option<usize> {
    let number = line.strip_prefix(b"\0")?.trim_ascii_end();
    str::from_utf8(number).ok()?.parse().ok()
}

/// Merges a remote version into text with conflict markers. What the markers enclose stays as it
/// is. Returns `None` when nobody can tell where a conflict ends.
///
/// All results come from one comparison, because another one can pair repeated lines differently.
pub fn merge_around_conflicts(
    ancestor: &[u8],
    local: &[u8],
    remote: &[u8],
    last: LastWord,
) -> Option<MergedAround> {
    let is_text = |text: &&[u8]| !text.contains(&0) && str::from_utf8(text).is_ok();
    if ![ancestor, local, remote].iter().all(is_text) {
        return None;
    }
    let (outside, conflicts) = take_out(local)?;
    // The remote version may have a line of an open conflict right beside its place.
    let has_part_of_conflict = |local: &[u8], remote: &[u8]| {
        let whole = put_back(local, &conflicts, |conflict| conflict.text);
        let whole = Lines::new(&whole);
        let is_part = |line: &[u8]| !line.trim_ascii().is_empty() && whole.count(line) > 0;
        local.contains(&0) && Lines::new(remote).iter().any(is_part)
    };
    // A person who still sees a line in an open conflict did not delete it.
    let shown_in_conflict = |old: &[u8], new: &[u8]| {
        let new = Lines::new(new);
        let is_shown = |line: &&[u8]| {
            !line.trim_ascii().is_empty()
                && new.count(line) == 0
                && conflicts
                    .iter()
                    .any(|conflict| Lines::new(&conflict.remote).count(line) > 0)
        };
        Lines::new(old)
            .iter()
            .filter(is_shown)
            .collect::<Vec<_>>()
            .concat()
    };
    let as_remote = |text: &[u8]| put_back(text, &conflicts, |conflict| &conflict.remote);
    let (mut text, mut start) = (Vec::new(), Vec::new());
    let (mut sent, mut sent_start) = (Vec::new(), Vec::new());
    let mut is_held = false;
    for Piece { old, local, remote } in pieces(ancestor, &outside, remote, has_part_of_conflict) {
        let mut push = |parts: [&[u8]; 4]| {
            let texts = [&mut text, &mut start, &mut sent, &mut sent_start];
            for (text, part) in texts.into_iter().zip(parts) {
                push_lines(text, part);
            }
        };
        match (local, remote) {
            (None, None) => push([old; 4]),
            (None, Some(theirs)) => push([&theirs; 4]),
            (Some(ours), None) if Lines::new(&ours).iter().all(|line| line.starts_with(b"\0")) => {
                push([&ours, old, old, old]);
            }
            (Some(ours), None) => {
                let new = as_remote(&ours);
                let mut kept = shown_in_conflict(old, &new);
                push_lines(&mut kept, &new);
                push([&ours, old, &kept, &kept]);
            }
            (Some(ours), Some(theirs)) if ours.contains(&0) => {
                if as_remote(&ours) == theirs {
                    push([&ours, &theirs, &theirs, &theirs]);
                } else {
                    is_held = true;
                    push([&ours, old, &theirs, old]);
                }
            }
            (Some(ours), Some(theirs)) if ours == theirs => push([&theirs; 4]),
            (Some(ours), Some(theirs)) => {
                let last = last_word_of(ancestor, old, &[&ours, &theirs], last);
                match settle_additions(old, &ours, &theirs, last) {
                    Some(both) => push([&both, &theirs, &both, &both]),
                    None => {
                        push([b"", &theirs, &theirs, &theirs]);
                        push_line_end(&mut text);
                        push_conflict(&mut text, &ours, &theirs);
                    }
                }
            }
        }
    }
    Some(MergedAround {
        text: put_back(&text, &conflicts, |conflict| conflict.text),
        start: is_held.then_some(start),
        sent,
        sent_start: is_held.then_some(sent_start),
    })
}

/// Puts one line that no text has in the place of each conflict.
fn take_out(text: &[u8]) -> Option<(Vec<u8>, Vec<Conflict<'_>>)> {
    let lines = Lines::new(text);
    let mut outside = Vec::with_capacity(text.len());
    let mut conflicts = Vec::new();
    let mut open: Option<(usize, Option<usize>)> = None;
    for (number, line) in lines.iter().enumerate() {
        open = match (open, Marker::of(line)) {
            (None, Some(Marker::Local)) => Some((number, None)),
            (Some((start, None)), Some(Marker::Separator)) => Some((start, Some(number + 1))),
            (Some((start, Some(remote))), Some(Marker::Remote)) => {
                outside.extend_from_slice(format!("\0{}\n", conflicts.len()).as_bytes());
                conflicts.push(Conflict {
                    text: lines.get(start..number + 1),
                    local: lines.get(start + 1..remote - 1),
                    remote: lines.get(remote..number).to_vec(),
                });
                None
            }
            (Some(_), Some(_)) | (None, Some(Marker::Remote)) => return None,
            (None, _) => {
                outside.extend_from_slice(line);
                None
            }
            (open, None) => open,
        };
    }
    open.is_none().then_some((outside, conflicts))
}

fn put_back<'a>(
    text: &[u8],
    conflicts: &'a [Conflict<'a>],
    content: impl Fn(&'a Conflict<'a>) -> &'a [u8],
) -> Vec<u8> {
    let mut whole = Vec::with_capacity(text.len());
    for line in Lines::new(text).iter() {
        match number_of(line).and_then(|number| conflicts.get(number)) {
            Some(conflict) => push_lines(&mut whole, content(conflict)),
            None => whole.extend_from_slice(line),
        }
    }
    whole
}
