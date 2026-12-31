use crate::{
    change::{Bias, ChangeSet},
    selection::{Selection, Selections},
    view::Editor,
};
use gpui::{Context, MouseDownEvent, Pixels, Point, Task, Window};
use std::{ops::Range, time::Duration};

const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(16);
const AUTOSCROLL_SPEED: f32 = 0.3;

/// A selection being made with the mouse.
pub(crate) struct Drag {
    granularity: Granularity,
    origin: Range<usize>,
    /// Selections that the drag adds to.
    kept: Vec<Selection>,
    before: Selections,
    position: Point<Pixels>,
    _autoscroll: Task<()>,
}

impl Drag {
    /// What was selected when the drag started.
    pub fn before(&self) -> &Selections {
        &self.before
    }

    pub fn map(&mut self, changes: &ChangeSet) {
        self.origin = changes.map_offset(self.origin.start, Bias::Right)
            ..changes.map_offset(self.origin.end, Bias::Right);
        self.before = self.before.map(changes);
        for selection in &mut self.kept {
            *selection = selection.map(changes);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Granularity {
    Character,
    Word,
    Line,
}

impl Editor {
    pub(crate) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.sync(cx);
        self.finish_composition(cx);
        let is_plain = event.click_count <= 1 && !event.modifiers.modified();
        if is_plain && self.press_below_last_table(event.position, cx) {
            return;
        }
        let Some((offset, _)) = self.offset_for_position(event.position) else {
            return;
        };
        let granularity = match event.click_count {
            0 | 1 => Granularity::Character,
            2 => Granularity::Word,
            _ => Granularity::Line,
        };
        let origin = if event.modifiers.shift {
            let anchor = self.selections.primary().anchor;
            anchor..anchor
        } else {
            self.unit_around(offset, granularity)
        };
        self.drag = Some(Drag {
            granularity,
            origin,
            kept: if event.modifiers.alt && !self.is_single_line() {
                self.selections.iter().collect()
            } else {
                Vec::new()
            },
            before: self.selections.clone(),
            position: event.position,
            _autoscroll: Self::autoscroll(cx),
        });
        self.drag_to(event.position, cx);
        window.notify_text_selection_changed(&self.focus_handle);
    }

    /// Selects what a context menu at this point is about: the selection that the point is in, or
    /// else the word there.
    pub fn select_for_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.sync(cx);
        self.finish_composition(cx);
        if self.select_table_part_at(position, cx) {
            window.notify_text_selection_changed(&self.focus_handle);
            return;
        }
        let Some((offset, _)) = self.offset_for_position(position) else {
            return;
        };
        let is_in = |selection: Selection| {
            let range = selection.range();
            !selection.is_caret() && range.start <= offset && offset <= range.end
        };
        if self.selections.iter().any(is_in) {
            return;
        }
        let word = self.unit_around(offset, Granularity::Word);
        let is_word = self
            .display
            .text
            .slice(word.clone())
            .contains(char::is_alphanumeric);
        let selection = if is_word {
            Selection::new(word.start, word.end)
        } else {
            Selection::new(offset, offset)
        };
        self.set_selections_without_scrolling(Selections::new(selection, Vec::new()), cx);
        window.notify_text_selection_changed(&self.focus_handle);
    }

    pub(crate) fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((offset, affinity)) = self.offset_for_position(position) else {
            return;
        };
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.position = position;
        let granularity = drag.granularity;
        let origin = drag.origin.clone();
        let kept = drag.kept.clone();
        let reached = self.unit_around(offset, granularity);
        let selection = if reached.start < origin.start {
            Selection::new(origin.end, reached.start)
        } else {
            Selection::new(origin.start, reached.end.max(origin.end))
        };
        let selections = Selections::new(selection.with_affinity(affinity), kept);
        if selections != self.selections || selection.is_caret() {
            self.set_selections_without_scrolling(selections, cx);
        }
    }

    pub(crate) fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            self.update_revealed();
            cx.notify();
        }
    }

    fn unit_around(&self, offset: usize, granularity: Granularity) -> Range<usize> {
        let text = &self.display.text;
        match granularity {
            Granularity::Character => offset..offset,
            Granularity::Word => {
                let word = text.word_around(offset);
                self.display.clip(word.start, Bias::Left)..self.display.clip(word.end, Bias::Right)
            }
            Granularity::Line => {
                let line = self.display.line_at(text.row_at(offset));
                line.range.start..text.next_grapheme(line.range.end)
            }
        }
    }

    /// Scrolls while the pointer is held above or below the editor, or beside text that does not
    /// wrap.
    fn autoscroll(cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |editor, cx| {
            loop {
                cx.background_executor().timer(AUTOSCROLL_INTERVAL).await;
                let result = editor.update(cx, |editor, cx| {
                    let (Some(drag), Some(frame)) = (&editor.drag, &editor.frame) else {
                        return;
                    };
                    let position = drag.position;
                    let bounds = frame.bounds;
                    if !editor.display.wraps() {
                        let before = (position.x - bounds.left()).min(Pixels::ZERO);
                        let after = (position.x - bounds.right()).max(Pixels::ZERO);
                        let overshoot = before + after;
                        if overshoot != Pixels::ZERO {
                            editor.scroll_sideways_by(overshoot * AUTOSCROLL_SPEED, cx);
                            editor.drag_to(position, cx);
                        }
                    }
                    if editor.is_single_line() {
                        return;
                    }
                    let above = (position.y - bounds.top()).min(Pixels::ZERO);
                    let below = (position.y - bounds.bottom()).max(Pixels::ZERO);
                    let overshoot = above + below;
                    if overshoot != Pixels::ZERO {
                        editor.scroll_by(overshoot * AUTOSCROLL_SPEED, cx);
                        editor.drag_to(position, cx);
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        })
    }
}
