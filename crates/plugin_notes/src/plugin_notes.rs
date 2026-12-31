//! What plugins read of a note, in the shape that Obsidian documents: its metadata with positions,
//! and the HTML of its blocks.

use std::{fmt::Write as _, ops::Range};

use indexmap::IndexMap;
use markdown::{
    Alignment, AutolinkKind, Block, BlockKind, Callout, CodeBlock, Document, Inline, InlineKind,
    Line, Link, LinkTarget, List, ListKind, Located, NoteLink, Section, Span, Subpath, Table,
    TableRow, Value, WikiLink, WikiLinkKind, callout_family, unescape,
};
use plugin_host::{
    Block as BlockEntry, FileMetadata, FrontmatterLink, Heading, LinkReference, ListItem, Loc,
    Position, Section as SectionEntry, TagReference,
};
use serde_json::json;
use theme::CALLOUT_LOOKS;

/// What Obsidian's `CachedMetadata` holds for a note.
pub fn metadata(text: &str) -> FileMetadata {
    Document::parse(text).map_or_else(
        |_| FileMetadata::default(),
        |document| Reader::new(text).metadata(&document),
    )
}

/// The HTML of a whole text.
pub fn html(text: &str) -> String {
    let Ok(document) = Document::parse(text) else {
        return escape(text);
    };
    blocks(&document, text).map(|block| block.html()).collect()
}

/// The top-level blocks of a note, which plugins process one by one. `text` is what `document` was
/// parsed from.
pub fn blocks<'a>(
    document: &'a Document,
    text: &'a str,
) -> impl Iterator<Item = NoteBlock<'a>> + 'a {
    document.sections().flat_map(move |section| {
        section.blocks().iter().map(move |block| NoteBlock {
            html: Html {
                document,
                section,
                text,
            },
            block,
        })
    })
}

pub struct NoteBlock<'a> {
    html: Html<'a>,
    block: &'a Block,
}

impl NoteBlock<'_> {
    /// Without the line break and the blank lines after it.
    pub fn range(&self) -> Range<usize> {
        let range = self.html.section.resolve(self.block.span);
        let length = self.html.text[range.clone()].trim_end().len();
        range.start..range.start + length
    }

    /// The first and the last line, from zero.
    pub fn lines(&self) -> (usize, usize) {
        let range = self.range();
        let breaks = |text: &str| text.bytes().filter(|byte| *byte == b'\n').count();
        let first = breaks(&self.html.text[..range.start]);
        (first, first + breaks(&self.html.text[range]))
    }

    /// The language of a code block, when it names one.
    pub fn language(&self) -> Option<&str> {
        match &self.block.kind {
            BlockKind::Code(code) => self.html.language(code),
            _ => None,
        }
    }

    pub fn html(&self) -> String {
        self.html.block(self.block)
    }
}

