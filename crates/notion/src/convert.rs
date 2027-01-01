//! Turns a page into the Markdown of a note.

use import::{Findings, Fitted, portable};
use markdown::{PatchError, PropertyChange, Value, patch_frontmatter};
use notes_index::IncomingLinks;
use vault::VaultPath;

use crate::{
    Finding, Source,
    callout::callout,
    column::{is_choice, shown_text, words},
    database::{Collection, Database, is_collection, is_collection_title},
    links::Links,
    report::settings,
    source::SourceFile,
};
use html_markdown::{
    blocks::{
        Block, Kind, add_line, code_of, heading, item_of, join, math, prefixed, quote, table_of,
    },
    dom::{Dom, Node},
    inline::{Line, Piece, Place, Style, code, encoded, formula, web_link},
};

/// Nobody writes lists this deep. What is deeper comes as plain text.
pub(crate) const DEEPEST: usize = 64;
const LONGEST_ICON: usize = 32;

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
        links: Links { links, folder },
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
    Ok((with_properties(text, &changes)?, page.findings))
}

fn properties(dom: &Dom, file: &SourceFile) -> Vec<PropertyChange> {
    let header = dom.root().find(|node| node.has_class("page-header-icon"));
    let icon = header.map(|header| header.text().trim().to_owned());
    about(icon.as_deref(), file.title.as_deref())
}

/// Puts `changes` above `text`, which has no properties yet. A divider that starts the page would
/// open a block of properties, so it is written in another way.
pub(crate) fn with_properties(
    mut text: String,
    changes: &[PropertyChange],
) -> Result<String, PatchError> {
    if text
        .lines()
        .next()
        .is_some_and(|line| line.trim_end() == "---")
    {
        text.replace_range(..3, "***");
    }
    Ok(patch_frontmatter(&text, changes)?.apply(&text))
}

/// The icon of a page, and its title where the file cannot have it as a name. The title still finds
/// the note then.
pub(crate) fn about(icon: Option<&str>, title: Option<&str>) -> Vec<PropertyChange> {
    let mut changes = Vec::new();
    let mut set = |key: &str, value| {
        let key = key.to_owned();
        changes.push(PropertyChange::Set { key, value });
    };
    let icon = icon.filter(|icon| !icon.is_ascii() && icon.len() <= LONGEST_ICON);
    if let Some(icon) = icon {
        set("icon", Value::String(icon.to_owned()));
    }
    if let Some(title) = title.filter(|title| portable(title) != **title) {
        set("aliases", Value::List(vec![Value::String(words(title))]));
    }
    changes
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

pub(crate) struct Page<'a> {
    pub source: &'a Source,
    links: Links<'a>,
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
                blocks.extend(quote(&content));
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
                Some(latex) => blocks.push(math(&latex)),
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
                let link = self.links.to(note, &title);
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
        let title = self.line(node);
        blocks.extend(heading(level, &title));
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
        let Some(content) = node.elements().next_back() else {
            return;
        };
        let content = self.blocks(content.children());
        blocks.push(callout(icon.as_deref(), &content));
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
        self.links.to(&target.path, label)
    }

    fn picture(&mut self, address: &str, alt: &str, width: Option<u32>) -> String {
        if let Some(target) = self.source.follow(self.file, address) {
            return self.links.picture(&target.path, width);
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
        self.findings
            .add(Finding::MissingFile, missed(address, self.file));
    }
}

/// Names a file that is not there, and the page that has a link to it.
pub(crate) fn missed(address: &str, file: &SourceFile) -> String {
    let name = percent_encoding::percent_decode_str(address).decode_utf8_lossy();
    let name = crate::source::name_of(&name);
    format!("{name} in {}", file.path)
}

fn code_block(node: Node<'_>) -> Block {
    let code = node.find(|node| node.name() == "code").unwrap_or(node);
    let language = code
        .classes()
        .find_map(|class| class.strip_prefix("language-"));
    let language = language
        .map(str::to_lowercase)
        .filter(|language| language != "plain");
    code_of(&code.text(), &language.unwrap_or_default())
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
