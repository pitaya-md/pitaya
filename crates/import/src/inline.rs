//! Finds what a line of Markdown of another app holds.

/// The longest part of a line that can be one link, macro or code. It keeps long lines fast.
const LONGEST: usize = 1 << 14;

/// Goes through a line. `piece` gets what is left at each of `marks`, and what was written before it. It
/// answers what to write there and how much of the line that was, or nothing when it stays.
pub fn rewrite(
    line: &str,
    marks: &[char],
    mut piece: impl FnMut(&str, &str) -> Option<(String, usize)>,
) -> String {
    let mut text = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(next) = rest.find(marks) {
        text.push_str(&rest[..next]);
        rest = &rest[next..];
        let near = &rest[..rest.floor_char_boundary(LONGEST)];
        let (new, length) = piece(near, &text).unwrap_or_else(|| {
            let first = rest.chars().next().map_or(0, char::len_utf8);
            (rest[..first].to_owned(), first)
        });
        text.push_str(&new);
        rest = &rest[length..];
    }
    text.push_str(rest);
    text
}

/// The code at the start of `text`, with its marks.
pub fn code_at(text: &str) -> Option<&str> {
    let marks = text.len() - text.trim_start_matches('`').len();
    let end = (marks > 0).then(|| text[marks..].find(&text[..marks]))??;
    Some(&text[..marks + end + marks])
}

/// The mark of a block of code that `line` begins.
pub fn fence_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let marks = [('`', "```"), ('~', "~~~")];
    marks.into_iter().find_map(|(mark, least)| {
        let length = line.len() - line.trim_start_matches(mark).len();
        // A line with the marks on both sides is code inside of a line.
        let is_open = line.starts_with(least) && !line[length..].contains(mark);
        is_open.then(|| &line[..length])
    })
}

/// What is between two marks at the start of `text`, and how long it is with them.
pub fn between<'t>(text: &'t str, start: &str, end: &str) -> Option<(&'t str, usize)> {
    let inner = text.strip_prefix(start)?;
    let length = inner.find(end)?;
    Some((&inner[..length], start.len() + length + end.len()))
}

/// Where the part ends that `open` begins at the start of `text`.
pub fn end_of(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, character) in text.char_indices() {
        if character == open {
            depth += 1;
        } else if character == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(index + close.len_utf8());
            }
        }
    }
    None
}

/// A link of Markdown, such as `[label](address "title")`.
#[derive(Clone, Copy, Debug)]
pub struct InlineLink<'t> {
    /// Whether the link shows what it leads to, as `![](picture.png)` does.
    pub is_shown: bool,
    pub label: &'t str,
    pub address: &'t str,
    /// How long the link is.
    pub length: usize,
}

impl<'t> InlineLink<'t> {
    /// The link at the start of `text`.
    pub fn at(text: &'t str) -> Option<Self> {
        let is_shown = text.starts_with('!');
        let start = usize::from(is_shown);
        let close = start + end_of(&text[start..], '[', ']')?;
        let after = &text[close..];
        if !after.starts_with('(') {
            return None;
        }
        let end = end_of(after, '(', ')')?;
        let address = after[1..end - 1].trim();
        let address = address.split(" \"").next().unwrap_or(address);
        Some(Self {
            is_shown,
            label: &text[start + 1..close - 1],
            address: address.trim_matches(['<', '>']),
            length: close + end,
        })
    }
}

/// A tag as Pitaya reads it: letters, digits, `_`, `-` and `/`.
pub fn tag_name(tag: &str) -> String {
    let words = tag.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/')));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").trim_matches('/').to_owned()
}
