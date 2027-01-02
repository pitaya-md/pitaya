//! Turns what only Bear writes into what Pitaya reads.

use std::collections::BTreeSet;

use import::{InlineLink, Links, between, code_at, fence_of, rewrite, tag_name};
use percent_encoding::percent_decode_str;

use crate::{Finding, Source, source::Note};

pub(crate) struct Writer<'a> {
    pub source: &'a Source,
    pub links: Links<'a>,
    pub note: &'a Note,
    pub findings: BTreeSet<Finding>,
}

impl Writer<'_> {
    pub(crate) fn text(&mut self, text: &str) -> String {
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        // The name of the note has the title already.
        let heading = format!("# {}", self.note.title);
        let after = text.strip_prefix(&heading);
        let after = after.filter(|after| after.is_empty() || after.starts_with('\n'));
        let text = after.unwrap_or(&text);
        let text = text.trim_start_matches('\n');
        let mut fence: Option<&str> = None;
        let mut lines = Vec::new();
        for line in text.split('\n') {
            if let Some(mark) = fence {
                if line.trim().starts_with(mark) {
                    fence = None;
                }
                lines.push(line.to_owned());
                continue;
            }
            fence = fence_of(line);
            lines.push(match fence {
                Some(_) => line.to_owned(),
                None => self.line(line),
            });
        }
        lines.join("\n")
    }

    fn line(&mut self, line: &str) -> String {
        rewrite(line, &['`', '\\', '#', '[', '!', '~'], |rest, before| {
            self.piece(rest, before)
        })
    }

    fn piece(&mut self, rest: &str, before: &str) -> Option<(String, usize)> {
        match rest.as_bytes().first()? {
            b'`' => code_at(rest).map(|code| (code.to_owned(), code.len())),
            b'\\' => {
                let escaped = rest.chars().take(2).map(char::len_utf8).sum();
                Some((rest[..escaped].to_owned(), escaped))
            }
            b'#' => self.tag(rest, before),
            b'~' if rest.starts_with("~~") => {
                let marks = rest.len() - rest.trim_start_matches('~').len();
                Some((rest[..marks].to_owned(), marks))
            }
            b'~' => underlined(rest).map(|(inner, length)| {
                let inner = self.line(inner);
                (format!("<u>{inner}</u>"), length)
            }),
            _ if rest.starts_with("[[") => {
                let (inner, length) = between(rest, "[[", "]]")?;
                Some((self.note_link(inner)?, length))
            }
            _ => self.link(rest),
        }
    }

    /// A tag with spaces has a `#` on both sides.
    fn tag(&mut self, rest: &str, before: &str) -> Option<(String, usize)> {
        let marks = rest.len() - rest.trim_start_matches('#').len();
        if marks > 1 || before.ends_with(|c: char| !c.is_whitespace() && c != '(') {
            return Some((rest[..marks].to_owned(), marks));
        }
        let (name, length) = between(rest, "#", "#")?;
        let is_end = |c: char| c.is_whitespace() || (c.is_ascii_punctuation() && c != '#');
        let is_closed = !name.is_empty()
            && name.trim() == name
            && (rest.len() == length || rest[length..].starts_with(is_end));
        if !is_closed {
            return None;
        }
        let tag = tag_name(name);
        if tag.is_empty() {
            return None;
        }
        if tag != name {
            self.findings.insert(Finding::Tag);
        }
        Some((format!("#{tag}"), length))
    }

    /// `[[Title]]`, `[[Title|words]]`, `[[Title/Heading]]` or `[[/Heading]]`.
    fn note_link(&mut self, inner: &str) -> Option<String> {
        let (target, label) = inner.split_once('|').unwrap_or((inner, ""));
        if let Some(heading) = target.strip_prefix('/') {
            let label = Some(label).filter(|label| !label.is_empty());
            return Some(format!("[[#{heading}|{}]]", label.unwrap_or(heading)));
        }
        let title = target.replace("\\/", "/");
        if let Some(note) = self.source.titled(&title) {
            let label = if label.is_empty() { &*title } else { label };
            return Some(self.links.to(note, label));
        }
        // A title can have a `/` too, so that the last one comes first.
        let cuts = target.rmatch_indices('/').map(|(at, _)| at);
        let found = cuts.into_iter().find_map(|at| {
            let note = self.source.titled(&target[..at].replace("\\/", "/"))?;
            Some((note, &target[at + 1..]))
        });
        let Some((note, heading)) = found else {
            self.findings.insert(Finding::LostLink);
            return None;
        };
        let label = if label.is_empty() { heading } else { label };
        let link = self.links.to(note, "");
        let path = link
            .strip_prefix("[[")
            .and_then(|link| link.strip_suffix("]]"));
        Some(match path {
            Some(path) => format!("[[{path}#{heading}|{label}]]"),
            None => self.links.to(note, label),
        })
    }

    fn link(&mut self, rest: &str) -> Option<(String, usize)> {
        let link = InlineLink::at(rest)?;
        let mut length = link.length;
        // How Bear shows a file follows it, as `<!-- {"width":300} -->`.
        let mut options = serde_json::Value::Null;
        if let Some((text, more)) = between(&rest[length..], "<!--", "-->")
            && let Ok(own) = serde_json::from_str(text)
        {
            options = own;
            length += more;
        }
        let address = percent_decode_str(link.address).decode_utf8_lossy();
        let written = if let Some(name) = address.strip_prefix("assets/") {
            match self.note.files.get(&name.to_lowercase()) {
                Some(file) if link.is_shown => {
                    let width = options["width"].as_f64().map(|width| width as u32);
                    self.links.picture(file, width)
                }
                Some(file) if options["embed"] == "true" || options["embed"] == true => {
                    self.links.picture(file, None)
                }
                Some(file) => self.links.to(file, link.label),
                None => {
                    self.findings.insert(Finding::MissingFile);
                    return None;
                }
            }
        } else if link.address.starts_with("bear://") {
            match self.source.opened_by(link.address) {
                Some(note) => self.links.to(note, link.label),
                None => {
                    self.findings.insert(Finding::LostLink);
                    return None;
                }
            }
        } else {
            rest[..link.length].to_owned()
        };
        Some((written, length))
    }
}

/// `~words~`, which is not `~~words~~`.
fn underlined(text: &str) -> Option<(&str, usize)> {
    let (inner, length) = between(text, "~", "~")?;
    let is_words = !inner.is_empty() && inner.trim() == inner;
    (is_words && !text[length..].starts_with('~')).then_some((inner, length))
}
