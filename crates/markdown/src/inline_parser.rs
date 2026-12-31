use std::{borrow::Cow, ops::Range};

use memchr::{memchr, memmem};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::smallvec;

use crate::{
    Autolink, AutolinkKind, Inline, InlineKind, Link, LinkTarget, Segments, Span, Styled, Subpath,
    Verbatim, WikiLink, WikiLinkKind,
    chars::{is_punctuation, is_script_whitespace},
    html::{self, MissingTerminators},
    link::{
        Labels, decode_entity, footnote_key, label_key, scan_destination, scan_label, scan_title,
        skip_blanks_and_newline,
    },
    tag,
    wikilink::{self, SubpathScan},
};

/// Deeper nesting stays plain text, which bounds every recursive walk over the tree.
const MAX_NESTING: u8 = 100;

/// One line of inline content: a source range that includes its line ending.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// The labels known while parsing, and every label the text asked for. The answers decide the
/// result, so a section must be parsed again when one of them changes.
pub(crate) struct References<'a> {
    pub(crate) labels: &'a Labels,
    pub(crate) lookups: FxHashSet<Box<str>>,
}

impl References<'_> {
    fn is_defined(&mut self, key: Box<str>) -> bool {
        let defined = self.labels.contains_key(&key);
        self.lookups.insert(key);
        defined
    }
}

/// Inline content as contiguous text, with the way back to source positions.
pub(crate) struct Content<'a> {
    source: &'a str,
    base: usize,
    text: Cow<'a, str>,
    /// Text offset and source offset of each contiguous part, in order.
    parts: Vec<(usize, usize)>,
}

