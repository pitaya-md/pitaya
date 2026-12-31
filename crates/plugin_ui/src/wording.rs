//! The words of plugins that the app shows as its own.

const LONGEST_NAME: usize = 100;
const LONGEST_REASON: usize = 300;

/// A name or a label in one line. What is too long is cut.
pub(crate) fn shown_name(name: &str) -> String {
    in_one_line(name, LONGEST_NAME)
}

/// Why something failed, in one line. What is too long is cut.
pub(crate) fn shown_reason(reason: &str) -> String {
    in_one_line(reason, LONGEST_REASON)
}

fn in_one_line(text: &str, most: usize) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let line = words.join(" ");
    match line.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}
