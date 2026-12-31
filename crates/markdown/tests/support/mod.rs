use std::{fmt::Write, ops::Range, slice};

use markdown::{
    Block, BlockKind, Document, HeadingMarkers, Inline, InlineKind, Line, LinkTarget, ListKind,
    Section, Span, unescape,
};

pub struct Html<'a> {
    document: &'a Document,
    source: &'a str,
    output: String,
}

/// Renders the CommonMark subset of a document the way the CommonMark test suite writes it.
pub fn to_html(source: &str) -> String {
    let document = Document::parse(source).expect("source fits");
    let mut html = Html {
        document: &document,
        source,
        output: String::new(),
    };
    for section in document.sections() {
        html.blocks(section, section.blocks(), false);
    }
    html.output
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn escape_url(url: &str) -> String {
    let mut output = String::new();
    for byte in url.bytes() {
        match byte {
            b'&' => output.push_str("&amp;"),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => output.push(byte.into()),
            byte if b"-_.+!*'(),%#@?=;:/,+$~".contains(&byte) => output.push(byte.into()),
            byte => write!(output, "%{byte:02X}").expect("string write"),
        }
    }
    output
}

impl Html<'_> {
    fn text(&self, section: Section, span: Span) -> &str {
        &self.source[section.resolve(span)]
    }

    fn lines(&self, section: Section, lines: &[Line]) -> String {
        lines
            .iter()
            .map(|line| {
                let padding = " ".repeat(line.padding.into());
                format!("{padding}{}\n", self.text(section, line.span))
            })
            .collect()
    }

    fn newline(&mut self) {
        if !self.output.is_empty() && !self.output.ends_with('\n') {
            self.output.push('\n');
        }
    }

    fn blocks(&mut self, section: Section, blocks: &[Block], tight: bool) {
        for block in blocks {
            if !(tight && matches!(block.kind, BlockKind::Paragraph(_))) {
                self.newline();
            }
            self.block(section, block, tight);
        }
    }

    fn block(&mut self, section: Section, block: &Block, tight: bool) {
        match &block.kind {
            BlockKind::Paragraph(content) if tight => self.inlines(section, content),
            BlockKind::Paragraph(content) => {
                self.output.push_str("<p>");
                self.inlines(section, content);
                self.output.push_str("</p>\n");
            }
            BlockKind::Heading(heading) => {
                write!(self.output, "<h{}>", heading.level).expect("string write");
                self.inlines(section, &heading.content);
                writeln!(self.output, "</h{}>", heading.level).expect("string write");
            }
            BlockKind::ThematicBreak => self.output.push_str("<hr />\n"),
            BlockKind::Code(code) => {
                let info = code
                    .fence
                    .map_or("", |fence| self.text(section, fence.info));
                let info = unescape(info);
                match info.split_whitespace().next() {
                    Some(language) => {
                        let language = escape(language);
                        write!(self.output, "<pre><code class=\"language-{language}\">")
                            .expect("string write");
                    }
                    None => self.output.push_str("<pre><code>"),
                }
                let text = escape(&self.lines(section, &code.lines));
                self.output.push_str(&text);
                self.output.push_str("</code></pre>\n");
            }
            BlockKind::Html(lines) => {
                let text = self.lines(section, lines);
                self.output.push_str(&text);
            }
            BlockKind::Quote(quote) => {
                self.output.push_str("<blockquote>\n");
                self.blocks(section, &quote.children, false);
                self.newline();
                self.output.push_str("</blockquote>\n");
            }
            BlockKind::List(list) => {
                let tag = match list.kind {
                    ListKind::Bullet => "ul",
                    ListKind::Ordered { .. } => "ol",
                };
                match list.kind {
                    ListKind::Ordered { start } if start != 1 => {
                        writeln!(self.output, "<ol start=\"{start}\">").expect("string write");
                    }
                    _ => writeln!(self.output, "<{tag}>").expect("string write"),
                }
                for (section, item) in section.items(list) {
                    self.newline();
                    self.output.push_str("<li>");
                    self.blocks(section, &item.children, list.tight);
                    self.output.push_str("</li>\n");
                }
                writeln!(self.output, "</{tag}>").expect("string write");
            }
            BlockKind::LinkDefinition(_) => {}
            kind => panic!("CommonMark has no {kind:?}"),
        }
    }

    fn inlines(&mut self, section: Section, inlines: &[Inline]) {
        for inline in inlines {
            self.inline(section, inline);
        }
    }

    fn wrapped(&mut self, section: Section, tag: &str, children: &[Inline]) {
        write!(self.output, "<{tag}>").expect("string write");
        self.inlines(section, children);
        write!(self.output, "</{tag}>").expect("string write");
    }

    fn inline(&mut self, section: Section, inline: &Inline) {
        let text = self.text(section, inline.span);
        match &inline.kind {
            InlineKind::Text | InlineKind::Tag => {
                let text = escape(text);
                self.output.push_str(&text);
            }
            InlineKind::Escape | InlineKind::Entity => {
                let text = escape(&unescape(text));
                self.output.push_str(&text);
            }
            InlineKind::SoftBreak => self.output.push('\n'),
            InlineKind::HardBreak => self.output.push_str("<br />\n"),
            InlineKind::Code(code) => {
                let content: String = code
                    .content
                    .iter()
                    .map(|span| self.text(section, *span))
                    .collect();
                let content = escape(&content.replace('\n', " "));
                write!(self.output, "<code>{content}</code>").expect("string write");
            }
            InlineKind::Emphasis(styled) => self.wrapped(section, "em", &styled.children),
            InlineKind::Strong(styled) => self.wrapped(section, "strong", &styled.children),
            InlineKind::Html => {
                let text = text.to_owned();
                self.output.push_str(&text);
            }
            InlineKind::Autolink(link) if link.brackets.is_none() => {
                let text = escape(text);
                self.output.push_str(&text);
            }
            InlineKind::Autolink(link) => {
                let destination = self.text(section, link.destination);
                let scheme = if link.kind == markdown::AutolinkKind::Email {
                    "mailto:"
                } else {
                    ""
                };
                let html = format!(
                    "<a href=\"{scheme}{}\">{}</a>",
                    escape_url(destination),
                    escape(destination)
                );
                self.output.push_str(&html);
            }
            InlineKind::Link(link) => {
                let (destination, title) = self.target(section, &link.target);
                write!(self.output, "<a href=\"{destination}\"{title}>").expect("string write");
                self.inlines(section, &link.children);
                self.output.push_str("</a>");
            }
            InlineKind::Image(link) => {
                let (destination, title) = self.target(section, &link.target);
                let alt = self.plain(section, &link.children);
                write!(
                    self.output,
                    "<img src=\"{destination}\" alt=\"{alt}\"{title} />"
                )
                .expect("string write");
            }
            kind => panic!("CommonMark has no {kind:?}"),
        }
    }

    fn plain(&self, section: Section, inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match &inline.kind {
                InlineKind::SoftBreak | InlineKind::HardBreak => "\n".to_owned(),
                InlineKind::Text | InlineKind::Escape | InlineKind::Entity => {
                    escape(&unescape(self.text(section, inline.span)))
                }
                kind => self.plain(section, kind.children()),
            })
            .collect()
    }

    fn target(&self, section: Section, target: &LinkTarget) -> (String, String) {
        let (section, destination, title) = match target {
            LinkTarget::Inline { destination, title } => (section, *destination, *title),
            LinkTarget::Reference { label } => {
                let label = self.text(section, *label);
                let (section, definition) = self
                    .document
                    .definition(label)
                    .expect("a reference link has a definition");
                (section, definition.destination, definition.title)
            }
        };
        let destination = escape_url(&unescape(self.text(section, destination)));
        let title = title.map_or(String::new(), |title| {
            format!(
                " title=\"{}\"",
                escape(&unescape(self.text(section, title)))
            )
        });
        (destination, title)
    }
}