impl<'a> Content<'a> {
    pub(crate) fn new(source: &'a str, base: usize, segments: &[Segment]) -> Self {
        let mut parts: Vec<(usize, usize)> = Vec::with_capacity(1);
        let mut len = 0;
        let mut previous_end = None;
        for segment in segments {
            if previous_end != Some(segment.start) {
                parts.push((len, segment.start));
            }
            len += segment.end - segment.start;
            previous_end = Some(segment.end);
        }
        let text = match (parts.as_slice(), previous_end) {
            (&[(_, start)], Some(end)) => Cow::Borrowed(&source[start..end]),
            _ => {
                let mut text = String::with_capacity(len);
                for segment in segments {
                    text.push_str(&source[segment.start..segment.end]);
                }
                Cow::Owned(text)
            }
        };
        Self {
            source,
            base,
            text,
            parts,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    fn part_at(&self, at: usize) -> usize {
        if self.parts.len() == 1 {
            return 0;
        }
        self.parts.partition_point(|(start, _)| *start <= at) - 1
    }

    pub(crate) fn source_offset(&self, at: usize) -> usize {
        let (text_start, source_start) = self.parts[self.part_at(at)];
        source_start + at - text_start
    }

    pub(crate) fn span(&self, range: Range<usize>) -> Span {
        let start = self.source_offset(range.start);
        let end = if range.is_empty() {
            start
        } else {
            self.source_offset(range.end - 1) + 1
        };
        Span::new(start - self.base, end - self.base)
    }

    /// Splits a text range where the source is not contiguous.
    fn contiguous(&self, range: Range<usize>) -> impl Iterator<Item = Range<usize>> {
        let first = self.part_at(range.start);
        let mut start = range.start;
        self.parts[first + 1..]
            .iter()
            .map(|(start, _)| *start)
            .take_while(move |next| *next < range.end)
            .chain(std::iter::once(range.end))
            .map(move |end| std::mem::replace(&mut start, end)..end)
    }

    fn starts_with_escaped_pipe(&self, at: usize) -> bool {
        if self.text.as_bytes()[at] != b'|' {
            return false;
        }
        let part = self.part_at(at);
        let (start, source) = self.parts[part];
        part > 0 && start == at && self.source.as_bytes()[..source].ends_with(b"\\")
    }

    fn segments(&self, range: Range<usize>) -> Segments {
        if self.parts.len() == 1 {
            return smallvec![self.span(range)];
        }
        self.contiguous(range).map(|part| self.span(part)).collect()
    }
}

/// A cached forward search. The answer holds for every position up to the match, or up to the
/// end of the searched region when there is none.
#[derive(Default)]
struct Search {
    known: Range<usize>,
    found: Option<usize>,
}

impl Search {
    fn next(
        &mut self,
        at: usize,
        limit: usize,
        find: impl FnOnce(Range<usize>) -> Option<usize>,
    ) -> Option<usize> {
        if !self.known.contains(&at) {
            self.found = find(at..limit);
            self.known = at..self.found.unwrap_or(limit) + 1;
        }
        self.found
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BracketKind {
    Link,
    Image,
    Footnote,
}

struct Bracket {
    /// Index of the opening bracket in the output.
    index: usize,
    kind: BracketKind,
    /// Start of the text after the bracket.
    content_start: usize,
    active: bool,
    /// Whether another bracket opened after this one, which rules out a shortcut reference.
    has_inner_bracket: bool,
}

#[derive(Clone, Copy)]
struct DelimiterRun {
    byte: u8,
    start: usize,
    len: usize,
    original_len: usize,
    can_open: bool,
    can_close: bool,
}

enum Item {
    Node { inline: Inline, height: u8 },
    Run(DelimiterRun),
    Bracket(Range<usize>),
}

pub(crate) fn parse(content: &Content, references: &mut References) -> Vec<Inline> {
    let mut parser = InlineParser {
        content,
        text: content.text(),
        position: 0,
        text_start: 0,
        items: Vec::new(),
        brackets: Vec::new(),
        backticks: Backticks::default(),
        dollar: Search::default(),
        double_dollar: Search::default(),
        parenthesis: Search::default(),
        percent: Search::default(),
        square: Search::default(),
        missing_html: MissingTerminators::default(),
        failed_autolink_end: 0,
        line_end: 0,
        references,
    };
    parser.run()
}

struct InlineParser<'a, 'r, 'l> {
    content: &'a Content<'a>,
    text: &'a str,
    position: usize,
    /// Start of the plain text that is not in the output yet.
    text_start: usize,
    items: Vec<Item>,
    brackets: Vec<Bracket>,
    backticks: Backticks,
    dollar: Search,
    double_dollar: Search,
    parenthesis: Search,
    percent: Search,
    square: Search,
    missing_html: MissingTerminators,
    failed_autolink_end: usize,
    /// End of the last line that `line_end` looked for.
    line_end: usize,
    references: &'r mut References<'l>,
}

const SPECIAL: [bool; 256] = {
    let mut table = [false; 256];
    let bytes = b"\n\\`*_~=[]!<&$%#^@:w";
    let mut index = 0;
    while index < bytes.len() {
        table[bytes[index] as usize] = true;
        index += 1;
    }
    table
};

impl InlineParser<'_, '_, '_> {
    fn run(&mut self) -> Vec<Inline> {
        let bytes = self.text.as_bytes();
        let block_id = self.scan_block_id();
        let end = block_id.as_ref().map_or(bytes.len(), |id| id.start);
        while self.position < end {
            let Some(skip) = bytes[self.position..end]
                .iter()
                .position(|byte| SPECIAL[usize::from(*byte)])
            else {
                break;
            };
            self.position += skip;
            let at = self.position;
            if !self.scan_special(bytes[at]) {
                self.position = self.position.max(at + 1);
            }
        }
        self.flush_text(end);
        let mut inlines = resolve(self.content, std::mem::take(&mut self.items)).0;
        if let Some(range) = block_id {
            let caret = range.start + self.text[range.clone()].find('^').unwrap_or_default();
            inlines.push(Inline {
                span: self.content.span(range.clone()),
                kind: InlineKind::BlockId {
                    id: self.content.span(caret + 1..range.end),
                },
            });
        }
        inlines
    }

    fn scan_block_id(&self) -> Option<Range<usize>> {
        let text = self.text;
        let before = text.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
        if before.len() == text.len() {
            return None;
        }
        let before = before.strip_suffix('^')?;
        let content = before.trim_end_matches(is_script_whitespace);
        if content.len() == before.len() && !before.is_empty() {
            return None;
        }
        let blanks = before.len() - before.trim_end_matches([' ', '\t']).len();
        Some(before.len() - blanks..text.len())
    }

    /// The end of the line that holds `at`. Positions only grow, so one line is enough to cache.
    fn line_end(&mut self, at: usize) -> usize {
        if at >= self.line_end {
            self.line_end = memchr(b'\n', &self.text.as_bytes()[at..])
                .map_or(self.text.len(), |index| at + index);
        }
        self.line_end
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.text.as_bytes().get(at).copied()
    }

    /// Consumes the construct at the current position. Returns `false` to keep the byte as text.
    fn scan_special(&mut self, byte: u8) -> bool {
        match byte {
            b'\n' => self.scan_line_break(),
            b'\\' => self.scan_backslash(),
            b'`' => self.scan_code(),
            b'*' | b'_' | b'~' | b'=' => self.scan_run(byte),
            b'[' => self.scan_open_bracket(),
            b']' => self.scan_close_bracket(),
            b'!' => self.scan_image_bracket(),
            b'^' => self.scan_footnote_bracket(),
            b'<' => self.scan_angle_bracket(),
            b'&' => self.scan_entity(),
            b'$' => self.scan_dollar_math(),
            b'%' => self.scan_comment(),
            b'#' => self.scan_tag(),
            b'@' => self.scan_mention() || self.scan_bare_email(),
            b':' => self.scan_bare_uri(),
            b'w' => self.scan_bare_www(),
            _ => false,
        }
    }

    fn flush_text(&mut self, end: usize) {
        if self.text_start < end {
            self.push_text(self.text_start..end);
        }
        self.text_start = end;
    }

    /// Emits text. A table cell drops the backslash of `\|` from its text, so a part that starts
    /// at such a pipe emits both characters as an escape.
    fn push_text(&mut self, range: Range<usize>) {
        for part in self.content.contiguous(range) {
            let mut start = part.start;
            if self.content.starts_with_escaped_pipe(start) {
                let pipe = self.content.span(start..start + 1);
                self.items.push(Item::Node {
                    inline: Inline {
                        span: Span::new(pipe.start() - 1, pipe.end()),
                        kind: InlineKind::Escape,
                    },
                    height: 0,
                });
                start += 1;
            }
            if start < part.end {
                self.items.push(Item::Node {
                    inline: Inline {
                        span: self.content.span(start..part.end),
                        kind: InlineKind::Text,
                    },
                    height: 0,
                });
            }
        }
    }

    fn push_node(&mut self, range: Range<usize>, kind: InlineKind) -> bool {
        self.push_nested(range, kind, 0)
    }

    fn push_nested(&mut self, range: Range<usize>, kind: InlineKind, height: u8) -> bool {
        self.flush_text(range.start);
        self.items.push(Item::Node {
            inline: Inline {
                span: self.content.span(range.clone()),
                kind,
            },
            height,
        });
        self.position = range.end;
        self.text_start = range.end;
        true
    }

    fn verbatim(&self, outer: Range<usize>, opening: usize, closing: usize) -> Box<Verbatim> {
        Box::new(Verbatim {
            opening: self.content.span(outer.start..outer.start + opening),
            content: self
                .content
                .segments(outer.start + opening..outer.end - closing),
            closing: self.content.span(outer.end - closing..outer.end),
        })
    }

    fn scan_line_break(&mut self) -> bool {
        let newline = self.position;
        let pending = &self.text[self.text_start..newline];
        let line = pending.strip_suffix('\r').unwrap_or(pending);
        let content = line.trim_end_matches([' ', '\t']);
        let kind = if line.ends_with("  ") {
            InlineKind::HardBreak
        } else {
            InlineKind::SoftBreak
        };
        self.push_node(self.text_start + content.len()..newline + 1, kind)
    }

    fn scan_backslash(&mut self) -> bool {
        let at = self.position;
        let Some(next) = self.byte(at + 1) else {
            return false;
        };
        if next == b'(' && self.scan_parenthesis_math() {
            return true;
        }
        if self.text[at + 1..].starts_with("\r\n") {
            return self.push_node(at..at + 3, InlineKind::HardBreak);
        }
        match next {
            b'\n' => self.push_node(at..at + 2, InlineKind::HardBreak),
            next if next.is_ascii_punctuation() => self.push_node(at..at + 2, InlineKind::Escape),
            _ => false,
        }
    }

    fn scan_code(&mut self) -> bool {
        let start = self.position;
        let len = run_length(self.text, start);
        let Some(close) = self.backticks.find(self.text, start + len, len) else {
            self.position = start + len;
            return false;
        };
        let inner = &self.text[start + len..close];
        let is_space = |c: char| matches!(c, ' ' | '\n' | '\r');
        let padded = inner.starts_with(is_space)
            && inner.ends_with(is_space)
            && !inner.trim_matches(is_space).is_empty();
        let (leading, trailing) = if padded {
            (
                if inner.starts_with("\r\n") { 2 } else { 1 },
                if inner.ends_with("\r\n") { 2 } else { 1 },
            )
        } else {
            (0, 0)
        };
        let outer = start..close + len;
        let code = self.verbatim(outer.clone(), len + leading, len + trailing);
        self.push_node(outer, InlineKind::Code(code))
    }

    fn scan_run(&mut self, byte: u8) -> bool {
        let start = self.position;
        let len = run_length(self.text, start);
        let end = start + len;
        self.position = end;
        if matches!(byte, b'~' | b'=') && len != 2 {
            return false;
        }
        let before = self.text[..start].chars().next_back().unwrap_or(' ');
        let after = self.text[end..].chars().next().unwrap_or(' ');
        let (space_before, space_after) = (before.is_whitespace(), after.is_whitespace());
        let (can_open, can_close) = if byte == b'=' {
            (!space_after, !space_before)
        } else {
            let (mark_before, mark_after) = (is_punctuation(before), is_punctuation(after));
            let left = !space_after && (!mark_after || space_before || mark_before);
            let right = !space_before && (!mark_before || space_after || mark_after);
            if byte == b'_' {
                (
                    left && (!right || mark_before),
                    right && (!left || mark_after),
                )
            } else {
                (left, right)
            }
        };
        if !can_open && !can_close {
            return false;
        }
        self.flush_text(start);
        self.items.push(Item::Run(DelimiterRun {
            byte,
            start,
            len,
            original_len: len,
            can_open,
            can_close,
        }));
        self.text_start = end;
        true
    }

    fn scan_wiki_link(&mut self, start: usize, bracket: usize, kind: WikiLinkKind) -> bool {
        let text = self.text;
        let limit = self.line_end(bracket + 1);
        let close = self.square.next(bracket + 2, limit, |range| {
            memchr(b']', text.as_bytes().get(range.clone())?).map(|index| range.start + index)
        });
        let Some(scan) = close.and_then(|close| wikilink::scan(text, bracket, close)) else {
            return false;
        };
        let subpath = scan.subpath.map(|subpath| match subpath {
            SubpathScan::Heading(range) => Subpath::Heading(self.content.span(range)),
            SubpathScan::Block(range) => Subpath::Block(self.content.span(range)),
        });
        let has_subpath = subpath.is_some_and(|subpath| match subpath {
            Subpath::Heading(span) | Subpath::Block(span) => !span.is_empty(),
        });
        if scan.target.is_empty() && !has_subpath {
            return false;
        }
        let link = WikiLink {
            kind,
            opening: self.content.span(start..bracket + 2),
            target: self.content.span(scan.target),
            subpath,
            alias: scan.alias.map(|alias| self.content.span(alias)),
            closing: self.content.span(scan.end - 2..scan.end),
        };
        self.push_node(start..scan.end, InlineKind::WikiLink(Box::new(link)))
    }

    fn scan_mention(&mut self) -> bool {
        let at = self.position;
        self.text[at..].starts_with("@[[") && self.scan_wiki_link(at, at + 1, WikiLinkKind::Mention)
    }

    fn scan_open_bracket(&mut self) -> bool {
        let at = self.position;
        match self.byte(at + 1) {
            Some(b'[') if self.scan_wiki_link(at, at, WikiLinkKind::Link) => return true,
            Some(b'^') if self.scan_footnote_reference() => return true,
            _ => {}
        }
        self.push_bracket(at..at + 1, BracketKind::Link)
    }

    fn scan_image_bracket(&mut self) -> bool {
        let at = self.position;
        if self.byte(at + 1) != Some(b'[') {
            return false;
        }
        if self.byte(at + 2) == Some(b'[') && self.scan_wiki_link(at, at + 1, WikiLinkKind::Embed) {
            return true;
        }
        self.push_bracket(at..at + 2, BracketKind::Image)
    }

    fn scan_footnote_bracket(&mut self) -> bool {
        let at = self.position;
        self.byte(at + 1) == Some(b'[') && self.push_bracket(at..at + 2, BracketKind::Footnote)
    }

    fn push_bracket(&mut self, range: Range<usize>, kind: BracketKind) -> bool {
        self.flush_text(range.start);
        if let Some(outer) = self.brackets.last_mut() {
            outer.has_inner_bracket = true;
        }
        self.brackets.push(Bracket {
            index: self.items.len(),
            kind,
            content_start: range.end,
            active: true,
            has_inner_bracket: false,
        });
        self.position = range.end;
        self.text_start = range.end;
        self.items.push(Item::Bracket(range));
        true
    }

    fn scan_footnote_reference(&mut self) -> bool {
        let at = self.position;
        let Some(scan) = scan_label(self.text, at) else {
            return false;
        };
        let label = at + 2..scan.inner.end;
        let name = &self.text[label.clone()];
        if name.is_empty() || name.contains(char::is_whitespace) {
            return false;
        }
        if !self.references.is_defined(footnote_key(name)) {
            return false;
        }
        let label = self.content.span(label);
        self.push_node(at..scan.end, InlineKind::FootnoteReference { label })
    }

    fn scan_close_bracket(&mut self) -> bool {
        let at = self.position;
        let Some(bracket) = self.brackets.pop() else {
            return false;
        };
        if !bracket.active {
            return false;
        }
        let (target, end) = if bracket.kind == BracketKind::Footnote {
            (None, at + 1)
        } else {
            match self.scan_link_target(&bracket, at) {
                Some((target, end)) => (Some(target), end),
                None => return false,
            }
        };
        self.flush_text(at);
        let (mut children, height) = resolve(
            self.content,
            self.items.drain(bracket.index + 1..).collect(),
        );
        if height >= MAX_NESTING {
            self.items.extend(
                children
                    .into_iter()
                    .map(|inline| Item::Node { inline, height }),
            );
            self.brackets.clear();
            return false;
        }
        let Some(Item::Bracket(opening)) = self.items.pop() else {
            return false;
        };
        let start = opening.start;
        let opening = self.content.span(opening);
        let closing = self.content.span(at..end);
        let kind = match target {
            None => InlineKind::InlineFootnote(Box::new(Styled {
                opening,
                children,
                closing,
            })),
            Some(target) => {
                if bracket.kind == BracketKind::Link {
                    drop_bare_autolinks(&mut children);
                }
                let link = Box::new(Link {
                    opening,
                    children,
                    closing,
                    target,
                });
                if bracket.kind == BracketKind::Image {
                    InlineKind::Image(link)
                } else {
                    for outer in &mut self.brackets {
                        outer.active &= outer.kind != BracketKind::Link;
                    }
                    InlineKind::Link(link)
                }
            }
        };
        self.text_start = start;
        self.push_nested(start..end, kind, height + 1)
    }

    fn scan_link_target(&mut self, bracket: &Bracket, at: usize) -> Option<(LinkTarget, usize)> {
        if self.byte(at + 1) == Some(b'(')
            && let Some(found) = self.scan_inline_target(at + 2)
        {
            return Some(found);
        }
        let explicit = (self.byte(at + 1) == Some(b'['))
            .then(|| scan_label(self.text, at + 1))
            .flatten();
        let (label, end) = match explicit {
            Some(scan) if !scan.inner.is_empty() => (scan.inner, scan.end),
            _ if bracket.has_inner_bracket => return None,
            Some(scan) => (bracket.content_start..at, scan.end),
            None => (bracket.content_start..at, at + 1),
        };
        if label.len() > 999 {
            return None;
        }
        let key = label_key(&self.text[label.clone()]);
        if key.is_empty() || !self.references.is_defined(key) {
            return None;
        }
        let label = self.content.span(label);
        Some((LinkTarget::Reference { label }, end))
    }

    fn scan_inline_target(&self, start: usize) -> Option<(LinkTarget, usize)> {
        let destination = scan_destination(self.text, skip_blanks_and_newline(self.text, start))?;
        let title_start = skip_blanks_and_newline(self.text, destination.end);
        let title = (title_start > destination.end)
            .then(|| scan_title(self.text, title_start))
            .flatten();
        let after = title.as_ref().map_or(destination.end, |title| title.end);
        let close = skip_blanks_and_newline(self.text, after);
        (self.byte(close) == Some(b')')).then(|| {
            let target = LinkTarget::Inline {
                destination: self.content.span(destination.inner),
                title: title.map(|title| self.content.span(title.inner)),
            };
            (target, close + 1)
        })
    }

    fn scan_angle_bracket(&mut self) -> bool {
        let at = self.position;
        if let Some((kind, end)) = scan_bracketed_autolink(self.text, at) {
            let link = Autolink {
                kind,
                destination: self.content.span(at + 1..end - 1),
                brackets: Some((
                    self.content.span(at..at + 1),
                    self.content.span(end - 1..end),
                )),
            };
            return self.push_node(at..end, InlineKind::Autolink(Box::new(link)));
        }
        match html::scan_inline(self.text, at, &mut self.missing_html) {
            Some(end) => self.push_node(at..end, InlineKind::Html),
            None => false,
        }
    }

    fn scan_entity(&mut self) -> bool {
        let at = self.position;
        match decode_entity(&self.text[at..]) {
            Some((_, len)) => self.push_node(at..at + len, InlineKind::Entity),
            None => false,
        }
    }

    fn scan_dollar_math(&mut self) -> bool {
        let start = self.position;
        let text = self.text;
        let len = run_length(text, start);
        let limit = self.line_end(start + len - 1);
        let close = match len {
            1 => {
                if !can_open_dollar(text, start) {
                    return false;
                }
                self.dollar.next(start + 1, limit, |range| {
                    memchr::memchr_iter(b'$', &text.as_bytes()[range.clone()])
                        .map(|index| range.start + index)
                        .find(|at| can_close_dollar(text, *at))
                })
            }
            2 => self.double_dollar.next(start + 2, limit, |range| {
                memmem::find_iter(&text.as_bytes()[range.clone()], b"$$")
                    .map(|index| range.start + index)
                    .find(|at| {
                        !is_escaped(text, *at) && text.as_bytes().get(*at + 2) != Some(&b'$')
                    })
            }),
            _ => None,
        };
        let Some(close) = close.filter(|close| !text[start + len..*close].trim().is_empty()) else {
            self.position = start + len;
            return false;
        };
        let outer = start..close + len;
        let math = self.verbatim(outer.clone(), len, len);
        self.push_node(outer, InlineKind::Math(math))
    }

    fn scan_parenthesis_math(&mut self) -> bool {
        let start = self.position;
        let text = self.text;
        let limit = self.line_end(start + 1);
        let close = self.parenthesis.next(start + 2, limit, |range| {
            memmem::find_iter(&text.as_bytes()[range.clone()], b"\\)")
                .map(|index| range.start + index)
                .find(|at| !is_escaped(text, *at))
        });
        let Some(close) = close.filter(|close| !text[start + 2..*close].trim().is_empty()) else {
            return false;
        };
        let outer = start..close + 2;
        let math = self.verbatim(outer.clone(), 2, 2);
        self.push_node(outer, InlineKind::Math(math))
    }

    fn scan_comment(&mut self) -> bool {
        let start = self.position;
        let text = self.text;
        if self.byte(start + 1) != Some(b'%') {
            return false;
        }
        let close = self.percent.next(start + 2, text.len(), |range| {
            memmem::find(&text.as_bytes()[range.clone()], b"%%").map(|index| range.start + index)
        });
        let Some(close) = close else {
            self.position = start + 2;
            return false;
        };
        let outer = start..close + 2;
        let comment = self.verbatim(outer.clone(), 2, 2);
        self.push_node(outer, InlineKind::Comment(comment))
    }

    fn scan_tag(&mut self) -> bool {
        let at = self.position;
        let source = self.content.source;
        let start = self.content.source_offset(at);
        let follows_code = self.text_start == at
            && matches!(
                self.items.last(),
                Some(Item::Node { inline, .. }) if matches!(inline.kind, InlineKind::Code(_))
            );
        match tag::scan(source, start, follows_code) {
            Some(range) => self.push_node(at..at + range.len(), InlineKind::Tag),
            None => false,
        }
    }

    fn is_bare_link_boundary(&self, start: usize) -> bool {
        match self.text[..start].chars().next_back() {
            None => true,
            Some(c) => c.is_whitespace() || matches!(c, '*' | '_' | '~' | '(' | '[' | ']'),
        }
    }

    fn scan_bare_uri(&mut self) -> bool {
        let at = self.position;
        if !self.text[at..].starts_with("://") {
            return false;
        }
        let pending = &self.text.as_bytes()[self.text_start..at];
        let scheme = [&b"https"[..], b"http"].into_iter().find(|scheme| {
            pending.len() >= scheme.len()
                && pending[pending.len() - scheme.len()..].eq_ignore_ascii_case(scheme)
        });
        let Some(scheme) = scheme else {
            return false;
        };
        let start = at - scheme.len();
        self.scan_bare_url(start, at + 3, AutolinkKind::Uri)
    }

    fn scan_bare_www(&mut self) -> bool {
        let at = self.position;
        self.text[at..].starts_with("www.") && self.scan_bare_url(at, at, AutolinkKind::Www)
    }

    fn scan_bare_url(&mut self, start: usize, domain: usize, kind: AutolinkKind) -> bool {
        if start < self.failed_autolink_end || !self.is_bare_link_boundary(start) {
            return false;
        }
        let rest = &self.text[domain..];
        let len = bare_url_len(rest);
        let host_len = rest[..len]
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(len);
        let host = &rest[..host_len];
        let last_labels = host.rsplit('.').take(2);
        if host.is_empty() || last_labels.into_iter().any(|label| label.contains('_')) {
            self.failed_autolink_end = domain + len;
            return false;
        }
        let end = domain + trim_url_end(&rest[..len]).len();
        if end <= domain {
            return false;
        }
        let link = Autolink {
            kind,
            destination: self.content.span(start..end),
            brackets: None,
        };
        self.push_node(start..end, InlineKind::Autolink(Box::new(link)))
    }

    fn scan_bare_email(&mut self) -> bool {
        let at = self.position;
        let pending = &self.text[self.text_start..at];
        let local = pending.len()
            - pending
                .trim_end_matches(|c: char| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+')
                })
                .len();
        let start = at - local;
        if local == 0 || !self.is_bare_link_boundary(start) {
            return false;
        }
        let rest = &self.text[at + 1..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(rest.len());
        let domain = rest[..len].trim_end_matches('.');
        if !domain.contains('.') || domain.ends_with(['-', '_']) {
            return false;
        }
        let end = at + 1 + domain.len();
        let link = Autolink {
            kind: AutolinkKind::Email,
            destination: self.content.span(start..end),
            brackets: None,
        };
        self.push_node(start..end, InlineKind::Autolink(Box::new(link)))
    }
}

fn run_length(text: &str, start: usize) -> usize {
    let bytes = &text.as_bytes()[start..];
    bytes.iter().take_while(|byte| **byte == bytes[0]).count()
}

fn is_escaped(text: &str, at: usize) -> bool {
    let before = &text.as_bytes()[..at];
    before
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count()
        % 2
        == 1
}

fn can_open_dollar(text: &str, at: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at + 1..].chars().next();
    !is_escaped(text, at)
        && after.is_some_and(|c| !is_script_whitespace(c) && !c.is_ascii_digit())
        && !before.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ')' | '$'))
}

