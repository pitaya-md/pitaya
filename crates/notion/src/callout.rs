//! The callouts of a page, as Markdown.

use html_markdown::blocks::{Block, Kind, join, prefixed};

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
