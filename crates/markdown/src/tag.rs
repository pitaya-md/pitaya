use std::ops::Range;

use crate::chars::{is_letter, is_letter_or_number, is_script_whitespace};

/// Returns the range of the tag whose `#` is at `at`, marker included.
///
/// `text` must hold the source characters before `at`, because they decide whether a tag may
/// start there. A tag may always start after inline code.
pub(crate) fn scan(text: &str, at: usize, follows_code: bool) -> Option<Range<usize>> {
    let body = &text[at + 1..];
    if !body.starts_with(|c| is_letter(c) || c == '_')
        || !(follows_code || is_boundary(&text[..at]))
    {
        return None;
    }
    let len = body
        .find(|c| !(is_letter_or_number(c) || matches!(c, '_' | '/' | '-')))
        .unwrap_or(body.len());
    Some(at..at + 1 + body[..len].trim_end_matches('/').len())
}

fn is_boundary(before: &str) -> bool {
    match before.chars().next_back() {
        None => true,
        Some('(') => !before.ends_with("]("),
        Some(c) => is_script_whitespace(c) || matches!(c, '*' | '~' | '>' | '"' | '\'' | '“' | '‘'),
    }
}
