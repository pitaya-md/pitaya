use language::tr;
use std::fmt::Write;

use crate::{
    diagram::instead,
    page::{
        Block, Callout, DiagramKind, Inline, List, Page, Picture, Style, Table, Target, plain_text,
    },
};

/// The page as Markdown, with nothing that the page itself does not show: no destinations of links
/// to other notes, no comments, and no source of a diagram or a drawing. `address` tells where a picture is.
pub fn plain_markdown(page: &Page, address: &mut dyn FnMut(&Picture) -> String) -> String {
    let mut writer = Writer { address };
    let mut text = writer.blocks(&page.blocks);
    for (index, content) in page.footnotes.iter().enumerate() {
        let content = indented(&writer.blocks(content), "    ");
        let _ = write!(text, "\n[^{}]: {}", index + 1, content.trim_start());
    }
    text
}

struct Writer<'a> {
    address: &'a mut dyn FnMut(&Picture) -> String,
}

/// Keeps text from being read as a mark.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if "\\`*_[]<>~=|$%&#^!+-".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    let digits = escaped.len()
        - escaped
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    if digits > 0 && escaped[digits..].starts_with(['.', ')']) {
        escaped.insert(digits, '\\');
    }
    escaped
}

/// A run of backticks that is longer than each in the text.
fn fence(text: &str, shortest: usize) -> String {
    let runs = text.split(|character| character != '`').map(str::len);
    "`".repeat(shortest.max(runs.max().unwrap_or_default() + 1))
}

fn indented(text: &str, by: &str) -> String {
    let lines = text.lines().map(|line| match line {
        "" => by.trim_end().to_owned(),
        line => format!("{by}{line}"),
    });
    lines.map(|line| line + "\n").collect()
}

impl Writer<'_> {
    fn blocks(&mut self, blocks: &[Block]) -> String {
        let blocks: Vec<_> = blocks.iter().map(|block| self.block(block)).collect();
        blocks.join("\n")
    }

    /// Ends with a new line.
    fn block(&mut self, block: &Block) -> String {
        match block {
            Block::Paragraph(content) => format!("{}\n", self.inlines(content)),
            Block::Heading(heading) => {
                let marks = "#".repeat(heading.level.into());
                format!("{marks} {}\n", self.line(&heading.content))
            }
            Block::Rule => "---\n".to_owned(),
            Block::Code(code) => {
                let fence = fence(code, 3);
                format!("{fence}\n{code}\n{fence}\n")
            }
            Block::Math(source) => format!("$$\n{source}\n$$\n"),
            Block::Diagram(it) => match it.kind {
                DiagramKind::Mermaid => format!("{}\n", tr!("Mermaid diagram")),
                DiagramKind::Drawing => self.block(&instead(it)),
            },
            Block::Quote(children) => indented(&self.blocks(children), "> "),
            Block::Callout(it) => self.callout(it),
            Block::List(it) => self.list(it),
            Block::Table(it) => self.table(it),
        }
    }

    fn callout(&mut self, callout: &Callout) -> String {
        let title = self.line(&callout.title);
        let content = self.blocks(&callout.children);
        indented(&format!("[!{}] {title}\n{content}", callout.family), "> ")
    }

    fn list(&mut self, list: &List) -> String {
        let mut text = String::new();
        for (item, number) in list.items.iter().zip(list.start.unwrap_or(1)..) {
            if !list.is_tight && !text.is_empty() {
                text.push('\n');
            }
            let marker = match list.start {
                None => "- ".to_owned(),
                Some(_) => format!("{number}. "),
            };
            let children: Vec<_> = item.children.iter().map(|it| self.block(it)).collect();
            let children = children.join(if list.is_tight { "" } else { "\n" });
            let children = indented(&children, &" ".repeat(marker.len()));
            let task = match item.is_done {
                None => "",
                Some(false) => "[ ] ",
                Some(true) => "[x] ",
            };
            let _ = writeln!(text, "{marker}{task}{}", children.trim());
        }
        text
    }

    fn table(&mut self, table: &Table) -> String {
        use markdown::Alignment;
        let marks = table.alignments.iter().map(|alignment| match alignment {
            Alignment::None => "---",
            Alignment::Left => ":--",
            Alignment::Center => ":-:",
            Alignment::Right => "--:",
        });
        let marks: Vec<_> = marks.collect();
        let mut text = self.row(&table.header);
        let _ = writeln!(text, "| {} |", marks.join(" | "));
        for row in &table.rows {
            text.push_str(&self.row(row));
        }
        text
    }

    fn row(&mut self, cells: &[Vec<Inline>]) -> String {
        let cells: Vec<_> = cells.iter().map(|cell| self.line(cell)).collect();
        format!("| {} |\n", cells.join(" | "))
    }

    fn line(&mut self, content: &[Inline]) -> String {
        self.inlines(content).replace("\\\n", " ")
    }

    fn inlines(&mut self, content: &[Inline]) -> String {
        content.iter().map(|inline| self.inline(inline)).collect()
    }

    fn inline(&mut self, inline: &Inline) -> String {
        match inline {
            Inline::Text(text) => escaped(text),
            Inline::Break => "\\\n".to_owned(),
            Inline::Code(code) => {
                let fence = fence(code, 1);
                match code.starts_with('`') || code.ends_with('`') {
                    true => format!("{fence} {code} {fence}"),
                    false => format!("{fence}{code}{fence}"),
                }
            }
            Inline::Math(source) => format!("${source}$"),
            Inline::Styled(Style::Tag, content) => plain_text(content),
            Inline::Looked(_, content) => self.inlines(content),
            Inline::Styled(style, content) => {
                let (opening, closing) = match style {
                    Style::Emphasis => ("*", "*"),
                    Style::Strong => ("**", "**"),
                    Style::Strikethrough => ("~~", "~~"),
                    Style::Highlight => ("==", "=="),
                    Style::Underline => ("<u>", "</u>"),
                    Style::Subscript => ("<sub>", "</sub>"),
                    Style::Superscript => ("<sup>", "</sup>"),
                    Style::Key => ("<kbd>", "</kbd>"),
                    Style::Small => ("<small>", "</small>"),
                    Style::Tag | Style::NoteLink => ("", ""),
                };
                format!("{opening}{}{closing}", self.inlines(content))
            }
            Inline::Link(Target::Address(address), content) => {
                let address = address.replace('<', "%3C").replace('>', "%3E");
                format!("[{}](<{address}>)", self.inlines(content))
            }
            Inline::Link(Target::Heading(_), content) => self.inlines(content),
            Inline::Picture(picture) => {
                let size = match picture.size {
                    None => String::new(),
                    Some((width, None)) => format!("|{width}"),
                    Some((width, Some(height))) => format!("|{width}x{height}"),
                };
                let address = (self.address)(picture);
                format!("![{}{size}]({address})", escaped(&picture.alt))
            }
            Inline::Embed(name) => escaped(name),
            Inline::Footnote { index, .. } => format!("[^{}]", index + 1),
        }
    }
}
