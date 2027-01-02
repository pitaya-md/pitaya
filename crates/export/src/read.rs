use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use base64ct::{Base64, Encoding};
use language::tr;
use markdown::{
    AutolinkKind, Document, InlineKind, Line, LinkTarget, ListKind, Section, Span, Subpath,
    TableRow, WikiLink, WikiLinkKind, callout_family, is_image, split_size, unescape,
};

use crate::{
    page::{
        Block, Callout, Diagram, DiagramKind, Heading, Inline, List, ListItem, Page, Picture,
        PictureFormat, Style, Table, Target, plain_text,
    },
    raw_html::{self, Flow},
};
use theme::{CalloutTypes, TextLook};

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{}", tr!("the note cannot be read as Markdown"))]
    Markdown(#[from] markdown::Error),
}

/// How a part of the note's plain text shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub shown: Shown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// Another text in its place.
    Text(String),
    /// The text itself, with this look.
    Look(TextLook),
    /// These runs in its place, one after the other.
    Runs(Vec<Run>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub look: TextLook,
    /// Shows as a link only when a page may lead there.
    pub href: Option<String>,
    pub is_code: bool,
}

impl Run {
    fn inline(&self) -> Inline {
        let mut inline = match self.is_code {
            true => Inline::Code(self.text.clone()),
            false => Inline::Text(self.text.clone()),
        };
        if self.look != TextLook::default() {
            inline = Inline::Looked(self.look.clone(), vec![inline]);
        }
        match self.href.as_deref().and_then(address) {
            Some(target) => Inline::Link(target, vec![inline]),
            None => inline,
        }
    }
}

/// Reads a note as a page.
///
/// `replacements` are in order and do not overlap.
///
/// `callouts` are types that plugins declare.
///
/// `picture` gives the bytes of the picture that a destination in the note names. It is not asked
/// for pictures of the web: those become links, so that the page contacts nobody.
pub fn read_page(
    title: &str,
    text: &str,
    replacements: &[Replacement],
    callouts: &CalloutTypes,
    picture: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Result<Page, ReadError> {
    let document = Document::parse(text)?;
    let headings = Headings::read(&document, text);
    let mut reader = Reader {
        document: &document,
        text,
        replacements,
        callouts,
        picture,
        headings,
        footnotes: Vec::new(),
    };
    let blocks = document
        .sections()
        .flat_map(|section| reader.blocks(section, section.blocks()))
        .collect();
    let mut footnotes = Vec::new();
    while let Some(footnote) = reader.footnotes.get(footnotes.len()) {
        let section = footnote.section;
        footnotes.push(match footnote.content {
            FootnoteContent::Blocks(blocks) => reader.blocks(section, blocks),
            FootnoteContent::Inlines(content) => {
                vec![Block::Paragraph(reader.inlines(section, content))]
            }
        });
    }
    Ok(Page {
        title: title.to_owned(),
        blocks,
        footnotes,
    })
}

struct Reader<'a> {
    document: &'a Document,
    text: &'a str,
    replacements: &'a [Replacement],
    callouts: &'a CalloutTypes,
    picture: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
    headings: Headings,
    /// Those with a reference so far.
    footnotes: Vec<Footnote<'a>>,
}

struct Footnote<'a> {
    /// Where it stands in the note.
    at: usize,
    section: Section<'a>,
    content: FootnoteContent<'a>,
}

