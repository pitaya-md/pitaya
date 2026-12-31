use std::ops::Range;

const ABBREVIATIONS: &[&str] = &[
    "al", "approx", "art", "cap", "cf", "dr", "dra", "eg", "etc", "ex", "exa", "fig", "ie", "inc",
    "jr", "ltd", "ltda", "mr", "mrs", "ms", "no", "nr", "núm", "obs", "pag", "pág", "pp", "prof",
    "profa", "sec", "sr", "sra", "srta", "st", "vol", "vs",
];
const CLOSERS: &[char] = &['*', '_', '~', '=', '"', '\'', '”', '’', '»', ')', ']'];

/// Divides a paragraph after each sentence. `closed` holds the links, code and styled text, which
/// are never divided. In doubt two sentences stay together, because half a sentence can mislead.
pub(super) fn sentences(
    source: &str,
    range: Range<usize>,
    closed: &[Range<usize>],
) -> Vec<Range<usize>> {
    let text = &source[range.clone()];
    let mut sentences = Vec::new();
    let mut start = 0;
    for (offset, character) in text.char_indices() {
        let end = offset + character.len_utf8();
        let ends_here = match character {
            '。' | '！' | '？' => true,
            _ => {
                let before = &text[..offset];
                character.is_whitespace()
                    && !before.ends_with(char::is_whitespace)
                    && ends_sentence(before)
                    && starts_sentence(&text[offset..])
            }
        };
        let end = if character.is_whitespace() {
            offset
        } else {
            end
        };
        let at = range.start + end;
        if !ends_here || closed.iter().any(|span| span.start < at && at < span.end) {
            continue;
        }
        sentences.push(range.start + start..at);
        start = text.len() - text[end..].trim_start().len();
    }
    if start < text.len() {
        sentences.push(range.start + start..range.end);
    }
    sentences
}

fn ends_sentence(before: &str) -> bool {
    let before = before.trim_end_matches(CLOSERS);
    if before.ends_with(['!', '?', '…']) {
        return true;
    }
    let Some(before) = before.strip_suffix('.') else {
        return false;
    };
    let word = before
        .rsplit(|character: char| !character.is_alphanumeric() && character != '.')
        .next()
        .unwrap_or_default();
    let is_initial = word.rsplit('.').next().is_some_and(|last| {
        let mut letters = last.chars();
        letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none()
    });
    !is_initial && !ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

fn starts_sentence(rest: &str) -> bool {
    let first = rest
        .chars()
        .find(|character| character.is_alphanumeric() || !character.is_ascii());
    !first.is_some_and(char::is_lowercase)
}