fn can_close_dollar(text: &str, at: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text.as_bytes().get(at + 1);
    !is_escaped(text, at)
        && before.is_some_and(|c| !is_script_whitespace(c))
        && !after.is_some_and(|byte| *byte == b'$' || byte.is_ascii_digit())
}

fn scan_bracketed_autolink(text: &str, at: usize) -> Option<(AutolinkKind, usize)> {
    let inner = &text[at + 1..];
    let len = inner
        .bytes()
        .position(|byte| matches!(byte, b'<' | b'>') || byte.is_ascii_control() || byte == b' ')?;
    if inner.as_bytes()[len] != b'>' {
        return None;
    }
    let inner = &inner[..len];
    let kind = if is_uri(inner) {
        AutolinkKind::Uri
    } else if is_email(inner) {
        AutolinkKind::Email
    } else {
        return None;
    };
    Some((kind, at + len + 2))
}

fn is_uri(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| {
        (2..=32).contains(&scheme.len())
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
    })
}

fn is_email(text: &str) -> bool {
    text.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && local
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&byte))
            && domain.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
    })
}

/// The length up to a space, a `<` or a bracket that closes the text of a link.
fn bare_url_len(text: &str) -> usize {
    text.char_indices()
        .find(|&(at, c)| {
            c.is_whitespace() || c == '<' || (c == ']' && text[at + 1..].starts_with(['(', '[']))
        })
        .map_or(text.len(), |(at, _)| at)
}