#[derive(Clone, Copy)]
enum FootnoteContent<'a> {
    Blocks(&'a [markdown::Block]),
    Inlines(&'a [markdown::Inline]),
}

#[derive(Default)]
struct Headings {
    /// The id of each heading by where it starts.
    ids: HashMap<usize, String>,
    /// The first heading with some words.
    by_words: HashMap<String, String>,
}

impl Headings {
    fn read(document: &Document, text: &str) -> Self {
        let mut headings = Self::default();
        let mut taken = HashSet::new();
        for heading in document.headings() {
            let words = slug(&text[heading.resolve(heading.text)]);
            let mut id = words.clone();
            let mut number = 1;
            while !taken.insert(id.clone()) {
                number += 1;
                id = format!("{words}-{number}");
            }
            let start = heading.resolve(heading.span).start;
            headings.ids.insert(start, id.clone());
            headings.by_words.entry(words).or_insert(id);
        }
        headings
    }

    /// The heading that a link names. In `A#B` that is `B`, a heading below `A`.
    fn find(&self, subpath: &str) -> Option<Target> {
        let name = subpath.rsplit('#').next()?;
        let id = self.by_words.get(&slug(name))?;
        Some(Target::Heading(id.clone()))
    }
}

/// The words of a heading without marks, so that links in the forms of Obsidian and of GitHub find
/// it.
fn slug(text: &str) -> String {
    let words = text.split(|character: char| !character.is_alphanumeric());
    let words: Vec<_> = words
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    match words.is_empty() {
        true => "heading".to_owned(),
        false => words.join("-"),
    }
}

/// The address, when it is of a kind that a page may lead to.
pub(crate) fn address(destination: &str) -> Option<Target> {
    let start = destination.get(..8).unwrap_or(destination);
    let start = start.to_ascii_lowercase();
    let is_known = ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| start.starts_with(scheme));
    is_known.then(|| Target::Address(destination.to_owned()))
}

/// The bytes in a `data:` address.
fn inline_data(destination: &str) -> Option<Vec<u8>> {
    let (kind, data) = destination.strip_prefix("data:image/")?.split_once(',')?;
    kind.ends_with(";base64")
        .then(|| Base64::decode_vec(data).ok())?
}

