use crate::{
    blocks::{Block, Kind, add_line, code_of, heading, item_of, join, quote, table_of},
    dom::{Dom, Node},
    inline::{Line, Piece, Place, Style, code, encoded, web_link},
};

/// Elements deeper than this become plain text.
const DEEPEST: usize = 64;

/// What an app adds to the elements of a web page.
pub trait Page {
    /// Whether each `div` with text is a line, as in an editor, and one without any is an empty line.
    const HAS_LINES: bool;

    /// Reads an element as blocks. `None` leaves it to the rules of any page.
    fn blocks(&mut self, _: Node<'_>) -> Option<Vec<Block>> {
        None
    }

    /// Reads an element inside of a line, as Markdown that is ready.
    fn inline(&mut self, _: Node<'_>) -> Option<String> {
        None
    }

    /// The formatting of an element, which has `style` from what is around it and from its name.
    fn style(&mut self, _: Node<'_>, style: Style) -> Style {
        style
    }

    /// Whether the item of a list is done, when it has a checkbox.
    fn is_done(&mut self, _: Node<'_>) -> Option<bool> {
        None
    }
}

struct AnyPage;

impl Page for AnyPage {
    const HAS_LINES: bool = false;
}

/// The checkbox of a task at the start of a line.
pub fn checkbox(is_done: bool) -> &'static str {
    if is_done { "[x] " } else { "[ ] " }
}

/// Reads any web page, as the words that it shows. Pictures and links that name other files of the
/// page become text, because those files do not come along.
pub fn markdown_of(html: &[u8]) -> String {
    markdown_with(html, &mut AnyPage)
}

/// Reads a page that an app made.
pub fn markdown_with(html: &[u8], page: &mut impl Page) -> String {
    let dom = Dom::parse(html);
    let root = dom.root();
    let body = root.find(|node| node.name() == "body").unwrap_or(root);
    let mut reader = Reader {
        page,
        depth: 0,
        is_item: false,
    };
    join(&reader.blocks(body.children()), false)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_block(node: Node<'_>) -> bool {
    matches!(
        node.name(),
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "ul"
    )
}

fn is_hidden(node: Node<'_>) -> bool {
    matches!(
        node.name(),
        "head" | "noscript" | "script" | "select" | "style" | "svg" | "template" | "title"
    ) || node.attribute("hidden").is_some()
}

fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// The text of a block. Spaces and line breaks of the page count as one space.
struct Words {
    line: Line,
    ends_with_space: bool,
}

impl Default for Words {
    fn default() -> Self {
        Self {
            line: Line::default(),
            ends_with_space: true,
        }
    }
}

impl Words {
    fn text(&mut self, style: Style, text: &str) {
        let mut shown = String::with_capacity(text.len());
        for character in text.chars() {
            // A space that does not break is a character of its own.
            let is_space = character.is_ascii_whitespace();
            if !(is_space && self.ends_with_space) {
                shown.push(if is_space { ' ' } else { character });
            }
            self.ends_with_space = is_space;
        }
        self.line.text(style, &shown);
    }

    fn push(&mut self, style: Style, piece: Piece) {
        self.ends_with_space = match &piece {
            Piece::Break => true,
            Piece::Ready(text) => text.ends_with(' '),
            Piece::Text(_) => false,
        };
        self.line.push(style, piece);
    }
}

struct Reader<'p, P> {
    page: &'p mut P,
    depth: usize,
    /// Whether the blocks go into the item of a list, which has the checkbox of its first line.
    is_item: bool,
}

