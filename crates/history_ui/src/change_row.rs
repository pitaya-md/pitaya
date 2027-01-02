use std::ops::Range;

use gpui::{
    AnyElement, App, HighlightStyle, IntoElement, ParentElement, StrikethroughStyle, Styled,
    StyledText, div, px,
};
use language::tr;
use text_changes::{ChangeRow, LineKind};
use ui::{Label, LabelSize, ThemeContext, ThemeFont, Tone, rems_from_px};

const SIGN_WIDTH: f32 = 28.;
const LINE_TINT: f32 = 0.12;
const WORD_TINT: f32 = 0.26;
const STRIKE_TINT: f32 = 0.6;

/// A line of [`text_changes::Changes`], or how many are left out.
pub fn change_row(row: &ChangeRow, cx: &App) -> AnyElement {
    let (kind, text, changed) = match row {
        ChangeRow::Hidden(lines) => {
            let text = tr!(
                *lines,
                one: "{lines} line without a change",
                other: "{lines} lines without a change"
            );
            let text = Label::new(text).size(LabelSize::Small).tone(Tone::Muted);
            return div()
                .pl(rems_from_px(8. + SIGN_WIDTH))
                .pr(rems_from_px(16.))
                .py(rems_from_px(4.))
                .child(text)
                .into_any_element();
        }
        ChangeRow::Line {
            kind,
            text,
            changed,
        } => (*kind, text, changed),
    };
    let theme = cx.theme();
    let colors = &theme.colors;
    let (sign, color, sign_color) = match kind {
        LineKind::Same => ("", None, colors.text_muted),
        LineKind::Added => ("+", Some(colors.success), colors.success_text),
        LineKind::Removed => ("−", Some(colors.error), colors.error_text),
    };
    let rest = HighlightStyle {
        strikethrough: (kind == LineKind::Removed).then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(colors.error.opacity(STRIKE_TINT)),
        }),
        ..HighlightStyle::default()
    };
    let word = HighlightStyle {
        background_color: color.map(|color| color.opacity(WORD_TINT)),
        ..rest
    };
    let line = div()
        .w_full()
        .flex()
        .pl(rems_from_px(8.))
        .pr(rems_from_px(16.))
        .py(rems_from_px(3.))
        .theme_font(&theme.fonts.editor)
        .child(
            div()
                .w(rems_from_px(SIGN_WIDTH))
                .flex_none()
                .flex()
                .justify_center()
                .text_color(sign_color)
                .child(sign),
        )
        .child(div().flex_1().min_w_0().child(
            StyledText::new(text.clone()).with_highlights(marks(text.len(), changed, rest, word)),
        ));
    let line = match kind {
        LineKind::Removed => line.text_color(colors.text_secondary),
        LineKind::Same | LineKind::Added => line,
    };
    match color {
        Some(color) => line.bg(color.opacity(LINE_TINT)),
        None => line,
    }
    .into_any_element()
}

/// The whole line in parts, the changed words apart from the rest.
fn marks(
    length: usize,
    changed: &[Range<usize>],
    rest: HighlightStyle,
    word: HighlightStyle,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut marks = Vec::with_capacity(changed.len() * 2 + 1);
    let mut end = 0;
    for range in changed {
        marks.push((end..range.start, rest));
        marks.push((range.clone(), word));
        end = range.end;
    }
    marks.push((end..length, rest));
    marks.retain(|(range, _)| !range.is_empty());
    marks
}