/// Checks that every range is in bounds, on a character boundary, inside its parent and after
/// its previous sibling.
pub fn check_ranges(source: &str, document: &Document) {
    let mut previous_end = document
        .frontmatter()
        .map_or(0, |frontmatter| frontmatter.range().end);
    if let Some(frontmatter) = document.frontmatter() {
        check(source, frontmatter.range());
        check(source, frontmatter.yaml_range());
        check(source, frontmatter.closing_marker());
        for property in frontmatter.properties().unwrap_or_default() {
            check(source, property.key_range.clone());
            check(source, property.value_range.clone());
        }
        if let Err(error) = frontmatter.properties() {
            check(source, error.offset..error.offset);
        }
    }
    for section in document.sections() {
        let range = section.range();
        check(source, range.clone());
        assert!(
            previous_end <= range.start,
            "sections overlap in {source:?}"
        );
        assert_eq!(
            section.line(),
            source[..range.start].matches('\n').count(),
            "wrong line in {source:?}"
        );
        previous_end = range.end;
        check_blocks(source, section, range, section.blocks());
    }
    for tag in document.tags() {
        assert!(source[tag.resolve(tag.span)].starts_with('#'));
        assert_eq!(
            tag.line(),
            source[..tag.resolve(tag.span).start].matches('\n').count()
        );
    }
    for link in document.links() {
        assert!(source[link.resolve(link.span)].ends_with("]]"));
        assert_eq!(
            link.line(),
            source[..link.resolve(link.span).start]
                .matches('\n')
                .count()
        );
        check(source, link.resolve(link.target));
    }
    for task in document.tasks() {
        assert!(source[task.resolve(task.marker)].starts_with('['));
        assert_eq!(
            task.line(),
            source[..task.resolve(task.span).start]
                .matches('\n')
                .count()
        );
    }
    for heading in document.headings() {
        check(source, heading.resolve(heading.text));
    }
    for id in document.block_ids() {
        check(source, id.id);
        check(source, id.target);
    }
}

