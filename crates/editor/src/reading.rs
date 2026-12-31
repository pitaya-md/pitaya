//! Showing the text for reading: the same decorations, with nothing revealed and no caret.

use crate::{motion::Motion, view::Editor};
use gpui::{Context, Pixels, Window};

/// How far an arrow key scrolls, in lines.
const LINES_PER_KEY: f32 = 3.;
/// How much of a page stays on the screen when the next one shows, in lines.
const LINES_KEPT: f32 = 2.;

impl Editor {
    pub fn is_reading(&self) -> bool {
        self.is_reading
    }

    /// Shows the text for reading, or for writing again. The place in the text, the selection and
    /// the folds stay.
    ///
    /// While reading, nothing can be typed, a click opens a link, and the keys that move the caret
    /// scroll. [`apply`](Self::apply) and a decoration's controls, such as a check box, still
    /// change the text, unless the editor is read-only. Copied text leaves out what is hidden. What
    /// a search selected is revealed when it is hidden.
    pub fn set_reading(&mut self, is_reading: bool, cx: &mut Context<Self>) {
        if self.is_reading == is_reading {
            return;
        }
        self.finish_composition(cx);
        self.is_reading = is_reading;
        self.update_revealed();
        cx.notify();
    }

    /// Whether the keyboard and the clipboard change the text.
    pub fn accepts_typing(&self) -> bool {
        !self.is_read_only() && !self.is_reading
    }

    /// Whether the selections reveal the hidden text around them.
    pub(crate) fn is_revealing(&self) -> bool {
        if !self.is_reading {
            return true;
        }
        let selected = self.selections.primary().range();
        let matches = self.matches();
        let index = matches.partition_point(|found| found.start < selected.start);
        matches.get(index) == Some(&selected) && self.display.hides(&selected)
    }

    /// Scrolls to where `motion` would take the caret.
    pub(crate) fn scroll_with(&mut self, motion: Motion, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = &self.frame else {
            return;
        };
        let line = self.style().text.line_height_in_pixels(window.rem_size());
        let height = frame.bounds.size.height - self.covered_top();
        let page = (height - line * LINES_KEPT).max(line);
        match motion {
            Motion::Up => self.scroll_by(-line * LINES_PER_KEY, cx),
            Motion::Down => self.scroll_by(line * LINES_PER_KEY, cx),
            Motion::PageUp => self.scroll_by(-page, cx),
            Motion::PageDown => self.scroll_by(page, cx),
            Motion::DocumentStart => self.scroll_to(Pixels::ZERO, cx),
            Motion::DocumentEnd => self.scroll_to(self.content_height(), cx),
            _ => {}
        }
    }
}
