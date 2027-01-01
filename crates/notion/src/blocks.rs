//! The blocks of a note, as Markdown.

use crate::inline::{Line, Place, longest_run};

pub(crate) struct Block {
    pub text: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Paragraph,
    Item {
        is_numbered: bool,
        /// Whether a list can begin with it right after a line of text.
        is_first: bool,
    },
    Other,
}

impl Block {
    pub(crate) fn new(kind: Kind, text: String) -> Self {
        Self { text, kind }
    }
}

/// Puts blocks below each other. Inside an item of a list, the next list needs no empty line.
pub(crate) fn join(blocks: &[Block], is_item: bool) -> String {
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

pub(crate) fn prefixed(text: &str, prefix: &str) -> String {
    let lines = text.split('\n').map(|line| match line {
        "" => prefix.trim_end().to_owned(),
        line => format!("{prefix}{line}"),
    });
    lines.collect::<Vec<_>>().join("\n")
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

pub(crate) fn add_line(line: &Line, blocks: &mut Vec<Block>) {
    if !line.is_blank() {
        let text = line.markdown(Place::Paragraph);
        blocks.push(Block::new(Kind::Paragraph, text));
    }
}

pub(crate) fn item_of(content: &[Block], marker: &str) -> Block {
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
pub(crate) fn table_of(mut rows: Vec<Vec<String>>) -> Option<Block> {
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

pub(crate) fn heading(level: usize, title: &Line) -> Option<Block> {
    let text = title.markdown(Place::Line);
    let text = (!text.is_empty()).then(|| format!("{} {text}", "#".repeat(level)));
    text.map(|text| Block::new(Kind::Other, text))
}

pub(crate) fn quote(content: &[Block]) -> Option<Block> {
    let text = prefixed(&join(content, false), "> ");
    (!content.is_empty()).then(|| Block::new(Kind::Other, text))
}

pub(crate) fn code_of(text: &str, language: &str) -> Block {
    let fence = "`".repeat(longest_run(text).max(2) + 1);
    let text = text.trim_end_matches('\n');
    Block::new(Kind::Other, format!("{fence}{language}\n{text}\n{fence}"))
}

pub(crate) fn math(latex: &str) -> Block {
    let lines = latex
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty());
    let lines = lines.collect::<Vec<_>>().join("\n");
    Block::new(Kind::Other, format!("$$\n{lines}\n$$"))
}

/// A callout begins with its title, so the first line of `content` is that.
pub(crate) fn callout(icon: Option<&str>, content: &[Block]) -> Block {
    let kind = icon.and_then(callout_type);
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
        _ => ("", join(content, false)),
    };
    let mut text = format!("> [!{}]", kind.unwrap_or("note"));
    let shown_icon = icon.filter(|_| kind.is_none()).map(str::trim);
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
    Block::new(Kind::Other, text)
}
