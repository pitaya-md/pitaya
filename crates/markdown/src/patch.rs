use std::ops::Range;

use crate::Edit;

/// New text for a byte range of the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

impl Replacement {
    /// The edit to give to [`Document::edit`](crate::Document::edit).
    pub fn edit(&self) -> Edit {
        Edit {
            range: self.range.clone(),
            inserted: self.text.len(),
        }
    }
}

/// One change to a source. Everything outside its replacements stays as it is.
///
/// The replacements are in source order, do not overlap and all use the offsets of the
/// source before the change. Apply them from the last to the first, or all at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patch {
    replacements: Vec<Replacement>,
}

impl Patch {
    /// Puts replacements in order. `None` when two of them change the same text.
    pub fn new(replacements: impl IntoIterator<Item = Replacement>) -> Option<Self> {
        let mut replacements: Vec<_> = replacements.into_iter().collect();
        replacements.sort_by_key(|replacement| (replacement.range.start, replacement.range.end));
        let mut pairs = replacements.array_windows();
        let is_apart = pairs.all(|[left, right]| left.range.end <= right.range.start);
        is_apart.then_some(Self { replacements })
    }

    pub fn replacements(&self) -> &[Replacement] {
        &self.replacements
    }

    pub fn is_empty(&self) -> bool {
        self.replacements.is_empty()
    }

    /// `source` is the text that the patch was made for.
    pub fn apply(&self, source: &str) -> String {
        let mut output = String::with_capacity(source.len());
        let mut end = 0;
        for replacement in &self.replacements {
            output.push_str(&source[end..replacement.range.start]);
            output.push_str(&replacement.text);
            end = replacement.range.end;
        }
        output.push_str(&source[end..]);
        output
    }
}

/// Text under change that remembers which parts of it come from the source.
#[derive(Clone)]
pub(crate) struct Draft {
    base: Range<usize>,
    text: String,
    kept: Vec<Kept>,
}

/// A piece of the source that the draft still has.
#[derive(Clone, Copy)]
struct Kept {
    source: usize,
    text: usize,
    len: usize,
}

impl Draft {
    /// Starts from the part of the source in `range`.
    pub(crate) fn new(source: &str, range: Range<usize>) -> Self {
        Self {
            text: source[range.clone()].to_owned(),
            kept: vec![Kept {
                source: range.start,
                text: 0,
                len: range.len(),
            }],
            base: range,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn replace(&mut self, range: Range<usize>, text: &str) {
        self.text.replace_range(range.clone(), text);
        let after = range.start + text.len();
        self.kept = self
            .kept
            .iter()
            .flat_map(|kept| {
                let end = kept.text + kept.len;
                let before = Kept {
                    len: end.min(range.start).saturating_sub(kept.text),
                    ..*kept
                };
                let skipped = range.end.saturating_sub(kept.text);
                let rest = Kept {
                    source: kept.source + skipped,
                    text: after + (kept.text + skipped - range.end),
                    len: kept.len.saturating_sub(skipped),
                };
                [before, rest]
            })
            .filter(|kept| kept.len > 0)
            .collect();
    }

    /// Applies replacements that all use the offsets of the current text.
    pub(crate) fn replace_all(&mut self, mut replacements: Vec<Replacement>) {
        replacements.sort_by_key(|replacement| (replacement.range.start, replacement.range.end));
        for replacement in replacements.iter().rev() {
            self.replace(replacement.range.clone(), &replacement.text);
        }
    }

    pub(crate) fn finish(self) -> Patch {
        let mut replacements = Vec::new();
        let (mut source, mut text) = (self.base.start, 0);
        let end = Kept {
            source: self.base.end,
            text: self.text.len(),
            len: 0,
        };
        for kept in self.kept.iter().chain([&end]) {
            if kept.source > source || kept.text > text {
                replacements.push(Replacement {
                    range: source..kept.source,
                    text: self.text[text..kept.text].to_owned(),
                });
            }
            source = kept.source + kept.len;
            text = kept.text + kept.len;
        }
        Patch { replacements }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_replacements_and_refuses_an_overlap() {
        let replace = |range: Range<usize>, text: &str| Replacement {
            range,
            text: text.to_owned(),
        };
        let patch = Patch::new([replace(4..7, "2"), replace(0..3, "1")]).unwrap();
        assert_eq!(patch.apply("one two"), "1 2");
        assert_eq!(Patch::new([replace(0..3, "a"), replace(2..5, "b")]), None);
    }
}
