//! Turns a page into the Markdown of a note.

use import::{Findings, Fitted};
use markdown::{PatchError, PropertyChange, Value, patch_frontmatter};
use notes_index::IncomingLinks;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use vault::VaultPath;

use crate::{
    Finding, Source,
    column::{is_choice, shown_text, words},
    database::{Collection, Database, is_collection, is_collection_title},
    dom::{Dom, Node},
    inline::{Line, Piece, Place, Style, code, encoded, formula, longest_run, web_link},
    names::portable,
    report::settings,
    source::SourceFile,
};

/// Nobody writes lists this deep. What is deeper comes as plain text.
const DEEPEST: usize = 64;
/// Notion gives a picture that fills the page at least this width.
const FULL_WIDTH: u32 = 700;
const LONGEST_ICON: usize = 32;
const PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'\\');

/// Writes the page `file`, whose text is `html`.
pub(crate) fn note(
    source: &Source,
    links: &IncomingLinks,
    folder: &VaultPath,
    file: &SourceFile,
    html: &[u8],
    fitted: &[Vec<Fitted>],
) -> Result<(String, Findings<Finding>), PatchError> {
    let dom = Dom::parse(html);
    let mut page = Page {
        source,
        links,
        folder,
        file,
        findings: Findings::default(),
        collection_title: None,
        depth: 0,
    };
    let blocks = page.page(dom.root());
    let mut text = join(&blocks, false);
    if !text.is_empty() {
        text.push('\n');
    }
    let mut changes = properties(&dom, file);
    let of = |index: usize| Some((source.databases.get(index)?, fitted.get(index)?));
    if let Some((database, fitted)) = file.database.and_then(of) {
        changes.extend(page.properties(dom.root(), database, fitted));
    }
    let is_own = |database: &Database| database.note.as_ref() == Some(&file.path);
    let own = source.databases.iter().position(is_own).and_then(of);
    if let Some((database, fitted)) = own {
        changes.push(settings(database, fitted).change());
    }
    if !changes.is_empty() {
        text = patch_frontmatter(&text, &changes)?.apply(&text);
    }
    Ok((text, page.findings))
}

fn properties(dom: &Dom, file: &SourceFile) -> Vec<PropertyChange> {
    let mut changes = Vec::new();
    let mut set = |key: &str, value| {
        let key = key.to_owned();
        changes.push(PropertyChange::Set { key, value });
    };
    let header = dom.root().find(|node| node.has_class("page-header-icon"));
    let icon = header.map(|header| header.text().trim().to_owned());
    let icon = icon.filter(|icon| !icon.is_empty() && icon.len() <= LONGEST_ICON);
    if let Some(icon) = icon.filter(|icon| !icon.is_ascii()) {
        set("icon", Value::String(icon));
    }
    // The title is still there, and finds the note, where its file cannot have that name.
    let title = file
        .title
        .as_ref()
        .filter(|title| portable(title) != **title);
    if let Some(title) = title {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        set("aliases", Value::List(vec![Value::String(title)]));
    }
    changes
}

struct Block {
    text: String,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Paragraph,
    Item {
        is_numbered: bool,
        /// Whether a list can begin with it right after a line of text.
        is_first: bool,
    },
    Other,
}

impl Block {
    fn new(kind: Kind, text: String) -> Self {
        Self { text, kind }
    }
}

/// Puts blocks below each other. Inside an item of a list, the next list needs no empty line.
fn join(blocks: &[Block], is_item: bool) -> String {
    let mut text = String::new();
    let mut before: Option<Kind> = None;
    for block in blocks {
        let is_close = match (before, block.kind) {
            (
                Some(Kind::Item { is_numbered, .. }),
                Kind::Item {
                    is_numbered: is_next_numbered,
                    ..
                },
            ) => is_numbered == is_next_numbered,
            (Some(Kind::Paragraph), Kind::Item { is_first, .. }) => is_item && is_first,
            _ => false,
        };
        match before {
            None => {}
            Some(_) if is_close => text.push('\n'),
            Some(_) => text.push_str("\n\n"),
        }
        text.push_str(&block.text);
        before = Some(block.kind);
    }
    text
}

