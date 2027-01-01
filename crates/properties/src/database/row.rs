use std::{borrow::Cow, sync::Arc};

use markdown::{Frontmatter, Value};

use super::path::row_title;
use crate::{
    PropertyMap,
    text::{is_script_whitespace, trim},
    value_list,
};

/// One note of a database.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Relative to the vault, with `/`.
    pub path: Arc<str>,
    pub title: String,
    pub properties: PropertyMap,
    /// The first text of the note, see [`excerpt`].
    pub excerpt: String,
    /// Milliseconds since 1970.
    pub modified: i64,
    pub size: u64,
}

impl Row {
    pub fn new(
        path: Arc<str>,
        properties: PropertyMap,
        excerpt: String,
        modified: i64,
        size: u64,
    ) -> Self {
        Self {
            title: row_title(&path).to_owned(),
            path,
            properties,
            excerpt,
            modified,
            size,
        }
    }

    /// Reads a note. Frontmatter that YAML cannot read gives a row without properties.
    pub fn read(path: Arc<str>, source: &str, modified: i64, size: u64) -> Self {
        let (frontmatter, body) = split_frontmatter(source);
        let properties = frontmatter
            .and_then(|frontmatter| PropertyMap::from_frontmatter(&frontmatter).ok())
            .unwrap_or_default();
        Self::new(path, properties, excerpt(body), modified, size)
    }

    /// The picture that a property names.
    pub fn picture_in(&self, key: &str) -> Option<&str> {
        let source = match value_list(self.properties.get(key)).first()? {
            // YAML reads `[[picture.png]]` without quotes as a list in a list.
            Value::List(inner) => inner.first()?,
            value => value,
        };
        match source {
            Value::String(source) => Some(link_target(source)).filter(|source| !source.is_empty()),
            _ => None,
        }
    }
}

/// What `[[target]]` or `![[target|size]]` names, or the text itself.
fn link_target(source: &str) -> &str {
    let source = source.trim();
    let link = source.strip_prefix('!').unwrap_or(source);
    let link = link.strip_prefix("[[");
    let target = link.and_then(|link| link.strip_suffix("]]"));
    target.map_or(source, |target| {
        target.split('|').next().unwrap_or(target).trim()
    })
}

/// What a card shows of a note besides its properties.
#[derive(Clone, Debug, PartialEq)]
pub struct RowFace {
    /// The first lines of the note as they are.
    pub preview: String,
    /// The target of the first image.
    pub cover: Option<String>,
}

impl RowFace {
    pub fn read(title: &str, source: &str) -> Self {
        let (_, body) = split_frontmatter(source);
        Self {
            preview: preview(title, body),
            cover: cover(body),
        }
    }
}

fn split_frontmatter(source: &str) -> (Option<Frontmatter>, &str) {
    let frontmatter = Frontmatter::read(source);
    let body = &source[frontmatter.as_ref().map_or(0, |block| block.range().end)..];
    (frontmatter, body)
}

const EXCERPT_LEN: usize = 160;
const PREVIEW_LINES: usize = 7;
const PREVIEW_LINE_LEN: usize = 48;

const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "avif"];

/// The first text of a note without its frontmatter, on one line and at most 160 characters long.
pub fn excerpt(body: &str) -> String {
    let mut excerpt = String::new();
    let mut is_in_fence = false;
    for line in body.split('\n').map(trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            is_in_fence = !is_in_fence;
            continue;
        }
        if is_in_fence || line.is_empty() || line.starts_with('#') || line.starts_with("![") {
            continue;
        }
        let text = replace_links(&replace_wiki_links(strip_list_marker(line)))
            .replace(['*', '_', '`', '~'], "");
        let text = trim(&text);
        if text.is_empty() {
            continue;
        }
        if !excerpt.is_empty() {
            excerpt.push(' ');
        }
        excerpt.push_str(text);
        if excerpt.encode_utf16().count() >= EXCERPT_LEN {
            break;
        }
    }
    shorten(&excerpt, EXCERPT_LEN).into_owned()
}

fn preview(title: &str, body: &str) -> String {
    let mut lines = vec![Cow::Owned(format!("# {title}")), Cow::Borrowed("")];
    for line in body.split('\n') {
        let line = line.trim_end_matches(is_script_whitespace);
        let is_blank_again = line.is_empty() && lines.last().is_some_and(|last| last.is_empty());
        if is_blank_again || trim(line).starts_with("![") {
            continue;
        }
        lines.push(shorten(line, PREVIEW_LINE_LEN));
        if lines.len() >= PREVIEW_LINES {
            break;
        }
    }
    let mut preview = lines.join("\n");
    preview.truncate(preview.trim_end_matches(is_script_whitespace).len());
    preview
}

