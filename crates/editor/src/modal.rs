//! What a mode needs that reads keys as commands, such as Vim mode.

use crate::{Bias, Selection, motion::Motion, view::Editor};
use gpui::{App, Context, Window};
use std::{ops::Range, rc::Rc};

pub(crate) type ReadTyping = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaretShape {
    /// A line between two characters.
    #[default]
    Bar,
    /// A box on the character after a caret, or on the last one that a selection reached.
    Block,
}

impl Editor {
    /// Gives typed text to `read` and leaves the document as it is. Characters from dead keys and
    /// input methods come when they are complete. Commands, keys with an action and the clipboard
    /// still change the document.
    pub fn read_typing(
        &mut self,
        read: impl Fn(&str, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.finish_composition(cx);
        self.read_typing = Some(Rc::new(read));
    }

    /// Typed text goes into the document again.
    pub fn insert_typing(&mut self) {
        self.read_typing = None;
    }

    /// Whether typed text goes into the document.
    pub fn inserts_typing(&self) -> bool {
        self.accepts_typing() && self.read_typing.is_none()
    }

    pub fn set_caret_shape(&mut self, shape: CaretShape, cx: &mut Context<Self>) {
        if self.caret_shape != shape {
            self.caret_shape = shape;
            cx.notify();
        }
    }

    /// Where a selection's head goes when it moves by rows on the screen, up when `rows` is
    /// negative. Keep the result to move on in the same column.
    pub fn moved_by_rows(&self, selection: Selection, rows: isize, window: &Window) -> Selection {
        let motion = if rows < 0 { Motion::Up } else { Motion::Down };
        (0..rows.unsigned_abs()).fold(selection, |at, _| self.moved(at, motion, window))
    }

    /// The rows of the document that are drawn as one line with `row`. There is more than one when
    /// a fold or a block covers the others.
    pub fn rows_drawn_with(&self, row: usize) -> Range<usize> {
        self.display.line_at(row).rows
    }

    /// Scrolls the row of an offset to a part of the screen's height, 0 for the top and 1 for the
    /// bottom.
    pub fn scroll_row_to(&mut self, offset: usize, part: f32, cx: &mut Context<Self>) {
        let (Some(bounds), Some(row)) = (self.bounds(), self.caret_bounds(offset, Bias::Right))
        else {
            return;
        };
        let top = bounds.top() + self.covered_top();
        let free = bounds.bottom() - top - row.size.height;
        self.scroll_by(row.top() - top - free * part, cx);
    }

    /// How many rows of text fit on the screen.
    pub fn page_rows(&self, window: &Window) -> usize {
        let line = self.style().text.line_height_in_pixels(window.rem_size());
        let height = self.bounds().map_or(line, |bounds| bounds.size.height);
        ((height - self.covered_top()) / line).max(1.) as usize
    }
}
