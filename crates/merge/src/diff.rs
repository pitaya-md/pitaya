// The diff of diff-match-patch (Copyright 2018 The diff-match-patch Authors, Apache License 2.0),
// reduced to sequences of line numbers. packages/sync-engine/src/lineDiff.ts is the same algorithm.
// A merge depends on which of several equally short diffs is chosen, so change both files together.
// Edits are kept as lengths because their texts are always contiguous in `old` or `new`.

use Edit::{Delete, Equal, Insert};

/// Keeps the worst merge to a few seconds in a JavaScript engine without a JIT, as on phones.
/// Counting steps instead of time gives the same merge on every device.
const MAX_STEPS: usize = 1 << 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Equal(usize),
    Delete(usize),
    Insert(usize),
}

pub(super) fn diff(old: &[u32], new: &[u32]) -> Vec<Edit> {
    Differ { steps: 0 }.diff(old, new)
}

struct Differ {
    steps: usize,
}

impl Differ {
    fn diff(&mut self, old: &[u32], new: &[u32]) -> Vec<Edit> {
        if old == new {
            return if old.is_empty() {
                Vec::new()
            } else {
                vec![Equal(old.len())]
            };
        }
        let prefix = common_prefix(old, new);
        let (old_rest, new_rest) = (&old[prefix..], &new[prefix..]);
        let suffix = common_suffix(old_rest, new_rest);
        let old_middle = &old_rest[..old_rest.len() - suffix];
        let new_middle = &new_rest[..new_rest.len() - suffix];

        let mut edits = Vec::new();
        if prefix > 0 {
            edits.push(Equal(prefix));
        }
        self.diff_middle(old_middle, new_middle, &mut edits);
        if suffix > 0 {
            edits.push(Equal(suffix));
        }
        clean_up(edits, old, new)
    }

    fn diff_middle(&mut self, old: &[u32], new: &[u32], edits: &mut Vec<Edit>) {
        if old.is_empty() {
            edits.push(Insert(new.len()));
            return;
        }
        if new.is_empty() {
            edits.push(Delete(old.len()));
            return;
        }
        if old.len() > new.len() {
            if let Some(start) = find(old, new, 0) {
                edits.extend([
                    Delete(start),
                    Equal(new.len()),
                    Delete(old.len() - start - new.len()),
                ]);
                return;
            }
        } else if let Some(start) = find(new, old, 0) {
            edits.extend([
                Insert(start),
                Equal(old.len()),
                Insert(new.len() - start - old.len()),
            ]);
            return;
        }
        if old.len().min(new.len()) == 1 {
            edits.extend([Delete(old.len()), Insert(new.len())]);
            return;
        }
        if let Some(half) = self.half_match(old, new) {
            edits.extend(self.diff(&old[..half.old_start], &new[..half.new_start]));
            edits.push(Equal(half.len));
            edits.extend(self.diff(
                &old[half.old_start + half.len..],
                &new[half.new_start + half.len..],
            ));
            return;
        }
        match self.bisect(old, new) {
            Some((x, y)) => {
                edits.extend(self.diff(&old[..x], &new[..y]));
                edits.extend(self.diff(&old[x..], &new[y..]));
            }
            None => edits.extend([Delete(old.len()), Insert(new.len())]),
        }
    }