/// Drops the trailing punctuation that GFM keeps out of a bare URL.
fn trim_url_end(url: &str) -> &str {
    let mut url = url;
    let mut unmatched = url
        .bytes()
        .map(|byte| match byte {
            b')' => 1,
            b'(' => -1,
            _ => 0,
        })
        .sum::<i64>();
    loop {
        let Some(last) = url.bytes().next_back() else {
            return url;
        };
        match last {
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' | b']' => {}
            b')' if unmatched > 0 => unmatched -= 1,
            b';' => {
                let head = &url[..url.len() - 1];
                let name = head.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
                if name.len() < head.len()
                    && let Some(entity) = name.strip_suffix('&')
                {
                    url = entity;
                    continue;
                }
                return url;
            }
            _ => return url,
        }
        url = &url[..url.len() - 1];
    }
}

/// A link cannot contain a bare URL, so the text of `[https://a.b](https://a.b)` stays text.
fn drop_bare_autolinks(inlines: &mut Vec<Inline>) {
    let mut merged: Vec<Inline> = Vec::with_capacity(inlines.len());
    for mut inline in inlines.drain(..) {
        match &mut inline.kind {
            InlineKind::Autolink(link) if link.brackets.is_none() => inline.kind = InlineKind::Text,
            InlineKind::Emphasis(styled)
            | InlineKind::Strong(styled)
            | InlineKind::Strikethrough(styled)
            | InlineKind::Highlight(styled) => drop_bare_autolinks(&mut styled.children),
            _ => {}
        }
        push_merged(&mut merged, inline);
    }
    *inlines = merged;
}