struct Reader<'a> {
    text: &'a str,
    /// Where each line starts, in bytes and in UTF-16 code units.
    lines: Vec<(usize, usize)>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        let mut lines = vec![(0, 0)];
        let mut units = 0;
        for (index, character) in text.char_indices() {
            units += character.len_utf16();
            if character == '\n' {
                lines.push((index + 1, units));
            }
        }
        Self { text, lines }
    }

    fn loc(&self, offset: usize) -> Loc {
        let line = self.lines.partition_point(|(start, _)| *start <= offset) - 1;
        let (start, units) = self.lines[line];
        let col = self.text[start..offset].encode_utf16().count();
        Loc {
            line,
            col,
            offset: units + col,
        }
    }

    fn position(&self, range: Range<usize>) -> Position {
        let length = self.text[range.clone()].trim_end().len();
        Position {
            start: self.loc(range.start),
            end: self.loc(range.start + length),
        }
    }

    fn metadata(&self, document: &Document) -> FileMetadata {
        let mut metadata = FileMetadata::default();
        if let Some(frontmatter) = document.frontmatter() {
            let position = self.position(frontmatter.range());
            metadata.sections.push(SectionEntry {
                kind: "yaml".to_owned(),
                id: None,
                position,
            });
            metadata.frontmatter_position = Some(position);
            for property in frontmatter.properties().unwrap_or_default() {
                property_links(
                    &property.key,
                    &property.value,
                    &mut metadata.frontmatter_links,
                );
            }
            metadata.frontmatter = frontmatter.properties().ok().map(|properties| {
                properties
                    .iter()
                    .map(|property| (property.key.clone(), json_value(&property.value)))
                    .collect()
            });
        }
        metadata.headings = document
            .headings()
            .map(|heading| Heading {
                heading: self.text[heading.resolve(heading.text)].to_owned(),
                level: heading.level,
                position: self.position(heading.resolve(heading.span)),
            })
            .collect();
        metadata.tags = document
            .tags()
            .map(|tag| TagReference {
                tag: self.text[tag.resolve(tag.span)].to_owned(),
                position: self.position(tag.resolve(tag.span)),
            })
            .collect();
        for link in document.links() {
            let (target, display_text) = link_texts(&link, self.text);
            let reference = LinkReference {
                display_text: Some(display_text),
                link: target,
                original: self.text[link.resolve(link.span)].to_owned(),
                position: self.position(link.resolve(link.span)),
            };
            if link.is_embed {
                metadata.embeds.push(reference);
            } else {
                metadata.links.push(reference);
            }
        }
        let ids: Vec<_> = document.block_ids().collect();
        let id_of = |range: &Range<usize>| {
            ids.iter()
                .find(|block| block.target.start == range.start)
                .map(|block| self.text[block.id.clone()].to_lowercase())
        };
        for section in document.sections() {
            for block in section.blocks() {
                let range = section.resolve(block.span);
                metadata.sections.push(SectionEntry {
                    kind: section_kind(&block.kind).to_owned(),
                    id: id_of(&range),
                    position: self.position(range),
                });
                self.list_items(section, block, None, &id_of, &mut metadata.list_items);
            }
        }
        metadata.blocks = ids
            .iter()
            .map(|block| {
                let id = self.text[block.id.clone()].to_lowercase();
                let position = self.position(block.target.clone());
                (id.clone(), BlockEntry { id, position })
            })
            .collect::<IndexMap<_, _>>();
        metadata
    }

    fn list_items(
        &self,
        section: Section<'_>,
        block: &Block,
        parent: Option<i64>,
        id_of: &impl Fn(&Range<usize>) -> Option<String>,
        items: &mut Vec<ListItem>,
    ) {
        let BlockKind::List(list) = &block.kind else {
            for (section, child) in section.children(block) {
                self.list_items(section, child, parent, id_of, items);
            }
            return;
        };
        let line_of =
            |section: Section<'_>, span| self.loc(section.resolve(span).start).line as i64;
        let parent = parent.unwrap_or(-line_of(section, block.span));
        for (section, item) in section.items(list) {
            let own = item
                .children
                .iter()
                .take_while(|child| !matches!(child.kind, BlockKind::List(_)))
                .last()
                .map_or(item.marker, |child| child.span);
            let range = section.resolve(item.marker).start..section.resolve(own).end;
            items.push(ListItem {
                id: id_of(&section.resolve(item.span)),
                parent,
                task: item
                    .task
                    .and_then(|task| self.text[section.resolve(task.span)].chars().nth(1)),
                position: self.position(range),
            });
            for child in &item.children {
                self.list_items(
                    section,
                    child,
                    Some(line_of(section, item.marker)),
                    id_of,
                    items,
                );
            }
        }
    }
}

/// Where a link leads, with its subpath, and what it shows.
fn link_texts(link: &Located<'_, NoteLink>, text: &str) -> (String, String) {
    let slice = |span| &text[link.resolve(span)];
    let subpath = link
        .subpath
        .map_or_else(String::new, |subpath| match subpath {
            Subpath::Heading(span) => format!("#{}", slice(span)),
            Subpath::Block(span) => format!("#^{}", slice(span)),
        });
    let target = format!("{}{subpath}", slice(link.target));
    let shown = link.alias.map_or(&*target, slice).to_owned();
    (target, shown)
}

fn property_links(key: &str, value: &Value, links: &mut Vec<FrontmatterLink>) {
    match value {
        Value::String(text) => {
            let text = text.trim();
            if !text.starts_with("[[") {
                return;
            }
            let Ok(document) = Document::parse(text) else {
                return;
            };
            let Some(link) = document.links().next() else {
                return;
            };
            if link.resolve(link.span) == (0..text.len()) {
                let (target, display_text) = link_texts(&link, text);
                links.push(FrontmatterLink {
                    key: key.to_owned(),
                    link: target,
                    original: text.to_owned(),
                    display_text,
                });
            }
        }
        Value::List(items) => {
            for (index, item) in items.iter().enumerate() {
                property_links(&format!("{key}.{index}"), item, links);
            }
        }
        Value::Map(entries) => {
            for (name, value) in entries {
                property_links(&format!("{key}.{name}"), value, links);
            }
        }
        Value::Null | Value::Bool(_) | Value::Integer(_) | Value::Float(_) => {}
    }
}

