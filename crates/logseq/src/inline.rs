//! What Logseq writes inside of a line.

use std::collections::BTreeSet;

use html_markdown::inline::code;
use import::{InlineLink, Links, between, code_at, end_of, rewrite, tag_name};
use percent_encoding::percent_decode_str;
use vault::VaultPath;

use crate::{Finding, source::Source};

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
        rewrite(
            line,
            &['`', '(', '[', '{', '#', '^', '!'],
            |rest, before| self.piece(rest, before),
        )
    }

    /// What `rest` begins with, when Pitaya writes it in another way, and how long it is.
    fn piece(&mut self, rest: &str, before: &str) -> Option<(String, usize)> {
        if rest.starts_with('`') {
            return code_at(rest).map(|code| (code.to_owned(), code.len()));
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
        let link = InlineLink::at(rest)?;
        let InlineLink { label, address, .. } = link;
        let mut length = link.length;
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
            let file = self.file(address);
            file.map(|file| match link.is_shown {
                true => self.links.picture(file, width.map(|width| width as u32)),
                false => self.links.to(file, label),
            })
        };
        let own = own.or_else(|| size.map(|_| rest[..link.length].to_owned()));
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

/// Where the link at the start of `text` ends. A page can have a link in its name.
fn end_of_brackets(text: &str) -> Option<usize> {
    let end = end_of(text, '[', ']')?;
    text[..end].ends_with("]]").then_some(end)
}