fn check(source: &str, range: Range<usize>) {
    assert!(
        source.get(range.clone()).is_some(),
        "bad range {range:?} in {source:?}"
    );
}

fn check_blocks(source: &str, section: Section, parent: Range<usize>, blocks: &[Block]) {
    let mut previous_end = parent.start;
    for block in blocks {
        let range = section.resolve(block.span);
        check(source, range.clone());
        assert!(
            previous_end <= range.start && range.end <= parent.end,
            "{:?} at {range:?} leaves {previous_end}..{} in {source:?}",
            block.kind,
            parent.end
        );
        previous_end = range.end;
        let mut child_end = range.start;
        for (section, child) in section.children(block) {
            let child_range = section.resolve(child.span);
            check_blocks(
                source,
                section,
                child_end..range.end,
                slice::from_ref(child),
            );
            child_end = child_range.end;
        }
        let inlines: Vec<_> = block.inlines().cloned().collect();
        check_inlines(source, section, range, &inlines);
        let lines = match &block.kind {
            BlockKind::Code(code) => code.lines.as_slice(),
            BlockKind::Html(lines) => lines,
            BlockKind::Math(text) | BlockKind::Comment(text) => &text.lines,
            _ => &[],
        };
        for line in lines {
            check(source, section.resolve(line.span));
        }
        if let BlockKind::Heading(heading) = &block.kind
            && let HeadingMarkers::Atx { opening, .. } = heading.markers
        {
            assert!(source[section.resolve(opening)].starts_with('#'));
        }
        section.visit_markers(block, &mut |section, marker| {
            check(source, section.resolve(marker.span));
            assert!(
                marker.owner.contains(marker.span),
                "marker {:?} outside {:?} in {source:?}",
                marker.span,
                marker.owner
            );
        });
    }
}

fn check_inlines(source: &str, section: Section, parent: Range<usize>, inlines: &[Inline]) {
    let mut previous_end = parent.start;
    for inline in inlines {
        let range = section.resolve(inline.span);
        check(source, range.clone());
        assert!(
            previous_end <= range.start && range.end <= parent.end && !range.is_empty(),
            "{:?} at {range:?} leaves {previous_end}..{} in {source:?}",
            inline.kind,
            parent.end
        );
        previous_end = range.end;
        check_inlines(source, section, range, inline.kind.children());
    }
}

/// Every block of a document as a reader of whole lists sees it, one per line with its depth.
/// `text` turns the source of a block into what the line shows.
pub fn outline(document: &Document, text: &impl Fn(Range<usize>) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            outline_block(section, block, 0, text, &mut lines);
        }
    }
    lines
}

fn outline_block(
    section: Section,
    block: &Block,
    depth: usize,
    text: &impl Fn(Range<usize>) -> String,
    lines: &mut Vec<String>,
) {
    let shown = text(section.resolve(block.span));
    let BlockKind::List(list) = &block.kind else {
        let kind = format!("{:?}", block.kind);
        let name = kind.split(['(', ' ']).next().unwrap_or_default();
        lines.push(format!("{depth} {name} {shown:?}"));
        for (section, child) in section.children(block) {
            outline_block(section, child, depth + 1, text, lines);
        }
        return;
    };
    let (kind, tight) = (list.kind, list.tight);
    lines.push(format!("{depth} {kind:?} tight={tight} {shown:?}"));
    for (section, item) in section.items(list) {
        let [item_text, marker] = [item.span, item.marker].map(|span| text(section.resolve(span)));
        lines.push(format!("{depth} item {marker:?} {item_text:?}"));
        for child in &item.children {
            outline_block(section, child, depth + 1, text, lines);
        }
    }
}
