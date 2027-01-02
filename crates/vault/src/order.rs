use std::cmp::Ordering;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const LONGEST_RANKED_DIGIT_RUN: usize = 74;

/// The Rust side of `getFileNameSortKey` in `apps/mobile/src/utils/paths.ts`. Mobile and desktop
/// show the same order only while both produce the same keys.
pub(crate) fn sort_key(name: &str) -> Box<str> {
    if name.is_ascii() {
        let folded = name.to_ascii_lowercase();
        if !folded.bytes().any(|byte| byte.is_ascii_digit()) {
            return folded.into();
        }
        return rank_digit_runs(&folded);
    }
    let stripped: String = name
        .nfkd()
        .filter(|&mark| !is_combining_mark(mark))
        .collect();
    rank_digit_runs(&stripped.to_lowercase())
}

fn rank_digit_runs(text: &str) -> Box<str> {
    let mut key = String::with_capacity(text.len() + 4);
    let mut rest = text;
    while let Some(start) = rest.find(|character: char| character.is_ascii_digit()) {
        let (before, digits_onward) = rest.split_at(start);
        let end = digits_onward
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(digits_onward.len());
        let (run, after) = digits_onward.split_at(end);
        let significant = match run.trim_start_matches('0') {
            "" => "0",
            digits => digits,
        };
        let rank = b'0' + significant.len().min(LONGEST_RANKED_DIGIT_RUN) as u8;
        key.push_str(before);
        key.push(char::from(rank));
        key.push_str(significant);
        rest = after;
    }
    key.push_str(rest);
    key.into()
}

/// The order of names in the file tree, in which `Note 9` comes before `Note 10`.
pub fn compare_names(left: &str, right: &str) -> Ordering {
    compare_utf16(&sort_key(left), &sort_key(right))
}

/// Orders strings as JavaScript does, by UTF-16 code unit. That differs from UTF-8 byte order only
/// where U+E000..=U+FFFF, encoded with lead bytes 0xEE and 0xEF, meets a supplementary character.
pub(crate) fn compare_utf16(left: &str, right: &str) -> Ordering {
    let rank = |byte: u8| match byte {
        0xEE | 0xEF => u16::from(byte) + 0x100,
        _ => u16::from(byte),
    };
    left.bytes()
        .zip(right.bytes())
        .find(|(left, right)| left != right)
        .map_or_else(
            || left.len().cmp(&right.len()),
            |(left, right)| rank(left).cmp(&rank(right)),
        )
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn keys_match_the_typescript_implementation() {
        for (name, key) in [
            ("Note.md", "note.md"),
            ("Note 10.md", "note 210.md"),
            ("007", "17"),
            ("000", "10"),
            ("Ação 010.md", "acao 210.md"),
            ("x²", "x12"),
            ("ＡＢ１", "ab11"),
            ("ΟΔΟΣ", "οδος"),
            ("e\u{301}", "e"),
        ] {
            assert_eq!(&*sort_key(name), key, "{name}");
        }
    }
}
