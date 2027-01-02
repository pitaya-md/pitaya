use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ListAlignment, ListSizingBehavior, ListState,
    ParentElement, Styled, Window, div, list, prelude::FluentBuilder, px,
};
use history_ui::change_row;
use language::tr;
use memory::store::{DifferenceKind, DifferenceLine, SuggestionReview};
use text_changes::{ChangeRow, Changes, LineKind};
use ui::{Checkbox, rems_from_px};

/// Unchanged lines that stay around a hunk.
const CONTEXT: usize = 3;
const OVERDRAW: f32 = 400.;
/// How much of a hunk that stays out is seen.
const LEFT_OUT: f32 = 0.4;

type SetAccepted = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    /// Starts the hunk with this number.
    Hunk(usize),
    Line {
        hunk: Option<usize>,
        row: ChangeRow,
    },
}

/// What a suggestion changes, with a choice for each hunk. Whoever shows it keeps it, so that it
/// stays scrolled.
pub(crate) struct HunkList {
    rows: Rc<[Row]>,
    state: ListState,
}

fn same(lines: &[DifferenceLine]) -> impl Iterator<Item = Row> {
    let rows = lines.iter().map(|line| ChangeRow::Line {
        kind: LineKind::Same,
        text: line.text.trim_end_matches(['\r', '\n']).to_owned().into(),
        changed: Vec::new(),
    });
    rows.map(|row| Row::Line { hunk: None, row })
}

/// The unchanged lines between two hunks, or before the first or after the last one.
fn between(lines: &[DifferenceLine], is_first: bool, is_last: bool) -> Vec<Row> {
    let start = if is_first { 0 } else { CONTEXT };
    let end = if is_last { 0 } else { CONTEXT };
    let hidden = lines.len().saturating_sub(start + end);
    if hidden == 0 {
        return same(lines).collect();
    }
    let hidden_row = Row::Line {
        hunk: None,
        row: ChangeRow::Hidden(hidden),
    };
    same(&lines[..start])
        .chain([hidden_row])
        .chain(same(&lines[start + hidden..]))
        .collect()
}

fn rows(review: &SuggestionReview) -> Vec<Row> {
    let (lines, hunks) = (review.lines(), review.hunks());
    let mut rows = Vec::new();
    let mut shown = 0;
    for (index, hunk) in hunks.iter().enumerate() {
        rows.extend(between(&lines[shown..hunk.lines.start], index == 0, false));
        if hunks.len() > 1 {
            rows.push(Row::Hunk(index));
        }
        let text = |kind| {
            let lines = lines[hunk.lines.clone()].iter();
            let lines = lines.filter(|line| line.kind == kind);
            lines.map(|line| line.text.as_str()).collect::<String>()
        };
        let changes =
            Changes::between(&text(DifferenceKind::Removed), &text(DifferenceKind::Added));
        rows.extend(changes.rows.into_iter().map(|row| Row::Line {
            hunk: Some(index),
            row,
        }));
        shown = hunk.lines.end;
    }
    rows.extend(between(&lines[shown..], hunks.is_empty(), true));
    rows
}

impl HunkList {
    pub fn new(review: &SuggestionReview) -> Self {
        let rows: Rc<[_]> = rows(review).into();
        let state = ListState::new(rows.len(), ListAlignment::Top, px(OVERDRAW));
        Self { rows, state }
    }

    /// Without `set_accepted` it only shows.
    pub fn view(&self, review: &SuggestionReview, set_accepted: Option<SetAccepted>) -> AnyElement {
        let rows = Rc::clone(&self.rows);
        let accepted: Vec<_> = review.hunks().iter().map(|hunk| hunk.is_accepted).collect();
        let list = list(self.state.clone(), move |index, _, cx| match &rows[index] {
            Row::Hunk(hunk) => match &set_accepted {
                Some(set_accepted) => choice(*hunk, &accepted, set_accepted),
                None => div().h(rems_from_px(8.)).into_any_element(),
            },
            Row::Line { hunk, row } => {
                let is_left_out = hunk.is_some_and(|hunk| !accepted[hunk]);
                div()
                    .w_full()
                    .when(is_left_out, |line| line.opacity(LEFT_OUT))
                    .child(change_row(row, cx))
                    .into_any_element()
            }
        });
        div()
            .w_full()
            .min_h_0()
            .max_h_full()
            .flex()
            .flex_col()
            .child(
                list.with_sizing_behavior(ListSizingBehavior::Infer)
                    .min_h_0()
                    .py(rems_from_px(8.)),
            )
            .into_any_element()
    }
}

fn choice(hunk: usize, accepted: &[bool], set_accepted: &SetAccepted) -> AnyElement {
    let label = tr!(
        "Change {number} of {all}",
        number = hunk + 1,
        all = accepted.len()
    );
    let set_accepted = Rc::clone(set_accepted);
    div()
        .debug_selector(|| format!("agents.hunk-{hunk}"))
        .flex()
        .px(rems_from_px(12.))
        .pt(rems_from_px(12.))
        .pb(rems_from_px(6.))
        .child(
            Checkbox::new(("hunk", hunk), label, accepted[hunk]).on_toggle(
                move |is_accepted, window, cx| set_accepted(hunk, is_accepted, window, cx),
            ),
        )
        .into_any_element()
}
