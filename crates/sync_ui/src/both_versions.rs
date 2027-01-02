//! The two texts of a note that changed in two places, each with its own words marked.

use std::rc::Rc;

use gpui::{
    AnyElement, App, HighlightStyle, InteractiveElement, IntoElement, ListAlignment, ListState,
    ParentElement, StatefulInteractiveElement, Styled, StyledText, div, list, px,
};
use language::tr;
use text_changes::{ChangeRow, Changes, LineKind};
use ui::{Label, LabelSize, ThemeContext, Tone, rems_from_px};

const TALLEST: f32 = 360.;
const OVERDRAW: f32 = 400.;
/// From here on only the lines in sight are drawn.
const MOST_AT_ONCE: usize = 200;
const TINT: f32 = 0.2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Mine,
    Theirs,
}

pub(crate) struct Versions {
    pub(crate) mine: Version,
    pub(crate) theirs: Version,
}

impl Versions {
    /// `changes` leads from the text on this computer to the other one.
    pub(crate) fn new(changes: &Changes) -> Self {
        Self {
            mine: Version::new(changes, Side::Mine),
            theirs: Version::new(changes, Side::Theirs),
        }
    }
}

/// One of the texts. Whoever shows it keeps it, so that it stays scrolled.
pub(crate) struct Version {
    side: Side,
    rows: Rc<[ChangeRow]>,
    state: ListState,
}

impl Version {
    fn new(changes: &Changes, side: Side) -> Self {
        let other = match side {
            Side::Mine => LineKind::Added,
            Side::Theirs => LineKind::Removed,
        };
        let is_here =
            |row: &&ChangeRow| !matches!(row, ChangeRow::Line { kind, .. } if *kind == other);
        let rows: Rc<[_]> = changes.rows.iter().filter(is_here).cloned().collect();
        let state = ListState::new(rows.len(), ListAlignment::Top, px(OVERDRAW));
        Self { side, rows, state }
    }

    /// As tall as its text, up to a height from which it scrolls. `id` tells the versions apart.
    pub(crate) fn view(&self, id: &'static str, cx: &App) -> AnyElement {
        if self.rows.is_empty() {
            return Label::new(tr!("Both versions have the same text."))
                .tone(Tone::Muted)
                .into_any_element();
        }
        if self.rows.len() > MOST_AT_ONCE {
            let (rows, side) = (self.rows.clone(), self.side);
            return list(self.state.clone(), move |index, _, cx| {
                line(&rows[index], side, cx)
            })
            .w_full()
            .h(rems_from_px(TALLEST))
            .into_any_element();
        }
        div()
            .id(id)
            .w_full()
            .max_h(rems_from_px(TALLEST))
            .overflow_y_scroll()
            .children(self.rows.iter().map(|row| line(row, self.side, cx)))
            .into_any_element()
    }
}

fn line(row: &ChangeRow, side: Side, cx: &App) -> AnyElement {
    let (kind, text, changed) = match row {
        ChangeRow::Hidden(lines) => {
            let text = match lines {
                1 => tr!("1 line without a change").to_string(),
                lines => tr!("{lines} lines without a change"),
            };
            return div()
                .py(rems_from_px(4.))
                .child(Label::new(text).size(LabelSize::Small).tone(Tone::Muted))
                .into_any_element();
        }
        ChangeRow::Line {
            kind,
            text,
            changed,
        } => (*kind, text, changed),
    };
    let colors = &cx.theme().colors;
    let mark = match side {
        Side::Mine => colors.success,
        Side::Theirs => colors.error,
    };
    let mark = HighlightStyle {
        background_color: Some(mark.opacity(TINT)),
        ..HighlightStyle::default()
    };
    let is_new = kind != LineKind::Same && changed.is_empty();
    let whole = is_new.then_some(0..text.len());
    let words = changed.iter().cloned().chain(whole);
    let words = words.filter(|range| !range.is_empty());
    let marks: Vec<_> = words.map(|range| (range, mark)).collect();
    div()
        .w_full()
        .min_h(rems_from_px(22.))
        .child(StyledText::new(text.clone()).with_highlights(marks))
        .into_any_element()
}