impl<'a> Reader<'a> {
    fn slice(&self, section: Section<'a>, span: Span) -> &'a str {
        &self.text[section.resolve(span)]
    }

    /// A replacement that starts in the text before has shown there.
    fn replaced(&self, range: Range<usize>) -> Vec<Inline> {
        let first = self
            .replacements
            .partition_point(|replacement| replacement.range.end <= range.start);
        let replacements = self.replacements[first..].iter();
        let mut inlines = Vec::new();
        let mut text = String::new();
        let mut at = range.start;
        for replacement in replacements.take_while(|it| it.range.start < range.end) {
            let start = replacement.range.start.max(at);
            let end = replacement.range.end.min(range.end);
            text.push_str(&self.text[at..start]);
            match &replacement.shown {
                Shown::Text(shown) if replacement.range.start >= at => text.push_str(shown),
                Shown::Runs(runs) if replacement.range.start >= at => {
                    inlines.push(Inline::Text(std::mem::take(&mut text)));
                    inlines.extend(runs.iter().map(Run::inline));
                }
                Shown::Text(_) | Shown::Runs(_) => {}
                Shown::Look(look) => {
                    inlines.push(Inline::Text(std::mem::take(&mut text)));
                    let content = vec![Inline::Text(self.text[start..end].to_owned())];
                    inlines.push(Inline::Looked(look.clone(), content));
                }
            }
            at = end;
        }
        text.push_str(&self.text[at..range.end]);
        inlines.push(Inline::Text(text));
        inlines.retain(|inline| *inline != Inline::Text(String::new()));
        inlines
    }

    fn lines(&self, section: Section<'a>, lines: &[Line]) -> String {
        let lines = lines.iter().map(|line| {
            let padding = " ".repeat(line.padding.into());
            let text = self.slice(section, line.span);
            format!("{padding}{}", text.trim_end_matches(['\r', '\n']))
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    fn blocks(&mut self, section: Section<'a>, blocks: &'a [markdown::Block]) -> Vec<Block> {
        let blocks = blocks.iter();
        blocks
            .flat_map(|block| self.block(section, block))
            .collect()
    }

    fn block(&mut self, section: Section<'a>, block: &'a markdown::Block) -> Vec<Block> {
        use markdown::BlockKind;
        let block = match &block.kind {
            BlockKind::Paragraph(content) => {
                let content = self.inlines(section, content);
                if content.is_empty() {
                    return Vec::new();
                }
                Block::Paragraph(content)
            }
            BlockKind::Heading(heading) => {
                let at = section.resolve(block.span).start;
                Block::Heading(Heading {
                    level: heading.level,
                    id: self.headings.ids.get(&at).cloned().unwrap_or_default(),
                    content: self.inlines(section, &heading.content),
                })
            }
            BlockKind::ThematicBreak => Block::Rule,
            BlockKind::Code(code) => {
                let source = self.lines(section, &code.lines);
                let fence = code.fence.filter(|fence| fence.closing.is_some());
                let info = fence.map_or("", |fence| self.slice(section, fence.info));
                let language = info.split_whitespace().next();
                match language.and_then(DiagramKind::of) {
                    Some(kind) => Block::Diagram(Diagram { kind, source }),
                    None => Block::Code(source),
                }
            }
            BlockKind::Html(lines) => {
                return raw_html::paragraphs(&self.lines(section, lines));
            }
            BlockKind::Math(text) => Block::Math(self.lines(section, &text.lines)),
            BlockKind::Quote(quote) => {
                let children = self.blocks(section, &quote.children);
                match &quote.callout {
                    None => Block::Quote(children),
                    Some(callout) => {
                        let kind = self.slice(section, callout.kind).trim().to_lowercase();
                        let mut title = self.inlines(section, &callout.title);
                        let declared = self.callouts.get(&*kind);
                        if plain_text(&title).trim().is_empty() {
                            let label = declared.and_then(|declared| declared.label.as_deref());
                            let label = label.map_or_else(|| capitalized(&kind), str::to_owned);
                            title = vec![Inline::Text(label)];
                        }
                        let family = callout_family(declared.map_or(&kind, |it| &it.name));
                        let look = match declared {
                            None if family == "note" => self.callouts.get(family),
                            _ => declared,
                        };
                        Block::Callout(Callout {
                            family,
                            color: look.and_then(|look| look.color),
                            background_color: look.and_then(|look| look.background_color),
                            title,
                            children,
                        })
                    }
                }
            }
            BlockKind::Conflict(conflict) => {
                let (local, remote) = conflict.sides();
                let sides = [
                    ("note", tr!("This Computer"), local),
                    ("warning", tr!("Other Device"), remote),
                ];
                let sides = sides.map(|(family, title, children)| {
                    let look = self.callouts.get(family);
                    Block::Callout(Callout {
                        family,
                        color: look.and_then(|look| look.color),
                        background_color: look.and_then(|look| look.background_color),
                        title: vec![Inline::Text(title.to_string())],
                        children: self.blocks(section, children),
                    })
                });
                return sides.into();
            }
            BlockKind::List(list) => {
                let items = section.items(list).map(|(section, item)| ListItem {
                    is_done: item.task.map(|task| task.checked),
                    children: self.blocks(section, &item.children),
                });
                Block::List(List {
                    start: match list.kind {
                        ListKind::Bullet => None,
                        ListKind::Ordered { start } => Some(start),
                    },
                    is_tight: list.tight,
                    items: items.collect(),
                })
            }
            BlockKind::Table(table) => {
                let columns = table.alignments.len();
                let mut row = |row: &'a TableRow| {
                    let cells = row.cells.iter().take(columns);
                    let mut cells: Vec<_> = cells
                        .map(|cell| self.inlines(section, &cell.content))
                        .collect();
                    cells.resize(columns, Vec::new());
                    cells
                };
                Block::Table(Table {
                    header: row(&table.header),
                    rows: table.rows.iter().map(row).collect(),
                    alignments: table.alignments.clone(),
                })
            }
            BlockKind::Comment(_)
            | BlockKind::LinkDefinition(_)
            | BlockKind::FootnoteDefinition(_) => return Vec::new(),
        };
        vec![block]
    }

    fn inlines(&mut self, section: Section<'a>, content: &'a [markdown::Inline]) -> Vec<Inline> {
        let mut flow = Flow::default();
        let mut rest = content;
        while let [inline, after @ ..] = rest {
            rest = after;
            if let InlineKind::Text = inline.kind {
                let texts = self.replaced(section.resolve(inline.span));
                texts.into_iter().for_each(|text| flow.push(text));
                continue;
            }
            if !matches!(inline.kind, InlineKind::Html) {
                if let Some(inline) = self.inline(section, inline) {
                    flow.push(inline);
                }
                continue;
            }
            let tag = self.slice(section, inline.span);
            let Some(element) = raw_html::opens_dropped(tag) else {
                flow.tag(tag);
                continue;
            };
            let end = after.iter().position(|inline| {
                matches!(inline.kind, InlineKind::Html)
                    && raw_html::closes(self.slice(section, inline.span), element)
            });
            if let Some(end) = end {
                rest = &after[end + 1..];
            }
        }
        flow.finish()
    }

    fn inline(&mut self, section: Section<'a>, inline: &'a markdown::Inline) -> Option<Inline> {
        let styled = |reader: &mut Self, style, children| {
            Inline::Styled(style, reader.inlines(section, children))
        };
        let source = self.slice(section, inline.span);
        Some(match &inline.kind {
            InlineKind::Text => Inline::Text(source.to_owned()),
            InlineKind::Escape | InlineKind::Entity => Inline::Text(unescape(source).into_owned()),
            InlineKind::SoftBreak | InlineKind::HardBreak => Inline::Break,
            InlineKind::Code(code) => Inline::Code(self.joined(section, &code.content)),
            InlineKind::Math(math) => Inline::Math(self.joined(section, &math.content)),
            InlineKind::Emphasis(it) => styled(self, Style::Emphasis, &it.children),
            InlineKind::Strong(it) => styled(self, Style::Strong, &it.children),
            InlineKind::Strikethrough(it) => styled(self, Style::Strikethrough, &it.children),
            InlineKind::Highlight(it) => styled(self, Style::Highlight, &it.children),
            InlineKind::Tag => Inline::Styled(Style::Tag, vec![Inline::Text(source.to_owned())]),
            InlineKind::Link(link) => {
                let content = without_links(self.inlines(section, &link.children));
                let destination = self.destination(section, &link.target);
                let target = match destination.strip_prefix('#') {
                    Some(heading) => self.headings.find(&percent_decoded(heading)),
                    None => address(&destination),
                };
                match target {
                    Some(target) => Inline::Link(target, content),
                    None => Inline::Styled(Style::NoteLink, content),
                }
            }
            InlineKind::Image(link) => {
                let label = plain_text(&self.inlines(section, &link.children));
                let destination = self.destination(section, &link.target);
                self.picture(&destination, &label)
            }
            InlineKind::Autolink(link) => {
                let text = self.slice(section, link.destination);
                let scheme = match link.kind {
                    AutolinkKind::Uri => "",
                    AutolinkKind::Email => "mailto:",
                    AutolinkKind::Www => "http://",
                };
                let content = Inline::Text(text.to_owned());
                match address(&format!("{scheme}{text}")) {
                    Some(target) => Inline::Link(target, vec![content]),
                    None => content,
                }
            }
            InlineKind::WikiLink(link) => self.wiki_link(section, link),
            InlineKind::FootnoteReference { label } => {
                let label = self.slice(section, *label);
                let Some((section, definition)) = self.document.footnote(label) else {
                    return Some(Inline::Text(source.to_owned()));
                };
                let at = section.resolve(definition.marker).start;
                let content = FootnoteContent::Blocks(&definition.children);
                self.footnote(at, section, content)
            }
            InlineKind::InlineFootnote(it) => {
                let at = section.resolve(inline.span).start;
                self.footnote(at, section, FootnoteContent::Inlines(&it.children))
            }
            InlineKind::Html | InlineKind::Comment(_) | InlineKind::BlockId { .. } => return None,
        })
    }

    fn joined(&self, section: Section<'a>, spans: &[Span]) -> String {
        let parts = spans.iter().map(|&span| self.slice(section, span));
        parts.collect()
    }

    fn destination(&self, section: Section<'a>, target: &LinkTarget) -> String {
        match target {
            LinkTarget::Inline { destination, .. } => {
                unescape(self.slice(section, *destination)).into_owned()
            }
            LinkTarget::Reference { label } => {
                let destination = self.document.destination(self.slice(section, *label));
                destination.unwrap_or_default().to_owned()
            }
        }
    }

    fn footnote(
        &mut self,
        at: usize,
        section: Section<'a>,
        content: FootnoteContent<'a>,
    ) -> Inline {
        let known = self.footnotes.iter().position(|known| known.at == at);
        let index = known.unwrap_or_else(|| {
            self.footnotes.push(Footnote {
                at,
                section,
                content,
            });
            self.footnotes.len() - 1
        });
        Inline::Footnote {
            index,
            is_first: known.is_none(),
        }
    }

    fn picture(&mut self, destination: &str, label: &str) -> Inline {
        let (alt, size) = split_size(label);
        let bytes = if destination.starts_with("data:") {
            inline_data(destination)
        } else if let Some(target) = address(destination) {
            let words = match alt {
                "" => destination,
                alt => alt,
            };
            return Inline::Link(target, vec![Inline::Text(words.to_owned())]);
        } else {
            (self.picture)(destination)
        };
        let known = bytes.and_then(|bytes| Some((PictureFormat::of(&bytes)?, bytes)));
        match known {
            Some((format, bytes)) => Inline::Picture(Picture {
                format,
                bytes,
                alt: alt.to_owned(),
                size,
            }),
            None if !alt.is_empty() => Inline::Embed(alt.to_owned()),
            None if destination.starts_with("data:") => Inline::Embed(tr!("Picture").to_string()),
            None => Inline::Embed(destination.to_owned()),
        }
    }

    fn wiki_link(&mut self, section: Section<'a>, link: &WikiLink) -> Inline {
        let target = self.slice(section, link.target);
        let alias = link.alias.map(|alias| self.slice(section, alias));
        let alias = alias.filter(|alias| !alias.is_empty());
        if link.kind == WikiLinkKind::Embed && is_image(target) {
            return self.picture(target, alias.unwrap_or_default());
        }
        let subpath = link.subpath.map(|subpath| match subpath {
            Subpath::Heading(span) => ("#", self.slice(section, span)),
            Subpath::Block(span) => ("#^", self.slice(section, span)),
        });
        let (mark, name) = subpath.unwrap_or_default();
        let label = alias.map_or_else(|| format!("{target}{mark}{name}"), str::to_owned);
        if link.kind == WikiLinkKind::Embed {
            return Inline::Embed(label);
        }
        let at = match link.kind {
            WikiLinkKind::Mention => "@",
            _ => "",
        };
        let content = vec![Inline::Text(format!("{at}{label}"))];
        let is_here = target.is_empty() && mark == "#";
        match is_here.then(|| self.headings.find(name)).flatten() {
            Some(heading) => Inline::Link(heading, content),
            None => Inline::Styled(Style::NoteLink, content),
        }
    }
}

/// A link of a plugin inside of one of the note does not show, as pages have no such links.
fn without_links(content: Vec<Inline>) -> Vec<Inline> {
    let content = content.into_iter().flat_map(|inline| match inline {
        Inline::Link(_, content) => without_links(content),
        Inline::Styled(style, content) => vec![Inline::Styled(style, without_links(content))],
        Inline::Looked(look, content) => vec![Inline::Looked(look, without_links(content))],
        inline => vec![inline],
    });
    content.collect()
}

fn percent_decoded(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

fn capitalized(word: &str) -> String {
    let mut characters = word.chars();
    let first = characters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(characters).collect()
}