fn push_merged(inlines: &mut Vec<Inline>, inline: Inline) {
    if inline.kind == InlineKind::Text
        && let Some(last) = inlines.last_mut()
        && last.kind == InlineKind::Text
        && last.span.end() == inline.span.start()
    {
        last.span = last.span.cover(inline.span);
        return;
    }
    inlines.push(inline);
}

/// Positions of backtick runs by length, so that unmatched runs do not rescan the text.
#[derive(Default)]
struct Backticks {
    last_seen: FxHashMap<usize, usize>,
    scanned_to_end: bool,
}

impl Backticks {
    fn find(&mut self, text: &str, from: usize, len: usize) -> Option<usize> {
        if self.scanned_to_end && self.last_seen.get(&len).is_none_or(|last| *last < from) {
            return None;
        }
        let bytes = text.as_bytes();
        let mut at = from;
        while let Some(index) = memchr(b'`', &bytes[at..]) {
            let start = at + index;
            let run = run_length(text, start);
            let last = self.last_seen.entry(run).or_default();
            *last = start.max(*last);
            if run == len {
                return Some(start);
            }
            at = start + run;
        }
        self.scanned_to_end = true;
        None
    }
}

/// Lower bounds of the opener search, one per kind of closer. Nothing below a bound can match.
struct SearchBottoms([usize; 24]);

