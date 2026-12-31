use std::rc::Rc;

use gpui::{Context, Div, InteractiveElement, ParentElement, Window, div, prelude::FluentBuilder};
use vault::VaultPath;
use workspace::actions::{MoveToTrash, OpenToSide, Rename};

use crate::{NextCell, NextRow, OpenRow, PreviousCell, PreviousRow, page::DatabasePage};

pub(crate) const CELL_CONTEXT: &str = "DatabaseCell";

/// Where an arrow key leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
    Left,
    Right,
}

impl DatabasePage {
    /// A place that the arrow keys come to and go on from. The view has one that is the target,
    /// where the focus arrives.
    pub(crate) fn cell(
        &self,
        is_target: bool,
        go: impl Fn(&mut Self, Step, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let go = Rc::new(go);
        let [up, down, left, right] = [(); 4].map(|()| go.clone());
        div()
            .key_context(CELL_CONTEXT)
            .on_action(cx.listener(move |this, _: &PreviousRow, window, cx| {
                up(this, Step::Up, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &NextRow, window, cx| {
                down(this, Step::Down, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &PreviousCell, window, cx| {
                left(this, Step::Left, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &NextCell, window, cx| {
                right(this, Step::Right, window, cx);
            }))
            .when(is_target, |cell| cell.child(div().track_focus(&self.entry)))
    }

    /// Lets the commands for files work on a row, and not on the note with the settings.
    pub(crate) fn row_commands(&self, place: Div, row: &VaultPath, cx: &Context<Self>) -> Div {
        let [renamed, trashed, opened, aside] = [(); 4].map(|()| row.clone());
        place
            .on_action(cx.listener(move |this, _: &OpenRow, window, cx| {
                this.open_row(opened.clone(), window, cx);
            }))
            .on_action(cx.listener(move |this, _: &OpenToSide, window, cx| {
                this.open_row_aside(aside.clone(), window, cx);
            }))
            .on_action(cx.listener(move |this, _: &Rename, window, cx| {
                this.rename_row(renamed.clone(), window, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveToTrash, window, cx| {
                this.trash_row(trashed.clone(), window, cx);
            }))
    }
}