/// Cuts a text to `len` UTF-16 units, the unit of the mobile app, without splitting a character.
fn shorten(text: &str, len: usize) -> Cow<'_, str> {
    if text.len() <= len || text.encode_utf16().count() <= len {
        return text.into();
    }
    let mut units = 0;
    let end = text.char_indices().find_map(|(at, c)| {
        units += c.len_utf16();
        (units > len - 1).then_some(at)
    });
    format!("{}…", &text[..end.unwrap_or(text.len())]).into()
}

/// Removes a list, task or quote marker that has text after it.
fn strip_list_marker(line: &str) -> &str {
    let after_blanks = |text| {
        let rest = str::trim_start_matches(text, is_script_whitespace);
        (rest.len() < text.len()).then_some(rest)
    };
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if digits.len() < line.len() {
        return digits
            .strip_prefix(['.', ')'])
            .and_then(after_blanks)
            .unwrap_or(line);
    }
    let Some(text) = line
        .strip_prefix(['-', '*', '+', '>'])
        .and_then(after_blanks)
    else {
        return line;
    };
    let checkbox = ["[ ]", "[x]", "[X]"]
        .iter()
        .find_map(|checkbox| text.strip_prefix(checkbox))
        .filter(|_| !line.starts_with('>'));
    checkbox.and_then(after_blanks).unwrap_or(text)
}

/// Reads `[^stops]+` and returns it with the rest.
fn take_until<'a>(text: &'a str, stops: &[char]) -> Option<(&'a str, &'a str)> {
    let end = text.find(stops)?;
    (end > 0).then(|| text.split_at(end))
}

/// Writes the alias or the target in place of a `[[target|alias]]`.
fn replace_wiki_links(line: &str) -> Cow<'_, str> {
    let link = |text| {
        let (target, rest) = take_until(text, &[']', '|'])?;
        let (label, rest) = match rest.strip_prefix('|') {
            Some(alias) => take_until(alias, &[']'])?,
            None => (target, rest),
        };
        Some((label, rest.strip_prefix("]]")?))
    };
    replace_each(line, "[[", link, |before| {
        before.strip_suffix('!').unwrap_or(before)
    })
}

/// Writes the text in place of a `[text](target)`.
fn replace_links(line: &str) -> Cow<'_, str> {
    let link = |text| {
        let (label, rest) = take_until(text, &[']'])?;
        let (_, rest) = rest.strip_prefix("](")?.split_once(')')?;
        Some((label, rest))
    };
    replace_each(line, "[", link, |before| before)
}

fn replace_each<'a>(
    line: &'a str,
    opening: &str,
    read: impl Fn(&'a str) -> Option<(&'a str, &'a str)>,
    trim_before: impl Fn(&'a str) -> &'a str,
) -> Cow<'a, str> {
    let mut output = String::new();
    let mut rest = line;
    let mut search_from = 0;
    while let Some(at) = rest[search_from..].find(opening) {
        let at = search_from + at;
        match read(&rest[at + opening.len()..]) {
            Some((label, after)) => {
                output.push_str(trim_before(&rest[..at]));
                output.push_str(label);
                rest = after;
                search_from = 0;
            }
            None => search_from = at + 1,
        }
    }
    if output.is_empty() && rest.len() == line.len() {
        return line.into();
    }
    output.push_str(rest);
    output.into()
}

fn cover(body: &str) -> Option<String> {
    let image = body.match_indices("![").find_map(|(at, _)| {
        let (_, rest) = body[at + 2..].split_once(']')?;
        let rest = rest.strip_prefix('(')?;
        let rest = rest.trim_start_matches(is_script_whitespace);
        let rest = rest.strip_prefix('<').unwrap_or(rest);
        let end = rest.find(|c| matches!(c, ')' | '>') || is_script_whitespace(c))?;
        (end > 0 && rest[end..].contains(')')).then(|| &rest[..end])
    });
    let wiki_image = || {
        body.match_indices("![[").find_map(|(at, _)| {
            let (target, rest) = take_until(&body[at + 3..], &[']', '|', '#'])?;
            let (name, extension) = target.rsplit_once('.')?;
            let is_image = !name.is_empty()
                && IMAGE_EXTENSIONS
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known));
            let (_, rest) = rest.split_once(']')?;
            (is_image && rest.starts_with(']')).then_some(target)
        })
    };
    image.or_else(wiki_image).map(str::to_owned)
}