fn section_kind(kind: &BlockKind) -> &'static str {
    match kind {
        BlockKind::Paragraph(_) | BlockKind::LinkDefinition(_) | BlockKind::Conflict(_) => {
            "paragraph"
        }
        BlockKind::Heading(_) => "heading",
        BlockKind::ThematicBreak => "thematicBreak",
        BlockKind::Code(_) => "code",
        BlockKind::Html(_) => "html",
        BlockKind::Math(_) => "math",
        BlockKind::Comment(_) => "comment",
        BlockKind::Quote(quote) if quote.callout.is_some() => "callout",
        BlockKind::Quote(_) => "blockquote",
        BlockKind::List(_) => "list",
        BlockKind::Table(_) => "table",
        BlockKind::FootnoteDefinition(_) => "footnoteDefinition",
    }
}

fn json_value(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => json!(null),
        Value::Bool(value) => json!(value),
        Value::Integer(value) => json!(value),
        Value::Float(value) => json!(value),
        Value::String(value) => json!(value),
        Value::List(values) => values.iter().map(json_value).collect(),
        Value::Map(entries) => entries
            .iter()
            .map(|(key, value)| (key.clone(), json_value(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

struct Html<'a> {
    document: &'a Document,
    section: Section<'a>,
    text: &'a str,
}

impl<'a> Html<'a> {
    fn slice(&self, span: Span) -> &'a str {
        &self.text[self.section.resolve(span)]
    }

    fn lines(&self, lines: &[Line]) -> String {
        lines
            .iter()
            .map(|line| format!("{}\n", self.slice(line.span)))
            .collect()
    }

    fn blocks(&self, blocks: &[Block]) -> String {
        blocks.iter().map(|block| self.block(block)).collect()
    }

    fn block(&self, block: &Block) -> String {
        match &block.kind {
            BlockKind::Paragraph(content) => format!("<p>{}</p>", self.inlines(content)),
            BlockKind::Heading(heading) => {
                let content = self.inlines(&heading.content);
                let level = heading.level;
                format!(
                    "<h{level} data-heading=\"{}\">{content}</h{level}>",
                    escape(&self.plain(&heading.content))
                )
            }
            BlockKind::ThematicBreak => "<hr>".to_owned(),
            BlockKind::Code(code) => self.code(code),
            BlockKind::Html(lines) => self.lines(lines),
            BlockKind::Math(text) => format!(
                "<div class=\"math math-block\">{}</div>",
                escape(&self.lines(&text.lines))
            ),
            BlockKind::Comment(_) | BlockKind::LinkDefinition(_) => String::new(),
            BlockKind::Quote(quote) => match &quote.callout {
                Some(callout) => self.callout(callout, &quote.children),
                None => format!("<blockquote>{}</blockquote>", self.blocks(&quote.children)),
            },
            BlockKind::Conflict(conflict) => {
                let (local, remote) = conflict.sides();
                format!(
                    "<div data-conflict=\"local\">{}</div><div data-conflict=\"remote\">{}</div>",
                    self.blocks(local),
                    self.blocks(remote)
                )
            }
            BlockKind::List(list) => self.list(list),
            BlockKind::Table(table) => self.table(table),
            BlockKind::FootnoteDefinition(note) => format!(
                "<section class=\"footnotes\">{}</section>",
                self.blocks(&note.children)
            ),
        }
    }

    /// Shows all of a callout that the note has folded.
    fn callout(&self, callout: &Callout, children: &[Block]) -> String {
        let kind = self.slice(callout.kind).trim().to_lowercase();
        let family = callout_family(&kind);
        let is_name = |character: char| character.is_ascii_alphanumeric() || character == '-';
        let look = |part: &str| match kind.chars().all(is_name) {
            true => format!("var(--callout-{kind}-{part}, var(--callout-{family}-{part}))"),
            false => format!("var(--callout-{family}-{part})"),
        };
        let icon = CALLOUT_LOOKS.iter().find(|look| look.name == family);
        let icon = icon.map_or("", |look| look.icon.svg());
        let icon = icon.replacen("<svg", "<svg class=\"svg-icon\"", 1);
        let title = if callout.title.is_empty() {
            let mut characters = kind.chars();
            let first = characters.next().into_iter().flat_map(char::to_uppercase);
            escape(&first.chain(characters).collect::<String>())
        } else {
            self.inlines(&callout.title)
        };
        format!(
            "<div class=\"callout\" data-callout=\"{}\" style=\"background-color: {}\">\
             <div class=\"callout-title\" style=\"color: {}\"><div class=\"callout-icon\">{icon}</div><div class=\"callout-title-inner\">{title}</div></div>\
             <div class=\"callout-content\">{}</div></div>",
            escape(&kind),
            look("bg"),
            look("color"),
            self.blocks(children)
        )
    }

    fn language(&self, code: &CodeBlock) -> Option<&'a str> {
        self.slice(code.fence?.info).split_whitespace().next()
    }

    fn code(&self, code: &CodeBlock) -> String {
        let class = self.language(code).map_or_else(String::new, |language| {
            format!(" class=\"language-{} is-loaded\"", escape(language))
        });
        format!(
            "<pre><code{class}>{}</code></pre>",
            escape(&self.lines(&code.lines))
        )
    }

    fn list(&self, list: &List) -> String {
        let tag = match list.kind {
            ListKind::Bullet => "ul",
            ListKind::Ordered { .. } => "ol",
        };
        let mut html = format!("<{tag}>");
        for (section, item) in self.section.items(list) {
            let within = Html { section, ..*self };
            match item.task {
                Some(task) => {
                    let status = &within.slice(task.span)[1..2];
                    let checked = if task.checked { " checked" } else { "" };
                    let _ = write!(
                        html,
                        "<li class=\"task-list-item\" data-task=\"{}\">\
                         <input class=\"task-list-item-checkbox\" type=\"checkbox\"{checked}>",
                        escape(status.trim())
                    );
                }
                None => html.push_str("<li>"),
            }
            for child in &item.children {
                match &child.kind {
                    BlockKind::Paragraph(content) if list.tight => {
                        html.push_str(&within.inlines(content));
                    }
                    _ => html.push_str(&within.block(child)),
                }
            }
            html.push_str("</li>");
        }
        let _ = write!(html, "</{tag}>");
        html
    }

    fn table(&self, table: &Table) -> String {
        let row = |row: &TableRow, tag: &str| {
            let cells: String = table
                .alignments
                .iter()
                .enumerate()
                .map(|(index, alignment)| {
                    let content = row
                        .cells
                        .get(index)
                        .map_or_else(String::new, |cell| self.inlines(&cell.content));
                    let align = match alignment {
                        Alignment::None => "",
                        Alignment::Left => " align=\"left\"",
                        Alignment::Center => " align=\"center\"",
                        Alignment::Right => " align=\"right\"",
                    };
                    format!("<{tag}{align}>{content}</{tag}>")
                })
                .collect();
            format!("<tr>{cells}</tr>")
        };
        let body: String = table.rows.iter().map(|it| row(it, "td")).collect();
        format!(
            "<table><thead>{}</thead><tbody>{body}</tbody></table>",
            row(&table.header, "th")
        )
    }

    fn plain(&self, inlines: &[Inline]) -> String {
        inlines
            .iter()
            .map(|inline| match &inline.kind {
                InlineKind::Text => self.slice(inline.span).to_owned(),
                kind => self.plain(kind.children()),
            })
            .collect()
    }

    fn inlines(&self, inlines: &[Inline]) -> String {
        inlines.iter().map(|inline| self.inline(inline)).collect()
    }

    fn inline(&self, inline: &Inline) -> String {
        let wrap =
            |tag: &str, children: &[Inline]| format!("<{tag}>{}</{tag}>", self.inlines(children));
        match &inline.kind {
            InlineKind::Text => escape(self.slice(inline.span)),
            InlineKind::Escape => escape(&self.slice(inline.span)[1..]),
            InlineKind::Entity | InlineKind::Html => self.slice(inline.span).to_owned(),
            InlineKind::SoftBreak | InlineKind::HardBreak => "<br>\n".to_owned(),
            InlineKind::Code(code) => {
                let content: Vec<_> = code.content.iter().map(|&span| self.slice(span)).collect();
                format!("<code>{}</code>", escape(&content.join(" ")))
            }
            InlineKind::Math(math) => {
                let content: Vec<_> = math.content.iter().map(|&span| self.slice(span)).collect();
                format!(
                    "<span class=\"math math-inline\">{}</span>",
                    escape(&content.join(" "))
                )
            }
            InlineKind::Emphasis(styled) => wrap("em", &styled.children),
            InlineKind::Strong(styled) => wrap("strong", &styled.children),
            InlineKind::Strikethrough(styled) => wrap("del", &styled.children),
            InlineKind::Highlight(styled) => wrap("mark", &styled.children),
            InlineKind::InlineFootnote(styled) => wrap("sup", &styled.children),
            InlineKind::Link(link) => format!(
                "<a href=\"{}\" class=\"external-link\">{}</a>",
                escape(&self.destination(link)),
                self.inlines(&link.children)
            ),
            InlineKind::Image(link) => format!(
                "<img src=\"{}\" alt=\"{}\">",
                escape(&self.destination(link)),
                escape(&self.plain(&link.children))
            ),
            InlineKind::Autolink(link) => {
                let text = self.slice(link.destination);
                let scheme = match link.kind {
                    AutolinkKind::Uri => "",
                    AutolinkKind::Email => "mailto:",
                    AutolinkKind::Www => "http://",
                };
                format!(
                    "<a href=\"{scheme}{0}\" class=\"external-link\">{0}</a>",
                    escape(text)
                )
            }
            InlineKind::WikiLink(link) => self.wiki_link(link),
            InlineKind::Tag => {
                let tag = escape(self.slice(inline.span));
                format!("<a href=\"{tag}\" class=\"tag\">{tag}</a>")
            }
            InlineKind::FootnoteReference { label } => {
                format!(
                    "<sup class=\"footnote-ref\">{}</sup>",
                    escape(self.slice(*label))
                )
            }
            InlineKind::Comment(_) | InlineKind::BlockId { .. } => String::new(),
        }
    }

    fn destination(&self, link: &Link) -> String {
        match &link.target {
            LinkTarget::Inline { destination, .. } => {
                unescape(self.slice(*destination)).into_owned()
            }
            LinkTarget::Reference { label } => self
                .document
                .definition(self.slice(*label))
                .map_or_else(String::new, |(section, definition)| {
                    unescape(&self.text[section.resolve(definition.destination)]).into_owned()
                }),
        }
    }

    fn wiki_link(&self, link: &WikiLink) -> String {
        let subpath = link
            .subpath
            .map_or_else(String::new, |subpath| match subpath {
                Subpath::Heading(span) => format!("#{}", self.slice(span)),
                Subpath::Block(span) => format!("#^{}", self.slice(span)),
            });
        let target = escape(&format!("{}{subpath}", self.slice(link.target)));
        let label = link
            .alias
            .map_or_else(|| target.clone(), |alias| escape(self.slice(alias)));
        match link.kind {
            WikiLinkKind::Embed => format!(
                "<span class=\"internal-embed\" src=\"{target}\" alt=\"{label}\">{label}</span>"
            ),
            WikiLinkKind::Link | WikiLinkKind::Mention => format!(
                "<a data-href=\"{target}\" href=\"{target}\" class=\"internal-link\">{label}</a>"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "\
---
rating: 4
up: \"[[Shelf#New|the shelf]]\"
near: [\"see [[Emma]]\", \"[[Emma]]\"]
---
# Título

|Name|N|
|-|-|
|Dune|5|

- [ ] One
\t- [x] Two ^two

```js
1 < 2
```
";

    #[test]
    fn metadata_has_the_shape_that_obsidian_documents() {
        let metadata = metadata(NOTE);
        let sections: Vec<_> = metadata
            .sections
            .iter()
            .map(|it| (&*it.kind, it.position.start.line, it.position.end.line))
            .collect();
        assert_eq!(
            sections,
            [
                ("yaml", 0, 4),
                ("heading", 5, 5),
                ("table", 7, 9),
                ("list", 11, 12),
                ("code", 14, 16)
            ]
        );
        let items: Vec<_> = metadata
            .list_items
            .iter()
            .map(|it| {
                (
                    it.parent,
                    it.task,
                    it.position.start.line,
                    it.position.end.line,
                )
            })
            .collect();
        assert_eq!(items, [(-11, Some(' '), 11, 11), (11, Some('x'), 12, 12)]);
        assert_eq!(metadata.list_items[1].id.as_deref(), Some("two"));
        assert_eq!(metadata.frontmatter.unwrap()["rating"], 4);
        let links: Vec<_> = metadata
            .frontmatter_links
            .iter()
            .map(|it| (&*it.key, &*it.link, &*it.display_text))
            .collect();
        assert_eq!(
            links,
            [("up", "Shelf#New", "the shelf"), ("near.1", "Emma", "Emma")]
        );
        assert_eq!(metadata.headings[0].position.end.col, 8);
    }
}