impl<P: Page> Reader<'_, P> {
    fn blocks<'n>(&mut self, nodes: impl Iterator<Item = Node<'n>>) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut words = Words::default();
        let mut ends_line = false;
        for node in nodes.filter(|node| !is_hidden(*node)) {
            if let Some(own) = self.page.blocks(node) {
                self.add_words(&mut words, &mut blocks);
                blocks.extend(own);
                continue;
            }
            // A link or another inline element can have blocks in it.
            let has_blocks = node.elements().any(|node| node.walk().any(is_block));
            if P::HAS_LINES && node.name() == "div" && !has_blocks && self.depth < DEEPEST {
                let mut line = Words::default();
                let style = self.page.style(node, Style::default());
                self.inline_children(node, style, &mut line);
                if line.line.is_blank() {
                    self.add_words(&mut words, &mut blocks);
                    continue;
                }
                if !words.line.is_blank() {
                    words.push(Style::default(), Piece::Break);
                }
                words.line.append(line.line);
                ends_line = true;
            } else if is_block(node) || has_blocks {
                self.add_words(&mut words, &mut blocks);
                self.depth += 1;
                if self.depth > DEEPEST {
                    words.text(Style::default(), &node.text());
                } else {
                    self.add_block(node, &mut blocks);
                }
                self.depth -= 1;
            } else {
                let is_space = node.own_text().is_some_and(|text| text.trim().is_empty());
                if std::mem::take(&mut ends_line) && !words.line.is_blank() {
                    if is_space {
                        ends_line = true;
                        continue;
                    }
                    words.push(Style::default(), Piece::Break);
                }
                self.inline(node, Style::default(), &mut words);
            }
        }
        self.add_words(&mut words, &mut blocks);
        blocks
    }

    /// Ends a paragraph. In an editor, the lines of it that have a checkbox are items of a list.
    fn add_words(&mut self, words: &mut Words, blocks: &mut Vec<Block>) {
        let line = std::mem::take(words).line;
        if !P::HAS_LINES || self.is_item {
            return add_line(&line, blocks);
        }
        let text = line.markdown(Place::Paragraph);
        let has_checkbox = |line: &str| {
            let boxes = [false, true].map(checkbox);
            boxes.iter().any(|mark| line.starts_with(mark.trim_end()))
        };
        for lines in text
            .split('\n')
            .collect::<Vec<_>>()
            .chunk_by(|line, next| !has_checkbox(line) && !has_checkbox(next))
        {
            let text = lines.join("\n");
            let text = text.trim_matches('\n');
            if has_checkbox(text) {
                let content = Block::new(Kind::Paragraph, text.to_owned());
                blocks.push(item_of(&[content], "- "));
            } else if !text.is_empty() {
                blocks.push(Block::new(Kind::Paragraph, text.to_owned()));
            }
        }
    }

    fn add_block(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        match node.name() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = node.name()[1..].parse().unwrap_or(1);
                blocks.extend(heading(level, &self.line(node)));
            }
            "ul" | "ol" => self.add_list(node, blocks),
            "li" => {
                let content = self.item(node);
                blocks.push(item_of(&content, "- "));
            }
            "blockquote" => {
                let is_item = std::mem::take(&mut self.is_item);
                blocks.extend(quote(&self.blocks(node.children())));
                self.is_item = is_item;
            }
            "pre" => {
                let code = node.find(|node| node.name() == "code").unwrap_or(node);
                let mut classes = code.classes();
                let language = classes.find_map(|class| class.strip_prefix("language-"));
                blocks.push(code_of(&node.text(), language.unwrap_or_default()));
            }
            "hr" => blocks.push(Block::new(Kind::Other, "---".to_owned())),
            "table" => {
                let rows: Vec<Vec<_>> = rows_of(node).map(|row| cells_of(row).collect()).collect();
                // A page can put a table around its text only to place it.
                if rows.iter().all(|cells| cells.len() < 2) {
                    for cell in rows.into_iter().flatten() {
                        blocks.extend(self.blocks(cell.children()));
                    }
                    return;
                }
                let rows = rows.into_iter().filter(|cells| !cells.is_empty());
                let rows = rows.map(|cells| {
                    let cells = cells.into_iter();
                    let cells = cells.map(|cell| self.line(cell).markdown(Place::Cell));
                    cells.collect()
                });
                blocks.extend(table_of(rows.collect()));
            }
            _ => blocks.extend(self.blocks(node.children())),
        }
    }

    fn add_list(&mut self, list: Node<'_>, blocks: &mut Vec<Block>) {
        let is_numbered = list.name() == "ol";
        let start = list.attribute("start").and_then(|start| start.parse().ok());
        let mut number: u32 = start.unwrap_or(1);
        let mut items: Vec<Vec<Block>> = Vec::new();
        for child in list.elements().filter(|child| !is_hidden(*child)) {
            match (child.name(), items.last_mut()) {
                ("li", _) => items.push(self.item(child)),
                // Some apps put the list below an item right after it.
                ("ul" | "ol", Some(item)) => {
                    item.extend(self.blocks(std::iter::once(child)));
                }
                _ => {
                    add_items(&mut items, is_numbered, &mut number, blocks);
                    blocks.extend(self.blocks(std::iter::once(child)));
                }
            }
        }
        add_items(&mut items, is_numbered, &mut number, blocks);
    }

    fn item(&mut self, node: Node<'_>) -> Vec<Block> {
        let is_item = std::mem::replace(&mut self.is_item, true);
        let mut content = self.blocks(node.children());
        self.is_item = is_item;
        if let Some(is_done) = self.page.is_done(node) {
            let mark = checkbox(is_done);
            match content.first_mut() {
                Some(first) if first.kind == Kind::Paragraph => first.text.insert_str(0, mark),
                _ => content.insert(0, Block::new(Kind::Paragraph, mark.trim_end().to_owned())),
            }
        }
        content
    }

    fn line(&mut self, node: Node<'_>) -> Line {
        let mut words = Words::default();
        self.inline_children(node, Style::default(), &mut words);
        words.line
    }

    fn inline_children(&mut self, node: Node<'_>, style: Style, words: &mut Words) {
        self.depth += 1;
        for child in node.children() {
            self.inline(child, style, words);
        }
        self.depth -= 1;
    }

    fn inline(&mut self, node: Node<'_>, style: Style, words: &mut Words) {
        if let Some(text) = node.own_text() {
            return words.text(style, text);
        }
        if is_hidden(node) {
            return;
        }
        if self.depth >= DEEPEST {
            return words.text(style, &node.text());
        }
        if let Some(text) = self.page.inline(node) {
            // The box of a task is not a part of the words around it.
            let is_box = [true, false].map(checkbox).contains(&&*text);
            let style = if is_box { Style::default() } else { style };
            return words.push(style, Piece::Ready(text));
        }
        let mut inner = style;
        match node.name() {
            "br" => return words.push(style, Piece::Break),
            "strong" | "b" => inner.strong = true,
            "em" | "i" => inner.emphasis = true,
            "del" | "s" | "strike" => inner.strike = true,
            "u" | "ins" => inner.underline = true,
            "mark" => inner.highlight = true,
            "code" | "kbd" | "samp" | "tt" => {
                return words.push(style, Piece::Ready(code(&node.text())));
            }
            "a" => {
                let address = node.attribute("href").unwrap_or_default().trim();
                let is_kept = is_web(address) || address.starts_with("mailto:");
                let label = self.line(node).markdown(Place::Line);
                // An anchor inside of the page, or a picture without a file.
                if is_kept && !label.is_empty() {
                    return words.push(style, Piece::Ready(web_link(&label, address)));
                }
            }
            "img" => {
                let address = node.attribute("src").unwrap_or_default().trim();
                let alt = one_line(node.attribute("alt").unwrap_or_default());
                if is_web(address) {
                    let alt = alt.replace(['[', ']'], " ");
                    let picture = format!("![{}]({})", alt.trim(), encoded(address));
                    return words.push(style, Piece::Ready(picture));
                }
                return words.text(style, &alt);
            }
            "input" => {
                let is_box = node.attribute("type") == Some("checkbox");
                let is_on = node.attribute("checked").is_some();
                if is_box {
                    words.push(style, Piece::Ready(checkbox(is_on).to_owned()));
                }
                return;
            }
            _ => {}
        }
        if is_block(node) && !words.line.is_blank() {
            words.push(style, Piece::Break);
        }
        let inner = self.page.style(node, inner);
        self.inline_children(node, inner, words);
    }
}