fn prefixed(text: &str, prefix: &str) -> String {
    let lines = text.split('\n').map(|line| match line {
        "" => prefix.trim_end().to_owned(),
        line => format!("{prefix}{line}"),
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn is_block(node: Node<'_>) -> bool {
    match node.name() {
        "div" => !node.has_class("checkbox"),
        "a" => node.has_class("bookmark"),
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "li" | "blockquote"
        | "pre" | "figure" | "figcaption" | "details" | "summary" | "hr" | "table" | "nav"
        | "article" | "section" | "header" | "aside" | "iframe" | "video" | "audio" | "dl"
        | "dt" | "dd" => true,
        _ => false,
    }
}

/// What a browser does not show, or Notion shows as decoration.
fn is_hidden(node: Node<'_>) -> bool {
    match node.name() {
        "style" | "script" | "link" | "head" | "title" | "svg" | "colgroup" | "input" => true,
        _ => node.has_class("icon"),
    }
}

/// The level of a heading that folds, which only its size tells.
fn folding_level(summary: Node<'_>) -> Option<usize> {
    let style = summary.attribute("style")?;
    let size = style.split("font-size:").nth(1)?;
    let size: f32 = size.split("em").next()?.trim().parse().ok()?;
    Some(match size {
        size if size >= 1.8 => 1,
        size if size >= 1.45 => 2,
        size if size >= 1.2 => 3,
        size if size > 1. => 4,
        _ => return None,
    })
}

/// The type of callout that looks most like one with this icon.
fn callout_type(icon: &str) -> Option<&'static str> {
    let icon = icon.trim().trim_end_matches('\u{fe0f}');
    Some(match icon {
        "💡" => "tip",
        "ℹ" => "info",
        "⚠" | "🚧" => "warning",
        "❗" | "‼" | "🚨" | "🛑" | "⛔" => "danger",
        "❓" | "❔" | "🤔" => "question",
        "✅" | "✔" | "☑" => "success",
        "❌" | "✖" => "failure",
        "🐛" | "🐞" => "bug",
        "📝" | "🗒" => "note",
        _ => return None,
    })
}

pub(crate) struct Page<'a> {
    pub source: &'a Source,
    links: &'a IncomingLinks,
    /// The new folder in the vault.
    folder: &'a VaultPath,
    pub file: &'a SourceFile,
    findings: Findings<Finding>,
    /// The title of a database, which stands before its table.
    collection_title: Option<String>,
    depth: usize,
}

impl Page<'_> {
    fn page(&mut self, root: Node<'_>) -> Vec<Block> {
        let mut blocks = Vec::new();
        let cover = root.find(|node| node.has_class("page-cover-image"));
        let cover = cover.and_then(|cover| cover.attribute("src"));
        if let Some(cover) = cover.filter(|cover| self.source.follow(self.file, cover).is_some()) {
            let cover = self.picture(cover, "", None);
            blocks.push(Block::new(Kind::Paragraph, cover));
        }
        if let Some(text) = root.find(|node| node.has_class("page-description")) {
            self.add_paragraph(text, &mut blocks);
        }
        let body = root.find(|node| node.has_class("page-body"));
        let body = body.or_else(|| root.find(|node| node.name() == "article"));
        blocks.extend(self.blocks(body.unwrap_or(root).children()));
        blocks
    }

    fn blocks<'n>(&mut self, nodes: impl Iterator<Item = Node<'n>>) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut line = Line::default();
        for node in nodes {
            if is_hidden(node) {
                continue;
            }
            if is_block(node) {
                add_line(&std::mem::take(&mut line), &mut blocks);
                self.depth += 1;
                if self.depth > DEEPEST {
                    line.text(Style::default(), &node.text());
                } else {
                    self.add_block(node, &mut blocks);
                }
                self.depth -= 1;
            } else {
                self.inline(node, Style::default(), &mut line);
            }
        }
        add_line(&line, &mut blocks);
        blocks
    }

    fn add_block(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        match node.name() {
            "p" | "figcaption" | "summary" | "dt" | "dd" => {
                // Blocks below a paragraph are indented in Notion.
                let content = self.blocks(node.children());
                blocks.extend(content);
            }
            _ if is_collection_title(node) => {
                self.collection_title = Some(words(&shown_text(node)));
            }
            _ if is_collection(node) => self.add_collection(node, blocks),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = node.name()[1..].parse().unwrap_or(1);
                self.add_heading(level, node, blocks);
            }
            "ul" | "ol" => self.add_list(node, blocks),
            "li" => blocks.push(self.item(node, "- ")),
            "blockquote" => {
                let content = self.blocks(node.children());
                if !content.is_empty() {
                    let text = prefixed(&join(&content, false), "> ");
                    blocks.push(Block::new(Kind::Other, text));
                }
            }
            "pre" => blocks.push(code_block(node)),
            "details" => self.add_details(node, blocks),
            "hr" => blocks.push(Block::new(Kind::Other, "---".to_owned())),
            "table" => {
                let rows = self.rows(node);
                blocks.extend(table_of(rows));
            }
            // Pitaya has the headings of the open note in its sidebar.
            "nav" if node.has_class("table_of_contents") => {}
            "a" => self.add_bookmark(node, blocks),
            "iframe" | "video" | "audio" => {
                let address = node.find(|node| node.attribute("src").is_some());
                match address.and_then(|node| node.attribute("src")) {
                    Some(address) => {
                        let mut line = Line::default();
                        self.link(address, &Line::default(), Style::default(), &mut line);
                        add_line(&line, blocks);
                    }
                    None => blocks.extend(self.blocks(node.children())),
                }
            }
            "figure" if node.has_class("callout") => self.add_callout(node, blocks),
            "figure" if node.has_class("equation") => match latex(node) {
                Some(latex) => {
                    let lines = latex
                        .lines()
                        .map(str::trim_end)
                        .filter(|line| !line.is_empty());
                    let lines = lines.collect::<Vec<_>>().join("\n");
                    let text = format!("$$\n{lines}\n$$");
                    blocks.push(Block::new(Kind::Other, text));
                }
                None => blocks.extend(self.blocks(node.children())),
            },
            _ => blocks.extend(self.blocks(node.children())),
        }
    }

    /// A link to the database, or its table when some of its rows are nowhere else.
    fn add_collection(&mut self, table: Node<'_>, blocks: &mut Vec<Block>) {
        let title = self.collection_title.take().unwrap_or_default();
        let collection = Collection::read(table, None);
        if let Some(database) = self.source.behind(self.file, &collection) {
            if let Some(note) = database
                .note
                .as_ref()
                .filter(|note| **note != self.file.path)
            {
                let link = self.link_at(note, &title);
                blocks.push(Block::new(Kind::Paragraph, link));
            }
            return;
        }
        self.findings
            .add(Finding::Database, self.file.path.as_str());
        if !title.is_empty() {
            let mut line = Line::default();
            line.text(Style::default(), &title);
            let text = format!("#### {}", line.markdown(Place::Line));
            blocks.push(Block::new(Kind::Other, text));
        }
        let rows = self.rows(table);
        blocks.extend(table_of(rows));
    }

    fn add_paragraph(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        let line = self.line(node);
        add_line(&line, blocks);
    }

    fn line(&mut self, node: Node<'_>) -> Line {
        let mut line = Line::default();
        for child in node.children() {
            self.inline(child, Style::default(), &mut line);
        }
        line
    }

    fn add_heading(&mut self, level: usize, node: Node<'_>, blocks: &mut Vec<Block>) {
        let text = self.line(node).markdown(Place::Line);
        if !text.is_empty() {
            let text = format!("{} {text}", "#".repeat(level));
            blocks.push(Block::new(Kind::Other, text));
        }
    }

    fn add_list(&mut self, list: Node<'_>, blocks: &mut Vec<Block>) {
        let start = list.attribute("start").and_then(|start| start.parse().ok());
        let mut number: u32 = start.unwrap_or(1);
        for child in list.elements() {
            if child.name() != "li" {
                blocks.extend(self.blocks(std::iter::once(child)));
                continue;
            }
            let has = |class: &str| child.elements().any(|element| element.has_class(class));
            let block = if list.name() == "ol" {
                let block = self.item(child, &format!("{number}. "));
                let kind = Kind::Item {
                    is_numbered: true,
                    is_first: number == 1,
                };
                number = number.saturating_add(1);
                Block { kind, ..block }
            } else if has("checkbox-on") {
                self.item(child, "- [x] ")
            } else if has("checkbox-off") || list.has_class("to-do-list") {
                self.item(child, "- [ ] ")
            } else {
                self.item(child, "- ")
            };
            blocks.push(block);
        }
    }

    fn item(&mut self, node: Node<'_>, marker: &str) -> Block {
        // What folds is an item of a list with something below it, as here.
        let mut nodes = Vec::new();
        for child in node.children().filter(|child| !child.has_class("checkbox")) {
            match child.name() {
                "details" => nodes.extend(child.children()),
                _ => nodes.push(child),
            }
        }
        let content = self.blocks(nodes.into_iter());
        item_of(&content, marker)
    }

    fn add_details(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        let summary = node.elements().find(|child| child.name() == "summary");
        let level = summary.and_then(folding_level);
        match (summary, level) {
            (Some(summary), Some(level)) => {
                self.add_heading(level, summary, blocks);
                let rest = node.children().filter(|child| child.name() != "summary");
                blocks.extend(self.blocks(rest));
            }
            _ => {
                let content = self.blocks(node.children());
                blocks.push(item_of(&content, "- "));
            }
        }
    }

    fn add_callout(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        let icon = node.find(|node| node.has_class("icon")).map(Node::text);
        let icon = icon.filter(|icon| !icon.trim().is_empty());
        let kind = icon.as_deref().and_then(callout_type);
        let Some(content) = node.elements().next_back() else {
            return;
        };
        let content = self.blocks(content.children());
        let (title, rest) = match content.split_first() {
            Some((first, rest)) if first.kind == Kind::Paragraph => {
                let (title, more) = first.text.split_once('\n').unwrap_or((&first.text, ""));
                let mut body = more.trim_start_matches('\n').to_owned();
                let rest = join(rest, false);
                if !body.is_empty() && !rest.is_empty() {
                    body.push_str("\n\n");
                }
                (title, body + &rest)
            }
            _ => ("", join(&content, false)),
        };
        let mut text = format!("> [!{}]", kind.unwrap_or("note"));
        let shown_icon = icon.as_deref().filter(|_| kind.is_none()).map(str::trim);
        for part in [shown_icon.unwrap_or_default(), title] {
            if !part.is_empty() {
                text.push(' ');
                text.push_str(part);
            }
        }
        if !rest.is_empty() {
            text.push('\n');
            text.push_str(&prefixed(&rest, "> "));
        }
        blocks.push(Block::new(Kind::Other, text));
    }

    fn add_bookmark(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        let part = |class: &str| {
            let part = node.find(|node| node.has_class(class));
            let mut line = Line::default();
            line.text(
                Style::default(),
                part.map(Node::text).unwrap_or_default().trim(),
            );
            line
        };
        let mut line = Line::default();
        let address = node.attribute("href").unwrap_or_default();
        self.link(
            address,
            &part("bookmark-title"),
            Style::default(),
            &mut line,
        );
        let description = part("bookmark-description");
        if !description.is_blank() {
            line.push(Style::default(), Piece::Break);
            line.push(
                Style::default(),
                Piece::Ready(description.markdown(Place::Line)),
            );
        }
        if !line.is_blank() {
            let text = prefixed(&line.markdown(Place::Paragraph), "> ");
            blocks.push(Block::new(Kind::Other, text));
        }
    }

    fn rows(&mut self, table: Node<'_>) -> Vec<Vec<String>> {
        let rows = table.walk().filter(|node| node.name() == "tr");
        let rows = rows.map(|row| {
            let cells = row.elements();
            let cells = cells.filter(|cell| matches!(cell.name(), "td" | "th"));
            cells.map(|cell| self.cell(cell)).collect()
        });
        rows.filter(|row: &Vec<String>| !row.is_empty()).collect()
    }

    /// Notion puts chosen values, people and links of a cell next to each other.
    fn cell(&mut self, cell: Node<'_>) -> String {
        let is_value = |node: Node<'_>| {
            is_choice(node) || node.has_class("user") || (node.name() == "a" && !is_hidden(node))
        };
        let mut line = Line::default();
        let mut follows_value = false;
        for child in cell.children() {
            let is_next = is_value(child);
            if follows_value && is_next {
                line.text(Style::default(), ", ");
            }
            self.inline(child, Style::default(), &mut line);
            follows_value = is_next;
        }
        line.markdown(Place::Cell)
    }

    fn inline(&mut self, node: Node<'_>, style: Style, line: &mut Line) {
        if let Some(text) = node.own_text() {
            return line.text(style, text);
        }
        if is_hidden(node) {
            return;
        }
        if self.depth >= DEEPEST {
            return line.text(style, &node.text());
        }
        let mut inner = style;
        match node.name() {
            "br" => return line.push(style, Piece::Break),
            "strong" | "b" => inner.strong = true,
            "em" | "i" => inner.emphasis = true,
            "del" | "s" | "strike" => inner.strike = true,
            "u" => inner.underline = true,
            "mark" => self.highlight(node, &mut inner),
            "code" => return line.push(style, Piece::Ready(code(&node.text()))),
            "time" => return line.text(style, node.text().trim_start_matches('@')),
            "a" => {
                let picture = node.find(|node| node.name() == "img" && !is_hidden(node));
                let address = node.attribute("href").unwrap_or_default();
                // A picture is a link to itself, which opens it in a browser.
                if let Some(picture) = picture
                    && (picture.attribute("src") == Some(address)
                        || self.source.follow(self.file, address).is_some())
                {
                    return self.inline(picture, style, line);
                }
                let mut label = Line::default();
                for child in node.children() {
                    self.inline(child, Style::default(), &mut label);
                }
                return self.link(address, &label, style, line);
            }
            "img" => {
                let address = node.attribute("src").unwrap_or_default();
                let alt = node.attribute("alt").unwrap_or_default();
                let alt = if alt == address { "" } else { alt };
                let picture = self.picture(address, alt, width(node));
                return line.push(style, Piece::Ready(picture));
            }
            "div" if node.has_class("checkbox") => {
                let mark = if node.has_class("checkbox-on") {
                    "✓"
                } else {
                    ""
                };
                return line.text(style, mark);
            }
            "span" if node.has_class("notion-text-equation-token") => {
                if let Some(latex) = latex(node) {
                    line.drop_added_break();
                    return line.push(style, Piece::Ready(formula(&latex)));
                }
            }
            "span" => {
                let underline = node.attribute("style").unwrap_or_default();
                inner.underline |= underline.contains("border-bottom:")
                    || underline.contains("text-decoration:underline");
            }
            _ => {}
        }
        if inner != style || node.name() == "mark" {
            line.drop_added_break();
        }
        let is_block = is_block(node);
        if is_block && !line.is_blank() {
            line.push(style, Piece::Break);
        }
        self.depth += 1;
        for child in node.children() {
            self.inline(child, inner, line);
        }
        self.depth -= 1;
    }

    fn highlight(&mut self, node: Node<'_>, style: &mut Style) {
        let color = node
            .classes()
            .find_map(|class| class.strip_prefix("highlight-"));
        match color.map(|color| (color, color.strip_suffix("_background"))) {
            Some((_, Some("default"))) | Some(("default", None)) => {}
            Some((_, None)) => {
                let text = node.text();
                let text: String = text.trim().chars().take(40).collect();
                self.findings.add(Finding::TextColor, text);
            }
            Some((_, Some(_))) | None => style.highlight = true,
        }
    }

    fn link(&mut self, address: &str, label: &Line, style: Style, line: &mut Line) {
        if let Some(target) = self.source.follow(self.file, address) {
            let label = match label.is_blank() {
                true => target.title.clone().unwrap_or_default(),
                false => unescaped(&label.markdown(Place::Line)),
            };
            // The address of a page in Notion says nothing here.
            let label = if label.contains("://") { "" } else { &*label };
            let link = self.link_to(target, label);
            return line.push(style, Piece::Ready(link));
        }
        let scheme = address.split_once(':').map(|(scheme, _)| scheme);
        let is_scheme = |scheme: &&str| {
            let letters = |byte: u8| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte);
            !scheme.is_empty() && scheme.bytes().all(letters)
        };
        let scheme = scheme.filter(is_scheme).map(str::to_ascii_lowercase);
        let text = label.markdown(Place::Line);
        let text = match &*scheme.unwrap_or_default() {
            "javascript" | "data" | "vbscript" | "file" | "blob" => text,
            "" => {
                if !address.is_empty() && !address.starts_with('#') {
                    self.miss(address);
                }
                text
            }
            "mailto" | "tel" if address.split_once(':').is_some_and(|(_, to)| to == text) => text,
            _ => web_link(&text, address),
        };
        line.push(style, Piece::Ready(text));
    }

    pub(crate) fn link_to(&self, target: &SourceFile, label: &str) -> String {
        self.link_at(&target.path, label)
    }

    fn link_at(&self, target: &VaultPath, label: &str) -> String {
        let label = label.replace(['|', '[', ']', '\n'], " ");
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        match self.links.link_text(target) {
            Some(text) if label.is_empty() || label == text => format!("[[{text}]]"),
            Some(text) => format!("[[{text}|{label}]]"),
            // The new folder has a name that ends a link.
            None => {
                let label = if label.is_empty() {
                    target.name()
                } else {
                    &*label
                };
                format!("[{label}]({})", self.address_of(target))
            }
        }
    }

    fn address_of(&self, target: &VaultPath) -> String {
        let path = format!("/{}/{target}", self.folder);
        utf8_percent_encode(&path, PATH).to_string()
    }

    fn picture(&mut self, address: &str, alt: &str, width: Option<u32>) -> String {
        if let Some(target) = self.source.follow(self.file, address) {
            let size = width.filter(|width| *width < FULL_WIDTH);
            let size = size.map(|width| format!("|{width}")).unwrap_or_default();
            return match self.links.link_text(&target.path) {
                Some(text) => format!("![[{text}{size}]]"),
                None => format!(
                    "![{}]({})",
                    size.trim_start_matches('|'),
                    self.address_of(&target.path)
                ),
            };
        }
        let alt = alt.replace(['[', ']', '\n'], " ");
        match address.starts_with("http://") || address.starts_with("https://") {
            true => format!("![{}]({})", alt.trim(), encoded(address)),
            false => {
                // A picture inside of the page itself is not a file.
                if !address.is_empty() && !address.starts_with("data:") {
                    self.miss(address);
                }
                alt.trim().to_owned()
            }
        }
    }

    pub(crate) fn miss(&mut self, address: &str) {
        let name = percent_encoding::percent_decode_str(address).decode_utf8_lossy();
        let name = crate::source::name_of(&name);
        let example = format!("{name} in {}", self.file.path);
        self.findings.add(Finding::MissingFile, example);
    }
}

