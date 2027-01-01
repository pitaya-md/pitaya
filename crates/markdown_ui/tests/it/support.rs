use css::ColorScheme;
use editor::{
    Buffer, DecorationKind, DecorationRef, DecorationSet, LineStyle, Replacement, Selection,
    Selections, Widget,
};
use gpui::{ElementId, Refineable, TestAppContext, TextStyle};
use markdown_ui::{MarkdownStyle, Preview, PreviewContext};
use std::sync::Arc;
use theme::Theme;

pub fn style(theme: &Theme) -> Arc<MarkdownStyle> {
    TestAppContext::single().update(|cx| Arc::new(MarkdownStyle::new(theme, cx)))
}

pub fn context() -> PreviewContext {
    PreviewContext::new(style(Theme::builtin(ColorScheme::Light)), |_| None)
}

pub fn preview(source: &str) -> Preview {
    Preview::new(&Buffer::new(source).snapshot(), context()).unwrap()
}

/// Reads `‸` as the caret and `‹` as the fixed end of a selection.
pub fn parse_selection(marked: &str) -> (String, Option<Selection>) {
    let mut text = String::new();
    let mut anchor = None;
    let mut head = None;
    for character in marked.chars() {
        match character {
            '‸' => head = Some(text.len()),
            '‹' => anchor = Some(text.len()),
            _ => text.push(character),
        }
    }
    let selection = head.map(|head| Selection::new(anchor.unwrap_or(head), head));
    (text, selection)
}

/// The opposite of [`parse_selection`].
pub fn mark(text: &str, selections: &Selections) -> String {
    let mut marked = text.to_owned();
    let selections: Vec<_> = selections.iter().collect();
    for selection in selections.iter().rev() {
        if !selection.is_caret() {
            let range = selection.range();
            let (first, last) = if selection.is_reversed() {
                ('‸', '‹')
            } else {
                ('‹', '‸')
            };
            marked.insert(range.end, last);
            marked.insert(range.start, first);
        } else {
            marked.insert(selection.head, '‸');
        }
    }
    marked
}

/// What a note reads like with a selection: hidden text is left out, and `{name}` stands for a
/// widget. Without a selection nothing is revealed.
pub fn shown(marked: &str) -> String {
    let (source, selection) = parse_selection(marked);
    let preview = preview(&source);
    shown_in(
        &source,
        preview.decorations(),
        selection.map(Selections::single),
    )
}

pub fn shown_in(source: &str, set: &DecorationSet, selections: Option<Selections>) -> String {
    let active: Vec<DecorationRef> = match &selections {
        Some(selections) => set.active(0..source.len(), selections).collect(),
        None => set.iter().collect(),
    };
    let name = |widget: &Widget| {
        let ElementId::NamedInteger(name, _) = widget.key() else {
            panic!("unnamed widget");
        };
        if name == "space" {
            return String::new();
        }
        let kind = ["image", "note", "callout", "fold", "bullet", "copy"]
            .into_iter()
            .find(|kind| name.starts_with(&format!("{kind} ")));
        format!("{{{}}}", kind.unwrap_or(name))
    };
    let mut pieces = active
        .iter()
        .filter_map(|decoration| {
            let shown = match decoration.kind() {
                DecorationKind::Replace(Replacement::Hidden | Replacement::Gap) => String::new(),
                DecorationKind::Replace(Replacement::Indent) => " ".to_owned(),
                DecorationKind::Replace(
                    Replacement::Inline(widget) | Replacement::Block(widget),
                )
                | DecorationKind::Inline { widget, .. } => name(widget),
                _ => return None,
            };
            Some((decoration.range(), shown))
        })
        .collect::<Vec<_>>();
    pieces.sort_by_key(|(range, _)| (range.start, !range.is_empty()));
    let mut text = String::new();
    let mut offset = 0;
    for (range, shown) in pieces {
        if range.start >= offset {
            text.push_str(&source[offset..range.start]);
            text.push_str(&shown);
        }
        offset = offset.max(range.end);
    }
    text.push_str(&source[offset..]);
    text
}

pub fn look_in(preview: &Preview, source: &str, needle: &str) -> TextStyle {
    let start = source.find(needle).unwrap();
    let range = start..start + needle.len();
    let mut style = TextStyle::default();
    for line in line_styles(preview, source, needle) {
        style.refine(&line.text);
    }
    for decoration in preview.decorations().touching(range.clone()) {
        if let DecorationKind::Mark(mark) = decoration.kind()
            && decoration.range().start <= range.start
            && range.end <= decoration.range().end
        {
            style.refine(&mark.text);
        }
    }
    style
}

/// The boxes around the line with the first occurrence of `needle`, from the outside in.
pub fn line_styles(preview: &Preview, source: &str, needle: &str) -> Vec<Arc<LineStyle>> {
    let start = source.find(needle).unwrap();
    let line = source[..start].rfind('\n').map_or(0, |index| index + 1);
    preview
        .decorations()
        .touching(line..line)
        .filter(|decoration| decoration.range().start == line)
        .filter_map(|decoration| match decoration.kind() {
            DecorationKind::Line(style) => Some(style.clone()),
            _ => None,
        })
        .collect()
}