fn add_items(
    items: &mut Vec<Vec<Block>>,
    is_numbered: bool,
    number: &mut u32,
    blocks: &mut Vec<Block>,
) {
    for content in items.drain(..) {
        if !is_numbered {
            blocks.push(item_of(&content, "- "));
            continue;
        }
        let kind = Kind::Item {
            is_numbered,
            is_first: *number == 1,
        };
        let text = item_of(&content, &format!("{number}. ")).text;
        blocks.push(Block::new(kind, text));
        *number = number.saturating_add(1);
    }
}

/// The rows of a table, without those of a table in one of its cells.
fn rows_of(table: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    table.elements().flat_map(|part| {
        let is_row = part.name() == "tr";
        let rows = part
            .elements()
            .filter(move |row| !is_row && row.name() == "tr");
        is_row.then_some(part).into_iter().chain(rows)
    })
}

fn cells_of(row: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let cells = row.elements();
    cells.filter(|cell| matches!(cell.name(), "td" | "th"))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_page_keeps_its_words_and_their_structure() {
        let html = r##"<!doctype html><html><head><title> Trip
            plan </title><style>p { color: red }</style></head><body>
            <nav><a href="#top">Top</a></nav>
            <h1>Trip   <em>plan</em></h1>
            <p>Take the <strong>early </strong>train &amp; a <a href="https://example.com/a(b)">map</a>,
            5 * 3 is not *bold*.<br>Then walk.</p>
            <script>alert("no")</script>
            <ul><li>Boots<ol><li>Left</li><li>Right</li></ol></li>
            <li><input type="checkbox" checked> Water</li></ul>
            <pre><code class="language-rust">fn main() {
    run();
}</code></pre>
            <blockquote><p>One</p><p>Two</p></blockquote>
            <table><tr><th>Day</th><th>Place</th></tr><tr><td>1</td><td>A | B</td></tr></table>
            <img src="photo.png" alt="The lake"><img src="https://example.com/p.png" alt="Hut">
            <a href="https://example.com"><div>Card</div></a>
            </body></html>"##;
        let markdown = r"Top

# Trip *plan*

Take the **early** train & a [map](https://example.com/a%28b%29), 5 * 3 is not \*bold\*.
Then walk.

- Boots
  1. Left
  2. Right
- [x] Water

```rust
fn main() {
    run();
}
```

> One
>
> Two

| Day | Place |
| --- | --- |
| 1 | A \| B |

The lake![Hut](https://example.com/p.png)

Card";
        assert_eq!(markdown_of(html.as_bytes()), markdown);
    }

    #[test]
    fn a_page_as_deep_as_it_likes_is_read() {
        let html = format!("{}deep{}", "<div>".repeat(2_000), "</div>".repeat(2_000));
        assert_eq!(markdown_of(html.as_bytes()), "deep");
    }
}
