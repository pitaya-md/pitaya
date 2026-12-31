use std::{iter, ops::Range};

use unicode_segmentation::UnicodeSegmentation;

use crate::{lines::Lines, markdown::changed_lines};

/// The edits that turn `old` into `new`, in order. Each one is a range of `old` and what goes in its
/// place.
///
/// They take whole words, and whole lines where a line has nothing to do with the one before. Other
/// people can change the same place at the same moment, and what is left of their edits and of these
/// has to make sense together. Letters that two different lines have in common do not count.
pub fn text_edits(old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    let (old_lines, new_lines) = (Lines::new(old.as_bytes()), Lines::new(new.as_bytes()));
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (before, after) in changed_lines(old.as_bytes(), new.as_bytes()) {
        if before.len() == after.len() {
            for (before, after) in iter::zip(before, after) {
                let before = old_lines.range(before..before + 1);
                let after = &new[new_lines.range(after..after + 1)];
                let Some((range, text)) = edit_of_line(old, before, after) else {
                    continue;
                };
                match edits.last_mut() {
                    Some((last, inserted)) if last.end == range.start => {
                        last.end = range.end;
                        inserted.push_str(&text);
                    }
                    _ => edits.push((range, text)),
                }
            }
        } else {
            let after = &new[new_lines.range(after)];
            edits.push((old_lines.range(before), after.to_owned()));
        }
    }
    edits
}

fn edit_of_line(text: &str, line: Range<usize>, new: &str) -> Option<(Range<usize>, String)> {
    let old = &text[line.clone()];
    if old == new {
        return None;
    }
    let start: usize = iter::zip(old.split_word_bounds(), new.split_word_bounds())
        .take_while(|(old, new)| old == new)
        .map(|(part, _)| part.len())
        .sum();
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let end: usize = iter::zip(
        old_rest.split_word_bounds().rev(),
        new_rest.split_word_bounds().rev(),
    )
    .take_while(|(old, new)| old == new)
    .map(|(part, _)| part.len())
    .sum();
    let has_word = |part: &str| part.contains(char::is_alphanumeric);
    if !has_word(&old[..start]) && !has_word(&old[old.len() - end..]) {
        return Some((line, new.to_owned()));
    }
    let new = &new_rest[..new_rest.len() - end];
    Some((line.start + start..line.end - end, new.to_owned()))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use proptest::prelude::*;

    use super::text_edits;

    #[test]
    fn takes_whole_words_and_lines() {
        let edits = |old, new| text_edits(old, new);
        assert_eq!(edits("a word5\n", "a word57\n"), [(2..7, "word57".into())]);
        assert_eq!(
            edits("a\n- one\nb\n", "a\n- two\nb\n"),
            [(2..8, "- two\n".into())]
        );
        assert_eq!(edits("buy milk", "buy milk now"), [(8..8, " now".into())]);
        assert_eq!(edits("一二三\n", "一四三\n"), [(3..6, "四".into())]);
    }

    proptest! {
        #[test]
        fn leads_from_the_old_text_to_the_new_one(
            old in "([ab \\né漢]|\r\n){0,40}",
            new in "([ab \\né漢]|\r\n){0,40}",
        ) {
            let mut text = old.clone();
            for (range, inserted) in text_edits(&old, &new).into_iter().rev() {
                text.replace_range(range, &inserted);
            }
            prop_assert_eq!(text, new);
        }
    }
}