fn add_line(line: &Line, blocks: &mut Vec<Block>) {
    if !line.is_blank() {
        let text = line.markdown(Place::Paragraph);
        blocks.push(Block::new(Kind::Paragraph, text));
    }
}

fn item_of(content: &[Block], marker: &str) -> Block {
    let indent = " ".repeat(if marker.starts_with('-') {
        2
    } else {
        marker.len()
    });
    let content = prefixed(&join(content, true), &indent);
    let text = format!(
        "{marker}{}",
        content.get(indent.len()..).unwrap_or_default()
    );
    let kind = Kind::Item {
        is_numbered: false,
        is_first: true,
    };
    Block::new(kind, text)
}

/// A table of Markdown always has a header, so the first row is it.
fn table_of(mut rows: Vec<Vec<String>>) -> Option<Block> {
    let width = rows
        .iter()
        .map(Vec::len)
        .max()
        .filter(|_| !rows.is_empty())?;
    for row in &mut rows {
        row.resize(width, String::new());
    }
    let mut lines: Vec<_> = rows
        .iter()
        .map(|row| format!("| {} |", row.join(" | ")))
        .collect();
    lines.insert(1, format!("|{}", " --- |".repeat(width)));
    Some(Block::new(Kind::Other, lines.join("\n")))
}

fn code_block(node: Node<'_>) -> Block {
    let code = node.find(|node| node.name() == "code").unwrap_or(node);
    let language = code
        .classes()
        .find_map(|class| class.strip_prefix("language-"));
    let language = language
        .map(str::to_lowercase)
        .filter(|language| language != "plain");
    let text = code.text();
    let fence = "`".repeat(longest_run(&text).max(2) + 1);
    let text = text.trim_end_matches('\n');
    let language = language.unwrap_or_default();
    Block::new(Kind::Other, format!("{fence}{language}\n{text}\n{fence}"))
}

/// The source of a formula, which Notion keeps next to what it looks like.
fn latex(node: Node<'_>) -> Option<String> {
    let annotation = node.find(|node| node.name() == "annotation")?;
    Some(annotation.text().trim().to_owned())
}

fn width(node: Node<'_>) -> Option<u32> {
    let width = node.attribute("style")?.split("width:").nth(1)?;
    let width: f32 = width.split("px").next()?.trim().parse().ok()?;
    (width >= 1.).then_some(width as u32)
}

/// The label of a link to a note is plain text.
fn unescaped(markdown: &str) -> String {
    markdown::unescape(markdown).into_owned()
}