    /// Finds where the shortest edit paths from both ends meet (Myers 1986). The bounds that stop a
    /// diagonal outside of the grid, and the order of the walks, decide which meeting point is
    /// found first.
    fn bisect(&mut self, old: &[u32], new: &[u32]) -> Option<(usize, usize)> {
        let old_len = old.len() as isize;
        let new_len = new.len() as isize;
        let max_depth = (old_len + new_len + 1) / 2;
        let offset = max_depth;
        let diagonals = 2 * max_depth;
        let mut forward = vec![-1_isize; diagonals as usize];
        let mut backward = vec![-1_isize; diagonals as usize];
        forward[offset as usize + 1] = 0;
        backward[offset as usize + 1] = 0;
        let delta = old_len - new_len;
        let meets_going_forward = delta % 2 != 0;
        let (mut forward_start, mut forward_end) = (0, 0);
        let (mut backward_start, mut backward_end) = (0, 0);

        for depth in 0..max_depth {
            self.steps += 2 * (depth as usize + 1);
            if self.steps > MAX_STEPS {
                return None;
            }

            let mut diagonal = -depth + forward_start;
            while diagonal <= depth - forward_end {
                let index = offset + diagonal;
                let mut x = furthest(&forward, index, diagonal, depth);
                let mut y = x - diagonal;
                while x < old_len && y < new_len && item(old, x) == item(new, y) {
                    x += 1;
                    y += 1;
                }
                forward[index as usize] = x;
                if x > old_len {
                    forward_end += 2;
                } else if y > new_len {
                    forward_start += 2;
                } else if meets_going_forward {
                    let opposite = offset + delta - diagonal;
                    if (0..diagonals).contains(&opposite) {
                        let reached = backward[opposite as usize];
                        if reached != -1 && x >= old_len - reached {
                            return Some((x as usize, y as usize));
                        }
                    }
                }
                diagonal += 2;
            }

            let mut diagonal = -depth + backward_start;
            while diagonal <= depth - backward_end {
                let index = offset + diagonal;
                let mut x = furthest(&backward, index, diagonal, depth);
                let mut y = x - diagonal;
                while x < old_len
                    && y < new_len
                    && item(old, old_len - x - 1) == item(new, new_len - y - 1)
                {
                    x += 1;
                    y += 1;
                }
                backward[index as usize] = x;
                if x > old_len {
                    backward_end += 2;
                } else if y > new_len {
                    backward_start += 2;
                } else if !meets_going_forward {
                    let opposite = offset + delta - diagonal;
                    if (0..diagonals).contains(&opposite) {
                        let reached = forward[opposite as usize];
                        if reached != -1 && reached >= old_len - x {
                            let y = offset + reached - opposite;
                            return Some((
                                reached.clamp(0, old_len) as usize,
                                y.clamp(0, new_len) as usize,
                            ));
                        }
                    }
                }
                diagonal += 2;
            }
        }
        None
    }

    /// Looks for a common run at least half as long as the longer side.
    fn half_match(&mut self, old: &[u32], new: &[u32]) -> Option<HalfMatch> {
        let old_is_longer = old.len() > new.len();
        let (long, short) = if old_is_longer {
            (old, new)
        } else {
            (new, old)
        };
        if long.len() < 4 || short.len() * 2 < long.len() {
            return None;
        }
        let second_quarter = self.half_match_at(long, short, long.len().div_ceil(4));
        let third_quarter = self.half_match_at(long, short, long.len().div_ceil(2));
        let (long_start, short_start, len) = match (second_quarter, third_quarter) {
            (Some(second), Some(third)) => {
                if second.2 > third.2 {
                    second
                } else {
                    third
                }
            }
            (second, third) => second.or(third)?,
        };
        let (old_start, new_start) = if old_is_longer {
            (long_start, short_start)
        } else {
            (short_start, long_start)
        };
        Some(HalfMatch {
            old_start,
            new_start,
            len,
        })
    }

    fn half_match_at(
        &mut self,
        long: &[u32],
        short: &[u32],
        seed_start: usize,
    ) -> Option<(usize, usize, usize)> {
        let seed = &long[seed_start..seed_start + long.len() / 4];
        let mut best = (0, 0, 0);
        let mut from = 0;
        while let Some(found) = find(short, seed, from) {
            let after = common_prefix(&long[seed_start..], &short[found..]);
            let before = common_suffix(&long[..seed_start], &short[..found]);
            self.steps += before + after;
            if self.steps > MAX_STEPS {
                return None;
            }
            if best.2 < before + after {
                best = (seed_start - before, found - before, before + after);
            }
            from = found + 1;
        }
        (best.2 * 2 >= long.len()).then_some(best)
    }
}

fn furthest(reached: &[isize], index: isize, diagonal: isize, depth: isize) -> isize {
    let index = index as usize;
    if diagonal == -depth || (diagonal != depth && reached[index - 1] < reached[index + 1]) {
        reached[index + 1]
    } else {
        reached[index - 1] + 1
    }
}

fn item(items: &[u32], index: isize) -> Option<u32> {
    usize::try_from(index)
        .ok()
        .and_then(|index| items.get(index))
        .copied()
}

struct HalfMatch {
    old_start: usize,
    new_start: usize,
    len: usize,
}

fn find(haystack: &[u32], needle: &[u32], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|index| from + index)
}

fn common_prefix(left: &[u32], right: &[u32]) -> usize {
    left.iter()
        .zip(right)
        .take_while(|(left, right)| left == right)
        .count()
}

