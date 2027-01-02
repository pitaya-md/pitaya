//! What Logseq writes inside of a line.

use std::collections::BTreeSet;

use html_markdown::inline::code;
use import::Links;
use percent_encoding::percent_decode_str;
use vault::VaultPath;

use crate::{Finding, source::Source};

/// The longest part of a line that can be one link, macro or code. It keeps long lines fast.
const LONGEST: usize = 1 << 14;

pub(crate) struct Writer<'a> {
    pub source: &'a Source,
    pub links: Links<'a>,
    /// The path of the page in the graph.
    pub page: &'a str,
    pub findings: BTreeSet<Finding>,
}

impl Writer<'_> {
    /// Writes a line as Pitaya reads it. Code stays as it is.
    pub(crate) fn line(&mut self, line: &str) -> String {
        let mut text = String::with_capacity(line.len());
        let mut rest = line;
        while !rest.is_empty() {
            let next = rest.find(['`', '(', '[', '{', '#', '^', '!']);
            let Some(next) = next else {
                break;
            };
            text.push_str(&rest[..next]);
            rest = &rest[next..];
            let near = &rest[..rest.floor_char_boundary(LONGEST)];
            let written = self.piece(near, &text);
            let (new, length) = written.unwrap_or_else(|| {
                let first = rest.chars().next().map_or(0, char::len_utf8);
                (rest[..first].to_owned(), first)
            });
            text.push_str(&new);
            rest = &rest[length..];
        }
        text.push_str(rest);
        text
    }

    /// What `rest` begins with, when Pitaya writes it in another way, and how long it is.
    fn piece(&mut self, rest: &str, before: &str) -> Option<(String, usize)> {
        if rest.starts_with('`') {
            let marks = rest.len() - rest.trim_start_matches('`').len();
            let end = rest[marks..].find(&rest[..marks])?;
            let length = marks + end + marks;
            return Some((rest[..length].to_owned(), length));
        }
        if let Some((inner, length)) = between(rest, "((", "))") {
            return self.block(inner, None, false).map(|text| (text, length));
        }
        if let Some((inner, length)) = between(rest, "{{", "}}") {
            return Some((self.command(inner), length));
        }
        if let Some((inner, length)) = between(rest, "#[[", "]]") {
            return Some((self.tag(inner), length));
        }
        if rest.starts_with("[[") {
            let length = end_of_brackets(rest)?;
            return Some((self.page_link(&rest[2..length - 2], None, false)?, length));
        }
        if let Some((inner, length)) = between(rest, "^^", "^^") {
            return (!inner.trim().is_empty())
                .then(|| (format!("=={}==", self.line(inner)), length));
        }
        if rest.starts_with("![") || rest.starts_with('[') {
            return self.link(rest);
        }
        // `[#A]` is how much a task matters.
        let is_priority = rest.starts_with("#")
            && before.ends_with('[')
            && rest[1..].starts_with(['A', 'B', 'C']);
        (is_priority && rest[2..].starts_with(']')).then(|| (rest[1..2].to_owned(), 2))
    }

    fn page_link(&mut self, name: &str, label: Option<&str>, is_shown: bool) -> Option<String> {
        let page = self.source.page(name)?;
        let link = self.links.to(page, label.unwrap_or(name));
        Some(match is_shown {
            true => format!("!{}", self.links.to(page, "")),
            false => link,
        })
    }

    fn block(&mut self, id: &str, label: Option<&str>, is_shown: bool) -> Option<String> {
        let id = id.trim();
        let is_id = id.len() == 36
            && id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b'-');
        if !is_id {
            return None;
        }
        let Some((page, words)) = self.source.block(id) else {
            self.findings.insert(Finding::LostBlock);
            return None;
        };
        let label = match label {
            Some(label) => label,
            None => words,
        };
        // The path has no label, so that what follows it is the block.
        let link = self.links.to(page, "");
        let inner = link
            .strip_prefix("[[")
            .and_then(|link| link.strip_suffix("]]"));
        let Some(inner) = inner else {
            return Some(self.links.to(page, label));
        };
        let label = label.replace(['|', '[', ']', '\n'], " ");
        Some(match (is_shown, label.trim()) {
            (true, _) => format!("![[{inner}#^{id}]]"),
            (false, "") => format!("[[{inner}#^{id}]]"),
            (false, label) => format!("[[{inner}#^{id}|{label}]]"),
        })
    }

    /// A tag of Logseq is a link to a page, and can have any name.
    pub(crate) fn tag(&mut self, name: &str) -> String {
        let tag = tag_name(name);
        if tag != name {
            self.findings.insert(Finding::Tag);
        }
        match tag.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            true => format!("#{tag}"),
            false => self
                .page_link(name, None, false)
                .unwrap_or_else(|| format!("[[{name}]]")),
        }
    }

    fn command(&mut self, inner: &str) -> String {
        let (name, value) = inner.trim().split_once(' ').unwrap_or((inner.trim(), ""));
        let value = value.trim();
        let shown = match name.to_lowercase().as_str() {
            "embed" => match (between(value, "((", "))"), between(value, "[[", "]]")) {
                (Some((id, _)), _) => self.block(id, None, true),
                (_, Some((page, _))) => self.page_link(page, None, true),
                _ => None,
            },
            "video" | "youtube" | "vimeo" | "bilibili" | "tweet" | "twitter"
                if value.starts_with("https://") || value.starts_with("http://") =>
            {
                Some(value.to_owned())
            }
            "cloze" => Some(self.line(value)),
            _ => None,
        };
        shown.unwrap_or_else(|| {
            self.findings.insert(Finding::Macro);
            code(&format!("{{{{{inner}}}}}"))
        })
    }

    /// A link of Markdown whose address is a page, a block or a file of the graph.
    fn link(&mut self, rest: &str) -> Option<(String, usize)> {
        let is_shown = rest.starts_with('!');
        let start = usize::from(is_shown);
        let close = start + end_of(&rest[start..], '[', ']')?;
        let label = &rest[start + 1..close - 1];
        let after = &rest[close..];
        if !after.starts_with('(') {
            return None;
        }
        let end = end_of(after, '(', ')')?;
        let address = after[1..end - 1].trim();
        let mut length = close + end;
        // The size of a picture follows it, as `{:height 200, :width 300}`.
        let size = rest[length..]
            .strip_prefix("{:")
            .and_then(|size| size.split_once('}'));
        let mut width = None;
        if let Some((size, _)) = size {
            length += "{:".len() + size.len() + "}".len();
            let mut words = size.split([' ', ',', ':']).filter(|word| !word.is_empty());
            words.by_ref().find(|word| *word == "width");
            width = words.next().and_then(|width| width.parse::<f64>().ok());
        }
        let own = if let Some((id, _)) = between(address, "((", "))") {
            self.block(id, Some(label), false)
        } else if let Some((page, _)) = between(address, "[[", "]]") {
            self.page_link(page, Some(label), false)
        } else {
            let address = address.trim_matches(['<', '>']);
            let address = address.split(" \"").next().unwrap_or(address);
            let file = self.file(address);
            file.map(|file| match is_shown {
                true => self.links.picture(file, width.map(|width| width as u32)),
                false => self.links.to(file, label),
            })
        };
        let own = own.or_else(|| size.map(|_| rest[..close + end].to_owned()));
        Some((own?, length))
    }

    fn file(&self, address: &str) -> Option<&VaultPath> {
        let address = percent_decode_str(address).decode_utf8_lossy();
        let folder = self.page.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut parts: Vec<_> = folder.split('/').filter(|part| !part.is_empty()).collect();
        for part in address.split(['/', '\\']) {
            match part {
                "" | "." => {}
                ".." => _ = parts.pop(),
                part => parts.push(part),
            }
        }
        self.source.file(&parts.join("/"))
    }
}

/// A tag as Pitaya reads it: letters, digits, `_`, `-` and `/`.
pub(crate) fn tag_name(tag: &str) -> String {
    let words = tag.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/')));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join("-").trim_matches('/').to_owned()
}

/// What is between two marks at the start of `text`, and how long it is with them.
pub(crate) fn between<'t>(text: &'t str, start: &str, end: &str) -> Option<(&'t str, usize)> {
    let inner = text.strip_prefix(start)?;
    let length = inner.find(end)?;
    Some((&inner[..length], start.len() + length + end.len()))
}

/// Where the link at the start of `text` ends. A page can have a link in its name.
fn end_of_brackets(text: &str) -> Option<usize> {
    let end = end_of(text, '[', ']')?;
    text[..end].ends_with("]]").then_some(end)
}

/// Where the part ends that `open` begins at the start of `text`.
fn end_of(text: &str, open: char, close: char) -> Option<usize> {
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
