use crate::{
    blocks::{Block, Kind, add_line, code_of, heading, item_of, join, quote, table_of},
    dom::{Dom, Node},
    inline::{Line, Piece, Place, Style, code, encoded, web_link},
};

/// Elements deeper than this become plain text.
const DEEPEST: usize = 64;

/// Reads any web page, as the words that it shows. Pictures and links that name other files of the
/// page become text, because those files do not come along.
pub fn markdown_of(html: &[u8]) -> String {
    let dom = Dom::parse(html);
    let root = dom.root();
    let body = root.find(|node| node.name() == "body").unwrap_or(root);
    join(&Reader { depth: 0 }.blocks(body.children()), false)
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
        self.ends_with_space = piece == Piece::Break;
        self.line.push(style, piece);
    }
}

struct Reader {
    depth: usize,
}

impl Reader {
    fn blocks<'n>(&mut self, nodes: impl Iterator<Item = Node<'n>>) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut words = Words::default();
        for node in nodes.filter(|node| !is_hidden(*node)) {
            // A link or another inline element can have blocks in it.
            let has_blocks = || !is_block(node) && node.walk().any(is_block);
            if is_block(node) || has_blocks() {
                add_line(&std::mem::take(&mut words).line, &mut blocks);
                self.depth += 1;
                if self.depth > DEEPEST {
                    words.text(Style::default(), &node.text());
                } else {
                    self.add_block(node, &mut blocks);
                }
                self.depth -= 1;
            } else {
                self.inline(node, Style::default(), &mut words);
            }
        }
        add_line(&words.line, &mut blocks);
        blocks
    }

    fn add_block(&mut self, node: Node<'_>, blocks: &mut Vec<Block>) {
        match node.name() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = node.name()[1..].parse().unwrap_or(1);
                blocks.extend(heading(level, &self.line(node)));
            }
            "ul" | "ol" => self.add_list(node, blocks),
            "li" => blocks.push(self.item(node, "- ")),
            "blockquote" => blocks.extend(quote(&self.blocks(node.children()))),
            "pre" => {
                let code = node.find(|node| node.name() == "code").unwrap_or(node);
                let mut classes = code.classes();
                let language = classes.find_map(|class| class.strip_prefix("language-"));
                blocks.push(code_of(&node.text(), language.unwrap_or_default()));
            }
            "hr" => blocks.push(Block::new(Kind::Other, "---".to_owned())),
            "table" => {
                let rows = node.walk().filter(|node| node.name() == "tr");
                let rows = rows.map(|row| {
                    let cells = row.elements();
                    let cells = cells.filter(|cell| matches!(cell.name(), "td" | "th"));
                    let cells = cells.map(|cell| self.line(cell).markdown(Place::Cell));
                    cells.collect::<Vec<_>>()
                });
                blocks.extend(table_of(rows.filter(|row| !row.is_empty()).collect()));
            }
            _ => blocks.extend(self.blocks(node.children())),
        }
    }

    fn add_list(&mut self, list: Node<'_>, blocks: &mut Vec<Block>) {
        let is_numbered = list.name() == "ol";
        let start = list.attribute("start").and_then(|start| start.parse().ok());
        let mut number: u32 = start.unwrap_or(1);
        for child in list.elements().filter(|child| !is_hidden(*child)) {
            if child.name() != "li" {
                blocks.extend(self.blocks(std::iter::once(child)));
                continue;
            }
            if !is_numbered {
                blocks.push(self.item(child, "- "));
                continue;
            }
            let kind = Kind::Item {
                is_numbered,
                is_first: number == 1,
            };
            let text = self.item(child, &format!("{number}. ")).text;
            blocks.push(Block::new(kind, text));
            number = number.saturating_add(1);
        }
    }

    fn item(&mut self, node: Node<'_>, marker: &str) -> Block {
        item_of(&self.blocks(node.children()), marker)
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
                let mark = if is_on { "[x] " } else { "[ ] " };
                if is_box {
                    words.push(style, Piece::Ready(mark.to_owned()));
                    words.ends_with_space = true;
                }
                return;
            }
            _ => {}
        }
        if is_block(node) && !words.line.is_blank() {
            words.push(style, Piece::Break);
        }
        self.inline_children(node, inner, words);
    }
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