fn common_suffix(left: &[u32], right: &[u32]) -> usize {
    left.iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(left, right)| left == right)
        .count()
}

/// Merges neighboring edits of a kind, moves what a deletion and an insertion share into the
/// equalities around them, and slides single edits over an equality they can absorb.
fn clean_up(mut edits: Vec<Edit>, old: &[u32], new: &[u32]) -> Vec<Edit> {
    loop {
        edits = join_edits(&edits, old, new);
        let (slid, changed) = slide_edits(&edits, old, new);
        edits = slid;
        if !changed {
            return edits;
        }
    }
}

fn join_edits(edits: &[Edit], old: &[u32], new: &[u32]) -> Vec<Edit> {
    let mut joined = Vec::with_capacity(edits.len());
    let mut position = Position::default();
    let mut run = 0;
    let (mut deleted, mut inserted) = (0, 0);
    for &edit in edits.iter().chain([&Equal(0)]) {
        let mut equal = match edit {
            Delete(len) => {
                run += 1;
                deleted += len;
                continue;
            }
            Insert(len) => {
                run += 1;
                inserted += len;
                continue;
            }
            Equal(len) => len,
        };
        let deletion = &old[position.old..position.old + deleted];
        let insertion = &new[position.new..position.new + inserted];
        position.old += deleted + equal;
        position.new += inserted + equal;

        if run == 0
            && let Some(Equal(previous)) = joined.last_mut()
        {
            *previous += equal;
            continue;
        }
        if run > 1 && deleted > 0 && inserted > 0 {
            let prefix = common_prefix(insertion, deletion);
            if prefix > 0 {
                match joined.last_mut() {
                    Some(Equal(previous)) => *previous += prefix,
                    _ => joined.push(Equal(prefix)),
                }
            }
            let suffix = common_suffix(&insertion[prefix..], &deletion[prefix..]);
            deleted -= prefix + suffix;
            inserted -= prefix + suffix;
            equal += suffix;
        }
        if deleted > 0 {
            joined.push(Delete(deleted));
        }
        if inserted > 0 {
            joined.push(Insert(inserted));
        }
        joined.push(Equal(equal));
        run = 0;
        deleted = 0;
        inserted = 0;
    }
    if joined.last() == Some(&Equal(0)) {
        joined.pop();
    }
    joined
}

fn slide_edits(edits: &[Edit], old: &[u32], new: &[u32]) -> (Vec<Edit>, bool) {
    let Some((&first, _)) = edits.split_first() else {
        return (Vec::new(), false);
    };
    let mut slid = Vec::with_capacity(edits.len());
    slid.push(first);
    let mut position = Position::default().after(first);
    let mut changed = false;
    let mut index = 1;
    while let [edit, next, ..] = edits[index..] {
        let text = position.text(edit, old, new);
        if let (Some(Equal(previous)), Equal(following)) = (slid.last().copied(), next) {
            let before = &old[position.old - previous..position.old];
            let after_edit = position.after(edit);
            let after = &old[after_edit.old..after_edit.old + following];
            if text.ends_with(before) {
                slid.pop();
                slid.extend([edit, Equal(previous + following)]);
            } else if text.starts_with(after) {
                slid.pop();
                slid.extend([Equal(previous + following), edit]);
            } else {
                slid.push(edit);
                position = after_edit;
                index += 1;
                continue;
            }
            changed = true;
            position = after_edit.after(next);
            index += 2;
        } else {
            slid.push(edit);
            position = position.after(edit);
            index += 1;
        }
    }
    slid.extend_from_slice(&edits[index..]);
    (slid, changed)
}

#[derive(Clone, Copy, Default)]
struct Position {
    old: usize,
    new: usize,
}

impl Position {
    fn after(self, edit: Edit) -> Self {
        match edit {
            Equal(len) => Self {
                old: self.old + len,
                new: self.new + len,
            },
            Delete(len) => Self {
                old: self.old + len,
                ..self
            },
            Insert(len) => Self {
                new: self.new + len,
                ..self
            },
        }
    }

    fn text<'a>(self, edit: Edit, old: &'a [u32], new: &'a [u32]) -> &'a [u32] {
        match edit {
            Equal(len) | Delete(len) => &old[self.old..self.old + len],
            Insert(len) => &new[self.new..self.new + len],
        }
    }
}
