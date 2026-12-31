use std::ops::Range;

/// A name after `@` in text that a person types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    /// With the `@`.
    pub range: Range<usize>,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    Mention(&'a str),
}

/// How a message mentions someone: `@[[Ada Lovelace]]`.
pub fn mention(name: &str) -> String {
    format!("@[[{}]]", name.trim())
}

/// The text of a message, with its mentions apart.
pub fn parts(body: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut text = 0;
    let mut searched = 0;
    while let Some(found) = body[searched..].find("@[[") {
        let start = searched + found;
        let inside = start + 3;
        let Some((name, _)) = body[inside..].split_once("]]") else {
            break;
        };
        if name.is_empty() || name.contains([']', '\n']) {
            searched = inside;
            continue;
        }
        if start > text {
            parts.push(Part::Text(&body[text..start]));
        }
        parts.push(Part::Mention(name.trim()));
        text = inside + name.len() + 2;
        searched = text;
    }
    if text < body.len() {
        parts.push(Part::Text(&body[text..]));
    }
    parts
}

/// The names that a message mentions, each once.
pub fn mentioned(body: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for part in parts(body) {
        if let Part::Mention(name) = part
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

/// A message as a person types it, with `@Ada Lovelace` for each mention.
pub fn typed(body: &str) -> String {
    let parts = parts(body).into_iter();
    parts
        .map(|part| match part {
            Part::Text(text) => text.to_owned(),
            Part::Mention(name) => format!("@{name}"),
        })
        .collect()
}

/// The names of `names` that `text` mentions. Of two that fit, the longer one counts.
pub fn find_mentions(text: &str, names: &[impl AsRef<str>]) -> Vec<Mention> {
    let names = names.iter().map(|name| name.as_ref().trim());
    let mut names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.chars().count()));
    let mut mentions: Vec<Mention> = Vec::new();
    for (start, _) in text.match_indices('@') {
        let is_word = text[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        if !is_word || mentions.last().is_some_and(|last| start < last.range.end) {
            continue;
        }
        let rest = &text[start + 1..];
        let found = names.iter().find_map(|name| {
            let len = starts_with_name(rest, name)?;
            let ends = rest[len..].chars().next().is_none_or(ends_name);
            ends.then_some((*name, len))
        });
        if let Some((name, len)) = found {
            mentions.push(Mention {
                range: start..start + 1 + len,
                name: name.to_owned(),
            });
        }
    }
    mentions
}

/// The message to keep for a typed text.
pub fn stored(text: &str, names: &[impl AsRef<str>]) -> String {
    let mut body = String::new();
    let mut end = 0;
    for found in find_mentions(text, names) {
        body.push_str(&text[end..found.range.start]);
        body.push_str(&mention(&found.name));
        end = found.range.end;
    }
    body.push_str(&text[end..]);
    body.trim().to_owned()
}

/// How many bytes of `text` are the name, whatever the case of its letters.
fn starts_with_name(text: &str, name: &str) -> Option<usize> {
    let mut letters = text.chars();
    for expected in name.chars() {
        let letter = letters.next()?;
        if letter != expected && !letter.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
    }
    Some(text.len() - letters.as_str().len())
}

fn ends_name(letter: char) -> bool {
    letter.is_whitespace() || ".,;:!?)]}".contains(letter)
}