impl SearchBottoms {
    fn key(run: &DelimiterRun) -> usize {
        let byte = match run.byte {
            b'*' => 0,
            b'_' => 1,
            b'~' => 2,
            _ => 3,
        };
        byte * 6 + usize::from(run.can_open) * 3 + run.original_len % 3
    }

    fn truncate(&mut self, len: usize) {
        for bottom in &mut self.0 {
            *bottom = len.min(*bottom);
        }
    }
}

/// Pairs delimiter runs and turns the rest into text. Returns the height of the tallest node.
fn resolve(content: &Content, items: Vec<Item>) -> (Vec<Inline>, u8) {
    let mut output: Vec<Item> = Vec::with_capacity(items.len());
    let mut bottoms = SearchBottoms([0; 24]);
    for item in items {
        let Item::Run(mut closer) = item else {
            output.push(item);
            continue;
        };
        while closer.can_close && closer.len > 0 {
            let key = SearchBottoms::key(&closer);
            let bottom = bottoms.0[key];
            let opener = output[bottom..]
                .iter()
                .rposition(|item| matches!(item, Item::Run(opener) if pairs(opener, &closer)))
                .map(|index| bottom + index);
            let Some(opener) = opener else {
                bottoms.0[key] = output.len();
                break;
            };
            let (children, height) = collect(content, output.drain(opener + 1..));
            if height >= MAX_NESTING {
                output.extend(
                    children
                        .into_iter()
                        .map(|inline| Item::Node { inline, height }),
                );
                bottoms.0.fill(output.len());
                break;
            }
            let Some(Item::Run(run)) = output.last_mut() else {
                break;
            };
            let used = if run.len >= 2 && closer.len >= 2 {
                2
            } else {
                1
            };
            run.len -= used;
            let opening = run.start + run.len..run.start + run.len + used;
            if run.len == 0 {
                output.pop();
            }
            bottoms.truncate(output.len());
            let closing = closer.start..closer.start + used;
            closer.start += used;
            closer.len -= used;
            let styled = Box::new(Styled {
                opening: content.span(opening.clone()),
                children,
                closing: content.span(closing.clone()),
            });
            let kind = match (closer.byte, used) {
                (b'~', _) => InlineKind::Strikethrough(styled),
                (b'=', _) => InlineKind::Highlight(styled),
                (_, 2) => InlineKind::Strong(styled),
                _ => InlineKind::Emphasis(styled),
            };
            output.push(Item::Node {
                inline: Inline {
                    span: content.span(opening.start..closing.end),
                    kind,
                },
                height: height + 1,
            });
        }
        if closer.len > 0 {
            output.push(Item::Run(closer));
        }
    }
    collect(content, output.into_iter())
}

fn pairs(opener: &DelimiterRun, closer: &DelimiterRun) -> bool {
    opener.byte == closer.byte
        && opener.can_open
        && (matches!(opener.byte, b'~' | b'=')
            || !((opener.can_close || closer.can_open)
                && (opener.original_len + closer.original_len).is_multiple_of(3)
                && !(opener.original_len.is_multiple_of(3)
                    && closer.original_len.is_multiple_of(3))))
}

fn collect(content: &Content, items: impl Iterator<Item = Item>) -> (Vec<Inline>, u8) {
    let mut inlines = Vec::with_capacity(items.size_hint().0);
    let mut tallest = 0;
    for item in items {
        let text = match item {
            Item::Node { inline, height } => {
                tallest = height.max(tallest);
                push_merged(&mut inlines, inline);
                continue;
            }
            Item::Run(run) => run.start..run.start + run.len,
            Item::Bracket(range) => range,
        };
        let inline = Inline {
            span: content.span(text),
            kind: InlineKind::Text,
        };
        push_merged(&mut inlines, inline);
    }
    (inlines, tallest)
}
